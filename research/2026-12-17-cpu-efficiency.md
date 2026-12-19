# CPU efficiency study, 17 December 2026

Keep polling as the default. The existing `gpu/blocking-wait` build option
reduced process CPU time substantially, but decode slowed in both four-core
trials. The [benchmark protocol](../bench/PROTOCOL.md#fractional-cpu-quotas)
describes when to try the option. [Read-only diagnostics](../docs/benchmarks.md#cpu-diagnostics)
are available for further measurements.

## What the XTX runs showed

The study compared polling (A) with blocking (B) at revision `bde642a`.
The Ryzen 9 7950X used four or six physical cores selected by affinity, one
thread per core, with a Radeon RX 7900 XTX, Q8 KV, 131072 context, 1024-token
prefill chunks and speculation depth 2. Each letter denotes a fresh server.
The figures below are warm copy measurements. CPU time covers the process.

| Mask and order | CPU seconds per 1,000 tokens, A → B | Decode tokens/s, A → B | Decode change |
| --- | ---: | ---: | ---: |
| 4C4T ABBA | 3.496 → 0.070 | 286.91 → 281.24 | −1.98% |
| 4C4T BAAB | 3.529 → 0.172 | 281.93 → 263.54 | −6.52% |
| 6C6T ABBA | 3.469 → 0.041 | 289.32 → 290.67 | +0.47% |
| 6C6T BAAB | 3.486 → 0.047 | 286.79 → 280.88 | −2.06% |

Response hashes and accounting matched across 496 measured requests in the
completed blocks. The reverse four-core run was noisy and the six-core
result changed direction. Affinity leaves the host's caches and other activity
in place. A separate physical four-core trial with an R9700 stopped after
device loss. The cause was unresolved. No physical six-core trial completed.

## Where to resume

1. **Flat BPE rank lookup.** Encoding took 6.51% and 8.06% less time on the
   1 MiB case and 14.21% and 13.24% less on the 64 KiB long-identifier case.
   The test excluded startup and extra storage. Measure both costs, model
   reloads and live request latency across diverse inputs. Compare exact splits,
   token IDs and decoded bytes. The study targeted 10% lower encode time.
2. **Interleaved conversations.** Three retained span sets reused 7,173 bytes
   on returning to A after A, B and C. Two sets missed. Revisit this with
   today's segment permissions, bounded memory, cancellation and out-of-order
   publication. Check actual warm latency and cache invalidation. The original
   prototype predates native prompt segmentation.
3. **Wait policy.** Repeat independent starts in both orders with stable VRAM
   headroom, long prompts and SMT controls. Verify prompt and generated IDs,
   output bytes, tool calls, cache and draft counts. Complete the standard
   XTX comparison, two-seat pressure test and soak before changing defaults.

Scratch reuse, byte slices, ASCII dispatch and small BPE caches missed the
encode target. Hybrid waits of 5, 20 and 50 µs all fell through to blocking
in the stream probe. Synthetic queue and permit tests gave no evidence for
changing live admission or scheduling. The retained server tests check cached
versus full preparation through 100 tool turns and reconstruct nested Unicode
arguments across every byte split.
