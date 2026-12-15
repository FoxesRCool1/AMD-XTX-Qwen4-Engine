# Faster host n-gram lookup

**13 December 2026 · [Loader validation](2026-12-13-ngram-validation.md) · [Roadmap](../todo/2026-12-12-ngram.md)**

The shared CPU path now gathers directly into reusable output buffers, reuses
repeated groups inside a prompt tile and warms the selected file mapping.
The GPU still receives 2,048 F32 values per token. This change adds no device
filter, GPU allocation, shader, precision change or new tuning flag.

## What the duplicate count buys

The earlier 49.7% figure counted repeated row addresses in 1,024-token blocks
of long250k. A full-block dictionary can find more repeats but leaves less
independent work for the CPU pool. The [gather](../crates/model/src/ple/gather.rs)
uses 128-token tiles. The bigram and trigram hashes each determine eight rows
of the same immutable table. Each half gets 256 slots storing the full mixed
word and an offset into earlier output. A slot collision with a different word
is a miss. A hit copies 4 KiB from that tile and skips eight modulo operations,
row reads and conversions. The index takes 8 KiB per active tile on 64-bit hosts.
No decoded data persists across tiles, prompts, draft windows or model changes.

The following local CPU measurements use the actual gather on stock IQ4_NL
with two Rayon workers, a populated mapping and 1,024-token blocks. Hit rates
come from simulating the production index on those blocks starting at token
zero. Server boundaries can differ. Each timing pair shows two runs, in
microseconds per token. Strategies alternated order on successive passes
over the complete prompt. Both paths use the same output buffer and hints.

| Prompt | Tokens | 128-token tile hits | Direct | With reuse |
|---|---:|---:|---:|---:|
| reason | 407 | 4.67% | 0.480 / 0.610 | 0.449 / 0.464 |
| copy | 1,307 | 15.42% | 0.426 / 0.423 | 0.340 / 0.340 |
| long | 19,505 | 15.87% | 0.510 / 0.457 | 0.431 / 0.380 |
| qwen-toolcall | 10,542 | 8.69% | 0.482 / 0.478 | 0.432 / 0.431 |
| long250k | 249,978 | 23.37% | 0.469 / 0.463 | 0.362 / 0.370 |

With 512-token tiles, long250k hits rose to 34.82% and the two-worker
times fell to 0.336 / 0.343. With four workers, only two such tiles fit a
block. That slowed long250k from 0.197 to 0.341 and reason from 0.252 to
0.700. Keep 128 for the shared path. With one worker a high-diversity
synthetic stream took 0.989 direct and 0.993 with reuse. Under CPU contention
and in some rotating short-window tests, direct writes alone also won.
Revisit tile size with the hardware planner if CPU quotas or uploads dominate.

## Allocation and prefetch

* Counting allocator calls on 1,024 copy tokens gave 17,408 for the original
  scalar embeddings, zero for eight prompt tiles and zero for 256 four-token
  windows after destination allocation. This counts the gather itself. The
  scheduler, initial buffer allocation and other decoding work still allocate.
* The [engine](../crates/engine/src/spec/machine.rs) alternates two buffers
  per active generation, up to 8 MiB each at 1,024 tokens or 16 MiB at 2,048.
  The future chunk observes header cuts. Reuse requires matching position
  and length in the same immutable prompt. Both buffers are released at the
  end of prefill. Plain, quiet, paired and speculative steps reuse a separate
  buffer of up to 32 KiB per generation and recompute each window from history.
* On x86-64, CPU prefetch hints for each group precede its dequantization.
  Other hosts use the same computation without those intrinsics. In three
  exploratory IQ4_NL runs on long, direct writes took 0.643–0.656 µs/token,
  adding hints took 0.465–0.471, and adding the prototype index brought this
  to 0.398–0.407. The original gather took 1.748–1.805. These measurements
  used warm rotating windows and a prototype that checked eight row IDs.
* A warm OS page cache still left 75,074–75,584 minor faults on first access
  to 16,384 tokens in a new mapping. Three single-thread trials took
  13.95–14.84 µs/token. Populating that mapping first took 452–481 ms and
  reduced the same pass to one minor fault and 2.14–2.18 µs/token. No major
  faults occurred. This moves work into startup and does not guarantee residency.
* The [background reader](../crates/gguf/src/model.rs) uses the selected open
  file. After each sequential read it requests Linux `PopulateRead` for that
  range, at most 4 MiB. On rejection it continues sequential reads alone.
  A weak mapping reference lets it stop between ranges on unload. In the
  quiet production probe, reading and populating the full 10.73 GiB mapping
  took about 1.36 s with a warm page cache. Cold disk and memory pressure
  remain unmeasured.

## Correctness and R9700 comparison

The full workspace CPU check passed 211 tests. On ten stock prompts totaling
496,267 tokens, the prompt and window paths each matched all 1,016,354,816
F32 bit patterns from the scalar reference. Unit tests cover IQ4_NL and BF16,
collisions, EOS, media IDs, resumed chunks, recycled buffers and draft rejection.
The full BF16 table still needs end-to-end testing.

The required candidate runner used the checkout's dense prefill. Its hashes
differed from the F16 snapshot, so the comparator rejected the run. All timing
results below use the same stripped candidate twice with the corrected R9700
Q8 snapshot's settings (`PF_F16=1 KV_Q8_LEGACY=1`). The fixed client used
five seeds per prompt, 512 output tokens, depth two, a 131,072-token context
and two Rayon workers. The reference pools three frozen sweeps. Both controls
matched all 30 generations on text hash, lengths, finish reason, draft counts
and round counts. All 14 cache replays matched on hashes and token counts.

| Prompt | Median PLE µs/round, snapshot → runs | Prefill tok/s change | First-token time change | Decode tok/s change |
|---|---:|---:|---:|---:|
| copy | 68.7 → 4.6 / 4.6 | +3.03% / +3.75% | −2.88% / −3.51% | +0.49% / +0.29% |
| long | 32.6 → 4.8 / 4.7 | +0.71% / +0.57% | −0.70% / −0.56% | +0.03% / −0.06% |
| reason | 35.5 → 4.8 / 4.7 | +8.05% / +4.34% | −7.05% / −3.87% | +0.08% / +0.02% |

Decode stayed close to baseline. Median draft wait rose by 23–28 µs per
round, absorbing part of the host savings. Prompt reuse is disabled during
decode. The runner warmed the table and memory locking failed in both the
reference and candidate. Automatic clocks, shared host load and other changes
in the checkout prevent attributing the entire endpoint difference to this
optimization. The earlier loader-only controls also saw higher prefill rates.
No local GPU was used. XTX release performance remains unverified.

The rental also passed all eight paired-versus-solo cases with identical
tokens and first logits on both sequences. These covered spoiled drafts, an
early stop, staggered prompts and suffix proposals. On reason, greedy and
sampled depth-two decoding agreed with plain decoding even with forced
rejections.

The current dense prefill mode separately passed plain versus speculative
decoding on copy and reason, including greedy and sampled outputs, forced
draft rejections, suffix proposals and cancellation followed by retry.
These checks compare outputs within the same format. They cover the tested
candidate, which predates concurrent diagnostic tracing changes in the decoder.
