# Rebuilding the prefill profile

The offline analyzer uses Python's standard library. Run the tests without a
server. For a real report point it at a manifest of completed local captures.

```sh
python3 -IB tools/roofline/test_roofline.py -v
python3 -IB tools/roofline/test_controls.py -v
python3 -IB tools/roofline/analyze.py --manifest "$ROOT/manifest.json" --out "$ROOT"
```

By default the reducer reads `calibration/ceilings.jsonl` beside the manifest.
Use `--calibration FILE` for another matching RF05 reduction. A missing default
file leaves only the nominal XTX references. A calibration must match the GPU,
driver and revision when present in the manifest. Rows failing the ISA check
remain visible with `valid=False` and cannot provide compute lines.

## Input and scopes

Use schema 1 with one device and build per manifest. Each run supplies
`run_id, sha, device, phase, mode, ctx, prompt_tokens, hot, chunk, batch, stage,
spec, kv, format, server_log, client`. The client capture is one cold JSON
record. The log holds the matching `pf_trace` events. Paths are relative to the
manifest. `shader_keys` maps FNV-1a keys to SPIR-V names and hashes. The reducer
checks these hashes against the SHA-256 manifest. The stable variant includes
the actual shader key, specialization constants, workgroup and grid, matrix
shape, role, wave, memory path, depth band, padding and format.

This reducer targets the single-slot, non-batched cold server path. A 500,000
token prompt has 499,999 traced positions. The final chunk starts at 499,712
and contributes 287 real positions, padded to 320. The endpoint accounts for
the last prompt token. No GPU interval is imputed to it.

| Artifact | Interpretation |
| --- | --- |
| `runs.csv` | Endpoint times and throughput, counts, matching production median and change in prompt time. Controls match input and output hashes, build, card, stage, context, ring, batch and speculation. |
| `depth.csv` | Whole chunks assigned by start to 16,384-position bands. Intervals run from the first chunk start to the next band's first start, or the final chunk end. The rate is total real positions divided by elapsed time. |
| `samples.jsonl` | Endpoint, host chunk, CPU gather, layer stage, GPU submission, GPU phase, expert histogram and individual operation records. Scopes overlap. Never sum across scopes. |
| `families.csv` | Mutually exclusive broad GPU groups. Use these totals when timestamps assign work to a neighbouring operation. |
| `groups.csv` | Disjoint phase rankings for each run. Each share uses the GPU interval of the corresponding recorded chunks. `gpu_tokens` and `coverage` distinguish samples from traces. |
| `kernel-summary.csv` | One row per measured variant and band. `depth_gpu_share` uses that band's sampled GPU time. Durations can include waits on earlier operations. Work and traffic are summed before forming ratios. |
| `ceilings.csv` | Nominal and local limits, units, validity and dispersion. GB is decimal. |
| `prefill-depth.svg` | First run per configuration at the largest traced prompt, at most six series. Open endpoints retain partial-band duration. |
| `roofline-fp16.svg`, `roofline-fp32.svg` | First detail run at the largest sampled prompt. Open circles are logical-operand projections. Local lines combine separate medians for device copy and the matching arithmetic path. |

`trace` captures host events. `span` adds full GPU coverage and stage statistics.
`detail` times selected chunks and captures routing histograms. This path
checks that the phase and operation times, dispatch counts and barrier counts
reconcile exactly. Archived `dc3` runs can be replayed separately. They repeat
a single span per layer, counted once, and time only a subset of phases.

Host `wait` includes GPU completion. The PLE gather can overlap the preceding
submission. `gather_us` measures wall time with Rayon workers. `bar_write_us`
covers the host upload into mapped storage. The host and GPU timestamps belong
to separate clocks. Report them as separate timelines and never add wait,
gather and GPU duration together.

## Arithmetic and bytes

The counting rules in `work.py` apply to these prefill shaders. They count
named operations within each interval. The whole timed interval includes any
unmodeled work. Every scalar FMA counts twice. One 16 × 16 × 16 cooperative
multiply-add counts 8,192 operations per subgroup.

- `gemm_f16` uses the real row count and real token columns for useful work.
  Executed rows and columns are rounded to 64. Split modes 0, 1, 2 and 3
  perform one, three, two and two products. K segments partition the reduction
  and store separate FP32 partials. The integer-tile variant also performs a
  16-wide minimum correction per 256 columns. MTP uses actual recorded tiles
  with four streams for the embedding projection. Prefill has no per-token
  LM-head estimate.
- Expert counts come from 256-bin histograms before and after excluding dummy
  tokens. Each expert pads to 16 rows and emits items of at most 128 rows.
  Fused gate and up use two matrices with a single packed result. IQ4_XS,
  Q4_K and Q5_K include scales in 136, 144 and 176 bytes per 256 weights.
  A register decode creates no intermediate external matrix.
- `pf_attn_score` computes four 128-wide dots per visible pooled group.
  The useful count uses floor((position + 1) / 4). Executed work uses 64
  columns, a 32-group tile boundary and the selected query split. Top-k
  counts radix keys, first-pass histogram atomics and key bits. Later-pass
  atomics depend on the input. The sliced path records candidates and merge
  separately.
- QK and PV use 16 heads of width 256. Visible cells include the open tail
  after at most 512 complete blocks. In `pf_attn_tiles.glsl` each active
  128-cell partial uses two KV heads, eight waves and 32 cooperative products
  per wave. Independent queries still execute both matrix column halves.
  Dense pairs share the longer prefix. Softmax, conversions and maps are
  excluded. The causal experiment has no executed-work estimate.
- GDN separates projections from the four-tap convolution and the recurrent
  core. The core counts one decay multiply, two dot products and the rank-one
  update per state element. Padding does not advance recurrence. Scalar gate
  math, replicated reductions and transcendental functions are excluded.
  Gated normalization reports elements. Transfers report payload.

`logical` is a payload scenario with operand reuse inside a dispatch. Packed
weights count once per active expert, score inputs once per round and sparse
KV once per visit. `modeled` repeats matrix operands per wave, expert weights
per work item, and query vectors per active partial. These are comparison
scenarios, without cache-line, overfetch or eviction simulation. They are
neither external traffic measurements nor guaranteed bounds. The CSV keeps
actual VRAM and PCIe read/write counters empty when unavailable. The layer
stage payload separates unique staged blocks from repeated fallback cells.
Mixed host-fallback intervals receive no device-only roof projection.

A point uses executed FLOPs divided by modeled operand bytes and by the
matching elapsed seconds. The reference is the smaller of peak compute and
intensity times bandwidth. The ideal duration is the larger of FLOPs divided
by peak and bytes divided by bandwidth. Fractions above one remain visible.
A missing operand count, zero FLOPs or zero time yields no log point. No
projected fraction alone proves a bottleneck or predicts a speedup.

## Reading instrumented comparisons

The uninstrumented control modes are `production`, `extended` and `off`.
Each stage configuration has its own median. For large changes in timing
between neighbouring phases compare `families.csv` at matching depths.
A cross in a compute plot flags an interval above the nominal compute
reference. Keep its value for diagnosis. Such an interval cannot support a
claim of achieved device utilization. The assumed logical bytes alone cannot
establish an external memory bottleneck.

Version `0f5d9d3` reported a round range that included two query buffers.
For that build alone the reader verifies the layout, preserves
`raw_round_bytes`, and reports the range excluding the queries as
`round_bytes`. New recordings use the allocation boundary directly.
