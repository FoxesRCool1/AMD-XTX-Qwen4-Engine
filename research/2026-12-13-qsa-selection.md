# LQ3 · What Qwen4 selected on the local RX 7900 XTX

**Keep the 512-block default.** Across 24 matched pairs the indexer selected the complete answer value somewhere in the question in every case. The clearest place to investigate selective expansion is the last prompt position, where the model decides how to start its reply. A separate Q8 control moved 23 of 200 development questions between right and wrong with a net gain of one. Prioritize numerical attribution in LQ4 before changing attention budgets.

[Reproduce the study](../bench/results/lq3-xtx-20261213/README.md) · [Measurements](../bench/results/lq3-xtx-20261213/summary.txt) · [Free answers](../bench/results/lq3-xtx-20261213/comparison.txt) · [Roadmap](../todo/2026-12-12-long-context-quality.md)

## Which information made it through?

I matched one exact answer to one failure within the same LQ1 archive and task type, without reuse. Among maximum-size matchings I minimized the sum of absolute differences in mean evidence position. The selection used only the two frozen LQ1 development runs and evidence locations. It includes all seven positive task types, 13 pairs at 25K, five at 80K and six at 128K. Questions with no answer have no gold span. The holdout and 256K tiered cache were excluded.

There are 50 evidence records and 38 answer strings per group. A record can contain an identifier while the answer occupies another block. For each string, I also checked whether **one layer at one position** selected every four-token block intersecting the string. Layer and position can differ between strings in the same answer.

| Phase | Complete values on successes | Complete values on failures | Mean record hit rate on successes | Mean record hit rate on failures |
|---|---:|---:|---:|---:|
| Question text | 38/38 | 38/38 | 83.74% | 84.91% |
| Format instruction and chat suffix | 38/38 | 38/38 | 65.43% | 65.94% |
| Last prompt token, predicting the first reply token | 30/38 | 23/38 | 72.36% | 78.96% |
| Remaining forced predictions | 38/38 | 38/38 | 97.96% | 98.52% |

Record hit rate is the fraction of record × layer × position combinations with at least one selected block overlapping the record. Average within each case, then across cases. During the question, successes had higher hit rates in 11 pairs and lower rates in 13. Reconstructed attention mass on an evidence record averaged 4.39% per head on successes and 4.17% on failures. The corresponding means for the answer text alone were 0.505% and 0.441%. A record appearing in the selection does not establish that the model used the right part of it.

## Where a larger budget could matter

At the last prompt position, six pairs had more completely visible values in the successful case, one favored the failure and 17 tied. Among individual failed-case layer/record misses at this position, 69 best overlapping blocks ranked 513–1,024, 42 ranked 1,025–2,048 and seven ranked lower. A single block can cover only part of the value. The following calculation instead requires every block of each value in the same layer.

| Budget in four-token blocks | Successes | Failures |
|---|---:|---:|
| 512 observed | 30/38 | 23/38 |
| 1,024 with scores held fixed | 34/38 | 32/38 |
| 2,048 with scores held fixed | 38/38 | 38/38 |

This is a coverage calculation. Allowing extra blocks would change the softmax denominator, layer outputs and later scores. The calculation cannot predict an accuracy gain. Start LQ7 with 1,024 blocks at the final prompt position only, compare actual answers, and include regressions, first-token latency and memory. The small number of discordant pairs makes this exploratory.

## The Q8 control changed real answers

The LQ1 binary predates the [Q8 writer correction](2026-12-12-q8-quality.md). I used `KV_Q8_LEGACY=1` for the primary trace. I also ran the same executable with the newer rounding rule. Both runs use LQ1's F16 prefill, 2,048-token chunks and resident Q8 at context 131,072. The newer server's dense prefill default is outside this comparison.

| Free generation with native MTP | LQ1 rounding | Revised rounding | Fixed | Regressed |
|---|---:|---:|---:|---:|
| 25K, archive 0 | 21/50 | 24/50 | 4 | 1 |
| 25K, archive 1 | 19/50 | 23/50 | 4 | 0 |
| 80K | 30/50 | 24/50 | 0 | 6 |
| 128K | 29/50 | 29/50 | 4 | 4 |
| **Development** | **99/200** | **100/200** | **12** | **11** |

The old rule reproduced the two saved LQ1 runs. All 204 response signatures per run, including four cache repeats, matched. A fresh server also reproduced all 204 revised-writer signatures. Each signature includes delivered text, stop reason, tool-call flag and reasoning-presence flag. Single-value retrieval rose from 34/40 to 38/40 with the revised writer. Correct abstentions fell from 36/40 to 33/40 and versioned retrieval fell from 6/20 to 3/20. The paired sign test over the 23 changed grades gives a nominal two-sided p of 1.0. Shared documents, multiple comparisons and small subgroups limit inference. The six losses at 80K warrant diagnosis on those cases. They do not establish a general length effect.

Within the 48 traced requests, the first greedy choice changed ten times. Seven switched from `[]` to an opening bracket and quote, and six of those became exact in free generation. For example, `dev-0-25000-05` now returns the correct single value, while `dev-2-80000-48` goes from a correct set to an empty answer. The matched subset alone would suggest 24 to 28 exact. Use the full 200 questions to judge the trade-off.

## What was measured

* **GPU observations.** The opt-in diagnostic copied post-RoPE queries, the visible indexer scores and the shader's ordered 512 block IDs at each of ten trunk QSA layers. The primary trace covers 894 question positions, 1,536 format and suffix positions and 552 predictions, totaling 29,820 layer observations. The entire selected set agreed with descending recorded score and lower block index on ties. Ranks and cutoffs are computed on the host from these shader scores.
* **Host reconstruction.** The CPU recomputed per-head softmax mass over the recorded selection plus the visible incomplete tail using the captured Q and Q8 keys. It rounds Q and dequantized K to F16 for paired prefill and uses F32 for step queries. Reduction order can differ from GPU partials. Mass is measured before gating, and is diagnostic rather than a causal contribution score.
* **Forced answers.** The trace follows the NR3 plain-step protocol after a shared, byte-checked archive checkpoint. Gold is one sorted, compact JSON array. For each token we saved its full-vocabulary natural log probability, rank and top prediction under the correct preceding tokens. The median probability of the canonical opener was 0.720 on successes and 0.255 on failures. Other correct serializations exist, including fenced replies. Forced tokens reveal the target, so later high coverage cannot demonstrate unassisted recall.
* **Controls.** Traced and uninstrumented processes produced byte-identical prediction records for all 552 steps under each rounding rule. Per-head reconstruction and readbacks cost time and host memory. No throughput benchmark or speed claim is made. The normal server ran without the diagnostic feature. No serving defaults changed.
