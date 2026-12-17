# N-gram loader validation

**13 December 2026 · [Original review](2026-12-12-pr11-ngram.md) · [Roadmap](../todo/2026-12-12-ngram.md)**

This report covers the loader before gather optimization. See the
[follow-up measurements](2026-12-13-ngram-gather.md) for the new CPU path
and repeated R9700 controls.

The private checkout now accepts a native BF16 second shard or a standalone
IQ4_NL or BF16 table with a complete UD-IQ4_XS pair. The CPU lookup and GPU
weight plan retain their existing code. Table selection is independent of the
GPU. The default remains the bundled table. Keep BF16 experimental and Q8_0
outside serving until full-table tests are available.

## What changed since the PR review

- [The model loader](../crates/model/src/load.rs) verifies the complete base
  before [selecting the host table](../crates/model/src/ngram.rs). A replacement
  occupies the same second file slot. Its mapping, tensor descriptor and read
  handles replace the originals together. Prefetch clones an open handle.
- The server, CPU inspection commands and endpoint benchmark share the same
  explicit path and environment precedence. Generic GGUF reads and model
  discovery ignore the variable. The structural check cannot authenticate a
  same-shaped table's publisher. Use trusted files.
- The [endpoint manifest](../crates/benchrun/src/ngram.rs) checks reported
  selection against the client's actual files. Alternate benchmarks require
  the server's SHA-256 values. The [stock comparator](../tools/compare-xtx.py)
  rejects replacements even if the client hashes match the stock pair.
  For historical runs it fills in the original UD-IQ4_XS profile and sampling
  presets. A reported sampling override, different prefill or different output
  still prevents a match.

## CPU checks

The [loader tests](../crates/model/tests/ngram.rs) include two small synthetic
shards and selected row reads from sparse, full-length fixtures. They exercise
duplicate, missing, misplaced, truncated and unsupported tensors, split
metadata, first and last BF16 values, preserved MTP identity, restoration of the
stock table and unrelated opens. See also the [CLI](../crates/cli/tests/ngram.rs)
and [server configuration](../crates/server/tests/profile.rs) tests.

For a separate manual check, I used the real headers and exact byte ranges from
[ISTA][ista] and [Unsloth][uns]. Both BF16 payloads begin at byte 192 and use
256 bytes per row. The corrected loader's gathers matched independent BF16 bit
expansion for all 144 ISTA rows and all 16 Unsloth rows from the first position.
The overlapping bytes matched between publishers. I checked the Unsloth
`.gguf_file` with the real BF16 projector via `--print-config`. Sparse fixtures
were confined to directory inspection and selected row reads.

The server's opt-in hash mode matched [both stock hashes](../docs/setup.md).
The IQ4_NL tensor payload alone hashes to
`cd720cc0146767267d846b745fe9f2b70387e768f77801dea57b92cdcf4c53da`.
Neither full alternate file was downloaded or authenticated.

## Cloud R9700 regression check

The workspace checks passed, including 209 default CPU tests, formatting and
Clippy. The standard R9700 candidate run completed on the stock model. Its
timings were excluded because the current branch uses dense prefill with
293,748,736 scratch bytes. The fixed R9700 Q8 snapshot uses F16 prefill with
243,552,256 scratch bytes.

I ran the same stripped server twice under the original snapshot settings
(`PF_F16=1 KV_Q8_LEGACY=1`) with the unchanged cloud client, verified card,
driver, shards, workloads and runner. A third pass selected the same complete
IQ4_NL file explicitly via `AMD_ENGINE_NGRAM`. Startup and model metadata
confirmed the replacement. **All 45 cold completions matched the snapshot**
on text hash, lengths, finish reason, draft counts and round counts. All 21
cache replays matched on hashes and token counts. The comparator correctly
refused to treat the explicit replacement as a stock timing run. The two
bundled runs were eligible for timing comparison.

| Workload | Snapshot decode tok/s | Run 1 | Run 2 | Change in median prefill tok/s |
|---|---:|---:|---:|---:|
| copy | 230.135 | 229.274 (−0.37%) | 228.957 (−0.51%) | +3.26%, +1.85% |
| long | 242.101 | 241.059 (−0.43%) | 241.080 (−0.42%) | +0.90%, +0.40% |
| reason | 221.124 | 219.944 (−0.53%) | 220.295 (−0.37%) | +7.43%, +8.80% |

**Decode throughput remains a follow-up.** All six medians fell below the
range of the three reference medians. Compare each seed with its median across
the three reference runs, then take the median across seeds per workload. The
reported host time for PLE was 6.3–13.4 µs higher per round and draft wait was
18.9–26.7 µs higher. The runner warmed the table. The memory lock failed in all
three reference runs and both controls. These were automatic-clock runs of a
checkout with other changes since the snapshot. They do not isolate the cost
of this loader. Keep the existing XTX release gate. No local GPU was used.

The cloud checks used stock weights throughout. They leave full BF16 latency,
quality, memory pressure and cross-board performance open. A future paired
test should hold the entire checkout fixed except for the loader, interleave
builds, and capture page faults and CPU contention along with the same metrics.

## Next-token distributions

I ran a separate CPU reference experiment on `c81f253` with F32 activations
and F32 K/V. Each sequence started from empty state and used one forward chunk.
The trunk was always the updated stock UD-IQ4_XS. The reference read stock
embeddings normally. For each alternate table an isolated probe supplied only
the requested rows by exact key, failing if any were absent. This bypassed
format admission. No sparse file was used for inference.

The prompts were plain text without a chat template. For each list the last ID
was a scoring target only. Every preceding ID was supplied as input regardless
of the model's prediction.

| Text | Token IDs | Positions |
|---|---|---:|
| `1+1=2` | 16, 10, 16, 28, 17 | 4 |
| `The capital of France is Paris` | 760, 6511, 314, 9338, 369, 11751 | 5 |

An independent implementation of the hash from the primary GGUF header
matched all 144 addresses. I checked every HTTP range and length against
the pinned ISTA files. All 18,432 F32 values per alternate table matched an
independent decoder bit for bit. Q8_0 used four 34-byte blocks per row, each
with a little-endian half scale and 32 signed bytes. Repeating the stock
forward produced identical logits.

Each row below averages over the nine positions. KL uses the BF16-table
distribution as the first argument and natural logs over all 248,320 logits.
Total variation is half the sum of absolute probability differences. NLL is
the mean negative log probability of the supplied next ID in nats.

| Host table | Top token agrees with BF16 | Mean KL | Worst KL | Mean total variation | NLL |
|---|---:|---:|---:|---:|---:|
| IQ4_NL | 9/9 | 0.014932 | 0.068058 | 0.056495 | 3.36630 |
| Q8_0 probe | 9/9 | 0.003624 | 0.018680 | 0.020621 | 3.40369 |
| BF16 | 9/9 | 0 | 0 | 0 | 3.39316 |

Q8_0 was closer to BF16 on average, but two of the five prose positions
had larger KL than stock. Stock scored the supplied next IDs best on this tiny
sample. These observations cannot establish answer quality, predict speed or
replace a representative numerical gate. Preserve the user's explicit choice.

## Prompt locality

I rendered ten [benchmark workloads](../bench/workloads/README.md) with the
CPU CLI. Text files became one user message. Captured requests retained their
messages, tools and effort. I hashed all positions using the previous two
tokens across chunk boundaries. Repeats are one minus distinct row IDs divided
by lookups. Chunk columns reset the distinct set every 1,024 or 2,048 tokens
and sum the distinct counts before dividing. Real engine chunking also depends
on prompt tails, checkpoints, request scheduling and cache hits.

The last columns count distinct 4 KiB file pages touched by any byte in each
requested row, including rows crossing a page boundary. I used offset 192 and
strides 72, 136 and 256. These are footprint estimates for one complete pass.
OS read-ahead, eviction, prefaults, locking and concurrent requests change
actual I/O and memory use.

| Workload | Tokens | Unique rows | Repeats overall | 1,024 | 2,048 | IQ4_NL MiB | Q8_0 MiB | BF16 MiB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| multilingual | 269 | 3,800 | 11.7% | 11.7% | 11.7% | 15.1 | 15.2 | 15.7 |
| reason | 407 | 5,680 | 12.8% | 12.8% | 12.8% | 22.6 | 22.8 | 23.6 |
| copy | 1,307 | 14,040 | 32.9% | 30.7% | 32.9% | 55.5 | 56.4 | 58.0 |
| qwen-memory | 8,413 | 89,279 | 33.7% | 23.0% | 26.3% | 348.7 | 356.8 | 369.0 |
| qwen-toolcall | 10,542 | 118,861 | 29.5% | 20.8% | 23.3% | 461.8 | 473.3 | 490.2 |
| qwen-patch | 12,557 | 138,434 | 31.1% | 22.8% | 24.9% | 536.0 | 550.2 | 570.4 |
| long | 19,505 | 134,480 | 56.9% | 37.3% | 42.2% | 520.9 | 534.8 | 553.6 |
| long80k | 65,291 | 350,161 | 66.5% | 37.8% | 44.6% | 1,302.3 | 1,362.0 | 1,426.4 |
| long128k | 127,998 | 476,269 | 76.7% | 44.9% | 50.5% | 1,725.8 | 1,827.6 | 1,926.4 |
| long250k | 249,978 | 792,523 | 80.2% | 49.7% | 55.5% | 2,704.0 | 2,943.8 | 3,149.3 |

Try a direct gather first. Compare it with reusing one eight-head half at a
time, keyed by table identity and all eight row IDs. In a sequential simulation,
a 512-entry least-recently-used cache (2 MiB decoded data plus keys) hit 12.2%
of halves on reason, 19.7% on qwen-toolcall and 51.9% on long250k. Reusing an
already resident row saves dequantization but can still incur an extra copy.
Measure gather wait, faults and contention before spending RAM on this cache.
The loader introduces no row cache.

[ista]: https://huggingface.co/ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF/tree/5ad37d0645bfce69cab202c1077fad1243e25bed/ngram
[uns]: https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/tree/3260a77d6f04ad2a5b227b1915b6a1d148140fad/engram
