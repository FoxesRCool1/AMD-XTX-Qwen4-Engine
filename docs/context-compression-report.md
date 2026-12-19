# Context capacity and verification

The default remains 131,072 positions. The existing 262,144 setting still supports two resident sequences. Every larger setting requires Q8 KV and a single sequence. Use a dedicated test server and reserve space for the reply. A 524,288-position context with 4,096 positions reserved accepts 520,192 rendered input tokens. A full input leaves no space and returns HTTP 400.

This development branch combines the earlier capacity, prefill and verification experiments. The results below identify the individual builds used for measurement. The combined build has no independent million-token quality validation.

## Inspect the plan first

Use the first shard of the two-file Qwen4 model. Check that the selected GPU is idle and that no other model is loaded. On the development XTX, follow the [benchmark protocol](../bench/PROTOCOL.md). Use a fresh loopback port.

```sh
cargo build --offline --locked --release -p server
server="${CARGO_TARGET_DIR:-target}/release/crimson-server"
"$server" --offline --device '7900 XTX' --ctx 524288 --experimental-context \
  --kv q8 --seqs 1 --spec 2 --print-plan
```

Check `fits`, per-heap `short_bytes`, `hot`, `chunk` and `layers`. A saved snapshot can be passed via `--heap-snapshot FILE` with `--print-plan`. Plans do not allocate KV, run attention or evaluate answers. The server checks placement again when loading. A fixed `--kv-hot` ring never silently shrinks. To test a smaller ring, use a multiple of 1,024 between 4,096 and the context minus 1,024. Avoid combining a manual value with `KV_HOT`.

## Run the local experiment

```sh
"$server" --host 127.0.0.1 --offline --port 18247 --device '7900 XTX' \
  --ctx 524288 --experimental-context --kv q8 --seqs 1 --spec 2 --preload
```

Use a second terminal and an unused output filename.

```sh
python3 -IB tools/context_probe.py --port 18247 --tokens 500000 \
  --max-tokens 128 --warm --edit --out probe.jsonl
```

The client validates rendered token IDs, worker counts and cache reuse, then grades five versioned records. It compares a middle edit with an uncached replay in the same process. A wrong answer fails the command even when every input token was processed. Restart the server to obtain an independent cold load. Read `/v1/models` to verify `n_ctx`, `seq_ctx`, `kv_hot`, `prefill_chunk_tokens` and `experimental_context`. Native on-disk snapshots are disabled above 262,144. The default 4 GiB park allowance cannot hold a second complete large history. A rejected park can require recomputation.

## Testing the upper sizes

For 786,432 and 1,048,576 positions, inspect the plan again at the target size. Check the trained context of the loaded model. Validate 524,288 before 786,432 and 786,432 before 1,048,576. Monitor host memory and swap activity throughout the test. Stop if sustained swap-out begins. The example runs the plan only.

```sh
"$server" --offline --device '7900 XTX' --ctx 1048576 --experimental-context \
  --kv q8 --seqs 1 --spec 2 --print-plan
```

To run the capacity test on a dedicated local server, use the same arguments with `--host 127.0.0.1 --port 18247 --confirm-context 1048576 --preload` in place of `--print-plan`. The confirmation must match the requested size. The model and heap checks still apply.

## Optional experiments

Start a fresh process for each configuration. Inspect `prefill_chunk_tokens`, `prefill_batch_tokens`, `kv_hot` and `prefill_scratch_bytes` in the loaded model's metadata. Keep the same rendered input and check output tokens before comparing latency.

| Setting | Effect and limits |
|---|---|
| `PF_BATCH_TOK=auto` | Tries 8,192 and then 4,096 routed expert tokens on the XTX with F16 prefill and 2,048-token chunks. Numeric caps of 4096 and 8192 are available. Compatible XTX loads now default to auto. Set `PF_BATCH_TOK=0` for one chunk. The ring, heap budget, images and pending jobs can restrict batching. |
| `PF_STAGE_EXTEND=1` | Reuses idle mixer space for selected cold blocks when this increases the slot count. This requests single-chunk prefill. The original family area remains available as a fallback. |
| `PF_TRACE=1 PF_STAGE_STATS=1 PF_DC3_TIMING=1` | Records per-layer block demand, overflow, logical payload and GPU timing. These measurements use the existing submission fence. They do not measure physical PCIe traffic. |
| `PF_TRACE=1 PF_RF=span` or `PF_TRACE=1 PF_RF=detail` | Records phase times or sampled commands. See the [roofline analysis](../tools/roofline/ANALYSIS.md). Use one timer at a time. These diagnostics and stage statistics use single chunks. |
| `CRIMSON_KEEP_TAIL=1` | Preserves an editable checkpoint for eligible short, greedy append requests above 262,144 tokens. Repeating the append itself can require additional work. |
| `CRIMSON_W12=1` | Requests up to twelve verification columns for eligible solo generations. The normal width is four. Budgeted placement keeps the narrow path. |
| `CRIMSON_DRAFT_BRIDGE=1` and `CRIMSON_ADAPTIVE_MTP=1` | Independent switches to extend unambiguous draft continuations and reduce repeatedly rejected speculation. Both start off. |

## Single-slot memory plan

Approximate MiB for one sequence, Q8, 2,048-token prefill chunks, no expert offload and MTP depth 2. Device includes model weights, runtime and reserve. System RAM includes the mapped n-gram table, KV and system reserve. It overlaps the host heap. The BAR requirement is about 350 MiB. Check the actual snapshot before use.

| Positions | GPU ring positions | Host KV MiB | Pooled keys MiB | Ring MiB | Device MiB | RAM MiB |
|---:|---:|---:|---:|---:|---:|---:|
| 262,144 | 106,496 | 2,992 | 176 | 1,215.5 | 21,648 | 23,718 |
| 393,216 | 98,304 | 4,488 | 264 | 1,122 | 21,644 | 25,214 |
| 524,288 | 90,112 | 5,984 | 352 | 1,028.5 | 21,641 | 26,710 |
| 786,432 | 74,752 | 8,976 | 528 | 853.2 | 21,645 | 29,702 |
| 1,048,576 | 59,392 | 11,968 | 704 | 677.9 | 21,650 | 32,694 |

The GPU ring duplicates recent host cells. Reducing the ring saves device memory while preserving the full host history. In a separate short test on this XTX, reducing the ring from 106,496 to 16,384 positions saved 1,028.5 MiB. Moving one layer of routed expert weights to the host saved another 416 MiB and dropped median warm decode from 291 to 253 tokens/s. All five outputs matched. Only one 19,505-token fixture was tested in this comparison. Lossless compression saved at most 4.46% on 12.75 MiB of sampled Q8 cache. No live codec is enabled.

## Code and evidence

[PR #16](https://github.com/Maggus407/Crimson/pull/16) informed the placement audit. Budgeting uses the existing runtime buffers and physical heaps. [PR #18](https://github.com/Maggus407/Crimson/pull/18) informed the two extended sizes. [PR #17](https://github.com/Maggus407/Crimson/pull/17) is a separate prefill experiment. Regular chunks remain the default. The comparison build with optional routed expert batching ran its 384K tests with batching disabled. The 512K tests used the isolated context branch.

The status below separates token handling from task accuracy. The test archives contain deterministic synthetic code, tables, operations records and text. Positions and token counts are checked after templating. They exercise one task family. No independent million-token quality benchmark is claimed.

## Results on 17 December 2026

The 384K and 512K paths remain experimental. The original 512K test build only planned the two upper sizes. The combined development branch includes the confirmation check from the separate capacity build. No large-context setting is enabled by default.

| Sequence capacity | Cold inputs after templating | Latest-record task | Exact-date follow-up |
|---:|---|---|---|
| 393,216 | 250,000, 262,143, 262,144, 262,145, 385,247, 389,120 | 4/5 IDs through 262,145, then 3/5. No complete answer across these six inputs. | All five IDs correct in four of four checks, starting at 262,144 |
| 524,288 | 250,000, 393,215, 393,216, 393,217, 500,000, 510,623, 520,192 | Only the final input returned all five correct IDs. | All five IDs correct in seven of seven checks |

Every listed input had zero cached tokens on the first request. The warm follow-up reversed the service order. On the shared 250,000 input both builds matched prompt hashes, answer hashes and numbers of cached tokens. Repeating the 500,000 input after restarting the server reproduced the same token IDs, responses and grades over six requests. Cold time to the first visible token was 142.20 and 141.69 seconds. The 520,192 input took 148.99 seconds. The linked lookup on that archive still failed.

For both capacities an input one token short of the limit generated one token. A full input and a one-token overrun each returned HTTP 400. Editing a middle record resumed at 188,416 of 385,247 tokens and 237,568 of 500,000 tokens. The edited responses matched uncached recomputation exactly. Only the first answer included the new value. The single-slot server refused to park these histories under its 4 GiB limit and remained usable.

The 262,143 trial logged a driver fence fallback. It completed with no reset. Separate instrumented runs are excluded from speed claims. Later trials advised the OS to release unused clean weight pages after upload on the dedicated test server. This was an external measurement aid. The n-gram shard remained available throughout.

In an independent 32K test on the R9700, Crimson and llama.cpp with the same IQ4_XS file and Q8 KV preferred the older ID at the same seven of 35 positions. A run with Q8_0 weights did so at those seven and one more. These are first-digit logit comparisons with the correct prefix supplied. Original BF16 weights were checked only on shorter texts. This evidence points to model sensitivity to record order. It does not validate accuracy at 1M.

Quality remains unresolved. The original build made the same obsolete-record error at 32,768 tokens. Additional failures on linked records and exact formatting prevent release. Source-line replay and explicit dates change the task and are scored separately. Keep the existing defaults.

## Upper-capacity validation on the local XTX

The separate capacity binary from `8a439b7` enabled the 786,432 and
1,048,576 positions only with explicit confirmation of the planned size.
It used one sequence, Q8 KV, F16 prefill, a 2,048-token chunk, MTP depth
two and no expert weight offload. These results do not change the ordinary
server's admission rules.

| Capacity | Rendered input | Visible cold TTFT | Correct current IDs | Exact-date question |
|---:|---:|---:|---:|---:|
| 786,432 | 782,336 | 286.09 s, 282.78 s on restart | 3/5 | 5/5 |
| 1,048,576 | 1,000,000 | 463.88 s, 435.22 s on restart | 3/5 | 5/5 |
| 1,048,576 | 1,044,480 | 466.65 s | 2/5 | 5/5 |

Both million-token requests had zero cached tokens. After a restart the
input IDs and six response hashes matched, including the same obsolete IDs.
The warm follow-up reused 1,000,040 tokens and took 355 and 348 ms. The
request with one token reserved at 1,048,575 used the preceding prefix and
generated exactly one token. Inputs of 1,048,576 and 1,048,577 returned HTTP
400. The analogous three checks at 786,432 also passed. A separate direct
engine test exercised the last valid address, rejected out-of-range calls
and reproduced full logits and the final K/V bytes after rollback.

Three earlier attempts were interrupted by the host swap guard. The two
completed late runs used an exclusive model window and incremental release of
clean, uploaded weight pages on the test host. Neither showed page-out or a
driver error. Those mitigations and the small sample limit extrapolation to
machines running other large jobs. The 1M replay demonstrates capacity and
repeatability. Linked retrieval and the current-record task still fail.
These results do not establish reliable million-token retrieval.

## Direct engine layouts

Commit `0834b97` validates the layout before allocation. The direct decoder
rejects the unsupported 196,608-position sliced layout and two sequences at
1M. The capped pair-union bitmaps and totals use at most 16,416 shared bytes.
Prefill allocation and dispatch agree on the decoder's actual ring, including
an explicitly resident cache. On the related instrumentation branch, 14 XTX
processes checked invalid layouts before submission and compared exact
selections, checkpoints, K/V and logits for 18,753-token fixtures. These
short parity fixtures complement the separate deep endpoint checks.

The optional DC3 experiment on a separate branch reused idle scratch space
without growing the prefill buffer. On the 500,000-token input the median of
five paired prompt-time reductions was 12.39 s, or 9.12 percent. The answer
hash was unchanged in all pairs. The measured server revision was
`0f5d9d3`. Neither this experimental allocator nor expert batching is a
new serving default.
