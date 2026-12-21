# Guarded long-context checks on the RX 7900 XTX

Use a dedicated checkout and the verified local two-shard Qwen4-35B-A3B UD-IQ4_XS model. Keep the desktop reserve and the automatic clock profile. The launcher leaves the current model service and clock settings alone. The launcher queues on the common benchmark lock. After acquiring it, a running model, insufficient memory or a non-automatic clock profile blocks startup.

## 500K

From the repository root, set `MODEL` to the absolute path of the first shard. Use a new private directory for each attempt.

```bash
set -euo pipefail
umask 077
cargo build --release --locked --offline -p server --features engine/kv-sweep
mkdir -p target
OUT=$(mktemp -d target/xtx-checks.XXXXXX)
cp target/release/crimson-server "$OUT/server"
launcher=(python3 -IB tools/roofline/xtx_context.py --build "$OUT/server" --model "$MODEL")
"${launcher[@]}" --action serve --out "$OUT/live" --port 18349 --timeout 3600
```

Wait for the ready message before using the loopback endpoint. Keep the guard running. The deadline covers the entire server process including load. Stop it with Ctrl+C. A manual stop records an interruption. Only automated checks write a success marker. Test actions store generated tokens in the private result directory. Serve mode omits the token and round logs.

**Expert placement during decode.** On the RX 7900 XTX the server automatically
uses spare prefill storage at 524,288 and 1,048,576 positions when the layout
supports it. This requires V7, one text sequence, Q8 KV, MTP depth 2 and
seven to nine leading host expert layers. The startup log reports
`472 routed experts can reuse prefill scratch during decode` when available.
The table contains exact copies of the packed gate, up and down weights.
Other experts retain their original addresses. A new bulk prefill restores
those addresses before reusing the buffer. No additional KV capacity or
weight conversion is required.

The server skips new copies for output limits below 256 or when the
previous eligible answer and copy cost predict too little benefit.
For a control run add `--fixed-experts` to the launcher command with a
fresh output directory. With a direct server invocation set
`CRIMSON_EK=fixed` before startup. Both preserve the context window,
KV ring, layer placement and prefill settings. The 128K default window
and the 256K profile are unchanged.

The profile uses one Q8 slot, MTP depth two, a 90,112-position ring, host expert layers 0 through 7, 2,048-token physical chunks, an 8,192-token expert batch and a serial 280-page sweep. A read-only file advisory may release already uploaded clean pages of the first shard during isolated load, including the tail once the worker is ready. The PLE shard is left alone. No downloads or clock changes are performed.

The experimental HTTP endpoint checks the rendered input and the entire positive output limit before queueing. At 500,000 rendered tokens there are 24,288 positions left. A larger declared output request returns HTTP 400. Include system text, tool schemas and template markers when counting input. The metadata for this adapter declares zero internal positions. Ordinary contexts through 262,144 retain the previous output cap behavior.

## Compact prefill

For the 512K text server, use the same build and variables as above.
Stop the first server before starting this one.

```bash
"${launcher[@]}" --action serve --compact-prefill --out "$OUT/compact" --port 18349 --timeout 3600
```

This option requires V7, eight host expert layers and the pinned 280-page
sweep. The launcher checks the selected ring size, one Q8 slot, the
4,096 promotion slots per cache and the memory reserve before starting.
Look for `engine: direct draft rows=49152 row_bytes=1680` and
`engine: XTX prefill enabled (2048/16384, F16)` in `server.log`.
The GPU ring defaults to 90,112 positions. If the startup budget is too
tight, try a smaller ring with the same full 512K history in host RAM.
This can increase host transfers on long prompts. The launcher never
switches ring sizes automatically.

```bash
"${launcher[@]}" --action serve --compact-prefill --compact-hot 61440 --out "$OUT/compact-small" --port 18349 --timeout 3600
```

To return to the default, omit both flags and use a fresh output directory.

On a cold start with 8,193 to 261,887 new prefill tokens, the first expert
batch can use up to 16,384 tokens. It borrows unused space in the pinned
KV buffer until the GPU finishes that batch. Later batches and warm
continuations use at most 8,192 tokens. Physical chunks stay at 2,048.
The option leaves the 1M profile unchanged.

### Memory and output checks

With the same 61,440-position test ring and 280 pages in both runs, the
draft kernel saved 78.75 MiB by indexing the original Q6_K output rows
through the existing slot map. Staging 2,048 PLE rows at a time saved
another 47.97 MiB of mapped BAR memory. The combined 126.72 MiB measures
memory bound to engine buffers. Free VRAM also depends on the driver
and other processes.

On the RX 7900 XTX, the integrated path matched the previous server's
generated token IDs and all 301 logged MTP rounds across six requests.
These included a warm continuation, batches just over 8K and 16K, and
131,072 new prefill tokens crossing the test ring.

A separate prototype test compared the compact 90,112-position ring with
the 61,440-position control on 65 retrieval tasks that fit in both rings.
Both produced the same answers and scored 49/65. Matching the control
preserved its errors too.

### Timing limits

The integrated build ran two comparison blocks on the same RX 7900 XTX
with automatic clocks and the 61,440-position ring. Each mode used a
fresh worker per block. The order was compact first, then default first.
After warm-up, each worker repeated the same code and prose prompts
three times each without prefix reuse. Each median below covers six
requests with 16,384 new prefill tokens and 256 generated tokens.
Prefill uses the new token count divided by server prompt time.

| Prompt | Default prefill (tok/s) | Compact prefill (tok/s) | Default decode (tok/s) | Compact decode (tok/s) |
| --- | ---: | ---: | ---: | ---: |
| Code | 5,784 | 5,419 | 201.56 | 202.41 |
| Prose | 5,912 | 6,458 | 154.02 | 155.06 |

The code prefill regression appeared in both blocks. Code decode ranged
from 5.6% slower to 6.2% faster across blocks. One earlier control
stopped on a memory budget check and was repeated in full. These two
prompts cannot establish a general throughput gain or a 2% decode bound.

In prototype measurements with the 90,112-position ring and automatic
clocks, median native prefill reached 6,560 tokens/s on code and 6,553
on prose. Each median covers three fresh workers with two warm-ups each,
16,384 new prefill tokens and 256 generated tokens. Some 8K controls
failed memory admission, so these rates do not establish a speedup.
The smallest startup margin above the guard was just 15.84 MiB. Keep
the guard enabled even if a previous run succeeded.

## Validation

Run one worker at a time. With the variables and the frozen server above, use a fresh output directory for each action.

```bash
for test in rf code continuation tools; do
  "${launcher[@]}" --action "$test" --out "$OUT/$test"
done
python3 -IB tools/roofline/xtx_review.py --count 1 --edits "$OUT/continuation" "$OUT/rf" "$OUT/code"
```

RF and code compare prompt, answer, generated IDs and MTP rounds with the archived fingerprints. They also require cancellation, a cold reset and a warm follow-up. Matching a historical answer can reproduce an incorrect result. Continuation checks overflow, identical reuse, append and cumulative changes near 5%, 50% and 95%, followed by separate uncached controls. The tool test uses a newly generated file in a temporary directory, validates the requested operations and runs a fixed isolated check. Model output never supplies an executable command.

For real disconnect probes, build a separate server with `engine/kv-replay` and supply `--action cancel --phase PHASE --reference DIR`. Each phase uses its own worker. The decode probe appends a request for a long answer so it can observe a visible SSE delta before completion. The subsequent cold control is always the unchanged 98,592-token case. The reference directory must contain the archived 98,592-token RF `client.json` and `tokens.jsonl` for pinned 280 pages. The phases are `queued`, `batch`, `late`, `handoff` and `decode`. The queued measurement includes waiting for the first job. A fresh cold reference and warm continuation follow each cancellation.

After passing the pilots and recovery checks, use `python3 -IB tools/roofline/xtx_series.py --build "$OUT/server" --model "$MODEL" --out "$OUT/series"`. This runs ten fresh processes per task, alternating which task starts each pair. A pair holds the benchmark lock continuously. Both launches perform a fresh preflight. The same command resumes after inspection of a stopped attempt. Successful runs are checked again. It refuses to mix builds and keeps failed attempts.

## Stop conditions

Each worker must retain 3,136 MiB of free physical VRAM and 24 GiB of available host RAM. The monitor rejects process swap, system swap-out over 128 MiB in the rolling ten-second check or increases at six successive checks, new AMDGPU warnings, a changed reset counter when exposed, or a clock change. Missing reset counters remain unknown. Inspect `kernel.log`, `server.log`, `usage.jsonl` and `failure.json` on a stop. Stop all further GPU work after a reset.

## Bounded prefill and the million-token window

Use the same build and variables as above. The two large windows require explicit confirmation. Check 524,288 positions before trying 786,432 and verify 786,432 before trying 1,048,576. The following commands each launch their own worker with fresh budget checks and a private loopback endpoint.

```bash
for n in 524289 655360 786432 917504 1000000; do
  "${launcher[@]}" --action capacity --tokens "$n" --pages 280 --timeout 1800 --out "$OUT/$n"
done
for n in 655360 1000000; do
  "${launcher[@]}" --action capacity --tokens "$n" --pages 256 --timeout 1800 --out "$OUT/$n-alt"
done
python3 -IB tools/roofline/xtx_capacity_report.py --strict "$OUT"/[0-9]*
```

Serve the extended window or return to the smaller profile with a fresh process. Stop the preceding worker and verify its release before the next command.

```bash
"${launcher[@]}" --action serve --ctx 1048576 --pages 280 --timeout 3600 --out "$OUT/million"
# After shutdown
"${launcher[@]}" --action serve --ctx 524288 --timeout 3600 --out "$OUT/return"
```

The extended profile uses a 65,536-position ring, 2,048 promotion slots per cache and the unchanged single-slot Q8 host mirror. Set PF_KV_SWEEP=bounded with PF_KV_SWEEP_PAGES=256 or 280 to opt into this path. The ten trunk rings back the pool. At the first batch that would exceed its address space, the worker finishes the previous submission, compacts the indexers, restores the rings from the complete host histories and invalidates the slot maps. The remaining batches use existing tiered attention. The stage copies each claimed cold block once per layer and chunk. A missed block is read in place from the host. Selection order and the causal mask use the existing kernels. The MTP cache remains separate. No larger sweep allocation is made.

The CPU-only server plan accepts --print-plan --heap-snapshot FILE. Pass its JSON output to tools/roofline/xtx_budget.py with --tokens, --pages, --storage-range and --max-allocation from the device probe. The report separates peak heap budgets, the ring alias, mapped host history, staging, the 4 GiB park target and the 16 GiB AMDKV002 file limit. Validate actual free memory again at launch. A capacity test checks prompt length, a cold answer, an appended turn, disconnect and renewed request. The renewed request can recompute the entire prompt. Its generated token IDs must match the cold result. No output quality is inferred from this check.

## Automatic XTX F16 prefill

The engine selects V7 by default on a compatible RX 7900 XTX. Ordinary server loads need no prefill flags. Read `xtx_prefill` in the device plan and in the loaded server's model metadata. If the full batch does not fit, the engine can admit a smaller batch and use the original kernels. Setting `PF_XTX_PREFILL=0` disables V7 and restores the original batch default unless a batch was specified.

The guarded launcher clears inherited overrides. Serve mode tries the engine default first. If V7 misses the memory or batch requirement, the launcher announces a second full preflight without V7. The context, reserve, expert placement and required batch stay fixed. Use `--no-xtx-prefill` to disable V7 or `--xtx-prefill` to require it. Automated reference checks keep V7 disabled unless explicitly requested. Each launch checks the actual activation against the selected profile.

```bash
"${launcher[@]}" --action rf --xtx-prefill --out "$OUT/rf-xtx"
"${launcher[@]}" --action capacity --tokens 1000000 --pages 280 --xtx-prefill --timeout 1800 --out "$OUT/million-xtx"
```

The optimized path requires an RX 7900 XTX, F16 prefill, a 2,048-token chunk and an 8,192-token batch. It pairs the prepared GDN gates with the matching scan, packs normalized outputs, uses a register-based hyper-connection mixer, and pools aligned indexer groups in parallel. Unaligned positions retain serial pooling. The MTP pass builds keys and values without computing unused queries.

For host-resident IQ4_XS Gate/Up and Q4_K Down weights the batch planner reserves 68 MiB for two alternating staging banks. Existing space before the residual can cover part of this allocation. No staging bank survives the expert pass. The KV sweep pool belongs to the attention rings and remains separate. Declining the optimized path retains the usual expert kernels. Recheck the heap plan and the physical reserve with the chosen setting. Short-prompt throughput does not predict million-token latency.

## If a launch is refused

Keep the recorded failure. When VRAM is short the launcher checks a second placement against the same heap snapshot. If it fits, explicitly add `--host-layers 9` to a new invocation to move one more expert layer to host RAM. The original eight-layer profile remains the default. Neither the window nor the safety reserve changes. The report tools reject mixed placements or mixed prefill settings.

On Linux with a delegated systemd user slice, a transient scope can disable swapping for the worker and its client. The launch still checks system-wide swap activity, process swap and available host RAM. The scope ends with the command.

```bash
systemd-run --user --scope --quiet --property=MemorySwapMax=0 \
  "${launcher[@]}" --action serve --ctx 1048576 --pages 280 \
  --xtx-prefill --host-layers 9 --timeout 3600 --out "$OUT/live-nine"
```
