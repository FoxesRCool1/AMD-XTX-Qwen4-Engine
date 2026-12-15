# Long-prompt decode investigation · 14 December 2026

This checks the [original harness timing failures](results.md#server-baseline-and-adverse-results)
on the local RX 7900 XTX. The workload is the 19,505-token prompt in a
131,072-token context. These measurements do not cover 80K or 128K inputs.

## Fresh alternating runs

**The original cold long-prompt decode loss did not repeat.** Keep the
existing default. Both full cold comparisons still returned 1. Reasoning
decode fell 0.18% and 0.43%, and the second pair also flagged copy decode
(−0.27%), long prefill (−0.052%) and long time to first token (+0.065%).

| Long prompt | First reference → candidate | Second reference → candidate |
|---|---:|---:|
| Cold decode, tokens/s | 327.374 → 329.144 (+0.54%) | 327.285 → 327.291 (+0.002%) |
| Cold median of paired rate changes | +0.96% | +0.07% |
| Cold prefill, tokens/s | 5,013 → 5,060 | 5,005 → 5,003 |
| Cold first token, ms | 3,898.73 → 3,862.05 | 3,904.53 → 3,907.05 |
| Cached decode, tokens/s | 321.077 → 316.020 (−1.57%) | 319.929 → 319.564 (−0.11%) |
| Cached first token, ms | 10.410 → 10.572 | 10.713 → 10.330 |

The first cached slowdown also affected copy (−1.18%) and reasoning
(−1.48%). On long, the main model fence accounted for 97–120 additional
µs per round across the four cache hits. The second pair ranged from
−7 to +21 µs. The two references themselves differed by −0.36% on cached
long decode. These data do not establish a persistent long-specific cause.
If the loss returns, collect synchronized GPU timestamps and clock, power
and temperature samples around the slow seeds before changing kernels.

All 60 candidate requests across both pairs matched their references on
text hashes, token counts, finish reasons, cache reuse, draft counts and
rounds. All six endpoint probes matched each time. The XTX used high
clocks, RADV Mesa 26.3.1, Q8 KV, F16 prefill, 2,048-token chunks and one
sequence. The n-gram table could not be locked. Peak sampled VRAM and GTT
were 23,771 and 1,701 MiB. Kernel diagnostics were empty and the clock
setting returned to automatic. Raw logs, checksums and paired reports are
in the private directory `runs/decision/xtx-long-20261214`.

## Why the first two measurements differed

Both original comparisons used the same reference. The strict gate takes
the median of five rates for each server. Different seeds can occupy the
middle position because they need different numbers of rounds to generate
512 tokens. Pairing identical seeds helps locate the delay. The release
gate still uses the original medians.

| Candidate against xtx-repeat | Gate decode change | Median of paired changes | Worst cold seed | Extra µs/round | Main model wait | Draft wait | All other time |
|---|---:|---:|---:|---:|---:|---:|---:|
| xtx-final | −4.85% | −1.60% | 3 (−5.98%) | 512.0 | 438.6 | 68.8 | 4.6 |
| xtx-confirm | −1.57% | −0.25% | 2 (−1.57%) | 128.5 | 119.9 | 6.1 | 2.5 |

The time breakdown refers to the worst seed in each row. Seed 3 needed
191 rounds on both servers. In the first comparison its rate fell from
332.9 to 313.0 tokens/s, moving it into the middle position previously held
by seed 2. Seeds 4 and 5 also slowed by 4.16% and 1.60%. In the confirmation
seed 3 was within 0.25% of reference. With 19,504 tokens reused, the median
paired changes were −0.07% and −0.13% across seeds 2–5.

The [host timeline](../../crates/engine/src/spec/timeline.rs) measures wall
time waiting at Vulkan fences. It cannot separate GPU execution, scheduling,
clock changes or host wake-up latency. The two frozen server executables
contain the same 101 SPIR-V modules. I matched the complete compiled shader
files in each binary and compared their SHA-256 digests. This checks shader
bytes only. Dispatch order, driver behavior and runtime conditions can vary.

## Reproduction

The archived reference and candidate SHA-256 digests start with
`68115a2ad5ee` and `fb6c10b0f004`. The client starts with `2d6b33494fbe`.
The original executables are preserved in `runs/decision/harness-evidence`.
Use the local safety checks in [the protocol](../../bench/PROTOCOL.md#xtx-regression-check)
before starting the wrapper. Run each server separately with a fresh output
directory. Keep all four directories.

```sh
frozen=runs/decision/harness-evidence
out=target/long-xtx-repeat
mkdir "$out" || exit 1
cmp "$frozen/bench-endpoint" target/decision-ref/bench-endpoint || exit 1
for i in 1 2; do
    bash tools/decision/xtx.sh "$frozen/raw/amd-engine-server" "$out/ref$i" || exit 1
    sleep 5
    bash tools/decision/xtx.sh "$frozen/final-server" "$out/cand$i" || exit 1
    sleep 5
done
```

For each pair, run both offline checks. The first command flags any adverse
cold median. The second reports per-seed decode and wait changes after
checking client, probes, settings, output and speculative work. It checks
the initial fill for each warm prompt and excludes it from cached timings.

```sh
python3 tools/compare-xtx.py "$out/ref1/cold.jsonl" "$out/cand1/cold.jsonl"
python3 tools/harness/decode.py "$out/ref1" "$out/cand1"
python3 tools/harness/test_decode.py
```
