# Cold Q8 history sweep on the RX 7900 XTX

This is an experimental path for one text sequence at context 524288. The
normal build and the default environment retain the existing cache policy.
The feature also enables extended DC3 staging with expert batches so the
same executable can provide a matched X control.

## Layout and lifetime

Ten trunk caches share one device allocation. During decode, each cache has
its usual two rings followed by pooled and raw indexer keys. The Vulkan
buffer views carry both a device address and a copy offset. The decoder owns
the allocation and frees it once. During a sweep the indexers are packed at
the end of the allocation. MTP, decode slots, GDN state, checkpoints and PLE
remain separate. No extra full history is allocated at handoff.

Each K or V cell occupies 544 bytes. A 2048-position page across both
planes costs 2.125 MiB. The experiment limits the two planes to 280 pages
(595 MiB) out of 935 MiB of ring payload. The remaining 340 MiB is unused
within that allocation. The admission plan already includes the batch.
On this board, moving from 2048 to 8192 costs 290.625 MiB of device memory,
48.025 MiB of BAR and 96 MiB of host gather space. Device and BAR have
distinct Vulkan heap indices. The 8192 prefill scratch is 710.067 MiB.
It stays allocated across the transition, preserving the hidden row.

For a batch ending at exclusive position e, D is ceil(e / 2048). Each
layer keeps h = min(D, floor((280 - D) / 9)) pages, or zero in plain mode.
The first 10h pages are interleaved by page then layer. The active layer
borrows the remaining contiguous suffix. The planner checks that previously
written cells still needed by the private prefix were resident. It rejects
a history larger than the pool. Selection, causality, partial boundaries,
RoPE and indexer positions stay logical.

Before the first chunk of a layer, copy the old suffix from the host into
the two planes. After the last reader, mirror only fresh real positions
back to the host. Barriers protect reuse. Finish the last batch, move the
indexers to their decode offsets in ascending order, refill all ten rings
from the mirror and invalidate the slot maps. The prompt driver finishes
at a fenced boundary on disconnect and discards incomplete state on error.
Snapshot export refuses the temporary layout.

## Reproduction

Follow the local checks in CLAUDE.md and bench/PROTOCOL.md before using the
GPU. Select the local XTX and the two-shard Qwen4-35B-A3B UD-IQ4_XS MTP model.
Run the CPU planner with Python 3.10+ and NumPy.

```sh
python3 tools/roofline/crimson_kv_sweep.py --verify
python3 tools/roofline/crimson_kv_sweep.py --tokens 524288 --verify
python3 tools/roofline/crimson_kv_sweep.py --slots 4096 --verify
cargo test --locked --release -p engine --features kv-replay --lib
```

For GPU diagnostics, use a fresh process for each ignored test. No tracing
or stage overrides should be set. Prebuild before timing.

```sh
export PF_BATCH_TOK=8192 PF_MAX_TOK=2048
cargo test --locked --release -p engine --features kv-replay --lib \
  batch::sweep::deep_layer -- --ignored --nocapture --test-threads=1
PF_KV_SWEEP=pinned cargo test --locked --release -p engine --features kv-replay --lib \
  batch::sweep::handoff -- --ignored --nocapture --test-threads=1
```

The layer replay uses the RF input fingerprint and reaches position 491520
with the real model. After layer 35 the one-shot test can release finished
caches to fund the separate diagnostic history. Restore the residual,
pending expert data and recurrent state before each sample. Measure layers
36 through 38 and the mixer, projections and attention of layer 39. The
candidate interval includes mirroring the new cells. For the local control
only, preload the historical suffix before timing. The overlap arm uses a
second queue in the same compute family, semaphores at start and join, and
both GPU timestamps on the first queue. Selection dumps run outside timing.

## Endpoint procedure

Build a single executable with
`cargo build --locked --release -p server --features engine/kv-sweep`.
Use `PF_STAGE_EXTEND=1 PF_MAX_TOK=2048` for all four configurations. Leave
trace, profiling, RF and stage counters unset.

| Arm | PF_BATCH_TOK | PF_KV_SWEEP | Active history |
|---|---:|---|---|
| single | 0 | unset | DC3 X, one chunk |
| x | 8192 | unset | DC3 X, four chunks |
| plain | 8192 | plain | one layer, no private pages |
| pinned | 8192 | pinned | one layer, shrinking private pages |

For each workload (`rf` and `code`) run five blocks of four. Alternate
pinned, x, plain, single with the reverse order. Use a fresh private output
directory ending in `-PAIR-WORK-ARM` for each process. Run the server
on a free loopback port with these options, substituting the log paths.

```sh
target/release/crimson-server --host 127.0.0.1 --offline --device '7900 XTX' \
  --port 18248 --ctx 524288 --experimental-context --kv q8 --kv-hot 90112 \
  --seqs 1 --spec 2 --preload --round-log "$out/rounds.jsonl" \
  --test-token-log "$out/tokens.jsonl" >"$out/server.log" 2>&1
```

Once loaded, run the matching client once. For example, for pinned RF use
`python3 -IB tools/roofline/kv_capture.py --port 18248 --arm pinned --workload rf --out "$out/client.json"`.
The client warms with novel.txt, exercises disconnect on an uncached copy
2.5 seconds after streaming headers, then issues a greedy request with
checkpointing enabled. It rejects any prefix hit. Cancellation latency is
an upper bound to the first idle metrics response, polled every 10 ms.
The main measurement starts just before POST and stops at first visible
content. Prompt construction, tokenization checks and server preload are
outside the timer. The code review history is deterministic synthetic
Rust development data, rendered as one user message like RF. It contains
no private repository text.

Collect `tools/roofline/sensors.py` output as sensors.csv and sample board
VRAM every 250 ms in usage.tsv (Unix seconds, VRAM bytes, optional other
columns). Keep the binary's sha256sum line and a final `status=0` on clean
monitored shutdown in run.log. Keep raw logs private, especially token IDs.
Pass successful output directories to `tools/roofline/kv_report.py`. It
checks fingerprints and writes one CSV row per measurement. Time differences
are computed within each block before taking the median.

## Local results, 18 December 2026

### Last full RF batch

Positions 491520 through 499711 have four private pages per layer,
so the K and V suffix transfers total 525,860,864 bytes. The X control
has 25,178 stage slots in mixer scratch. The previous family-only plan
has 14,297. The two queues are compute queues with transfer support in
one family. There is no dedicated transfer family on this configuration.

[GPU timestamps](kv-sweep-layer.csv) include two discarded warm-ups and
seven measured samples per arm, alternating order.

| Layer 36 to end of attention 39 | Median ms | Paired median vs X, ms |
|---|---:|---:|
| DC3 X | 230.62 | 0 |
| Preloaded local | 167.33 | −64.62 |
| Serial | 181.64 | −49.22 |
| Two queues | 183.28 | −47.34 |

The two-queue path cost a paired median 1.99 ms more than serial. Its net
cost over preloaded was 16.43 ms, including contention. These timestamps
do not isolate the instant when the copy finished. Serial therefore runs
at the endpoint. The replay matched all 4,194,304 ordered block IDs,
8,912,896 new KV bytes, 268,435,456 residual bytes and 67,108,864
projection bytes for all three local arms against X.

At 499999 positions the planner counts 154.575 GB of explicit transfers
with shrinking private pages and 174.963 GB with plain storage. The final
287-position batch leaves 6144 private positions per layer. The last
input token goes to decode. These are payload estimates, not measured
PCIe traffic. The optional 4096-slot reuse case is CPU-only.

### Handoff and restore

The isolated 98591-position test compared X, plain and pinned on one
decoder. Each candidate started with different poison values in the
trunk allocation and host planes. The exported snapshot matched across
1,315,556,928 bytes. The last residual row of each batch, all logits,
greedy predictions, MTP draft IDs and margins matched across 2,341,421
32-bit words. This includes three teacher-forced steps at the end and
three after each restore, first at 92160 and then at 51200. The latter
rolls back past the first private-prefix shrink. Full logits and snapshot
comparisons cover this targeted test. The 500k endpoint checks cover
generated token IDs, visible answers and the recorded round decisions.

### Cold 500k endpoint

The [40 individual runs](kv-sweep-endpoint.csv) record visible TTFT,
server prefill, peak board VRAM, cancellation latency and position,
the first three decode rounds, and parity digests. The RF request has
the same input and answer digests as the archived RF500-X result.
Each arm uses 245 checkpoints and identical weight placement with no
host expert layers. All server runs use the same release binary on RADV
Navi31, Mesa 26.3.1, with high clocks. Host n-gram pages were unlocked
across the series. VRAM includes other board users and is sampled,
so small differences do not measure allocation sizes.

The table reports five-run medians except for the two maxima. Round
times are the median at each of the first three decode positions.

| Workload | Arm | TTFT s | Prefill s | Max MiB | Cancel ms | Max cancel ms | First 3 rounds ms |
|---|---|---:|---:|---:|---:|---:|---|
| rf | single | 126.268 | 126.079 | 23381 | 82.4 | 93.1 | 10.98 / 10.06 / 9.71 |
| rf | x | 113.503 | 113.312 | 23764 | 31.1 | 1382.9 | 11.32 / 10.22 / 9.82 |
| rf | plain | 103.336 | 103.142 | 23751 | 92.5 | 123.4 | 11.60 / 10.74 / 9.80 |
| rf | pinned | 102.420 | 102.229 | 23804 | 92.3 | 1414.1 | 11.37 / 10.60 / 9.81 |
| code | single | 124.151 | 124.046 | 23381 | 51.5 | 369.1 | 10.94 / 10.36 / 9.10 |
| code | x | 112.622 | 112.517 | 23775 | 72.3 | 1382.3 | 11.21 / 10.52 / 9.25 |
| code | plain | 103.586 | 103.456 | 23777 | 103.5 | 144.6 | 11.93 / 10.64 / 9.18 |
| code | pinned | 102.358 | 102.253 | 23720 | 61.7 | 113.1 | 11.68 / 10.79 / 9.10 |

### Paired results and decision

Each entry is the median of five within-block differences in seconds.
Negative values mean the first arm finished earlier. Differences of
the separately reported arm medians can differ from these values.

| Comparison | RF TTFT | RF prefill | Code TTFT | Code prefill |
|---|---:|---:|---:|---:|
| x − single | −12.765 | −12.767 | −11.457 | −11.458 |
| plain − x | −10.477 | −10.480 | −8.894 | −8.895 |
| pinned − x | −11.223 | −11.223 | −10.027 | −10.028 |
| pinned − plain | −0.839 | −0.842 | −1.229 | −1.203 |

Pinned reduced TTFT in all ten comparisons against batched X. The median
within-pair reduction was 9.92% for RF and 8.84% for code. Most of the
additional gain beyond batching came from keeping the active layer local.
Pinning saved a further 0.45–1.60 seconds over plain in individual pairs.
The short cancellation probe occasionally crossed another 8192-token
boundary. Both X and pinned had release delays above 1.3 seconds. Five
samples per workload do not establish tail latency at full depth.

Five endpoint attempts were stopped for host swap-out and repeated at
the same position in the order. The CSV retains the largest system-wide
10-second swap-out sample in each accepted run, including a 40.61 MiB
sample for RF plain in block 3. No GPU fault was logged. During separate
diagnostics, one upload also triggered the swap guard and one extra
replay allocation was refused. The completed replay released unused
draft and slot buffers before allocating the diagnostic arena. The endpoint
kept all of them throughout.

All arms emitted the same 41 RF tokens and 68 coding tokens per workload.
The recorded MTP decisions and rounded margins also matched. RF accepted
27 of 28 drafted tokens and code accepted 41 of 53. RF still returned
obsolete release IDs for alder and cedar, scoring 3/5. Keep the path
opt-in. The retrieval gate remains open and visible TTFT is well above
60 seconds.
