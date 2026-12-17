# RDNA3 external review, 2026-12-15

## Findings at a glance

| Package | Evidence | Decision |
|---|---|---|
| P0.1 | Zero discrepancies in 3,280 MoE comparisons and both 2,400-token window tests | Keep the current arithmetic and regression coverage |
| P0.2 | Largest paired workload median against production +1.25%, below 3% | Keep all tuning off by default |
| P1.1 | Forced Linux text fallback and Windows cross-check passed, warm page hints cost time | Keep fallback opt-in, PLE test only, Windows hardware pending |
| P1.2 | Shared and split memory tests passed | Keep preflight, await 8060S testing |
| P1.3 | 223K handed successfully, 90K budget refusal and 250K eviction reproduced expensive replay | Keep byte diagnostics and current admission policy |
| P2.1 | Three internal PCIe profiles | Keep counters opt-in, await same-card USB4 pair |

## Criteria recorded before GPU testing

Use the installed updated UD-IQ4_XS pair, native MTP and Q8 KV for serving. Require exact step/window
bits and matching output IDs, unchanged oracle tolerances and the existing quality gate for arithmetic
changes. Screen each candidate in isolation by paired GPU span and wall time, at least seven A/B/A
triples after warm-up. For a default require ≥3% reproducible gain in median committed decode on
the target workload, no repeatable regression per bench/PROTOCOL.md, and no loss over 3% on protected
workloads. Keep launch clock settings untouched. Automatic-clock results are diagnostic only.

## P0.1 — keep the router fix and add the regression test

[Issue 13](https://github.com/Maggus407/AMD-Engine/issues/13) originally concerned a different F32
accumulation order. [The later field report, section 四](https://lcz.me/topic/3865) describes
a small Q4_K difference around block 27. It mentions several model variants. The exact failing
GGUF pair and post-fix build are uncertain. A Q4_K down projection is normal in this IQ4_XS pair.

The unmodified workspace passed the named ignored tests individually, including `mv_unrolled_slots`,
`mv_cols`, `moe_cols` and `window_vs_steps`. Each exact filter selected one test. The last checked
2,400 positions, 1,423 windows and 3,633 columns with 1,406 rejects, including 128 complete rejects.
No differences in logits, residuals or tokens. The Q8 repeat also matched. Separately, the f64
MoE oracle matched all expert IDs in 614 cases. Worst relative L2 was 5.7e-8 for logits, 4.0e-7
for weights, 5.6e-7 routed, 3.9e-7 shared and 5.0e-7 combined. These distances are not the bit test.

The [diagnostic](../../crates/engine/tests/moe_trace.rs) runs block 27 first, then the remaining
39 trunk blocks and MTP 40. Four inputs per block use seeds 3, 81 (identical) and 901 (partial
reuse), plus real CPU forward activations. Widths 1–4 compare snapshots from independent calls
with one window on the same weights. Each submission poisons the destinations and padding,
synchronizes and downloads all 13 scratch and output regions before reuse. First failures show
the column, tensor, slot, both IDs, row, bits, absolute distance, ULP or non-finite class, and
pipeline records. The separate window test follows through final residual and vocabulary logits.

| Fresh process | Actual routed down at width four on block 27 | Windows | Failures |
|---|---|---:|---:|
| default | mvr_q4_k, NCOL 1, form 1, ahead 0 | 656 | 0 |
| MVR_Q4B=0 | same, form 0 | 656 | 0 |
| MVR_DEDUP=1 | same, NCOL 4 | 656 | 0 |
| MVR_AHEAD=2 | same, ahead 2 | 656 | 0 |
| MVR=0 | mv_q4_k, LPR 8, WG 256 | 656 | 0 |

Each run saw 369 changing and 123 repeated routing cases. Trunk gate/up are IQ4_XS, down is Q4_K
and shared projections are Q8_0. All six MTP projections are Q5_K. In block 27 the F32 router
selects the unrolled single-column key on wave32. Routed K=512 uses 64 rows per group, physical
`cols=1`, `expert_cols=C`, 8C slots, wave32 through C=3 and wave64 at C=4. The [pipeline trace](parity.csv) comes
from the actual kernel cache entry at dispatch. See [column selection](../../crates/engine/src/matvec/rows.rs)
and [MoE recording](../../crates/engine/src/moe.rs).

The [generation gate](../../crates/engine/tests/spec_parity.rs) matched first-logit bits and all
96 committed IDs across depths 0–3 and a depth-three alternating first/last draft corruption.
Fresh sequence, cleared shortlist ring, no suffix or EOS, greedy, F16 prompt, Q8 KV, 131,072 limit,
one seat. Rendered prompt lengths were 1,307 (code), 169 (prose), 10,542 (tool call) and 19,505
(history). The sampled test below uses matching streams only between same-policy arms.

**Decision.** No supported-path Q4_K failure reproduced in 3,280 comparisons. Keep the existing
reduction order, format validation and unrolling. There is no evidence for a first good revision
of the second report. To resume, request the reporter's commit and diff, GPU PCI ID, Mesa/LLVM,
both shard hashes, flags, and the complete failing diagnostic line and test log. No private prompts.

## P0.2 — no default change

The [XT fork](https://github.com/zubenelakrab/AMD-RX7900XT-Qwen4-Engine/tree/efc336d75d126bbc8bedda3201473037dfb397ee)
reports a code gain from 287.8 to 368.5 tok/s on 84 CUs, IQ3_XXS, greedy, two 320-token runs.
Its average over five tasks is 25.33%. The format, CU count and bundled changes differ here.
We reviewed its Rust dispatch and shader sources. MIT, copyright 2026 Maggus407. The [preparer](../../tools/rdna3/prepare.py)
checks five normalized source hashes and uses our includes. Three raw modules, the Q6 head,
shared fusion and HC down, failed Vulkan validation on 32-bit loads claiming two-byte alignment
(VUID PhysicalStorageBuffer64-06314). No invalid module was dispatched. Only variants assembled
from aligned 16-bit reads passed validation. Results for those three apply to these adaptations.

| Case | Local baseline and isolated trial | Result and action |
|---|---|---|
| K1 Q5_K | 12,288 rows, K=2048, RPG 64 → 60, 68, 76 | Exact. 64 gives 192 groups for 96 CUs. 76 gives 162. At 76 GPU latency improved 3.08% at C=1 and regressed 6.11% at C=4. Keep 64. |
| K1 IQ4_XS | 512 rows per gate slot, K=2048, 32 → 28, 36, 40 | Exact. 16, 19, 15, 13 groups per slot. Take 36 to full decode. |
| K1 Q4_K | 2,048 rows per down slot, K=512, 64 → 48, 80, 96 | Exact. 32, 43, 26, 22 groups per slot. Width-dependent reversals and scatter. Keep 64. |
| K1 Q6_K | 248,320-row K=2048 head, local generic LPR32 WG256 versus XT LPR64 RPG 16, 60, 64 | A different reduction. All trials differed on 188,327 words at C=1. Reject. No direct RPG parameter on the local head. |
| K2 | Q8_0 gate, up and SwiGLU fused, 120 → 40 dispatches | Avoids two 512-float intermediates written and reread over 40 layers, 327,680 logical bytes per column. 18,413 of 20,480 results differed at C=1. Reject. |
| K3 | Wave32 top eight and optional shared gate on ties and close scores | IDs matched, six of 32 weights and all four fused shared values changed. Reject. |
| K4 HC | Q8_0 HC down, original and adapted loads | Exact at widths one and two. 6,034 and 11,031 different words at three and four. Reject. At four columns ACO reports 256 → 192 VGPRs and 5 → 8 subgroups/SIMD, 1,024 B LDS, zero spills. |
| K4 GDN | Original, 128×4 grid, then four independent state rows loaded early | All four widths matched on no-commit fixtures. All three use 96 VGPRs, zero LDS and no spills. Gate the local equivalent separately on real commits. |
| K5 | Fork IQ2/IQ3 half-lattice LDS and sign-mask XOR in mvr_iq_fast_common.glsl | No corresponding active tensor. SC117-only follow-up if an identical format is already available. No IQ4 conversion or inferred mixed-FMA win. |

[Kernel data](kernels.csv) covers 66 cases with seven A/B/A triples each after one second of
alternating warm-up. Positive percentages mean time saved versus the mean of the two bracketing
controls. Times in µs include a GPU span and synchronized host wall. Poisoned outputs and repeat
reads detect missing or unstable writes. [Compiler data](compiler.csv) reports ACO resource limits
and instruction counts. They do not measure achieved occupancy or physical memory traffic.
The [existing KT investigation](../2026-12-12-kt-xtx.md) and [XTX decode study](../2026-12-12-local-decode.md)
also found that isolated schedules need end-to-end controls.

[Committed decode data](decode.csv) covers six workloads, seeds 1–7, 128 IDs each, one warm-up
seed excluded by design. Each seed runs A/B/A/C/A or A/C/A/B/A with one shared control.
The 210 measured generations matched IDs, rounds and accepted/drafted counts within every seed.
The serving depth and margins, shortlist 40,960 plus ring, no suffix, MT19937, temperature 1,
top-k 20, top-p 0.95, prompt reset, F16 chunks of 1,024 and Q8 at 131,072 were fixed. Positive
percentages here mean higher rate at fixed work. Times are seconds. No observed pair was removed.

| Prompt | Tokens | IQ4 RPG 36 median | GDN preload median |
|---|---:|---:|---:|
| novel | 169 | +0.40% | +0.95% |
| copy | 1,307 | +0.43% | +1.11% |
| reason | 407 | +0.33% | +0.95% |
| qwen-patch | 12,557 | +0.27% | +1.19% |
| qwen-toolcall | 10,542 | +0.53% | +1.03% |
| long | 19,505 | +0.49% | +1.25% |

The GDN reasoning range included −7.17%. The largest workload median was +1.25%. Neither arm
cleared 3%. No combination or release speedup claim. The local preload is an independently
written scheduling experiment under `kernel-tuning`. Its own CPU reference, Q8 window and greedy
gates passed. Use `GDN_WIN=base` or build normally to stay on the original schedule.

### Repetition and attribution

A [second kernel sweep](kernel-repeat.csv) repeated the 36 exact K1 row cases and eight GDN
cases, again seven A/B/A triples per case. All were exact. Q5_K 76 helped at C=1 (+5.46%)
and hurt at C=4 (−7.20%). IQ4_XS 36 at C=4 repeated at +23.87%, while C=1 moved to −0.52%.
Q4_K 48 at C=1 repeated at +5.76%, but was below 1% at C=2 and C=3. Moving GDN from
eight to four rows per wave saved 6.26–18.63% of isolated GPU time. Preloading four rows
on the same grid saved another 25.18–35.22% versus that grid on these no-commit fixtures.

The first decode comparison measured the **complete** local preload variant against production,
including the change to four rows. The [fixed-grid follow-up](grid.csv) used the four-row
grid as the bracketing control for both the original kernel and the local preload. The stock
kernel already beat the four-row grid by 0.43–0.74% in workload medians. On the fixed grid,
preload improved median decode by 1.25–1.95%, with individual pairs from −4.76% to +4.72%.
All 210 generations matched the reference IDs and acceptance counts for their seed.
This explains why the isolated kernel percentage is misleading for serving.

A [third decode sweep](rows.csv) ran the exact row settings independently against the stock
schedule. Q4_K 48 lost 0.39–0.88% in workload medians. One reasoning pair lost 6.07%.
Q5_K 68 ranged from −0.03% to +0.25%. Across all three sweeps the 630 measured generations
matched IDs, draft counts, acceptance counts and rounds within their seed groups. The
experiments used the same six prompts and generation settings. No candidate justified a new
default. All the above ranges refer to workload medians unless a pair is specified.

## P1.1 — keep the Linux fast path, isolate the portable text path

The [Windows patch](https://github.com/FeliksMaks/Qwen4-Vulkan-AMD/blob/7546b592c81161dae5d9b7c25de72a49b1789122/patches/qwen4-vk-windows-rdna3.patch)
targets e22f9be and also changes draft depth, chunking and PLE. Its
[4×4 FMA shader](https://github.com/FeliksMaks/Qwen4-Vulkan-AMD/blob/7546b592c81161dae5d9b7c25de72a49b1789122/kernels/gemm_f16_fma.comp)
uses 8-byte loads and the same 64-row × 16-K physical tiles. Its low-part pointers do not
provide the local split correction. Replacing just this multiplication would still leave
cooperative attention and expert shaders. No root license found for that patchset. The local
implementations are independent. There was no fork build, script execution or depth change.

* [Device check](../../crates/gpu/src/matrix.rs) verifies the compute stage, feature and a
  non-saturating FP16 × FP16 → FP32 16³ subgroup operation. The local driver advertises it,
  default subgroup 64, required sizes 32–64. On Windows the unverified proprietary AMD driver
  stops before cooperative pipeline creation with the opt-in setting. Vendor marketing names
  do not select a tuning profile.
* With `AMD_ENGINE_NO_WMMA=1`, extension enablement and eager matrix creation are skipped.
  A capability check rejects a cooperative module before Vulkan sees it. Text ingestion uses
  the existing step/window path, including native MTP. Direct bulk prefill and vision are
  refused. The [scalar kernel](../../kernels/gemm_scalar.comp) is a separate dense test
  path, with split corrections, segmented K, padded extents and explicit strides.
* The [GEMM tests](../../crates/engine/tests/gemm.rs) passed on RADV in both modes, including
  12 edge shapes from 1×1 to 5×2047, the 3/4/5 and 63/64/65 edges and an extra split run.
  The first version of the new test expected exact integers even for cooperative products.
  The hardware returned −19.000004 for −19. We applied the existing 6e−6 × sum of absolute
  contributions bound to that new cooperative assertion. Scalar integer products and guard
  regions remain exact. No existing assertion changed.
* Forced windows passed Q8 step parity and all 20 fresh greedy generations in 328 s.
  A live 32,768-context worker took 8.054 s to first visible output at 4,096 tokens, 0.087 s
  warm, then 0.138 and 0.109 s after displacement. All four facts and response hashes matched.
  This checks parity within a path. It does not imply identical rounding between algorithms.
* [Positioned reads](../../crates/gguf/src/model/positioned.rs) retain Unix read_exact_at
  and loop over Windows seek_read, with interrupted, short, overflow and EOF tests. On Windows
  the existing Unix pinning API reports unsupported. Signal handling and the diagnostic clock
  have platform branches. Windows GNU cross-check passed for GPU, GGUF, engine, model and
  server test targets. The ring build initially failed without a cross compiler, then Clang
  lacked assert.h. We unpacked only the MinGW headers under the ignored target directory
  after checking the Arch package index SHA-256. No Windows driver, real positioned I/O,
  pinning or reload result.

**Decision.** Keep explicit text fallback experimental. Leave RADV and generation policy alone.
Use the [Windows run card](../../tools/rdna3/README.md) for two unload and reload cycles,
file tests, driver identity and hardware parity. Never force the reported crashing pipeline.

### PLE experiment

The external process-wide cache indexes by row. Reusing an index after replacing a mapping
could return the previous table's data. The [isolated reader](../../crates/model/tests/ple_cache.rs)
borrows one table and drops its slots on replacement. Collisions, A/B/A table changes and
injected hint failures passed. 262,144 × (512 + 8) bytes is 136,314,880 bytes or **130 MiB**.
The serving implementation already reuses gather storage since
[c6c6b28](https://github.com/Maggus407/AMD-Engine/commit/c6c6b284632efe3150e6b5d7b3c9ae9c91fb592f).

Seven rotations of each arm, 128 source tokens repeated once, 4,096 real IQ4_NL row reads.
All FP32 bits matched window_into. On Linux only the synced private sparse fixture got
DONTNEED between mappings. Cold means first pass after that hint. No global cache flush.
WILLNEED is a per-row Linux approximation. Windows uses PrefetchVirtualMemory and its first
pass has uncontrolled page state. [Medians](ple.csv) in ms exclude cache allocation.

| Cache | Hint | First pass | Warm |
|---|---|---:|---:|
| off | off | 94.200 | 0.288 |
| on | off | 93.517 | 0.070 |
| off | on | 12.948 | 2.237 |
| on | on | 12.849 | 1.953 |

**Decision.** Page hints helped this cold fixture and cost time warm. The cache's warm savings
on a repetitive sample do not establish an end-to-end benefit over the live gather and warming
policy. Keep both out of serving. See the [earlier gather tests](../2026-12-13-ngram-gather.md).

## P1.2 — preflight shared RAM, no 8060S tuning profile

The [launch settings](https://github.com/FeliksMaks/Qwen4-Vulkan-AMD/tree/7546b592c81161dae5d9b7c25de72a49b1789122)
advertise 92.8 tok/s at a 128K limit and an 18.6% loss on substituting Wave32 and RPG 8/32
for Wave64 and 16/64. They select IQ3_S with separate PLE/MTP and three drafts. The advertised
IQ RPG switches have no equivalent pair of active kernels here. Neither those numbers nor
the CU count justify applying that profile to this model.

The [preflight](../../crates/server/src/engine_worker/uma.rs) runs before uploading weights.
Integrated devices or a physical heap used for both Host and Device/BAR use one available
physical memory reading. Separate host and device heaps on this XTX followed the existing
allocation path. ReBAR alone does not imply shared system memory. The report lists each
memory type, heap size, current budget and usage. The shared estimate includes weight arenas,
the mapped PLE size, the larger of staging and live decode, then at least 4 GiB reserve.
Live decode includes all seats, KV planes, shortlist, scratch, prefill and capped checkpoint
capacity. Later parking remains subject to its own peak and headroom checks. A refusal gives
the need and available bytes. No quant change, physical capacity addition or fixed halving.
This is conservative for pageable PLE. Driver allocation padding, OS activity and later live
sessions still require the regular heap checks. Shared preflight currently admits text only.

CPU tests covered integrated split heaps, a single heap, separate heaps with and without
ReBAR, overlapping staging lifetimes, 1/2 tiered seats and Q8 versus F16. **Decision.** No UMA
throughput or compatibility claim. Start the [one-seat hardware profile](../../tools/rdna3/README.md)
before two, save budgets, bandwidth, desktop frame times and sustained results. Revisit the
wave pair only on a device and kernel that support it.

## P1.3 — the replay cost is real, a 190K cutoff is not established

The [December 13 SC117 experiment](https://github.com/victoralcazardev/rx7900xtx-local-llm/tree/6d7974948ba011adb9d5a2f8359ba9c42804331d/results/20261213-qwen4-amd-engine-512k-tiered)
changes capacity, ring, residency and cache size on 31.25 GiB system RAM. Its 524,288 arm
has a 262,144 ring. A 223K parent fits inside that ring and needs a copy on this code path.
The authors saw a 50.4 s replay there and a 0.40 s restore on the untiered 360,448 arm.
Their refusal reason remains unknown. We inspected the launch script, oracle, preemption client
and returned JSON. The client targets approximate lengths and streams the return. For example
the 205000-named tiered record shows 189,842 actual input tokens, 13 cached and about 43 s
to return. The corresponding control reused 189,841. The table's faster tiered 190K result
uses a different budget. There is no single time or threshold for this length. Repository
code and documentation have separate licensing. We generated independent synthetic prompts.

### Local path and measurement

Follow the serving worker through [session](../../crates/engine/src/spec/session.rs),
[shelf planning](../../crates/engine/src/spec/shelf.rs),
[park and restore](../../crates/engine/src/decode/ckpt/park.rs) and
[cache reporting](../../crates/server/src/api/report/cache.rs). The worker can resume a
resident checkpoint, copy packed KV through the ring limit, hand over the host planes above
it, or replay. Restore can consume a source without eviction. Preserving two competing handed
sources is constrained separately. The existing ownership and victim rules remain.

Use a fresh worker, Q8, 262,144 positions per seat, spec 2, 512-token F16 chunks, 4 GiB shelf,
12 GiB host cache, ring 106,496 and one seat unless stated otherwise. The first automatic
chunk attempt fell back to 1,024 and safely refused at 0.477 GiB requested versus 0.453 GiB
of remaining Device budget. The measured arms share the explicit smaller chunk. No reserve
was removed. The process memlock limit was 8 MiB and the 10.73 GiB n-gram table remained
pageable. Host KV, PLE residency, memlock, available RAM and Vulkan heap budget are distinct.

The [probe](../../tools/rdna3/probe.py) counts the rendered input, uses seed 731 + requested
length for filler, greedy generation with request seed 1 and thinking disabled, P → A → P → B → P. It times the first
non-empty SSE content from client request start. [Per-turn CSV](parking.csv) also gives the
full request wall time, server swap, read/reuse counts, events, byte categories and sampled
memory extrema. Each run has one cold request and two returns. All full parent answers recovered
four codes embedded in the first 40% and matched the original visible content SHA-256. These
are synthetic recall checks. The token-ID gate is in P0.1.

| Input | Fed before switch | First visible, s | Return A, s | Return B, s | Reused on each return |
|---:|---:|---:|---:|---:|---:|
| 157,000 | 157,027 | 39.108 | 0.220 | 0.221 | 156,999 |
| 190,000 | 190,027 | 51.605 | 0.221 | 0.222 | 189,999 |
| 211,000 | 211,027 | 61.436 | 1.112 | 0.955 | 210,999 |
| 223,000 | 223,027 | 67.038 | 0.465 | 0.323 | 222,999 |

All eight returns took the handed route with one prompt token recomputed and no eviction.
At 223K the first park used 157,011,712 payload bytes plus 1,589,133,312 checkpoint bytes
and 892,108 token bytes. The separately owned 3,137,339,392 handed plane bytes count once
in the host ledger. Host usage went from 4,726,472,704 to a peak of 8,020,823,808 bytes.
Token IDs count in the shelf and are excluded from Vulkan buffer totals. Free checkpoints and
spare planes are tracked separately. The guard keeps a further 4 GiB of RAM available.
Background CPU tests overlapped part of the sweep. The higher 211K latency is retained.

### Single-factor checks and refusals

* At fed counts 106,495 / 106,496 / 106,497 the worker copied / copied / handed on both
  switches. Three-token edge outputs test placement only. At 8,219 fed, rings 4,096 and
  8,192 handed, 16,384 copied. First returns were 0.105, 0.111 and 0.094 s respectively.
* At 90,000 input a 4 GiB shelf copied and restored in 0.187 / 0.192 s. With 1 GiB both
  attempts reported shelf_budget and both returns recomputed 90,000 tokens in 20.470 /
  20.445 s. The first diagnostic prototype reported a 1,208,473,260-byte minimum before
  including a protected checkpoint. Computing the plan before reporting the floor gives
  1,141,899,264 + 360,108 + 2 × 66,213,888 = **1,274,687,148**. The rerun confirmed this
  number twice. CPU tests cover below, at and above budget and protected checkpoints.
* At 8,192 input and ring 4,096 a 4 GiB host cap refused 3,143,126,272 additional bytes
  with 892,772,352 and then 734,392,320 free. Returns replayed in 2.189 / 2.150 s.
  A 12 GiB cap admitted both and restored in 0.105 / 0.111 s.
* With two seats on that 12 GiB profile the first return used a live checkpoint in 0.088 s.
  An extra C competing after B forced a handover. The second return consumed its parked
  source in 0.140 s, retained=false, evicted=0.

**Decision.** Keep the new diagnostics. No local evidence warrants a different scheduler,
budget, compression or context ceiling. The measured 256K path already avoided the long
replays when budget permitted. No 512K prototype or support claim. Going beyond the supported
limit requires a separate positional, index-width, encoding, cache geometry and budget review.

## P2.1 — measure explicit copies, leave USB4 open

The [Windows report](https://github.com/FeliksMaks/Qwen4-Vulkan-AMD/tree/7546b592c81161dae5d9b7c25de72a49b1789122)
quotes 2,642 prefill and 209–228 decode tok/s for an XT over USB4. It has no same-card internal
control. Our link was motherboard PCIe 16 GT/s ×16, XTX. [Local counter data](transfers.csv)
is one diagnostic observation per profile, 131,072 limit, one seat, 512 chunks, 8,192 actual
input, 28 generated tokens, fresh worker, warm repeat and two displacements. Same visible
SHA and recall across arms. Host means one expert layer. Tier means KV_HOT=4096 alone.

| Profile | Model load s | Load H→D B | First prefill s | Warm tok/s | First return H→D / D→H B | Return visible s |
|---|---:|---:|---:|---:|---:|---:|
| Resident | 2.84 | 20,155,641,344 | 1.832 | 322.01 | 170,010,944 / 85,868,864 | 0.104 |
| Host | 2.45 | 19,719,433,728 | 1.946 | 282.77 | 170,010,944 / 85,868,864 | 0.113 |
| Tier | 2.72 | 20,155,641,344 | 2.092 | 300.57 | 96,491,520 / 98,124,096 | 0.120 |

The [transfer feature](../../crates/gpu/src/transfer.rs) counts explicit Vulkan copy payload
on completion, including command replay and staging. BAR uploads through the mapped API add
349,634,560 bytes on load in each arm. Dispatch-only, copy-only and mixed GPU spans are
separate. The first resident return spent 83.91 / 8.90 / 0 ms respectively with 97.81 ms
of host fence wait. Wait overlaps GPU work. Mixed spans cannot be attributed entirely to
either category. Shader reads of mapped host weights, direct mapped stores, coherence traffic
and link overhead require external counters. Profiling adds timestamps and can perturb time.

**Decision.** Keep the profiler opt-in. Repeat the [three profiles](../../tools/rdna3/README.md)
on the same GPU, driver and comparable host over both links. No eGPU recommendation from these data.

## Reproduction and provenance

The initial baseline was the actual dirty `harness` workspace at
`5c2dd25d450d08933e7708efe181544731d71928`, compiled before changes into a separate target.
The [manifest](manifest.json) records the initial tracked binary diff hash, a separate hash
of the original untracked-file checksum list, the reviewed sources, server binaries and both
installed shard hashes. The public [d081412](https://github.com/Maggus407/AMD-Engine/commit/d08141214de49ca96a719513d2919778932461a0)
has separate history. Its kernels and the relevant GPU, matvec, rows and MoE sources matched
the local starting files. The [33151a4 router repair](https://github.com/Maggus407/AMD-Engine/commit/33151a4a0a27c401a998c4079fdd668eae8e0caa)
and [12b4a82 tests and cache changes](https://github.com/Maggus407/AMD-Engine/commit/12b4a82d101f4572f18e61ca9c9d41d2189daede)
are present by source comparison. The local tree has additional snapshot, parking, agent
and harness work. The original edits and new files in those areas were verified by checksum.

Local RX 7900 XTX, 96 CUs, PCI 1002:744c, Mesa RADV 26.3.1-arch1.3, Vulkan 1.4.363,
glslang 16.6.0, rustc 1.99.1 with LLVM 23.1.1, Arch kernel 7.3.6-arch1-2, Ryzen 9 7950X,
64 GB RAM. No rental, new model, tuning of clocks or voltage, publishing or blind tasks.
The raw files live in ignored `target/review-data`. [GPU cases](runs.csv) and
[workers](servers.csv) have executable SHA-256, selected options and memory observations.
Device, BAR and Host values are the lowest reported initialization budgets minus usage,
where available. Empty cells indicate unavailable observations. Runtime host and VRAM
values are sampled. Diagnostic binaries were built in stages. There is no separate source
diff snapshot for every intervening build. Binary hashes identify those runs. The early
preload-* runs used GDN_WIN=preload before this key was added to the logging allowlist.

The following commands assume the [local safety procedure](../../bench/PROTOCOL.md),
both installed shards, a private worker, a free card and monitoring throughout. Run GPU cases
one at a time, checking the exact filter with `--ignored --list` before execution. Stop on
reset, timeout or memory pressure. Keep original clocks. Use an existing reviewed checkout
of the pinned XT revision for XT. No external build scripts are needed.

```sh
export CARGO_TARGET_DIR="$PWD/target/review"
export AMD_ENGINE_DEVICE='7900 XTX'
export AMD_ENGINE_MODEL="$HOME/Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
./check.sh
bash tools/check-spec.sh

# P0.1. Repeat the trace in fresh processes, with just one override from the table.
cargo test --release --locked -p engine --features moe-trace --test moe_trace -- moe_matrix --exact --ignored --nocapture
cargo test --release --locked -p engine --test moe -- moe_vs_reference --exact --ignored --nocapture
WIN_N=2400 PF_F16=1 KV_Q8=1 cargo test --release --locked -p engine --test window -- window_vs_steps --exact --ignored --nocapture
PF_F16=1 KV_Q8=1 cargo test --release --locked -p engine --test spec_parity -- greedy_depths --exact --ignored --nocapture

# P0.2. Repeat rows for q5, q4 and q6. Repeat shared for router, hc and gdn.
python3 tools/rdna3/prepare.py "$XT"
REVIEW_SHAPE=iq4 cargo test --release --locked -p engine --test rdna3 -- rows --exact --ignored --nocapture
cargo test --release --locked -p engine --test rdna3 -- shared --exact --ignored --nocapture
cargo build --release --locked -p gpu --example shaderstats
python3 tools/rdna3/stats.py "$CARGO_TARGET_DIR/release/examples/shaderstats"
# Run once each for paired_decode, paired_grid and paired_rows, with a separate log per case.
PF_F16=1 PF_MAX_TOK=1024 cargo test --release --locked -p engine --features kernel-tuning --test spec_parity -- paired_decode --exact --ignored --nocapture

# P1.1. Repeat the forced dense reference with PF_SPLIT=1 and repeat the Q8 tests above in this mode.
AMD_ENGINE_NO_WMMA=1 cargo test --release --locked -p engine --test gemm -- tile_edges --exact --ignored --nocapture
AMD_ENGINE_NO_WMMA=1 cargo test --release --locked -p engine --test gemm -- gemm_vs_reference --exact --ignored --nocapture
cargo test --release --locked -p model --test ple_cache -- --include-ignored --nocapture
cargo +stable check --locked --offline --target x86_64-pc-windows-gnu -p server --features transfer-profile
# SYSROOT contains the MinGW target include directory, including assert.h.
CC_x86_64_pc_windows_gnu=clang AR_x86_64_pc_windows_gnu=llvm-ar CFLAGS_x86_64_pc_windows_gnu="--sysroot=$SYSROOT" \
  cargo +stable check --locked --offline --target x86_64-pc-windows-gnu -p gpu -p gguf -p engine -p model -p server --tests --features engine/moe-trace,engine/kernel-tuning,server/transfer-profile

# P1.2–P2.1. Select the corresponding profile in tools/rdna3/README.md.
cargo test --release --locked -p server --lib engine_worker::uma
cargo test --release --locked -p engine --lib spec::shelf
cargo build --release --locked -p server
```

For offline summaries, pass the rdna3 test logs to `python3 tools/rdna3/summarize.py`,
pipe each completed paired test separately through `python3 tools/rdna3/pairs.py`, or use
`python3 tools/rdna3/export.py NAME.out` alongside NAME.server and optional NAME.mem.
A log for the last command must come from the corresponding serial worker. Build
`--features transfer-profile` only for transfer diagnosis. Use plain builds for serving
and endpoint timing. Kernel experiments can be removed or left unselected without changing the
default shader schedule. The matvec trace is compiled only with `moe-trace`.

## Release controls

[Endpoint samples](samples.csv) and [paired deltas](endpoint.csv) compare the untouched local
executable with the final normal server, two fresh A/B rounds. Each had a warm-up then cold
copy / long / reason, seeds 1–5, 512 committed tokens each, 131,072 limit, Q8, F16 chunks
512, depth 2 with margins 0.5 and 1, temperature 1, top-k 20 and top-p 0.95. All 60 requests
matched text hashes, input and output counts, finish reason and draft statistics across builds
for their prompt and seed. Accepted/drafted totals per arm were 1,428/1,942, 1,582/1,793
and 1,434/1,958 for the three prompts respectively.

| Paired median decode change | Copy | Long | Reason |
|---|---:|---:|---:|
| First pass | −0.84% | +1.89% | +2.31% |
| Repeat | −0.02% | −0.10% | −0.21% |

The first run included concurrent CPU checks and a +15.48% long outlier. The repeat was
quieter. No repeatable performance loss observed. The comparator retained the project's
identity checks and explicitly read power=auto. This is diagnostic evidence only. No formal
fixed-clock certification. To repeat, use the same commands in two fresh workers, once with
each binary, and a distinct OUT and PORT. Use a fresh loopback port per worker.

```sh
PF_MAX_TOK=512 "$SERVER" --host 127.0.0.1 --port "$PORT" --kv q8 --preload --ctx 131072 --seqs 1 --hash-weights
# In another shell
cargo run --release --locked -p benchrun --bin bench-endpoint -- --url "http://127.0.0.1:$PORT" --prompts copy,long,reason --expect-prompt-tokens 1307,19505,407 --seeds 5 --out "$OUT"
python3 tools/rdna3/endpoint.py a1.jsonl b1.jsonl a2.jsonl b2.jsonl
```

[Public coding](coding.json) used the unchanged [quality driver](../../tools/harness/quality.py),
seed 11, high effort, 10 HumanEval and 10 sanitized MBPP tasks. The frozen plan hash is
`a7d88f5457e35b44a8056dae44012401b7eff31fb3ebce84b6054ec8077e1297`. All 20 reference
and empty controls behaved as expected. Each attempt had its own offline container, server
unload and a fresh session. The verified server binary predates only the protected-floor
diagnostic correction in the serving code. A 503 during the fifth load occurred before any
generation on that attempt. The driver needed 0.393 GiB with 0.384 GiB left. A busy loopback
port and an unsupported CLI ring setting were resolved before resumption. The 131,072 limit
was kept with the test override KV_HOT=65536 for the remaining 36 submissions. Four verified
checkpoints stayed byte-identical. No graded outcome was retried. Two truncated Python outputs
counted. Grading began after all 40 submissions were frozen.

| Suite | Python passed | Rust passed | Python passed and completed | Rust passed and completed |
|---|---:|---:|---:|---:|
| HumanEval | 9/10 | 10/10 | 8/10 | 10/10 |
| MBPP | 8/10 | 9/10 | 8/10 | 9/10 |
| Total | 17/20 | 19/20 | 16/20 | 19/20 |

These match the [earlier public aggregates](../../docs/harness/results.md#public-coding-comparison).
The small sample and ring change limit interpretation. No general quality improvement inferred.
Use the reproduction commands in that document with a new output directory. Never overwrite
a graded run. The existing harness suite ran 92 tests with one skip, after rerunning with the
native sandbox support its tests require. Both the multiagent unit suite and swarm probe
self-test ran 18 tests each. The final full workspace check reported 280 passed, 0 failed
and 135 ignored. The final explicit runs passed mv_unrolled_slots, mv_cols, moe_cols, both
2,400-position window tests and all 20 greedy generations. Each window run again reported
zero differing positions. No GPU reset, ring timeout or device loss was observed. Formatting, source length,
Clippy for default and diagnostic targets and the Windows cross-check passed.

### Multiagent acceptance

[Pressure](pressure.csv) uses the unchanged client, Q8 and the two native 262,144 profiles.
These are server TTFTs. One resident (106,496 ring and 12 GiB cap) restored the parent
in 111 ms and the child in 86 ms, then the third context caused an explicit handover eviction.
The 249,978-token parent replay took **85.492 s** versus 86.241 s cold. The 180,000-token
child still reused 179,999. With two residents (41,984 ring per seat and 16 GiB cap) the parent
was slower cold at 114.410 s. After the third context the parent and child restored in 140
and 44 ms with one input token recomputed each. The 12K overlap case passed both cold
and resident, with 0 then 11,999 child tokens reused. All returned greedy controls matched.
These deployment profiles change ring size and cap together. The smaller two-seat experiment
in P1.3 holds them fixed.

[Multiagent summary](multiagent.json) includes the nine edge cases and three saturation
and disconnect rounds. All expected 28 disconnects were accounted for and the queue drained.
The short churn check measured 76 cycles in 121.56 active seconds after five warm-ups, 648
requests overall. First and last 15-cycle medians gave 240.76 → 239.90 paired tok/s and
1.597 → 1.605 s per cycle. The cache stayed at 3,129.96 MiB, anonymous RSS grew 0.25 MiB,
threads stayed at 42 and descriptors at 19. This provides a bounded drift check only.
Use a fresh worker for each line in the [multiagent runbook](../../tools/multiagent/README.md).
Use PF_MAX_TOK=512 for pressure and add --overlap to its two-seat client. For extended
endurance the open command is `python3 tools/multiagent/soak.py --pid "$SERVER_PID" --device "/sys/class/drm/$CARD/device" --minutes 120`
against a fresh KV_HOT=4096, Q8, 65,536, two-seat worker with 4 GiB host cap.

### Reviewing the changes separately

The workspace already contains the edits. The ignored local `target/review-data/patches`
directory also holds an ordered review series with SHA256SUMS. The nine diffs separate MoE
parity, tuning probes, platform I/O, text fallback, PLE tests, shared memory, parking events,
transfer diagnostics and the report. They exclude pre-existing work. The series was applied
only to temporary copies of the original affected files and checked against the edited bytes.
No changes to the Git index. Review in order because the worker, GPU module and paired tests
have shared files. The diagnostics can be left off in normal builds.
