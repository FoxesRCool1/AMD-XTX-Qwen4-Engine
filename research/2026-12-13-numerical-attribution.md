# LQ4 · Where the two Q8 writers first diverge

**Keep the current writer and 512-block budget for now.** At the first sparse attention layer the two recorded XTX runs chose identical blocks on all 2,982 observed rows. The attention weights on those blocks already differed. In a separate controlled CPU experiment, changing the cache codes at just that layer was sufficient to change the next expert sets and later block choices. A global change to the indexer's tie rule has little support in these data.

[Evidence and replay](../bench/results/lq4-xtx-20261213/README.md) · [LQ3 sample design](2026-12-13-qsa-selection.md) · [Research queue](../todo/2026-12-12-long-context-quality.md)

The R9700 SSH connection closed before card verification. GPU work stopped there. This study combines archived XTX observations, a fresh CPU reference and a CPU rescore of earlier R9700 logits. All three use Qwen4-35B-A3B UD-IQ4_XS. The three experiments answer different questions. No new GPU timing, kernel change, server default or holdout evaluation is included.

## Six losses in the same 80K archive

The original writer uses the full-precision scale to choose codes. The revised writer uses the stored half scale and rounds ties to even. Both free runs used Q8 K/V, F16 prompt products, chunks of 2,048, native MTP depth two and the same LQ1 prompts. [Rechecking the responses](../bench/results/lq4-xtx-20261213/trace.txt) confirmed all repeats, including the four cache replays. Across 200 development questions the revised writer gained 12 and lost 11. In the 80K document it gained none and lost six, moving from 30 to 24 exact. These questions share one archive and were singled out after observing the results.

| Case suffix | Correct answer | Revised output | What happened |
|---|---|---|---|
| 20 | empty array | 84030 | Copied the value of `cfg_11348_old` for missing `cfg_11348` |
| 30 | 15969 | empty array | Abstained despite a match |
| 32 | 63567 | object with nested answer string | Correct ID, wrong structure |
| 39 | 60670 | object keyed by release ID | Correct ID, wrong structure |
| 40 | empty array | 72702 | Copied the value of `cfg_30280_old` for missing `cfg_30280` |
| 48 | 59791, 67870, 32515 | empty array | Lost all three members |

The required format is a JSON array of unique strings. Both malformed answers remain failures. Across the entire development split, all five new false positives on missing keys matched a supplied decoy. A verifier for exact identifiers and output types is worth testing separately. It must also measure incorrect rejections and the cost of any retry.

Only 32 and 48 were in the previously selected LQ3 trace sample. In case 32 the best full-value rank at the last prompt position improved from 229 to 183, inside the existing budget both times. The probability of the canonical opening `["` fell from 91.70% to 9.55%. The greedy choice changed to `[`. Given the correct opener, all five digits still ranked first. In case 48, all three values were visible during the question. At the final prompt position their best full-value ranks moved from 1,268 / 320 / 1,416 to 1,289 / 520 / 1,213. The one fully covered value crossed the cutoff. The greedy choice changed from a code fence to `[]`. Expanding the last-position budget could be tested on this case, but these ranks alone cannot predict a recovery.

### Independent 80K reference

A [fresh llama.cpp CPU run](../bench/results/lq4-xtx-20261213/summary.txt) answered **32/50** correctly, including five of the six regressions. All 50 responses reached an end token within 33 generated tokens, so the CPU cap of 48 versus 96 on the server did not bind. Five replies needed JSON cleanup. [Raw and cleaned responses](../bench/results/lq4-xtx-20261213/cpu.jsonl) are preserved. I verified the full ID hashes against LQ1, restored the 79,872-token prefix between tails and [repeated the first question](../bench/results/lq4-xtx-20261213/restore.txt) after the sweep. All 248,320 logits at the first prediction matched byte for byte.

| Pair on the same 50 questions | Both correct | Only XTX correct | Only CPU correct | Both wrong |
|---|---:|---:|---:|---:|
| Original XTX vs CPU | 28 | 2 | 4 | 16 |
| Revised XTX vs CPU | 23 | 1 | 9 | 17 |

On case 32 the CPU returned a valid array with the ID from revision 29, `78429`. The question asks for the latest revision, 48. The revised XTX answer contained that revision's ID but failed the schema check. Different failure modes can produce the same grade. The CPU reference uses F16 K/V, its own operators and greedy generation without MTP. It establishes an independent comparison on the same inputs. Comparing these totals cannot isolate a cache precision effect.

## The first observed change on XTX

The [paired trace](../bench/results/lq4-xtx-20261213/trace.txt) covers 48 matched requests with forced continuation and ten QSA layers. Each row is a case, position and layer. Layer numbers use zero-based positions in the full model. Selection is observed on the card. The CPU reconstructs per-head pre-gate attention mass from the captured query and keys.

| Layer | Rows with different selected sets / 2,982 | Blocks replaced per row | Rows with a tracked mass change above 0.0001 |
|---|---:|---:|---:|
| 3 | 0 | 0.00 | 829 |
| 7 | 2,375 | 1.41 | 1,134 |
| 11 | 2,980 | 5.49 | 1,797 |
| 19 | 2,982 | 32.80 | 2,707 |
| 35 | 2,982 | 105.72 | 2,734 |
| 39 | 2,982 | 85.44 | 2,360 |

Layer 3 also had identical cutoffs, tracked scores and ranks. Some reconstructed mass differed in 2,668 rows. At layer 7 the tracked scores changed on every row. Across all layers **26,206 of 26,229** changed selections had a unique cutoff score on both sides. The remaining 23 only indicate possible ties. Changes to tracked block ranks occurred 397,480 times in 487,410 comparisons, with 11,895 actual membership changes.

At the final prompt position I summed block replacements across the ten layers for each case. The seven gains ranged from 308 to 560, the three losses from 293 to 601 and the 38 unchanged grades from 283 to 694. A high replacement count alone would flag many stable answers.

On 552 canonical predictions, 20 greedy choices changed. The target improved rank 17 times and declined 15 times. Ten opening tokens changed in the 48 questions. Eight of the ten changed free-generation grades in this subset coincided with an opener flip. The archive stores target log probability, rank and top ID only. A full-vocabulary KL between these two XTX writers cannot be recovered from it.

## Isolating one layer on the CPU

I took the first 4,096 identical IDs from the 80K archive and ran the llama.cpp CPU build in fresh contexts. In layer 3 alone, a [callback](../tools/lq4_intervene.cpp) applied either writer to post-RoPE K and reshaped V, then passed reconstructed values to the ordinary F16 cache. All later layers used their usual F16 caches. The incoming K and V arrays matched exactly. The reference arm used the legacy rule for both planes. The three other arms updated K, V or both.

| Revised planes | Layer 3 top-eight set changes / 4,096 | Layer 7 top-512 set changes / 2,045 | Top token changes / 128 | Median KL | Mean KL |
|---|---:|---:|---:|---:|---:|
| K | 122 | 1,758 | 15 | 0.0380 | 0.2913 |
| V | 104 | 1,747 | 17 | 0.0271 | 0.5108 |
| K and V | 132 | 1,762 | 19 | 0.0332 | 0.5772 |
| Legacy repeat | 0 | 0 | 0 | 0 | < 1e-15 |

The [results from two processes](../bench/results/lq4-xtx-20261213/intervention.txt) matched exactly. The second explicitly required equal legacy activations, selected IDs and all 128 logit vectors on replay. The first sparse layer kept every block choice. With both planes revised, the first pre-gate output and router logits changed at position zero, the first expert set changed at position one, and the first layer 7 selection changed at 2,061. Selection statistics start at position 2,051, the first query with 513 complete blocks.

[KL in nats](../bench/results/lq4-xtx-20261213/positions.txt) is legacy to intervention over the vocabulary every 32 tokens, starting at position 31. These are **user-provided source code positions**, outside the answer distribution. Eight of 19 flips with both planes revised involved an end token. A single position at 479 contributed KL 19.35. This is a sensitivity test. It gives no answer accuracy estimate and cannot establish the exact failure path at 80K.

### Fixed-input controls

[Layer 3 data](../bench/results/lq4-xtx-20261213/layer.txt) isolate the arithmetic on identical CPU projections.

* **Quantization.** Among 2,097,152 components per plane, using the stored scale changed 14,722 K codes and 12,602 V codes under the old tie rule. Switching to nearest-even after that changed only one K and four V codes. Total squared error decreased slightly in both planes.
* **RMSNorm and RoPE.** A modeled 32-lane FP32 reduction differed from FP64 accumulation by relative L2 5.03e-8 on normalized K. With the recorded normalized inputs, the fused first product exactly reproduced all recorded rotated K components. Split products changed 107,433 components, with maximum absolute error 4.77e-7. The actual GPU reduction order and contraction remain unmeasured here.
* **Pooling and top 512.** The engine averages four raw F16 keys before normalization and rotates at the first position. FMA versus split changed five stored pool components and zero selected sets. The FP32 norm variant also changed zero sets. Normalizing before averaging changed 1,983 sets and using the last position changed 2,015. Those are deliberately incorrect controls. Direct sorting of llama.cpp's recorded scores matched all 2,045 sets with zero boundary ties. Host dot products with even the recorded pooled keys missed one set at position 3,203. That residual merits checking score accumulation order.
* **Router and softmax.** On fixed router logits the engine's descending-logit rule reproduced all 4,096 sets. At position 848 two experts swapped order inside the top eight. The eighth-to-ninth gap was below 0.001 at 169 positions. In a separate 624-head sample, FP32 versus FP64 attention softmax changed pre-gate outputs by relative L2 4.42e-7. Changing both Q8 planes gave 1.11e-3. The host F16 reconstruction itself differs from recorded CPU attention by 7.73e-5. These comparisons isolate substitutions within a reconstruction.

## Frozen 9.1b distributions

The [F16 product](../bench/results/lq4-xtx-20261213/estored.txt) and [dense](../bench/results/lq4-xtx-20261213/efinal.txt) R9700 archives both use the revised writer. They isolate prefill arithmetic at 1,024-token chunks. The dense setting uses two products for routed experts. Each rescore compared the same seven sets with the frozen llama.cpp CPU and Vulkan references. The earlier [cross-card study](2026-12-12-q8-reproduction.md) documents device dependence.

| Setting | Sets in spread | Mean KL from Vulkan | Vulkan top-1 agreement | NLL shift from Vulkan ± paired SE |
|---|---:|---:|---:|---:|
| F16 products | 5/7 | 0.0170 | 95.7% | +0.00199 ± 0.00273 |
| Dense | 7/7 | 0.0168 | 95.6% | +0.00035 ± 0.00283 |

The F16 gate failed by two choices on deep text and one on deep agent turns. Each set must meet both conditions, which explains the dense pass despite slightly lower pooled agreement. The [direct paired comparison](../bench/results/lq4-xtx-20261213/ranks.txt) gives KL(F16 ‖ dense) 0.00334. Of 6,971 scored targets, 84 changed top choice and 73 of those had an F16 margin below 0.5. The recorded next token improved rank 161 times and worsened 154 times. It moved into first place 26 times and out 24 times. Deep code alone had nine gains and 15 losses. No step-only set changed. These scores stop at 20K.

## What remains open

Keep LQ4 open for a direct, matched R9700 trace when the designated host is available. Start with the six failures and stable controls from the same archive. Keep the 2,048-token F16 product profile fixed across writer settings. At the final prompt position and first differing prediction, compare full logits on identical histories, pre-gate activations and layer 3 expert sets. Follow that with layer 7 score margins. Check both traced and ordinary outputs. Case 32 is a control for strong selection despite malformed output. Case 48 is a candidate for a subsequent last-position budget experiment. No evidence here justifies reverting the Q8 fix or applying a different pooling order.
