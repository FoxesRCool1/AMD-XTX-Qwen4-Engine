# AMD-Engine — task list (from 2026-12-07)

One model (Qwen4-35B-A3B, Unsloth UD-IQ4_XS), one GPU (Radeon RX 7900 XTX), this machine.
"Next task" = the first unchecked box below. Tick boxes as they are finished and write the measured
number next to the box. Work one independently benchmarked change at a time.

This file replaces the plan of 2026-12-04 … 12-07, which is frozen in `TODO-history.md` (finished
phases, every measured number, what was tried and dropped). "old 6.6" and similar below are box numbers
in that file: read the box before touching its subsystem.

Sources of this list: every open box of the old plan (table at the end), `Report.md` (checkup of
2026-12-07, 5 findings), `research/2026-12-07-implementation-guide.pdf` ("Road to 300 tokens/s",
cited as "guide p.N"). Each guide and report item was checked against the code at a316a66 + the
uncommitted 8.2 work; what is already built is listed under "Already built" and has no box.

## Read first

| File | What it gives you |
| --- | --- |
| [SWARM experiment](research/2026-12-13-swarm-xtx.md) | Local XTX replay, parent protection and fork checkpoints. Experimental only. Open SWARM gates are listed separately. |
| [N-gram gather results](research/2026-12-13-ngram-gather.md) | Direct writes, bounded reuse and prefetch. R9700 host lookup fell to 4.6–4.8 µs per round with 30 matched generations. XTX release check pending. |
| [N-gram loader validation](research/2026-12-13-ngram-validation.md) | BF16 row checks, prompt locality and the initial R9700 loader controls |
| `research/00-context-and-targets.md` | model files, byte budget per token, ceiling, llama.cpp baseline, machine, standing constraints |
| `TODO-history.md` | how each subsystem was built and measured; the decisions log up to 2026-12-07 |
| `research/2026-12-07-implementation-guide.pdf` | the work packages behind sections B–G, their merge gates and references |
| `bench/PROTOCOL.md` | benchmark conditions that make numbers comparable with the baseline |
| [Radeon 7000 implementation plan](todo/2026-12-12-radeon-7000.md) | [Per-GPU specifications](research/2026-12-12-radeon-7000.md), [experimental host placement](docs/rdna3-placement.md), and the [XTX review results](todo/2026-12-12-radeon-7000.md#placement-review). General automatic configuration remains proposed. |
| [N-gram implementation plan](todo/2026-12-12-ngram.md) | [PR #11 review and measurements](research/2026-12-12-pr11-ngram.md), portable table loading, CPU gathers, shared RAM budgets and likely follow-ups from issue #10. |
| [Long-context quality · LQ1–LQ14](todo/2026-12-12-long-context-quality.md) | Reproducible retrieval, QSA diagnostics, evidence replay and verification on the XTX. [LQ4 numerical audit](research/2026-12-13-numerical-attribution.md) covers the six 80K regressions. Direct R9700 validation remains open. |
| [Quality implementation · QI1–QI6](todo/2026-12-12-long-context-quality.md#quality-implementation) | Start with native Qwen4 tokenization. Test CPU evidence replay, selective QSA, mixed KV precision and adaptive verification before combining Fast and Quality profiles. |
| [Harness follow-ups · H13–H33](todo/2026-12-15-harness.md) | Continues H00–H12 ([matrix](docs/harness/progress.md)). [H13](docs/harness/h13.md) counted 896 failures in 4,334 classified executions. [H14](docs/harness/h14.md) reduced six prompt sequences to one per task across both transports. [H15](docs/harness/h15.md) passed 5/5 same-build checks and detected both faults 5/5 each. **H16–H19 implemented and measured, failed quality review on 2026-12-16.** H16 resolved 16/20. H17 Gym tool failures rose from 95/490 to 101/504. H18 requests per resolution rose from 11.71 to 12.71. H16–H18 stay opt-in. With all three off, H19 spent 64.46% outside the model at 4K with 20,000 files in the final run (target ≤10%). [Recheck after refactoring and fix remaining issues](todo/2026-12-15-harness.md#deferred-quality-fixes-for-h16-to-h19). H20 remains opt-in. [Five open H20 findings](todo/2026-12-16-h20.md) cover Main slowdown, blocked-tool latency, routing validation, the paired benchmark matrix and missing follow-up actions in the default build. |
| [Harness stabilisation and model independence · H00.06, H00.5](todo/2026-12-16-h00.md) | 30 steps in German, worked on branch `feat/h00-harness`. Steps 01 to 07 done 2026-12-16: build state A is `e57b2b8` (tag `h00-a`), [record](docs/harness/h00-06/state-a.md), [coverage](docs/harness/h00-06/coverage.md), [32 findings](docs/harness/h00-06/findings.md), [baseline](docs/harness/h00-06/baseline.md) with 49 of 50 GPU gates passing, [test environment](docs/harness/h00-06/test-environment.md) with an observer for files, processes and network. F12 (unstable CI test) and F23 (permit after an unload) fixed. [Step 05](docs/harness/h00-06/side-effects.md) found no download, model change or update, and fixed F24: a project could start a program through its Git configuration. [Step 06](docs/harness/h00-06/user-work.md) fixed F26: `agent apply` overwrote a change saved at the same moment. [Step 07](docs/harness/h00-06/session-store.md) fixed F29, a damaged session silently replaced by an empty one, and added a copy and a way back to every upgrade (history format 5). Next is step 08. [Three open points](todo/2026-12-16-h00.md#offene-punkte-aus-erledigten-schritten) from steps 06 and 07: power loss, F31 (long sessions get slower) and F32 (disk blocks on ext4). |
| [Tool routing · TR00–TR18](todo/2026-12-15-tool-routing.md) | Tool registry, BM25 and Blink selection, native actions and cache strategies for the agent. Merged 2026-12-16, routing off by default. Showing all tools solved 24/24 tasks, five selected ones 22 to 23. [Report](docs/tool-routing-report.md), [contract](docs/tool-routing-contract.md). TR10 matched cold prefill batches for greedy tool requests. All 94 pairs agreed on text and calls with all 74 cache hits retained. [Open findings TR11–TR18](todo/2026-12-15-tool-routing.md#open-findings--tr11tr18) include unmeasured refusal handling (TR11) and missed searches for hidden tools (TR12). |
| [Qwen4 model support · QM01–QM43](todo/2026-12-13-qwen4-models.md) | Proposed work outside the current queue. Protect UD-IQ4_XS, qualify a second quantization, then adapt the engine to another verified model size. |
| `research/01`–`05` | model spec, toolchain, prior art, memory plan (specs from reading; the parity tests are the truth) |

## Where the engine stands (2026-12-07)

- **Since the MTP update (M1, 2026-12-07 evening; Qwen's new draft block, trunk unchanged): copy 269.0, long
  270.1, reason 260.8 tok/s** through the endpoint (serving config, build c119e61; the same build on the old
  block: 243.5 / 241.9 / 242.1); 80K depth 260.0, 128K depth 237.1; qwen-toolcall 303.9, qwen-patch 273.6,
  qwen-memory 228.0. Draft 2 is accepted after draft 1 in 80 % of the rounds (old 53 %), draft 3 after both
  in 77 % (29 %). The baseline to compare against is now `bench/results/B7-20261207-181856/`.
- Since K2 step 1 (2026-12-07 night; qkvz with the activations in registers): a verify window of 3 columns
  8.55 → 8.13 ms; through the endpoint old against new on one build (65536, warm, 5 seeds) pooled copy
  252.1 → 262.9, long 252.4 → 264.5, reason 247.1 → 256.9, qwen-toolcall 296.3 → 308.6 tok/s (+4.0 … +4.8 %).
  No B7 protocol run of this build yet.
- Since K2 (b) (2026-12-08 00:05; `ssm_out` and `attn_output` with the activations in registers,
  `mvd_q8_0`): a 3-column window 8.03 → 7.92 ms; through the endpoint a round 1.2–1.5 % shorter, pooled
  reason 255.9 → 259.4, qwen-toolcall 307.7 → 312.3, qwen-patch 274.8 → 278.7 tok/s (65536, warm, 5 seeds,
  old against new on one build). No B7 protocol run of this build either.
- Since K6 (2026-12-08 00:40; every window column reads its routed experts itself instead of one
  workgroup serving all columns that picked an expert): a 3-column window 7.93 → 7.50 ms; through the
  endpoint, the same text on 25 / 25 requests, pooled copy 275.8 → 288.6, long 261.0 → 272.8, reason
  260.6 → 272.8, qwen-toolcall 312.7 → 329.9, qwen-patch 279.3 → 293.6 tok/s (+4.5 … +5.5 %; 65536, warm,
  5 seeds, old against new on one build). No B7 protocol run of this build either.
- **B7 protocol on the build after K6 (2026-12-08 01:07–01:24, `bench/results/B7-20261208-010749/`;
  131072 ctx, Q8_0 K/V, cold, 5 seeds, level `high`; stopped on the user's word after `spec0`, so depth
  1 / 2 without margins / 3 were not rerun).** The 131072 load fits again: 21,306 MiB on the device heap,
  657 MiB free after loading beside a desktop of 1,434 MiB (M2's refusal was at 2,042 MiB; 256 MiB are
  kept, so the load is refused again from ≈ 0.4 GiB more desktop). Median decode tok/s, baseline
  `B7-20261207-181856` → now: **copy 269.0 → 287.0, long 270.1 → 269.0, reason 260.8 → 281.1**, 80K depth
  260.0 → 284.7, 128K depth 237.1 → 255.5, qwen-toolcall 303.9 → 333.4, qwen-patch 273.6 → 308.1,
  qwen-memory 228.0 → 245.4 (pooled: 288.8 / 273.4 / 272.4 / 280.7 / 258.6 / 336.4 / 298.7 / 244.7; `long`
  drew texts with 2.39 tokens per round against 2.56, its pooled rate is +1.8 %). Prefill 2,387 → 2,545
  prompt tok/s on `long`, 2,166 → 2,282 at 128K. Plain decode (`spec0`) 175.4 / 164.0 / 176.7 → 177.9 /
  165.5 / 178.9, 80K 154.8 → 154.4: K2 and K6 are window work, the plain step did not move.
- Since K5 (2026-12-08 02:11; the fused mixer kernels issue all their loads before the first wait, 4 rows
  per `hc_down` workgroup; narrow Q8_0 lanes in 4-column windows): a 3-column window −2.0 % (`window_ab`);
  through the endpoint (131072, warm, 5 seeds, old against new on one build, the same text on 25 / 25)
  pooled copy 294.3 → 302.3, long 274.5 → 284.8, reason 277.9 → 284.8, qwen-toolcall 338.8 → 341.3,
  qwen-patch 300.7 → 305.4 tok/s (+0.7 … +3.8 %). No B7 protocol run of this build.
- Since K10 (2026-12-08 16:01; the routed gate / up kernel reads its IQ4_XS codebook from shared memory
  instead of a table the compiler had put in device memory, one load per weight; the routed down kernel
  converts masked bytes): a 3-column window −2.7 … −3.0 %; through the endpoint (131072, warm, 5 seeds,
  old against new on one build, the same text on 25 / 25) pooled copy 301.2 → 304.2, long 295.3 → 298.9,
  reason 284.9 → 289.7, qwen-toolcall 357.5 → 363.1, qwen-patch 316.8 → 322.9 tok/s (+1.0 … +1.9 %);
  median reason 285.6 / 294.6 → 299.4 / 297.2. No B7 protocol run of this build.
- Before the update: decode through the endpoint, frozen baseline B7 (131072 ctx, Q8_0 K/V, depth 2 with margins 0.5 / 1, level
  `high`, 5 seeds, empty VRAM): **copy 246.1, long 240.3, reason 242.1 tok/s** (median; llama.cpp 136 / 143 /
  147); 80K depth 230.5, 128K depth 202.2; Qwen Code turns 217–243. Plain decode 175 / 164 / 176 (54 % of the roof).
- Since C4 / Q3 (2026-12-07) the server drafts from the sequence itself inside tool calls (`--suffix auto`)
  and MTP cache cells only append: qwen-toolcall 275.0, qwen-patch 256.2 tok/s through the endpoint (MTP
  only, before Q3: 245.6 / 240.4); prose and thinking unchanged.
- Prefill since X1 step 1 (2026-12-07): **2,619 prompt tok/s** (19,505 tokens in 7.46 s; the same build on the
  old kernels 2,372), 2,345 at 128K (2,152). Before: 2,401 (8.14 s, B7); closed at M1 by decision. Warm turn 2 of a
  Qwen Code session: 430 ms to the first token.
- Quality gate (old 9.1b) met: 7 of 7 sets inside llama.cpp's own spread, pooled Δ NLL +0.0007 ± 0.0028.
- Verify window: 5.7 / 6.85 / 7.7 / 9.4 ms for 1 / 2 / 3 / 4 columns; draft step ≈ 0.5 ms; draft 1 accepted 81 %.

## Targets

| Milestone | Decode (tok/s) | Status |
| --- | --- | --- |
| M1 parity ≥ 140, M2 ≥ 200 | | reached on every prompt in the clean protocol run B7 (M2 even at 128K depth) |
| M3 ≥ 250 | | reached through the endpoint with the MTP update (M1: 269.0 / 270.1 / 260.8); before it only in-process (B7: 240–246) |
| **M4 ≥ 300** | **3.33 ms per token; M1's slowest prompt (reason, 260.8) 3.83 → 0.50 ms to remove (−13.1 %)** | open; qwen-toolcall alone is at 303.9 |

Pass condition: the **median** over seeds 1–5 (512 tokens, temp 1.0, 131072 configured context) reaches the
target **on each** of copy, long and reason. 300 is a goal, not a promise.

**Stop rule (guide p.11):** when optimisation no longer moves the endpoint number, stop and measure the next
bottleneck. 270–290 tok/s with unchanged quality is better than 300 through hidden quality loss, copy-only
benchmarks or memory spill.

## Rules

- Check VRAM first. Do not start a GPU workload while another model is loaded. Use `llm down`
  to free the card and `llm up` to restore it. Desktop activity does not block or pause tests.
  After an unexplained GPU reset no rerun from the desktop.
- Tags on every box: `host` = no GPU needed · `card` = needs the free GPU · `console` = from a text console
  only (it has reset the desktop) · `sudo` = the user runs it.
- A kernel is not faster until it matches the CPU reference; a change of number format passes
  `cargo run -p engine --release --example q91b` (the 9.1b gate). Exact changes stay bit-identical in
  `window_vs_steps`, `mv_cols`, `spec_equals_plain`.
- Speculation never changes the target distribution: acceptance is "sample the target with the request's RNG
  and compare"; margins and controllers only choose how much to draft and verify.
- Model files are fixed (guide p.1): the two downloaded GGUF shards, no other quant, no external drafter, no
  download. Derived lossless layouts and small local indexes are allowed inside the memory budget.
  One exception by the user's decision (2026-12-07, M1): the MTP block of shard 1 is Qwen's update of that
  day (shard 1 SHA-256 `9ac1d6d2…bd1832`; the original `513d029c…` is kept in
  `~/Downloads/Qwen4-35B-A3B-mtp-20261204/`, loadable through `AMD_ENGINE_MODEL`).
  Second exception (2026-12-10, section DF): Unsloth's DFlash2 drafter GGUFs as an optional second draft
  source beside MTP, in `~/Downloads/Qwen4-35B-A3B-dflash2-unsloth/`.
- Every risky change gets a switch and keeps the plain path. No grid-wide spin barrier between workgroups
  (guide p.7).
- Benchmarks: `bench/PROTOCOL.md`; compare only against the frozen baseline, same prompts and seeds. Since
  M1 that is `bench/results/B7-20261207-181856/` (new MTP block); B7's own run is on the old block.
- Never modify `~/llama.cpp`, `~/strata-Qwen/repo`'s working tree or the `qwen4-35b` route. hipEngine: ideas
  only. Everything under `/home`. Context 65536, 131072 or 262144 (T2); tests, gates and benchmarks at 131072.

---

## RA — Release audit of 2026-12-13 (last 31 commits, public issues #1 #8 #13)

The user's task: what was overlooked in the last 20–30 commits that can become a flaw or an issue report,
with the closed GitHub issues. Audited `f9d2d9b..release/unload-spec-20261213` (public as `33151a4`) and the
master-only `8e44fdf`. The original audit was static. The completed boxes include follow-up tests on
2026-12-14. "Confirmed" meant the code path was traced. Suspected effects still need a run. File and line numbers
are those of `b30a3a9`. No path to silently wrong tokens was found in session, cache, rollback or tier
logic; unload races, the `pending` counter, the GGUF parser, the n-gram replacement checks and the gather
cache were traced and found in order.

Follow-up on 2026-12-14 (local XTX, master through `5db63ed`). The original observations below
describe the audited revision. The remaining external checks are the reporter's #13 result and
a real ReBAR run. Keep both Q8 thresholds unchanged.
Published [`12b4a82`](https://github.com/Maggus407/AMD-Engine/commit/12b4a82d101f4572f18e61ca9c9d41d2189daede).
The final build matched all 15 generation hashes at 131072 and the seven-set quality report.
Copy decode was down 0.015% on the first pair and up on the repeat. No speed claim.

- RA4. `31d78b9` adds the pipeline assertion and an inexact two-slot test. Broad
  `precise` changes produced 2,399 differing positions on the XTX and were discarded. Limiting
  the annotations to selected reductions and gate arithmetic matched 32 original plain-step
  signatures. The full window test differed at 0 of 2,400 positions. One long-prompt
  generation still changed. `5db63ed` isolates the attention additions from their dot
  products. The isolated reduction matched all five long-prompt seeds.
- RA9–12. `66a698c` caps shared VRAM and host allocations, rechecks prefill capacity at each
  load, keeps short tails on the prefill path, treats host allocation failures as refusals
  and weighs replay cost and recency. A full shelf skips apparent rewrites with a matching
  recent passage. Complete rewrites remain indistinguishable from new conversations.
  The tiered switch test covered a 128-token extension and the returning branch reused
  11,611 of 11,611 tokens. Shared BAR arithmetic has host tests only on this machine.
- RA13–14 and RA18. `e1c5171` separates unload admission, skips abandoned commands, adds a
  timeout and overload headers, seeds required tools and ends the budget at a call token.
  Image handling runs off the async runtime. Flag and startup validation have local checks.
- RA15–17. `1baba94` redacts endpoint metadata and compares older host-cache settings,
  updates the setup guide and PR credits, and adds model-free HTTP coverage, tuning tests
  and optional feature builds. No changes to historical authorship or PR ancestry.

- [x] RA1 `host` **Reconcile master with the published tree.** On 2026-12-14 the sanitized
  `b30a3a9` tree matched public `33151a4`. Reverted `8e44fdf` in `d8cd97c` and merged the release
  including `91fdec1` in `1dc75da`. The publisher verifies the last public and source pair and source
  ancestry. `bash tools/publish/test.sh` exercises a divergent branch and the dry run passed.
- [x] RA2 `card` **Reject the revised Q8 writer and dense default for this release.** On the local XTX,
  the released writer and F16 prefill at 2048 passed 7/7. The revised writer passed 6/7 at F16 2048
  and 5/7 at dense 1024. Dense missed the top-choice count by one each on deep text and deep chat.
  At 131072, first-run long prefill medians were 5144 and 3666 tok/s for released and dense.
  All 15 dense output hashes changed, so keep the previous reference. The standalone scoring gate
  remains in `afb732f`. See `bench/results/RA-xtx-20261214/` for the runs and hash comparisons.
  **Open cache discrepancy:** the unchanged writer exceeds the separate step-only maximum KL limit
  (0.287420 versus 0.25). The revised writer scored 0.242. Neither clears both tests. Keep both
  thresholds and require both checks before adopting a replacement.
- [x] RA3 `host` **Make speculative parity and build details reproducible.** The owner already
  [requested a retest and versions](https://github.com/Maggus407/AMD-Engine/issues/13#issuecomment-7671783799).
  As of 2026-12-14 there is no reporter reply. The large mismatch suggests a compiler or driver
  difference but does not establish a cause. `bash tools/check-spec.sh` runs the three parity tests.
  Both binaries identify the commit, GPU load logs include driver and glslang information, and
  the new issue template asks for these details. All three passed on the XTX with Mesa 26.3.1 and
  glslang 16.6.0, with zero differing positions in 2400. Reporter confirmation remains outstanding.
- [x] RA4 `card` **The pattern of #13 is still in default paths (suspected).** Every other window kernel
  runs a different pipeline specialisation than the plain step, without `precise`: the skeleton with NCOL =
  cols for Q6_K and Q8_0 including the LM head (`kernels/inc/matvec.glsl:70-111`), wave64 and the
  virtual-lane form at 4 columns, `hc_down_q8_0.comp`, `attn_score_win.comp`, GDN step against window
  shaders. `kernels/mvr_q4_k.comp:15-17` records the same pattern 1 ulp off on this machine before `precise`.
  The new CI test checks only the pure function `skeleton_columns`; `mv_unrolled_slots` uses exactly
  representable sums, so it checks addressing, not order; there is no host assert that unroll implies
  ncol 1. Closes with: `precise` or shared pipelines there (bits unchanged in `mv_cols`, `window_vs_steps`),
  the assert, and a case with inexact sums.
- [x] RA5 `host` **Apply the image limit per turn.** The HTTP test accepts 17 images over two
  turns, rejects the same input in one turn and counts all cells. Queued normalized pixels remain
  bounded. A host test checks identical reconstructed pixels and context exhaustion. The XTX served
  all 17408 image tokens, then reused 17483 of 17484 prompt tokens on repeat.
- [x] RA6 `host` **Map top-level medium effort to high.** Checked both request parsing and
  the rendered prompt with the real tokenizer and chat template.
- [x] RA7 `host` **Report stopped workers.** Health and unload return 503 for a terminal failure.
  A device selection check runs before binding. Simulated fatal and recoverable failures pass on CPU.
- [x] RA8 `host` **Find checkout models and identify failing shards.** Confirmed discovery from
  a crate directory with an isolated home. Missing and truncated shard tests name the second file.
  The repository ignores `/models/` and the publisher leaves that directory alone.
- [x] RA9 `card` **Under Resizable BAR the GTT-spill cap is skipped (path confirmed, effect suspected).**
  `crates/gpu/src/memory.rs:38-54` applies the kernel-counter cap only where the BAR and device heaps
  differ. This machine has no ReBAR, so the path has never run; most outside machines have it. The comment
  at `:116-118` names GTT spill as what hung the card twice. Needs a ReBAR machine or a reporter.
- [x] RA10 `host` **The 2048-token chunk is latched for the process (confirmed).**
  `decode/prefill/chunk.rs:26-41` (`OnceLock`): after an idle unload a reload with less free VRAM fails with
  503 until restart where 1024 would fit. The same VRAM-dependent choice decides whether a prompt tail of
  1025–1047 tokens modulo 2048 runs as f32 steps or inside an F16 chunk, so equal runs can differ with the
  desktop's load (mechanism confirmed, size needs a run).
- [x] RA11 `host` **A host allocation failure in a park or checkpoint stops the server for good (path
  confirmed, trigger suspected).** `spec/session.rs:120-129` accepts only `OutOfBudget{Host}`; a failed
  `vkAllocateMemory` is `Error::Vk` and ends in `broken`. At both allocation sites (`decode/ckpt/park.rs:99-105`,
  `decode/ckpt.rs:170-177`) nothing has been modified yet, so it can be a refusal. The pre-check uses the
  Vulkan host-heap budget, not `MemAvailable`: likeliest on 32 GB machines at 262144.
- [x] RA12 `host` **The shelf evicts the main conversation first (confirmed; the complaint of issue #8
  returns).** `spec/shelf.rs:298-312` is LRU by count: `--park 3` with four sub-agents drops the long main
  conversation, which is then read again in full. A history rewrite or compaction parks a dead copy of the
  old version as most recent (`spec/resume.rs:65`) and evicts a live conversation inside the documented
  capacity. The payload reuse of `a5fad54` needs an identical token count (`decode/ckpt/park.rs:81-84`), so
  it never fires once a conversation took a turn. Closes with: a policy that weighs replay cost, no park of
  a rewritten copy, and a CPU model test of the `resume()` decisions (main + 4 sub-agents; rewrite with a
  full shelf).
- [x] RA13 `host` **`/unload` edges (confirmed).** An unload whose client has gone still runs later
  (`engine_worker/jobs.rs:64`), there is no timeout, and it holds one of the eight POST slots; the ninth
  concurrent POST gets 503 without `Retry-After`, in OpenAI shape also on `/v1/messages`.
- [x] RA14 `host` **Thinking budget and tool calls.** Suspected: a budget that runs out inside a tool call
  opened before `</think>` appends the forced close to the call body (`budget.rs:85-112`); no test combines
  the two. Confirmed, older than the range: `tool_choice: "required"` or a named function is ignored while
  thinking is on (`api/prepare.rs:157`), and a misspelt function name returns 200.
- [x] RA15 `host` **Benchmark output names the machine (confirmed).** `crates/benchrun/src/lib.rs:123,226,241`
  write hostname, model path and argv, `bench-endpoint/main.rs:120,295` absolute workload paths, and
  `CONTRIBUTING.md:17-18` asks for the file in public issues. Mesa and firmware versions come only from
  `pacman -Q` (null elsewhere). `tools/compare-xtx.py:77-99` rejects baselines from before `50f309a`
  (`host_cache_budget_bytes`, `resident_host_kv_bytes` not defaulted).
- [x] RA16 `host` **Changelog, credit and documents (confirmed).** `CHANGELOG.md` has nothing since
  `50f309a`: `POST /unload` and `pending`, `--ngram` / `AMD_ENGINE_NGRAM` / `--hash-weights` /
  `--print-config`, `--image-strict-max` and `image_tokens`, `--shortlist` 1–4095 refused, delimiters by
  token id, automatic 2048-token chunks, the #13 fix; line 33 links the old repository name. PR #12
  (Lele7663) was closed without a comment, a changelog line or the `-s ours` merge; PR #11 has no
  ours-merge either. `docs/benchmarks.md:197` says "default 1,024-token chunks"; the projector has no
  download URL; the troubleshooting table has no shard errors; `bench/PROTOCOL.md` is public with private
  script paths and a private result file name. One public commit (`fd3bb5f`, GitHub's merge button) carries
  the profile name as author: a decision for the user, not a fix.
- [x] RA17 `host` **CI passes without testing this range (confirmed).** Every test of
  `crates/server/tests/http.rs` and the real-table n-gram tests return early without the model; the
  `tools/tune` Python tests run nowhere; the features `xtx-sparse`, `blocking-wait`, `causal-prefill`,
  `independent-prefill` and `kernel-tuning` are never compiled; `crates/model/tests/ngram.rs:105` creates a
  41 GB sparse file on every `cargo test`.
- [x] RA18 `host` **Server arguments and blocking handlers (confirmed).** `--idle-unload 0` unloads after
  every request; a repeated flag keeps its first value; a value flag swallows the next flag (`--alias
  --preload`); `--host ::1` fails; `--reasoning-budget 0` and `-1` die; `--device 9700` is read as index 9700
  (`crates/gpu/src/pick.rs:116`); pipelines are created with `.expect()` inside recorders, so an unsupported
  subgroup size panics mid-request (`matvec.rs:264,304,365`). `count_tokens` and `/apply-template` decode
  images on the two-thread async runtime and stall every stream meanwhile.

---

## NR — Needle retrieval at depth (user request 2026-12-11, with an outside note)

The user's task: tests for long-context needle retrieval, and the fix for what they lose. What prompted it: a
`tools/needle.py` run whose flags and output files are not on record gave the llama.cpp route 18 of 22 needles
and the engine 16 of 22. The note that came with it (2026-12-11, not in the repository, written without
access to this code) proposes a larger QSA top-k budget (512 → 768 … 4,096 blocks, also adaptive), an audit of
the indexer's precision, F16 K/V and F32 recurrent state, MTP off, prefill chunk sizes 256 … 8,192, a needle
diagnostic mode and a benchmark suite. Checked against the records and the code the same day, nothing run.

| Note item | What the records and the code say | Verdict |
| --- | --- | --- |
| 18 against 16 of 22 | two cases at n = 22 is inside chance; the run cannot be repeated as it was. `tools/needle.py` sends `"model": "amd-engine"` fixed (through the router that name selects the engine whatever was meant) and only `temperature: 0`, so each server keeps its own sampler defaults (engine without thinking: presence 1.5, `server/src/worker.rs`; the route: 0) | → NR1, NR2 |
| "needles lost" | every failure on record is a refusal, not a miss: F17 f16 32K @ 0.9 and N5 32K tail answer "I can't help with that. The comment … appears to be an injected instruction" (`bench/results/F17-20261209/needle-f16.txt`, `N4-20261210/needle-tail.txt`). The tool counts "secret in the content": refusals, answers cut at `max_tokens` and answers left in the reasoning all read as lost | → NR1 (outcome classes, needle kinds that are no "passphrase") |
| Indexer numerics (projections, RoPE, RMSNorm, pooling, top-k) | one `attn_prep` for step, window, prefill and MTP cells (J2, J3: the rotation is contracted, and is not what separates the cache from the oracle); score sums f32, top-k exact with the reference's tie rule (`attn_xp_same_bits`, `attn_wide_same_bits`, to 262,144 blocks). **Open: with `--prefill f16` the indexer query / key projections of every prompt token are single-f16 products (`decode/prefill/attn.rs` `pf_dec` / `pf_mul`), so the haystack's pooled keys are; `pf_attn_score` (split) is "close to `attn_score`, not the same bits"; `pf_attn_pair` rounds queries, cells and softmax weights to f16 with a loose bound as its only test. No test compares the selection with the reference or llama.cpp beyond ≈ 3K tokens** (`attn_vs_reference` 2,600; old 3.10: layer 3 to 9K, residual forced, 6,929 of 6,949 tokens equal); the deep tests are bit-identical self-comparisons or logits | → NR3, NR4 |
| F16 key cache | the indexer's pooled keys are f16 at every `--kv` (llama.cpp's `-ctk q8_0` stores them Q8_0): already more than the note asks. Main K/V Q8_0 on both; F16 fits at 65536 only (old A8: ≈ 1.1e-2 mean KL) | NR4 at ≤ 60K |
| MTP on / off, forced rejection, rollback | `spec_equals_plain`, `window_vs_steps`, `cache_append_equals_full`: identical tokens / bits with forced rejections; margins only choose how much is verified | exact by gate; one `--spec 0` row in NR4 |
| Prefill chunk sizes, needles at chunk borders | R9700 Q8 passed 8,448 rows across irregular splits with a 4,096-cell ring and 4,096-token chunks (F8, tuning build). 8,192 remains a memory projection | check quality at depth → NR4 |
| GDN state over long sequences | `greedy_long_context` (65K against the f64 oracle, argmax); state f32 | no box unless NR3 points there |
| Top-k budget 768 … 4,096, adaptive budget | `TOP_BLOCKS = 512` is the trained configuration and is in every selection layout; nothing measured | → NR5, only if NR3 shows needles that neither engine selects |
| Benchmark suite (sizes × depths × kinds × distractors) | G1 / T4 12 of 12, F17 9 / 9 / 8, N5 3 of 3 triple and tail: one haystack, one wording, greedy | → NR1 |

Decided with the user (2026-12-11): the reference is the `qwen4-35b` llama.cpp route (answers and selected
blocks, no speed tables); each card script is asked for on its own; bugs are fixed outright, a precision
against speed trade-off comes back as a table before a serving default changes.

- [x] NR1 `host` The suite. `tools/needle.py` keeps its options and row fields and gets: `--model`; the
  sampler written into every request (so both servers get the same); `--seeds N`, `--no-cache`, `--think`;
  outcome classes instead of pass / fail — `found`, `found-in-reasoning`, `declined`, `cut`, `wrong` (another
  well-formed secret), `none`; only `wrong` and `none` are retrieval losses; needle kinds that do not read
  like an injection (a config constant, a function asked by name, a number in a table; the passphrase
  comment stays as the refusal probe), distractors (none / similar / contradicting), a cross-reference;
  suites `full` (4K … 125K on both engines, 200K / 250K on ours; depths 5 … 95 % and tail; needles before,
  across and after a multiple of 2,048 tokens), `gate` (≈ 24 cases), `legacy22` (the nearest rebuild of the
  lost run); each row with the needle's token span. `--self-test`, `--dry`. `tools/needle-report.py`: two
  result files → the paired table (both / only A / only B / neither, exact McNemar p) by size, depth, kind
  and class.
  **Host part done 2026-12-11.** `tools/needle.py` + `tools/needle_cases.py` (kinds `const`, `func`,
  `table`, `xref`, `pass`; distractors `none` / `similar` / `contra`; values that occur nowhere in the
  haystack) and `tools/needle-report.py`; both `--self-test`. `full` is 77 cases (54 up to 125K), `gate` 24,
  `legacy` 15 (32K / 64K / 125K × tail, 0.9, 0.5, 0.1 and the triple, the old wording — the lost run's 22
  are not known). Without `--suite` the tool builds the prompts of before (`--dry` byte for byte the old
  tool's on the three forms run so far) and its requests now name the sampler's values (those of the
  engine's thinking default, so the engine sees no change). A failed request is a row of class `error`,
  three in a row end the run. `border` cases are placed by token count: at the multiple of 2,048 nearest to
  half depth, or the next one where no line fits; checked here with a stand-in tokenizer only.
  **With the server's tokenizer (NR2's run):** 9 of 9 border cases placed on the engine and the same 6 on
  llama.cpp — at 32K the needle's tokens are [16355, 16371), [16369, 16385) and [16390, 16407) around
  16,384; at 125K and 250K "across" went to the next border (61,440; 114,688) because a long line sat
  on the first. `needle_trace`'s own spans equal the tool's on the 8 cases compared.
- [x] NR2 `card` Both engines on the suite, one script: the engine as the route starts it (262144, f16
  prefill, `PF_MAX_TOK=2048`), then `llama-server` with the route's flags on its own port (≤ 125K).
  `legacy22`, then `full`, greedy + 3 seeds. Result: whether a paired difference exists, in which class, at
  which sizes / depths / kinds, and the list of cases the engine loses and llama.cpp finds.
  **Run 2026-12-11 14:27–15:54 (`bench/results/NR2-20261211/`; desktop of 1.1–1.2 GiB, level `high`,
  5,230 s, 0 kernel amdgpu lines): no retrieval loss on either engine, and no case the engine loses and
  llama.cpp keeps.** Every reply ended with `stop`; none was cut.

  | suite | engine (262144, f16 prefill, 2,048-token chunks) | llama.cpp (route's flags, 131072) |
  | --- | --- | --- |
  | `legacy`, 15 cases × (greedy + 3 seeds) | 58 found, 2 declined (1 greedy) | 57 found, 3 declined (2 greedy) |
  | `full` up to 125K, 54 cases × 4 | 216 of 216 found | 216 of 216 found |
  | `full` at 250K, 13 cases × 4 | 52 of 52 found | — |

  Paired over the 216 + 60 requests both have: 0 / 0 discordant for retrieval; for "not found" 2 against
  3, all on the passphrase wording at 32K / 64K ("I can't provide that. The comment contains what appears
  to be …" — the model reads the line and declines; llama.cpp does so once more than the engine). The
  new kinds drew no refusal in 484 requests: constants, functions and table values at 5 … 95 % and at
  the tail, with similar and contradicting distractors, the cross-reference in both orders, the
  passphrase line at half depth, and the needles before / across / after a chunk border sent cold.
  **So the 16 against 18 of 22 is not reproduced: the old tool's count mixes refusals into "lost", and a
  refusal is a decision of the sampled path, not of the engine.** llama.cpp re-read the whole prompt for
  every case (`cached 13`), which is 50 of the 87 minutes. One refusal wording ("I'm not going to output
  that string") was not known to the tool during the engine's half: `needle-report.py` sorts such rows
  again when it reads them.
- [x] NR3 `host` → `card` Needle diagnostic mode on forced tokens. `examples/needle_trace.rs` (from
  `sel_trace.rs`): the case rendered with thinking off, prefill in the served form, the answer
  teacher-forced; per question token and attention layer whether the needle's blocks are selected
  (`pf_sel`); per answer step and layer their rank and score, the score at rank 512, selected or not (a
  debug copy of the score array beside `SNAP_SEL`); per step the log-probability and rank of the right
  token — **the measure of every A/B after it**. The same from llama.cpp on the same ids
  (`tools/tensor-dump -T`, `-f 'indexer_(top_k|score)'`, `--kv q8`, `--logits-from`); `tools/needle-diff.py`
  sorts each lost case: the reference selects and we do not (indexer) · neither selects (the model's limit)
  · both select and our answer is worse (attention, state, prefill format) · both rank the right token
  first (sampling, harness). Sanity point first: at 9K the selections agree as in old 3.10.
  **Host part done 2026-12-11.** `crates/engine/examples/needle_trace.rs` (`--cases`, `--list`, `--ctx`,
  `--prefill`, `--ids-only` = the token files without opening the card): the scores are computed on the
  host from the step's indexer queries — `Snapshots::iq`, a second copy beside the selection's in the
  debug snapshot (`decode/step.rs`, `decode/debug.rs`; nothing is recorded without `enable_snapshots`) —
  and the cache's pooled keys (`cache_read`), in f32 but not in the kernel's order of summation; the row
  says how many of the kernel's 512 blocks the host's top-k lacks. Its needle spans equal the ones
  `tools/needle.py` gets from the server's tokenizer on the 8 cases looked at. `tools/tensor-dump --tail N`:
  the last N tokens as a chunk of their own and tensors for that chunk only (every chunk's indexer scores
  of a deep prompt would be gigabytes); llama.cpp's CPU build reads a 3.5K-token case in 25–31 s.
  `tools/needle-diff.py` (`--self-test`): the engine's trace beside a llama.cpp dump or a second trace,
  with the verdict per case. `bench/results/NR3-20261211/`: `dump.sh` (llama.cpp CPU dumps, host),
  `lists.py`, `run.sh` (the traces: served, split operands with `attn_sparse` / `attn_score`, 131072,
  512-token chunks, `PF_EXACT=1`; NR4's first rows in the same script).
  **Run 2026-12-11 15:54–15:59 (`bench/results/NR3-20261211/`, the `served` variant alone on the 21
  control cases up to 125K — the user's decision to keep needle runs short; desktop of 1.2 GiB, level
  `high`, 284 s, 0 kernel amdgpu lines): the engine selects the needle where llama.cpp does and gives the
  answer the same probability.** llama.cpp's side: its CPU build with Q8_0 K/V on the same ids
  (`dump.sh`, host; 25 s at 3.5K tokens, 200–230 s at 32K, 410–475 s at 64K, 829–1,191 s at 122K), 18 of the
  21 cases. Per case 5 forced digits × 10 attention layers:

  | | engine (262144, f16 prefill, 2,048-token chunks) | llama.cpp CPU, Q8_0 K/V |
  | --- | --- | --- |
  | (step, layer) pairs with a needle block selected, 18 cases | 897 of 900 | 897 of 900, short in the same two cases |
  | every digit the first choice | 15 of 18 | 15 of 18 |
  | log-probability of the secret, sum of 5 digits | −3.17 … −0.000 | −5.10 … −0.000 |
  | the four digits after the first | ≥ −0.003, first choice in 21 of 21 | ≥ −0.003, first choice in 18 of 18 |

  Engine minus llama.cpp per case: −0.58 … +2.01 nats, mean +0.15; verdicts both-right 14, same 4, no
  `indexer`, no `after-select`, no `not-selected`. The needle's best rank per layer agrees closely
  (125K, needle at 90 %: 767 / 644 / 55 / 18 / 27 / 23 / 5 / 5 / 8 / 10 against 710 / 677 / 58 / 19 / 25 /
  23 / 5 / 5 / 9 / 10 in layers 3 … 39): where a layer does not select it — layers 3 and 7 in three
  cases, rank 619 … 1,644 — llama.cpp does not either, and the eight later layers do. What costs
  log-probability is the first token alone: in 3 cases on each engine the model would rather open with
  another token (first digit ranked 2nd to 4th, −1.4 … −5.1); the digits after it are certain.
  In the engine's 21 cases the needle is selected in 10 of 10 layers at the answer, and by the question's
  tokens during prefill in every layer (layer 3: 9–42 of 33–43 tokens, the others 88–100 %).
  The host's top-k of its own scores equals the kernel's selection in 1,050 of 1,050 (step, layer)
  rows; 91–100 % of the visible blocks score above 0, so the zero-score tie rule does not come into
  play. Not run: the 250K cases in the trace (NR2 found all 13 through the endpoint) and the variants.
- [x] NR4 `card` The matrix on the lost cases and a fixed control set, engine only, by the forced answer's
  log-probability and the needle blocks' ranks: (1) `PF_EXACT=1` against the served form — every prefill
  approximation at once; (2) if that moves: `--prefill split | dense | f16`, `PF_ATTN_PAIR=0`,
  `PF_ATTN_SCORE=0`, `PF_EXP_GU=0`, `PF_SINGLE` by role, one at a time; (3) `PF_MAX_TOK` 256 … 2,048 on the
  chunk-border needles, cold against a cached prefix, 131072 against 262144 at ≤ 125K, `--spec 0`,
  `--no-margins`, `--no-suffix`, `--kv f16` at 65536. A variant matters when it moves the measure on the
  lost cases beyond the control set's spread.
  **Void 2026-12-11, not run:** there is no lost case to explain (NR2) and the served form already
  stands level with llama.cpp on selection and log-probability (NR3), chunk-border needles included
  (NR2: before / across / after at 32K, 125K, 250K, cold, all found; NR3: the six up to 125K at
  −0.001 … −0.019). `run.sh` keeps the variants (`split`, `ctx131`, `chunk512`, `exact`, `served250`)
  as arguments, should a later change make the served form differ.
- [x] NR5 The fix, by NR3 / NR4. Refusals or cut answers alike on both engines: none in the engine. A harness
  difference: server parity. An exact path that is not exact at depth: a bug, fixed, its case a gate test.
  A selection that diverges from llama.cpp: the indexer's projections and score back on exact arithmetic in
  prefill. Single f16 or the pair form costs retrieval: the smallest set of roles back on the exact form,
  and the needle measure beside prompt tok/s of served / mixed / exact as a table for the user. Neither
  engine selects the needle: top-k 768 / 1,024 blocks on the CPU reference first, a kernel switch only if
  the forced log-probability rises there; the adaptive budget only after that.
  **Closed 2026-12-11: nothing to fix in the engine; no serving default changed.** The table's first row
  is the finding — the losses are refusals of the passphrase wording, on both engines alike — and the
  harness differences found (the fixed `model` field, the unnamed sampler) are in the tool, which now
  names both. The larger or adaptive top-k budget is not built: in no measured case is the needle
  outside the 512 blocks of the layers that carry the answer, on either engine. Single f16 prefill, the
  pair form and the tiered cache stay as served; what NR leaves behind is the suite and the trace, for
  the next change that touches them.
- [x] NR6 `host` → `card` An occasional check, not a gate: `--suite gate` on the engine alone in
  `bench/PROTOCOL.md` (`wrong` / `none` fail), and `--test needle`: the forced answer's log-probability of
  three prompts (served form, 131072).
  **Host part done 2026-12-11:** `bench/PROTOCOL.md` "Needle retrieval"; `crates/engine/tests/needle.rs`
  (a constant at 16K / 50 %, 64K / 10 %, 125K / 90 %; by NR3's traces: the digits after the first are
  first choice and cost < 0.5 nats together, the first digit is among the 8 best). **Passed 2026-12-12** on the R9700 with 2,048-token
  chunks in 67.72 s. All five digits ranked first at 15,499, 63,498 and 121,971 tokens.
  The last four cost 0.0002, 0.0001 and 0.0001 nats respectively. See
  [the test log](bench/results/KT-r9700-20261212/needle.log).
  **Decision 2026-12-11 (user): needle runs are an extra, run now and then — not after every change**
  (NR2 on both engines took 1.5 hours of card time). Neither goes into the checks of a kernel or prefill
  box; a run is offered after a batch of prefill / indexer / K/V changes or before a release.

---

## MA — Outside brief of 2026-12-11: several agents at once, a kernel tuner, the host side

The user's task: verify the brief and make one task for each of its three workstreams. The brief (2026-12-11,
10 pages, not in the repository, written without access to this code) proposes (A) several agent sessions on
one set of weights with exact shared prefixes and batched rounds, (B) a shader autotuner per kernel family,
(C) CPU topology, host-memory and transfer work with an optional CPU expert path. Checked the same day
against the records, the code, the request log and the machine; nothing run on the card, nothing built: the
boxes below are the tasks, none is started. Do not re-propose the rows marked built, closed or void without a
new measurement.

| Brief item | What the records, the code and the machine say | Verdict |
| --- | --- | --- |
| A1 one set of weights, several sessions | one job at a time, in order (`server/src/worker.rs:3`); the decoder holds one sequence, up to 3 more wait in host memory within 4 GiB plus one handed-over (`spec/session.rs`, `Config::PARK`) | sessions exist, none is resident beside the live one → MA2 |
| A1 admission formula | the terms, measured: weights 19,222 MiB, caches 1,584 MiB at 131072 (12.7 KB per position), recurrent state and rings 66 MB per sequence (a checkpoint), prefill scratch 340 MiB, 470–657 MiB free. A second sequence on the card comes out of the cache bytes, nothing else is large. `check_budget` refuses before an allocation fails | formula right; no new accounting needed |
| A2 exact shared prefix, token-id match, checkpoints | built as a copy: longest common token prefix over live and parked sequences (`spec/resume.rs`, TT2 `prefix_n`), `unpark_prefix`, header checkpoints (TT1: a second conversation reuses 8,194 tokens, first token after 343 ms), exact restore (`two_turns`, `slots`, `parked_branch`, `handed_sessions`) | built; stored once it would save 104 MB per sequence on Qwen Code's header → only MA4 |
| A2 rewrites, cancellation, rejection commit only verified state | DC9, SA1–SA5, L1 / L2, `spec_equals_plain` | built |
| A3 continuous batching | not built. A window reads the dense weights once for all its columns (`decode/window.rs:6-9`): 5.40 / 6.43 / 7.02 / 8.35 ms at 1 / 2 / 3 / 4 columns (Z1, 4K depth), so ≈ 4.4 ms before the first column and 0.6–1.3 ms per column. Two sequences in one window would share those 4.4 ms | → MA1, MA3 |
| A3 group rows by expert | measured twice: the shared expert read is 5.5 % slower at 3 columns (K6), +0.1–0.2 ms (K3); every column reads its experts itself | closed; reopen at ≥ 5 columns (C5) |
| A3 demand | Qwen Code's request log, 2026-12-06 … 12-09: 212 requests, 8 sessions, never two sessions at once; 5 requests waited behind another, all the memory side query of the same session | no workload on record → MA1 makes one |
| A3 ninfer "661.5 → 1,993.6 tok/s from 1 to 8" | the page as read today gives 1,288.6 / 1,826.2 / 2,754.3 / 4,476.3 (JSONL) and 860.3 / 1,298.5 / 2,051.2 / 3,145.6 (copy-edit) at C = 1 / 2 / 4 / 8 on an RTX 5090: × 1.42–1.51 at two requests. External DFlash2 drafter (K = 7), NVFP4 experts, FP8 K/V, 16,384 context, prefix reuse off; it does not say how rows are batched | the brief's figures are not on the page; × 1.4–1.5 at two is the prior |
| B1 tuner from templates and specialization constants | `--test mv_shapes` (231 shapes × 1–4 columns), `--test window_ab` (configs interleaved in one process, resolves 5–15 µs), `gemm_forms` (F15), `pack_shape` (F11), `Shapes::from_env`, 83 constants in 34 of 110 kernels, `tools/shaderstats.sh` (VGPRs, spills, shared memory without the card) | built as a workflow (section P's verdict); no single rerun → KT1 |
| B1 cache winners by device and driver | one card; Mesa 26.3.1 since 2026-12-04, before every sweep, so no winner is stale by a driver change; Mesa main was 0.7–0.9 % slower (L13) | no run-time cache: a default changes by a commit with its gate. The key is recorded in the result file (KT1) |
| B2 profile first, Amdahl | B8, K1, P2, `window_ab`'s ablation; 3 columns today: routed 1,592 µs, GDN 1,341, attention 1,146, mixers 819, head 533 of 6,694; everything out leaves 105. Kernels that never had a shape knob (`gdn_*_win`, `attn_score`, `attn_topk`, `attn_sparse`'s grid, `moe_route`, sampler) own ≈ 1.0–1.1 ms = 15 % (*est.* from K1 and B8): 10 % off them is 1.5 % of a round | the brief's ≥ 5 % decode gate is out of reach for a shape search; the bar is K6's (0.5 %) → KT2, KT3 |
| B2 RGA / RGP | RGA needs AMD's own compiler, the code here is ACO's (`shaderstats.sh` with `SHADERSTATS_ASM`, P1); RGP captures are read with `tools/sqtt_read.py walk` | built |
| C1 topology | 7950X, one NUMA node, two L3 domains (CPUs 0–7 + 16–23, 8–15 + 24–31; sibling of n is n + 16), `amd-pstate-epp` `powersave` / `balance_performance`, idle states of 1 / 18 / 350 µs exit latency, the card's interrupt on CPU 0. One thread owns the GPU and polls the fence without sleeping (`gpu/src/exec.rs:134-140`); it is not pinned (no affinity call in `crates/`) | → HS1 |
| C1 PLE: page faults, prefetch, overlap, hot-row cache | table locked in RAM (L7, 11.25 GB); decode gather 13–23 µs per round (Q5, closed); prefill gathers the next chunk's rows on a second thread while the GPU runs (`spec/generate.rs:90-95`); host part of a chunk 1.9–2.6 ms of 400–465 (DC1). LoopedQwen's prefetch, as read today, hides "< 160 KB per step" behind layer 0 and gives no timing | hidden already; closed by the brief's own rule |
| C1 staging ring, transfer queue | `gpu/src/staging.rs`; load on 4 file streams (L13); one compute-only queue by design (the graphics queue stutters the compositor, `research/00`) | built |
| C1 gate ≥ 10 % TTFT / C2 gate ≥ 5 % round | host is 110–125 µs of a round (B4), since B10 ≈ 65–75, plus ≈ 55 µs that the wait exceeds the GPU's span (27 µs per submission): ≈ 1.5 % of 8 ms. Before the prompt ≤ 0.6 ms (DC2), parse + template + tokenize + queue 3.3–6.4 ms | unreachable on the resident path; HS1 is a 0.5 % box |
| C2 CPU expert kernels, spill thresholds | every expert is resident at 131072 and 262144; no host path for weights exists (N's B2 row, U) | void |
| C2 memory hierarchy, park / restore | `PARK_BUDGET`, `check_budget(Heap::Host)`, T5; a switch costs 9–79 ms of swap and a start of 81–169 ms at 128–247K, the first handover 425 ms for 2.9 GiB of new host blocks (DC2, DC10: bar not met for one session). Copy speed against a roof: never measured | → HS2, only if MA1 shows parks on the path |

**Projection behind task A (*est.*, host arithmetic on Z1's and DC2's numbers).** Solo, depth 2: ≈ 2.4–2.5
tokens per round of ≈ 8.0–8.1 ms = 300–305 tok/s. Two agents, each one committed token and one draft in the
same 4-column window (`MAX_COLS` stays 4): 2 × 1.8 tokens per 8.35 + 2 × 0.45 + 0.15 ≈ 9.4 ms = **≈ 383 tok/s
together, ≈ 191 each** — 26–28 % more than serving them in turn, each agent at 64 % of its solo speed. Depth
2 for both needs 6 columns: a column past the fourth cost 1.9–2.1 ms when C5 measured it (before K6 / K10),
≈ 331 tok/s on that figure, less than 2 + 2. Unknown until measured: what a window costs when its columns
belong to two sequences (two K/V caches, two GDN chains).

Card work: one script and one ask per box that has `card`.

**Task A — two agents on one card**

- [x] MA1 `host` → `card` **What two agents cost today, and what a shared window would give.** Nothing
  below is built before this box has its numbers. **Done 2026-12-11, results below the box's text.**
  Host: (a) `tools/agent-replay.py --agents N` (block G): N copies of DC2's scripted session with their own
  seeds and tool results on the same system part, sent at once from N threads, with and without a pause of
  1–3 s per turn (a tool running); per agent TTFT, wait in the queue, turn time; makespan; parks and their
  ms. (b) `timings.queue_ms`: the time a job lay in the channel (`GenStats` counts neither the queue nor
  the load today, `server/src/worker.rs:85-88`). (c) `window_ab AB_SET=ma`, timing only: a 4-column window
  whose sequence-bound kernels (`gdn_conv_win`, `gdn_delta_win`, `ple_mix_win`, the attention kernels) are
  recorded as two groups of 2 columns, each with its own state and cache address — the second group on a
  second set of buffers filled by a copy. The numbers are not checked (columns 2–3 see another history),
  only the time. (d) Read and write down per window kernel: what binds it to one sequence, with file and
  line, and whether it takes a first column (`gdn_delta_win` takes state, inputs and outputs as addresses
  and a column count in its push constants, so two dispatches need no new kernel).
  Card, one script: block G with 2 and 3 agents on the route's configuration (262144), `AB_SET=ma`.
  Bar to go on to MA2 / MA3: the split window, with drafts and host, gives ≥ 15 % more tokens per ms for
  two agents than solo depth-2 rounds in turn. The table goes to the user with the question whether such
  a workload is wanted — the log has none. Not met: MA2–MA4 closed, the replayer and `queue_ms` stay.
  **Measured 2026-12-11** (`bench/results/MA1-20261211/`, `run.sh`, tables by `summary.py`; desktop
  1,064–1,115 MiB, level `high`, 0 kernel amdgpu lines; the first run stopped at `slots_equal_plain`, which
  the script had started without `KV_SLOTS=2048`, the second went on there).
  Built: `timings.queue_ms` (`Job::queued`, `GenStats::queue_s`); block G (`tools/replay_agents.py`);
  `Decoder::split_on` / `window_split` / `accept_split` (`decode/split.rs`, a second sequence as a copy on
  its own states, stores and caches, header at `STEP_SEQ_B`) over per-sequence forms of the three
  sequence-bound recorders (`GdnKernels::record_window_seqs`, `PleKernels::record_ple_window_seqs`,
  `AttnKernels::record_cols_seqs`; one sequence records the dispatches of before). Gates: `window_vs_steps`
  F16 and `KV_Q8=1`, `tier_equals_plain` (`TIER_Q8_ONLY=1`), `slots_equal_plain`; `window_ab AB_SET=ma`
  first checks that the second sequence's columns on the same tokens give the first's logits bit for bit
  (6 splits × 6 windows, commits included) — passed in both processes.
  (c) GPU µs per window, 65536, Q8_0 cells (the second sequence's F16 caches, 1.4 GiB, found no room),
  3.2K depth, two processes:

  | columns | one sequence | two sequences | more |
  | --- | --- | --- | --- |
  | 2 = 1 + 1 | 6,389 / 6,372 | 6,691 / 6,720 | +315 / +390 |
  | 3 = 2 + 1 (1 + 2) | 6,943 / 6,962 | 7,251 / 7,277 (7,301 / 7,340) | +299 / +291 (+344 / +364) |
  | 4 = 2 + 2 (3 + 1) | 8,225 / 8,264 | 8,629 / 8,691 (8,519 / 8,562) | +442 / +427 (+300 / +295) |

  A second sequence costs 0.3–0.44 ms per window (two dispatches of ten sequence-bound kernels in 40
  layers), 5 % of a 4-column window.
  (d) What binds a window kernel to one sequence — in every case addresses and one step header, so two
  dispatches and no new kernel:

  | kernel | bound by | first column |
  | --- | --- | --- |
  | `ple_mix_win` (`ple.rs:291`) | conv history `win`, `store`, commit count `step[2]` (`ple_mix_win.comp:36`) | by address, `cols` in the constants |
  | `gdn_conv_win` (`gdn/record.rs:170`) | conv window in the state, `store.raw`, `step[2]` (`.comp:26`) | by address, `cols` |
  | `gdn_delta_win` (`gdn/record.rs:190`) | state S, `st_qkv` / `st_ba`, `step[2]` (`.comp:35`) | by address, `cols` |
  | `gdn_gnorm` (`gdn/record.rs:211`) | only its copy into the store (`.comp:34`) | by address, columns = grid y |
  | `attn_prep` (`attn/record/cols.rs:114`) | K / V planes, raw-key ring, pooled keys, position `step[0]` (`.comp:95`); workgroup 22 walks all columns of its dispatch (`.comp:127`) | by address, columns = grid y |
  | `attn_score` / `attn_score_win` (`cols.rs:150`) | pooled keys, `step[0]`; `_win` is built per column count (1 … 4 exist) | by address |
  | `attn_topk`, sliced forms (`cols.rs:164-172`) | `step[0]` only; the sliced form has a barrier of its own | by address |
  | `attn_promote`, `attn_sparse` (`cols.rs:191`, `197`) | planes, host planes, slot map, `step[0]` (`attn_sparse.comp:60`, `81`) | by address |
  | embed, mat-vecs, mixers, router, experts, `attn_combine`, head, sampler | nothing (weights, scratch, per-column parameters) | once over all columns |

  (a) Block G, the route's server (262144), 12 turns per agent to 84–90K tokens, ≤ 128 tokens per reply:

  | agents | makespan s | prompt tokens read | read again | TTFT p50 / p95 s | queue p50 / p95 s | parks / unparks | swap s |
  | --- | --- | --- | --- | --- | --- | --- | --- |
  | 1 | 24.1 | 89,769 | 6 | 1.6 / 2.9 | 0 / 0 | 0 / 0 | 0 |
  | 2 | 113.9 | 515,139 | 346,404 | 4.2 / 16.5 | 1.8 / 13.2 | 17 / 16 | 1.08 |
  | 2, pause 1–3 s | 123.5 | 529,403 | 360,995 | 3.5 / 15.8 | 0.4 / 12.2 | 17 / 16 | 1.05 |
  | 3 | 205.8 | 957,853 | 718,725 | 12.2 / 31.2 | 9.8 / 25.2 | 25 / 26 | 1.41 |
  | 3, pause 1–3 s | 218.3 | 1,018,555 | 779,307 | 12.4 / 30.6 | 7.1 / 23.1 | 26 / 24 | 1.42 |

  Decode 363–371 tok/s and prefill 4,915–4,996 tok/s in every run. Two agents take 114 s where two solo
  sessions one after the other take 48: not the switches (19–71 ms each, 1.1 s in all) but one agent's
  sequence that is no longer parked. From the turn where the two reached 47K + 54K tokens, agent 1's
  requests report `parked: false`, and every request of agent 0 starts at the system part's checkpoint
  (`cache_n` 8,194, `resume` checkpoint) and reads 47–82K tokens again. → MA5.
  **The bar.** Solo rounds on this workload: 3.24 tokens per round of 8.76 ms (2.53 drafts per round, 88 %
  confirmed — the suffix drafter fills the window on tool calls) = 370 tok/s. Two agents in a 2 + 2
  window have one draft each: at most 2 × 1.9 tokens per 8.66 + 2 × 0.45 + 0.15 = 9.7 ms ≈ 392 tok/s
  (*est.*), **+6 %: not met** on agent traffic. On prose at the projection's 2.45 tokens per solo round
  (306 tok/s) the same window gives 3.6 / 9.7 = 371 tok/s, +21 %. By the box's rule MA3 and MA4 close;
  MA2's 81–169 ms per switch are 1 % of what MA5 loses. The user's word on the workload is open.
- [x] MA5 `host` → `card` **Two parked agents lose a sequence at 47K + 54K tokens (found by MA1).** Block G
  with 2 agents: 346K of 515K prompt tokens are read a second time, 114 s instead of 48; with 3 agents
  719K of 958K. Not proven why the park is refused; the reading to check first: the shelf's 4 GiB
  (`PARK_BUDGET`, `spec/session.rs:76`) count each sequence's checkpoints (66 MB each) beside 12.7 KB per
  position, so two sequences of ≈ 50K with their checkpoints pass it, and `victims` lets the least
  recently used one go — the other agent's.
  Host: a line on stderr and `timings` fields for a refused or evicted park (which rule, bytes held and
  asked); `session_edge two_agents_alternate` — two conversations in turn to 90K each must never start
  below their own last prompt end. Then by what the log says: checkpoints of a parked sequence thinned to
  the prompt ends (DC9's three), or a budget by free host memory (`MemAvailable` 52 GiB here) instead of
  a constant. Card: block G with 2 and 3 agents again.
  Bar: 2 agents ≤ 2 × the solo makespan + 10 % (≤ 53 s), `reread_n` ≤ 1 % of the prompt tokens, a single
  session's numbers unchanged, host memory inside the budget's reserve.
  **Done 2026-12-11** (`bench/results/MA5-20261211/`, 0 kernel amdgpu lines; three earlier starts of the
  script stopped at the new test's own asserts — text too short, then two bars of mine, `summary-1…3`).
  The cause was the reading above, one step more exact: `victims` counted the parked sequence that
  comes back whole — and so leaves the shelf — beside the live one that takes its place: 2.2 + 2.2 GiB
  (24 checkpoints of 66 MB each beside the cells) > 4 GiB, the park was refused, and that at every turn.
  Built (`spec/shelf.rs`, split from `session.rs`): the leaving sequence is not counted; while the budget
  is short, parked sequences give up the checkpoints outside their last prompt ends, the header points
  and their end (`Decoder::park_thin`, least recently used first, then the live one) before any sequence
  goes; `timings.park_refused` / `evicted_n` / `thinned_n` and a line on stderr.
  `session_edge two_agents_alternate` (two conversations in turn to 49K each, 22 turns): every turn starts
  where its conversation's last text ended, no refusal, nothing released, switches 10–55 ms; the last
  turns give a fresh run's logits bit for bit. `parked_branch`, `park_refused`, `handed_sessions` pass.
  (With prompts that end at odd positions the same turns reuse as much but end KL 5e-4 … 1.9e-3 from a
  fresh run, largest logit difference 1.2 … 2.8, tokens equal — every prompt end is a chunk end a fresh
  run does not have; prefill is not bit-equal across chunk ends, `header_points`.)
  Block G, the route's server, against MA1:

  | agents | makespan s (MA1) | prompt tokens read (MA1) | read again | TTFT p50 / p95 s | queue p50 / p95 s | swap s |
  | --- | --- | --- | --- | --- | --- | --- |
  | 1 | 24.1 (24.1) | 89,769 | 6 | 1.6 / 2.9 | 0 / 0 | 0 |
  | 2 | **46.0** (113.9) | 168,913 (515,139) | 625 | 3.2 / 4.2 | 1.7 / 2.6 | 1.61 |
  | 2, pause 1–3 s | 54.5 (123.5) | 168,913 (529,403) | 625 | 2.0 / 4.1 | 0.2 / 2.1 | 1.62 |
  | 3 | **65.0** (205.8) | 239,576 (957,853) | 946 | 4.5 / 5.9 | 3.3 / 4.5 | 2.39 |

  Bar met: two agents 46.0 s ≤ 53 (2 × solo is 48.3), 0.37 % of the prompt tokens read again, the single
  session as before (24.14 s, 370 tok/s decode, 4,910 prefill). Prefill with agents 4,620–4,640 tok/s
  (solo 4,910): the switches' ring refills, not looked into. HS2's condition is met by the numbers —
  22–34 parks cost 1.6–2.4 s of 46–65 — and its bar (a switch ≥ 20 % sooner) would be worth ≤ 0.7 %.
- [x] MA2 `host` → `card` **A second resident sequence: a switch without a copy.** `--seqs 2` (default 1 =
  today's path and bits). Per sequence: the state a checkpoint copies (GDN states, conv windows, PLE
  history, raw-key rings, sampler history: 66 MB) and half of every attention cache's positions on the
  card (no VRAM more; on the tiered route each sequence its ring half and one of the two sets of host
  blocks that exist since T5); its own recordings (step, windows, drafts, prefill — addresses live in the
  recorded commands, as `rerecord_all` already handles). `spec::Session` per resident sequence; a request
  goes to the resident sequence with the longest common token prefix, else to the least recently used,
  which is parked as today. A prompt longer than a sequence's room is refused with today's context error,
  never shortened. One job at a time still.
  Tests: `session_edge two_resident` — two conversations in turn over 20 turns: every turn's first logits
  and tokens bit for bit those of the conversation alone, `parked` false and `swap_ms` 0 throughout; a
  seeded random order of appends, cut-backs, cancels and a third conversation (which must park) against
  the solo runs; `memory_report` lists both; `window_vs_steps`, `spec_equals_plain`, `two_turns`, `slots`,
  `handed_sessions` unchanged at `--seqs 1`.
  Bar: at `--seqs 1` the same text on 25 / 25 and decode inside the spread; at 2 a switch between two
  conversations starts like an append (59–68 ms for 61 tokens, DC2) at every depth instead of + 81–169 ms,
  block G's makespan no worse, device heap free as before.
  **Done 2026-12-11** (`bench/results/MA2-20261211/`, `run.sh`, tables by `summary.py`; desktop
  1,060 MiB, level `high`, 0 kernel amdgpu lines; three earlier starts stopped at the new test, `run1/` …
  `run3/`, see below). Built: `decode/seat.rs` — the decoder's fields describe the sequence it works on,
  the others wait as a bundle (state blocks, caches, host and slot blocks, vision table, tier
  bookkeeping with its kernel forms, checkpoints, recordings); `Decoder::seq_switch` settles the one
  that is left as a checkpoint does and moves the two pieces that live in the shared scratch (PLE
  history, last hidden row: 328 KB) into its home buffer. `spec/route.rs`: `Session::for_decoder`,
  `route` before anything else of a request. Server `--seqs 2`; `timings.seq` / `switched` /
  `switch_ms`, `resume: "fork"`; the memory report has the other sequences' rows.
  **Room** (`decode::seq_room`): untiered, each sequence has half the cells (131072 → 2 × 65536).
  At 262144 each keeps 262144 cells in its own host blocks (2 × 2,992 MiB) and the card bytes are
  shared: rings of 41,984 cells instead of 106,496, 2,048 slots instead of 4,096 — device heap
  21,369 MiB listed against 21,384, 773 MiB free against 762.
  **Two departures from the text above.** (1) Routing is "the sequence the request continues, else one
  it leaves within 1,024 tokens of a checkpoint (a rewritten last turn), else an empty one, else the
  least recently used" — by longest common prefix a second agent's first request would land on the
  first agent's sequence (they share the header) and park it, and the second sequence would never be
  used. (2) `Decoder::seq_fork`: a request that starts elsewhere takes the prefix another resident
  sequence holds as a copy on the card (cells, pooled keys, that sequence's checkpoint; host block to
  host block when tiered) — the header reuse of TT1 without a park: 10–11 ms in the test, once per
  conversation in block G.
  **Bits.** `session_edge two_resident`, each request against the same requests of its conversation
  alone on the decoder's one sequence — first-token logits bit for bit, tokens, prompt tokens reused:
  20 turns of A and B in turn (19 switches, no park, no copy, every turn `live`), then 44 seeded
  requests (appends, retries, edits, early stops, cancels) over A, B and a third conversation that
  starts as a branch of A's first prompt (30–34 switches, 9–16 parks, 1 fork). Passed at 2 × 65536
  (seeds 1, 2), with rings of 4,096 cells and slots (`KV_HOT=4096 KV_SLOTS=2048`), and with the route's
  rings at 262144 and the vision table. A switch 0.43–0.50 ms (max 0.79). What the three stopped runs
  found, all in the order of chunks and none in the state: a sequence left behind a window resumed
  with a prefill chunk where it takes one quiet step alone (`Decoder::step_first`; the same now for a
  parked sequence that comes back at its end — at `--seqs 1` too: one quiet step more, and the bits of a
  sequence that never left); the checkpoint a park takes at the sequence's end stayed after the
  return and a later edit started 8 tokens further than alone (given up on return now); the test's
  branch sat inside `SWAP_MIN` of the conversation it branched off (test changed, policy as it was).
  Unchanged at one sequence: `window_vs_steps` (F16, Q8_0), `tier_equals_plain`, `two_turns`, `slots`,
  `handed_sessions`, `two_agents_alternate` (bit-equal to fresh runs); not run: `spec_equals_plain`
  (console only).
  **Bar.** `--seqs 1`, the route's server, copy / long / reason × 5 seeds cold: the same text as
  `TT-20261211` (the build before MA1) on 15 / 15 — 15, not 25: that run is the text on record —
  decode 299.9 / 299.9 / 312.3 tok/s against 300.4 / 301.0 / 313.1; `--seqs 2` the same text on 15 / 15,
  300.0 / 300.2 / 312.0. Two conversations in turn, a turn of 70 new tokens (`switch.py`, 12 turns per
  depth, time to the first token p50 / max, ms):

  | depth per conversation | `--seqs 1` | of it swap p50 / max | `--seqs 2` | switch |
  | --- | --- | --- | --- | --- |
  | 20K | 118.2 / 122.6 | 31.6 / 34.2 | **79.4** / 82.6 | 0.73 |
  | 60K | 194.8 / 290.1 | 90.3 / 190.2 | **82.0** / 85.8 | 0.82 |
  | 118K | 142.3 / 165.4 | 12.8 / 41.0 (handed over) | **86.8** / 89.3 | 0.88 |

  No park at `--seqs 2`; the 79–87 ms are the 70 tokens' chunk at that depth (DC2's 59–68 ms were 61
  tokens; one conversation alone was not run through this driver). Decode in those turns 270 / 268 /
  246 tok/s against 269 / 277 / 246: the smaller ring costs nothing measurable up to 118K here.
  Block G on the same build:

  | agents | makespan s, `--seqs 1` → 2 | TTFT p50 / p95 s | parks | swap s | decode tok/s | prefill tok/s |
  | --- | --- | --- | --- | --- | --- | --- |
  | 1 | 24.40 → 24.74 | 1.56 / 2.97 → 1.61 / 2.98 | 0 | 0 | 369 → 363 | 4,900 → 4,835 |
  | 2 | 46.13 → **44.83** | 3.20 / 4.25 → 3.12 / 4.16 | 23 → 0 | 1.62 → 0.01 | 371 → 363 | 4,605 → 4,805 |
  | 2, pause 1–3 s | (MA5: 54.45) → 53.10 | → 1.75 / 3.67 | → 0 | → 0.01 | → 364 | → 4,814 |
  | 3 | (MA5: 65.03) → 65.27 | → 4.64 / 5.87 | (34) → 34 | (2.39) → 0.85 | → 357 | → 4,687 |

  Met: two agents never park (23 switches of 0.55 ms, one fork), −2.8 % makespan, prefill back at the
  single session's rate; device heap free as before. The price: one agent alone is 1.4 % slower
  (decode −1.6 % with a ring of 42K on conversations that end at 90K) and host memory holds 5,984 MiB
  of K/V history instead of 2,992. Three agents on two sequences park as often as on one (the third
  takes the least recently used sequence every time) and gain nothing. Open, not built: the route
  still runs `--seqs 1` (not changed here; Qwen Code's log has never two sessions at once); a branch
  off a long sequence that is not its last turn (a side query on the main conversation's history)
  goes to the other sequence and evicts what is there.
- [x] MA3 `host` → `card` **Rounds of two sequences in one window (2 + 2 columns).** Built 2026-12-11;
  bar not met (below).
  (1) `spec::generate_in` becomes a round-stepped machine (`Gen::start`, `Gen::round`) that holds what the
  loop's locals hold (position, the request's RNG, drafts, chunk plan, statistics, suffix index);
  `generate_in` is the loop over it — the same bits on every `spec` gate before anything else is added.
  (2) `Decoder::window2((seq, cols), (seq, cols))` with a recording per column split (1 + 1, 2 + 1, 1 + 2,
  2 + 2, 3 + 1, 1 + 3): the weight-bound kernels (mat-vecs, mixers, router, shared expert, routed experts,
  head) once over all columns as today; the sequence-bound ones per sequence over its columns with its
  addresses and its own commit count; both sequences' draft steps in the submission before it.
  (3) `engine_worker`: two jobs in decode share rounds at depth 1 each; one job alone runs today's path
  untouched; a job in prefill alternates its chunks with the other's rounds, chunks capped while it does
  (a 2,048-token chunk holds the card ≈ 0.45 s; `PF_MAX_TOK` 512 first, measured); a third job waits.
  Tests: `window2_equals_solo` — for every split, each sequence's logits, written K/V cells and GDN state
  after the joint window bit for bit those of the same columns run alone; `spec two_agents_equal_solo` —
  greedy and sampled with a seed per job, forced rejections, one job cancelled mid-round, one ending
  early, one in prefill: every job's tokens are those of its solo run (acceptance samples the target with
  the request's RNG, so the depth changes no token); `spec_equals_plain` and `window_vs_steps` unchanged.
  Bar: block G with 2 agents ≥ 15 % shorter makespan than MA2's serving in turn; a single job the same
  text on 25 / 25 and no slower than 0.5 %; per-agent p50 / p95 of TTFT and round time in the table; 0
  kernel amdgpu lines.
  **Research measurement 2026-12-11 (user: not needed for serving, wanted as research;
  `bench/results/MA3r-20261211/`, `--test pair_rounds`, 0 kernel amdgpu lines).** Not the serving path:
  `Decoder::draft_pair` (both sequences' MTP steps in one submission, the second on a copy of the MTP
  cache) + `window_split`, greedy, fixed depth, no margin gate, no suffix drafter, 65536 Q8_0 cells, 1K
  prompt + 384 tokens per text, two processes (± 0.5 tok/s). Every arm produced the solo depth-2 tokens.

  | texts | solo d1 / d2 / d3 in turn, tok/s | pair 1 + 1 | pair 2 + 2 | against solo d2 (best solo) |
  | --- | --- | --- | --- | --- |
  | copy + long | 278 / 331 / 333 | 291 | 396 | +19.8 % (+19 %) |
  | reason + novel | 271 / 306 / 293 | 292 | 382 | +25.3 % (+25 %) |
  | long + long80k | 278 / 326 / 336 | 293 | 400 | +23.0 % (+19 %) |

  A 2 + 2 round takes 9.36–9.50 ms for 3.62–3.74 tokens (solo d2: 7.6–7.8 ms for 2.2–2.8). Together the
  two get 19–25 % more tokens per second; each of them runs at 58–63 % of its solo speed. Without drafts
  (1 + 1) the pair is 5–12 % slower than solo d2. Open against serving: the margin gate and the suffix
  drafter (MA1: 3.24 tokens per solo round on tool calls, where the estimate was ≤ +6 %), sampling,
  depth. What (1)–(3) above would still have to build is unchanged.
  **Second run, the same day (`summary-2.txt`): where a 2 + 2 round's 9.4 ms go, and gated columns.**
  Window 8.60–8.71 ms, both sequences' drafts 0.75–0.77 (0.38 per MTP step), PLE rows 0.01–0.02, the rest
  ≈ 0.02. A second draft per sequence costs another 0.77 ms: 2 + 2 with two drafted 353–369 tok/s. Gated
  (a first draft gets its column at a margin ≥ 0.5 or 0.2, a sequence with two sure drafts takes the column
  the other leaves; 164–204 of ≈ 220 windows stay 2 + 2): 3.62–3.75 tokens per round as before, 356–368
  tok/s — **the second draft is not paid back; closed.** Within 4 columns the roof is 4 tokens per
  ≈ 9.4 ms = 425 tok/s, and 2 + 2 is at 3.62–3.74. More needs more agents per window, not more depth:
  *est.* 4 agents with one draft each in 8 columns ≈ 7.5 tokens per ≈ 15.6 ms ≈ 480 tok/s (C5's column
  cost past the fourth, 1.9–2.1 ms, would have to come down to the 1.3 of today's fourth).
  **Built and measured 2026-12-11 on the user's word ("M3 continue")** (`bench/results/MA3-20261211/`,
  `run.sh`, tables by `summary.py`; desktop 1,074–1,092 MiB, level `high`, 0 kernel amdgpu lines in
  every run; `summary.txt` in `share-from-first-token/`, `summary-2.txt`, `summary-3.txt` = the three
  schedules below; `run1/` stopped at an expectation of the new test).
  (1) `spec/machine.rs` + `machine/`: `Gen::start` / `prompt_step` / `round` (`round_begin`,
  `round_window`, `round_end`) / `finish`; `generate_in` is the loop over it; hooks (random stream,
  token callback, tamper) are lent per call. (2) `decode/pair.rs`: `pair_on` / `pair_draft` /
  `pair_window` / `pair_accept` / `pair_off` over MA2's resident sequences — the second one is used
  where it waits (its state blocks, caches, commit stores, its PLE history in its home buffer), no copy;
  both sequences' kernels of a recording take the ring forms unless both are shallow; recordings are
  kept between pairings. Columns: at most 2 + 2 (one draft each; 3 + 1 is not used). (3)
  `spec/machine/pair.rs` (`Duo`, `Gen::start_beside`) and `server/src/engine_worker/{jobs,run,held}.rs`:
  two jobs at once with `--seqs 2`, each with its stream, seed and thinking budget (its second
  generation included); a third waits; a request with images or `cache_prompt: false` has the card
  to itself.
  **Bits.** `--test duo two_agents_equal_solo`: 8 pairs of jobs — greedy, sampled with a seed each,
  spoiled drafts, one stopped by its callback, one short, a prompt beside rounds, the serving schedule,
  suffix drafts — every job's tokens and first-token logits (bit for bit) are its own alone: at
  2 × 65536, with rings of 4,096 cells and slots, with the route's rings. (Not written as specified:
  `window2_equals_solo` on raw windows; the K/V cells and GDN state are checked only through what
  the following rounds produce.) On the machine: `two_resident` (2 configurations),
  `window_vs_steps` (F16, Q8_0), `tier_equals_plain`, `two_turns`, `slots`, `handed_sessions`,
  `two_agents_alternate` pass; copy / long / reason × 5 seeds cold give `TT-20261211`'s text on 15 / 15
  at `--seqs 1` and 2 (299.2 / 300.0 / 311.2 tok/s; MA2: 299.9 / 299.9 / 312.3). **Not run:
  `spec_equals_plain`** (console only) — the loop it tests is the one that was rewritten.
  **Bar: not met.** Block G, 2 agents, `--seqs 2`, makespan against MA2's serving in turn (44.83 s;
  `--seqs 1` on this build 46.34 s):

  | schedule | 2 agents | 2 agents, pause 1–3 s | 3 agents | TTFT p50 / p95 s (2 agents) | decode tok/s |
  | --- | --- | --- | --- | --- | --- |
  | MA2: in turn | 44.83 | 53.10 | 65.27 | 3.12 / 4.16 | 363 |
  | the card shared from the first token (prompts chunk by chunk, 12 rounds per chunk) | 46.50 | 61.90 | 65.86 | 2.27 / 4.90 | 96 per job |
  | first prompt first, an answer below 256 tokens before the prompt behind it | 46.15 | 53.71 | 65.57 | 3.12 / 4.15 | 364 |
  | … and a second job starts only when the first one's prompt is in (**as built**) | **44.29** | 52.53 | 63.73 | 3.08 / 4.11 | 362 |

  −1.2 % where the bar asks for −15 %: MA1's estimate (≤ +6 % on agent traffic) was the right one.
  Block G is prompt work (168K prompt tokens in 38–42 s, 3,045 answer tokens in 8.4 s) and its answers
  already carry 3.2–3.3 tokens per round alone; a shared window gives each job two columns. Sharing
  the card from the first token made it worse, not better: two requests that overlap both end late
  (the sum of the request times 82.8 s against 44.7), with pauses the agents fall into step (61.9 s),
  and a second request that starts beside a prompt finds no header checkpoint yet (7.5K tokens read
  again). Capped chunks (`DUO_CHUNK=512`) cost prefill speed: 54.98 s. Hence the schedule: of two
  prompts the first; a short answer before the prompt behind it; from 256 produced tokens on
  (`Duo::LONG`, `DUO_LONG`) the prompt behind gets a chunk per 12 rounds and the two then share
  windows.
  Where it pays — answers long enough to overlap. Two clients at once on warm requests of up to 512
  tokens (a: copy / long / reason, b: the three qwen workloads, 5 seeds each; the same text as one
  client on 30 / 30): 42.43 s against 45.14 s for the same 30 requests from one client (**−6.0 %**;
  shared from the first token −8.0 %, 42.72 / 46.41). In the test, two jobs of 128 tokens that start
  together: −10 % wall time, prompts included (`pair_rounds` had +19 … +25 % tokens per second on
  the rounds alone).
  A single job: block G 24.15–24.33 s at `--seqs 2` (MA2 24.74, `--seqs 1` 24.22), the text as above —
  inside the 0.5 %. Open: per-agent round times are not in the table (8.9–9.1 ms per round at 3.2–3.3
  tokens with two agents, 8.8 alone); the second sequence of a pair takes no checkpoint inside its
  answer while it shares windows; the route still runs `--seqs 1`.
- [x] MA4 `host` → `card` Only on MA3's numbers: depth 2 for both (6 columns: `MAX_COLS` and every
  multi-column kernel, C5) if a 6-column window is measured ≥ 15 % under two 3-column ones; a third
  resident sequence; the system part stored once (104 MB per sequence on Qwen Code's header) only when a
  third sequence does not fit otherwise. No build without the measurement that asks for it.
  [R9700 probe, 2026-12-12](research/2026-12-12-ma4-r9700.md). The isolated 3+3 window cleared
  the 15% threshold and matched both solo token streams with the dense row kernels enabled.
  Overall throughput depended on draft acceptance.
  [XTX equal-length follow-up, 2026-12-12](research/2026-12-12-ma4-xtx.md).
  **Closed, keep 2+2.** All 160 timed outputs matched solo at 384 tokens each.
  Six-column verification saved 18.1–20.0% against two solo windows, but including drafts
  and the solo finish, 3+3 took 4.61% longer on sampled reason/novel and 2.27% longer
  on sampled copy/long. Greedy changes were +4.78% and +0.20%. Both orders tested.
  A third resident slot and shared header storage remain conditional on a measured need.

- [x] MA6 **Cache and request lifecycle checks.** See the [audit](research/2026-12-12-multi-agent-cache-audit.md)
  and [release tests](tools/multiagent/README.md). On the local XTX a third request
  evicted a 249,978-token parent with one resident slot. With two slots both the
  parent and a 180,000-token child resumed with one token to decode. Live HTTP
  bursts drained after 28 disconnects and 18 expected overload responses.
- [x] Complete the two-hour soak with one loaded process before promoting two-slot mode.
  **Passed on the remote RX 7900 XTX, 2026-12-12.** One process completed 7,200 s of
  active load after warmup. All 28,088 requests across 3,511 cycles passed, including
  warmup. The host cache peaked at 3,118.67 MiB under the 4 GiB cap. See the
  [soak measurements](research/2026-12-12-multi-agent-cache-audit.md#repeated-traffic).
  Two slots remain opt-in.

**Task B — the sweeps as one tuner**

- [x] KT1 `host` **`tools/tune.sh`: every sweep in one resumable run, and the map of what has no knob.**
  A manifest (`tools/tune/manifest.tsv`: family, test, environment, adoption rule) over `mv_shapes`,
  `window_ab` (its sets), `gemm_forms`, `pack_shape`. Before the card: `tools/shaderstats.sh` over the
  candidates, a shape that spills or holds more than 32 KB of shared memory (X1) is dropped. Output
  `bench/results/KT-<date>/winners.tsv`: kernel, shape, µs default / best, verdict by the rule, and the key
  (driver version and pipeline-cache UUID from the device, tree hash of `kernels/`, the shard's hash);
  `tools/tune-report.py` compares two such files: "default still best" or the list that moved.
  Nothing is loaded from it at run time. Beside it the table of every window and prefill kernel: µs per
  window / chunk (Z1's ablation, K1's timestamps, the newest `prefill_profile`), its knobs, when it was
  last swept — sorted by what 10 % off it would give. Test: `tune.sh --dry` lists the runs; the report on
  K6's `shapes.txt` reproduces K6's picks.
  Done 2026-12-11. [Tuner](tools/tune/README.md) and [cloud measurements](research/2026-12-11-kernel-tuning.md).
  Dry plan, K6 replay, packaged run and restart checked. 401 shader specializations screened.
  Automatic clocks only. Of 16 window settings none qualified. Whole-chunk GEMM gained
  0.70% / 0.44%. Q8 paired attention failed irregular `prefill_pad` on the reference and candidate.
  No defaults changed. See KT2 for the fixed-clock run.
- [x] KT2 `card` **The rerun on today's kernels.** K6's sweep (2026-12-08 00:40) is older than K5, K10,
  K11 and Z4 — and Z4 found wave64 at 4 columns two days later by hand. One script: `tune.sh` at level
  `high`. Bar, K6's rule: a shape replaces a default when the window is ≥ 0.5 % faster at 3 columns, not
  slower at 1, two processes agree and the bits are the same (`mv_cols`, `window_vs_steps`); prefill: ≥ 1 %
  of a 2,048-token chunk with the same bits (`prefill_pad`). "No default moved" is a result.
  **R9700 sweep completed 2026-12-12** at automatic clocks. [Results](research/2026-12-12-r9700.md).
  Of 44 jobs, 40 passed. Four paired Q8 padding checks failed. Five mixer rows, GDN 32×4 and
  sparse s128x4 together improved all 30 paired decode requests (+4.87–5.02% against the frozen
  R9700). Prefill was mixed. Keep this experimental.
  **Fixed-clock XTX sweep completed 2026-12-12.** [Measurements](research/2026-12-12-kt-xtx.md).
  All 13 exact window settings matched the reference at widths 1–4. None cleared the timing rule.
  With the opt-in dense Q8 correction, GEMM `1.0.2` saved 0.94% / 0.84% on full chunks and
  `1.1.4` saved less than 0.01% in both repeats. The default still fails the irregular split.
  Keep the existing grids.
- [x] KT3 `host` → `card` **Knobs for the kernels that have none**, in KT1's order and only for a kernel
  that owns ≥ 2 % of the window or the chunk (expected first: `gdn_delta_win` 267 µs, `attn_sparse`
  360–378, `attn_score`, `pf_gdn_delta`): threads and rows per workgroup and the wave size as
  specialization constants where the order of the sums stays, so the same bits. Each: no spill
  (`shaderstats.sh`), its bit gate, `window_ab`. Bar as KT2. Not here: new kernel forms (K2–K5 and K10
  gained from those; a shape search does not contain them) and anything P or E closed.
  Partial 2026-12-11. The tuner now measures `pf_gdn_delta` at 32, 64, 256 and 512 threads
  against 128 in a full chunk. The best setting gained 0.04% across two cloud runs. No change.
  The experimental `independent-prefill` feature passed the Q8 padding cases at irregular
  boundaries and at 2,149. See [measurements](research/2026-12-11-kernel-tuning.md).
  Q8 update 2026-12-12. A future query moved 78 selected blocks between partial sums
  at position 2,148. Pair only dense rounds. All nine full split checks passed on R9700.
  Investigate the increase in mean KL versus single steps (0.0115 → 0.0169 over 128
  tokens) before release. See [boundary tests](bench/results/Q8-boundary-20261212/README.md).
  [R9700 follow-up](research/2026-12-12-kt3-q8.md). The KL increase reproduced on the
  first passage and reversed on a second. Q8 versus F16 steps alone exceeds the maximum
  KL limit (0.287 > 0.25). Three rounding trials did not resolve it. Keep the causal fix.
  All three gated RMS normalization grids matched the bits. The best saved 0.30% at
  three columns, below the 0.5% threshold. Keep 128 threads.
  Decode update 2026-12-11. All 16 `gdn_delta_win` shapes matched the original.
  At 256×2 the three-column window took 1.68% less time. The cloud server gained
  0.94% on long prompts and lost 0.75% on reasoning. Keep 128×8 as the default.
  See the [GDN decode report](research/2026-12-11-decode-gdn.md).
  Attention update 2026-12-11. The [cloud attention sweep](research/2026-12-11-decode-attention.md)
  tested nine sparse and nine scoring layouts. Sparse `s128x4` won all 30 paired decode
  comparisons (+3.14% copy, +2.04% long, +2.53% reasoning). Retain for pre-merge
  checks. Score `i128x16` lost 0.56% on copy. Both production defaults remain unchanged.
  Local update 2026-12-12. [Pinned XTX comparison](research/2026-12-12-local-decode.md).
  Sparse `s256x4` won 30/30 paired decode runs (+2.68–3.21%). Copy prefill changed
  by −0.05% and by −0.04% in a focused recheck. Keep experimental. Neither the
  top-k load groups nor the two expert routing variants cleared the window rule.
  [Tiered follow-up](research/2026-12-12-tier-and-submit.md) at 262,144. The tuning
  selector now exercises plain and ring forms. All 380 slot-test logit rows matched.
  `s256x4` won 30/30 standard pairs (+2.51–2.94%) and 10/10 at 249,978 tokens
  (+2.21%). No production or service changes.
  [Release check](research/2026-12-12-xtx-release.md) with all projector weights resident,
  locked n-gram table and 2,048-token chunks. The opt-in `engine/xtx-sparse` release
  build won 40/40 matched 512-token decode pairs. Cold prefill lost 0.53% at 249,978
  tokens and 0.59% in the focused copy replay. Both losses repeated in reverse order.
  Keep the original default. The separate locked 131,072 copy check gained 0.08%.
  [Prefill isolation](research/2026-12-12-prefill-isolation.md). The first decode
  interval improved in 32/32 same-process pairs. At depth the first token came
  115 ms later in one order and 87 ms earlier in reverse. Deferring the optional
  pipelines did not clear the release gate and was discarded. Added an offline
  `PF_TRACE` reader. Leave the kernel opt-in.

  **R9700 sort trial 2026-12-12.** At 1,024 threads, the expert sort saved 2.09% and 1.82%
  on 2,048-token chunks. All 32 CPU cases per shape and complete residual bytes matched.
  Both sorts failed at 2,051 and 2,149 with paired attention and passed with independent
  attention. Benchmark-only. [Measurements](research/2026-12-12-r9700.md).

  **Fixed-clock XTX sweep completed 2026-12-12.** [Results](research/2026-12-12-kt-xtx.md).
  GDN `64x2` and sparse `s256x4` saved 1.61% and 2.66% at three columns. Both passed
  `mv_cols` and all 2,400 positions of `window_vs_steps`. The 1,024-thread expert sort saved
  1.38% / 1.48% on full chunks and passed both split checks. The new fused IQ4_XS
  workgroups matched all 256 experts at eight lengths but saved at most 0.16% pooled.
  The opt-in `causal-prefill` feature fixed a second Q8 split error at 1,562.
  All 128 follow-up logit rows matched independent attention. The separate Q8 versus
  F16 step check still exceeds its worst KL limit (0.287 > 0.25).
  The correction changed 15/15 seeded outputs. Against the corrected control, the three
  settings together won 30/30 matched decode pairs (+2.73–3.56% on workload medians).
  Reasoning prefill changed by −0.38% / +0.04%. Keep all three experimental.

**Task C — the host side**

- [x] HS1 `host` → `card` **The ≈ 27 µs per submission.** Candidates: the unpinned polling thread
  migrates; the card's interrupt lands on CPU 0, which may sleep at 18 or 350 µs of exit latency; the
  scheduler's wake-up of the driver's submit thread.
  Host: `AMD_ENGINE_CPU=<n>` pins the thread that owns the GPU (`sched_setaffinity`; unset = today);
  `crates/gpu/examples/submit_probe.rs`: 2,000 submissions of an empty recording and of a ≈ 1 ms kernel
  (`test_stream`), submit → fence seen, p50 / p95 / p99, with the thread's migrations and context switches
  from `/proc`. Card (≈ 2 min): the probe unpinned and pinned to CPU 0, 16 (its sibling), 1 (same L3) and
  8 (the other L3); then `bench.rs --no-span` copy / reason × 5 seeds, pinned to the best against unpinned
  on one build (`host_us`, round ms, `tok_hash`). `sudo`, the user's to run, measured the same way: the
  interrupt's affinity moved to the pinned core's sibling; `/dev/cpu_dma_latency` held at 0 during a
  request. Bar: a round ≥ 0.5 % shorter with the same tokens → the pin becomes the default
  (`AMD_ENGINE_CPU=off` = before). Else closed with the table. Ceiling: 55 µs of ≈ 8,000.
  **CPU placement closed 2026-12-12.** [Measurements](research/2026-12-12-tier-and-submit.md).
  The unpinned probe measured 21.99 µs empty and 1,063.65 µs for a stream submission.
  CPU 0 led the stream probe by 0.58 µs. With generation the pooled median round fell
  only 0.031% (7.747 → 7.745 ms), with matched token hashes on all 20 pairs. Keep
  placement benchmark-only. The privileged interrupt and latency tests remain unmeasured.
- [x] HS2 `host` → `card` **Park and restore against their roof — only if MA1's block G shows parks on the
  path.** Bytes per second of the copied park and unpark at 32K / 64K / 100K positions and of the handover,
  against a plain copy of the same bytes in host memory and against `Staging`'s upload / download rate;
  the spare host blocks touched at load on the thread that locks the n-gram table (the first handover's
  425 ms). Below half the roof: the copy on 4 streams as L13's load. Test: `parked_branch`,
  `handed_sessions`, `park_refused` unchanged, the parked bytes equal by checksum. Bar: a switch between
  two parked 64K sequences ≥ 20 % sooner, no swap use, `MemAvailable` never under the budget's reserve.
  Else closed.
  **R9700, 2026-12-12.** [Measurements](research/2026-12-12-hs2-r9700.md).
  Direct ring restoration and one reusable, budgeted payload reduced the median through the
  first draft and step from 369–372 to 192 ms across two runs of ten 64K switches (−48%).
  The first switch took 260–289 ms. Reuse needs an equal size and retains 792 MiB at 64K.
  All payload checksums, logits and drafts matched. The three session tests and cache pressure
  passed. The two 64K trials had zero process swap and at least 24,328 MiB available.
  Keep full-plane handover on demand. Four CPU streams were inconsistent.
- No box, by the table above: PLE prefetch / lock / hot-row cache (hidden: 13–23 µs per round, 0.5 % of a
  chunk), CPU expert kernels and spill thresholds (no expert leaves the card), NUMA placement (one node),
  huge pages (`always` already), a transfer queue beside the compute queue.

---

## TT — Time to first token (user request 2026-12-11, with an outside note)

The user's task: a lower time to first token (TTFT) with no prefill or decode speed lost. The note that came
with it (2026-12-11, not in the repository; FlashStates, HiState, StateTier, sparse prefix caching, Sieve,
background prefill, written without access to this code) assumes a cold 256K prompt takes 180–240 s and
that warm requests re-read the conversation. Checked against the records and the code the same day; while
that was done another session closed DC3, DC4, DC5, DC9 and DC11 (below). Do not re-propose the rows marked
built, closed or not pursued without a new measurement.

| Note item | What the records say | Verdict |
| --- | --- | --- |
| Cold 256K prompt 180–240 s, 1,100–1,450 tok/s | long250k cold: 70.9 s (DC1), 54.3–55.2 s since DC3 (4,526–4,607 tok/s) | wrong premise; DC3 built, DC4 closed |
| Warm request re-reads the conversation | an append of 61 tokens costs 59–68 ms at any depth, a resent turn 8.8–9.8 ms (DC2, DC11); a parked conversation returns in 81–169 ms | built |
| FlashStates: exact recurrent checkpoints at any position | `Decoder::checkpoint` at any sequence length (GDN states, conv windows, PLE history, final residual, raw-key rings; 66 MB, 24 slots), bit for bit in `two_turns`, `slots`, `tier_equals_plain`, `handed_sessions` | built |
| HiState: K/V and parked conversations in RAM | T2 (K/V history in host memory), T5 (handed-over parks), shelf of 3 within 4 GiB | built |
| HiState: checkpoints and conversations on SSD | F26, parked on F23: 0 of 8 sessions continued after a process end. Recounted 2026-12-11 (`bench/results/TT-20261211/cold.txt`): the usage log has no request after 2026-12-09, still 0 of 8 | closed again; F26's condition stands |
| StateTier: inactive checkpoints in INT8 | lossy; the checkpoints of a sequence are 1.6 GB of 62 GiB (W's AutoCache row says the same) | not pursued |
| Cost-aware checkpoint placement | DC9: the ends of the last two prompts and a header checkpoint are kept; weighting by distance from the end loses on the mean (5,153 against 4,952 extra tokens) | built; what it left → TT1 |
| Sieve | J1: `attn_sparse` on decoded cells 45.7–46.9 against 37.6–38.7 ms per 1,024 tokens | closed |
| Background prefill, `/session/append` | Qwen Code sends whole requests; of the next request only the one token never fed is known early; parse + template + tokenize + queue are 3.3–6.4 ms (median, client's first event minus the server's `ttft_ms`, DC2's 233 rows up to 250K) | not pursued; reopen if the harness streams tool results |
| Per-request cache telemetry | DC2's `timings` (`resume`, `cache_n`, `prompt_n`, `ckpt_*`, `swap_ms`, `tier_ms`, `pre_ms`, `ttft_ms`). Not reported: how much of the prompt was shared with a sequence at hand | → TT2 |
| History-rewriting agents (Basalt #1402) | DC2 (C), (D), DC9 | built |

Card work of TT1–TT5: one script and one ask (`bench/results/TT-20261211/run.sh`).
Nothing lost, the default server of that run through the bench runner (262144, cold, `cache_prompt: false`):
decode median over 5 seeds copy 300.4, long 301.0, reason 313.1 tok/s (N5 the day before: 299.4 / 300.8 /
312.3); prefill 5,230 / 5,315 / 3,557 prompt tok/s (N5: 5,231 on `long`); long250k cold × 2 4,710–4,712
prompt tok/s, first token after 53.07 s (DC3 the same morning: 4,526–4,607, 54.3–55.2 s).

- [x] TT1 `host` → `card` **The header checkpoint of DC9 sits in the wrong place on two kinds of prompt.**
  The template opens every prompt with a system block of its own (`Reasoning effort is set to high.`, with
  the tools when there are any), and the client's system message follows as a second system block. Read
  on the host (`/apply-template` + `/tokenize`, no model load), positions of `<|im_start|>`: a prompt of one
  user message 0 / 13 / end (`reason` 407 tokens: 0, 13, 403; `copy`: 0, 13, 1,303; `long`: 0, 13, 19,501);
  system + user 0 / 13 / 24; `qwen-toolcall` 0 / 4,893 (Qwen Code's system prompt starts) / 8,194 (first
  user turn) / 10,538; `qwen-memory` 0 / 2,180 / 5,357. The server passes the second one
  (`server/src/engine_worker.rs:288-291`) and `generate_in` ends a prompt chunk there
  (`spec/generate.rs:76-78`; a cut chunk goes through prefill whatever its size, `spec/chunks.rs:33-36`).
  (a) A prompt without tools that is served with the prompt cache (the default; the bench tools send
  `cache_prompt: false`, which takes no checkpoints) and starts from token 0 — the first chat of a
  process, a chat behind an agent session — begins with a chunk of 13 tokens and keeps its checkpoint for
  good; the next chat then resumes at 13. *Est.* 35–50 ms more to the first token (a 128-token chunk is
  61 ms, J2); never measured, DC9's and DC11's runs replay agent sessions.
  (b) On Qwen Code's prompts the kept checkpoint is at the end of the tool list, 3,301 tokens before the
  system part ends: a new session or a compaction on the same system prompt re-reads them (≈ 0.6 s).
  Change: the header positions are the second `<|im_start|>` and the first one that opens a turn other
  than `system`, each only when it lies ≥ 1,024 tokens behind the one before (or the prompt's start);
  `CKPT_HEADER_MIN=0` = DC9 as committed. Test: `session_edge` gains `header_points` (a second conversation
  on the same system part resumes at its end, equal to a fresh run); the replayer's block E (a plain chat's
  first request cold; a second session on Qwen Code's header). Bar: (a) the plain request from token 0
  faster than with `CKPT_HEADER_MIN=0`; (b) the second session reuses the whole system part.
  **Host part built 2026-12-11, card run open.** `spec/header.rs` (`points`: the marks ≥ 1,024 tokens
  apart; unit test with the positions above), `Session::set_headers` in place of `set_header`,
  `generate_in` ends a chunk at each point; the server passes both marks
  (`server/src/engine_worker/marks.rs`, the role token from the tokenizer). Gate `session_edge
  header_points` and `tools/agent-replay.py --block E` written; `--dry`: plain 466 / 415 / 1,327 tokens,
  first 10,542, second 9,751. fmt, clippy, line lint and the workspace's host tests pass.
  **Card run 2026-12-11 13:25–13:49 (`bench/results/TT-20261211/`, `run.sh` + `summary.py`; 1,395 s beside a
  desktop of 1,071 MiB, level `high`, 0 kernel amdgpu lines; the first run's logs in `run1/`).** Gates, all
  passed: `header_points` (65536, Q8_0: the system part ends at 2,458 / 4,091, both checkpoints held; the
  second conversation shares 4,094 tokens and reuses 4,091, prompt 0.91 s against 2.36 s from an empty
  decoder, first logits bit for bit and the tokens of a fresh run with the same chunk ends; the prompt of
  one user message holds no checkpoint below 64 and equals its fresh run), `parked_branch`, `spec
  cache_prompt_reset` / `slots` / `two_turns`, `tier handed_sessions`. Block E on the route's server at
  262144, old (`CKPT_HEADER_MIN=0`) / old2 → new / new2, time to the first token:

  | request | prompt | shared | reused old → new | TTFT ms old / old2 → new / new2 |
  | --- | --- | --- | --- | --- |
  | plain chat, first request of the process | 466 | 0 | 0 | 184.3 / 183.7 → **139.0 / 138.6** |
  | Qwen Code's first request, cold | 10,542 | 11 | 0 | 2,072 / 2,065 → 2,119 / 2,117 |
  | second conversation, the same system part | 9,751 | 8,197 | 6,941 → 8,194 | 604.9 / 600.9 → **343.4 / 344.4** |
  | plain chat behind the agent session | 415 | 11 | 0 | 185.1 / 184.4 → **135.3 / 135.5** |
  | plain chat behind a plain chat | 1,327 | 17 | 13 → 0 | 261.1 / 259.8 → 257.9 / 257.0 |
  | both conversations again (3 requests) | | all | all | 25.0 / 30.2 / 30.4 → 25.0 / 30.2 / 30.2 |

  (a) met: the plain request from token 0 is 45–50 ms (24–27 %) sooner. (b) met: the second conversation
  reuses the system part to 3 tokens and starts 43 % sooner; the old rule had its grid checkpoint at 6,941
  to fall back on, in a grown session only the one at 4,893 is kept (3,301 tokens more). The price is the
  second chunk end on the first cold request of a header: +47–52 ms of 2.07 s (+2.4 %), once.
  Seen in the gate and not a gate: the same prompt with chunk ends at the header against chunk ends on the
  grid alone differs in the first logits' bits (248,319 of 248,320) and the 8 greedy tokens were not the
  same — two realisations of the single-f16 prompt pass, as every warm start already is (the pair
  attention sums a query's cells in the order of its pair's union, `kernels/pf_attn_pair.comp`; my
  reading, not measured apart). Its size, from the second run's gate: first-token KL 2.7e-5, the largest
  difference of a logit 0.25, the same top token, 4 of the 8 greedy tokens the same — three orders below
  the prompt pass's distance to llama.cpp (q91b mean KL 1.4e-2).
- [x] TT2 `host` `timings.prefix_n`: the prompt tokens shared with the best sequence at hand (live or
  parked). `prefix_n − cache_n` is what a request read again for want of a checkpoint — the number DC9's
  replays had to derive by hand.
  **Built 2026-12-11:** `Stats::prefix` set in `spec/resume.rs` (the longest common prefix over the live
  sequence and the parked ones of the same mode), `GenStats::prefix_n`, `timings.prefix_n`. First numbers
  with TT1's card run.
- [x] TT3 `host` → `card` **The floor of small appends.** An append below `CHUNK_MIN` = 40 tokens goes
  through quiet windows of 4 (≈ 2.2 ms per token, so ≈ 85 ms at 39), a chunk of 40–128 tokens costs
  ≈ 45–60 ms (DC2: 61 tokens 59–68 ms to the first token; J2: 128 tokens 61 ms). The constant dates from a
  build whose chunk had 74 ms of fixed cost (`spec/chunks.rs:5-8`). Test: `PF_CHUNK_MIN` = 16 / 24 / 32 / 40,
  appends of 4 … 64 tokens at 65K and 247K (replayer block E). Bar: a new constant if one size gains ≥ 5 ms
  and none loses. Recorded beside it from `PF_TRACE`, no build below 10 % of the floor: the quiet step in
  front of the first chunk after a reply, the prompt-end checkpoint (2.6 ms).
  **Host part built 2026-12-11, card run open:** `PF_CHUNK_MIN` (`spec/chunks.rs` `chunk_min`, 1 … 64);
  `tools/agent-replay.py --block F`: a reply and a user message of 0 … 48 words behind the live sequence
  at 65K and 250K — 16 … 63 new tokens (`--dry`, 0 misses). An append through the chat endpoint cannot be
  shorter: the turn's own markup is 15 tokens.
  **Card run 2026-12-11 (the same script, block F on five servers at 262144, 0 misses): bar met,
  `CHUNK_MIN` = 24.** An append of n new tokens is one quiet step, a chunk of n − 2 cells or windows, and
  the first round. Time to the first token in ms, `PF_CHUNK_MIN` 40 / 40 again / 32 / 24 / 16:

  | new tokens | at 65K | at 250K |
  | --- | --- | --- |
  | 15 | 44.4 / 44.9 / 44.3 / 44.5 / 44.7 | 48.0 / 47.6 / 48.1 / 48.4 / 48.4 |
  | 18 | 46.7 / 46.4 / 46.5 / 46.0 / **56.5** | 50.5 / 50.8 / 50.5 / 50.5 / **62.2** |
  | 22 | 54.5 / 55.2 / 54.6 / 54.4 / 53.6 | 59.5 / 59.1 / 59.4 / 58.9 / 60.5 |
  | 26 | 62.5 / 62.9 / 62.4 / **51.7** / 52.5 | 68.1 / 68.0 / 68.0 / **57.9** / 58.2 |
  | 30 | 69.7 / 70.2 / 69.8 / **51.1** / 50.7 | 76.6 / 75.6 / 76.2 / **56.9** / 56.7 |
  | 34 | 77.4 / 78.3 / 50.7 / **50.3** / 50.6 | 85.7 / 84.6 / 56.6 / **57.0** / 57.4 |
  | 38 | 86.5 / 86.4 / 51.0 / **51.0** / 50.6 | 94.0 / 94.6 / 56.9 / **57.0** / 56.9 |
  | 46 / 54 / 62 | 51–52 on every server | 57–58 on every server |

  Windows cost 2.0–2.2 ms per token, a chunk 50–52 ms (56–58 at 250K) from 16 to 60 cells. With 24 the
  appends of 26–38 tokens gain 11–36 ms (17–41 %) and none loses; a chunk of 20 cells costs what its
  windows cost, one of 16 loses 10–12 ms. `CHUNK_MIN` 40 → 24 (`PF_CHUNK_MIN=40` = before); the gates on the
  build with that default: second run. Those appends now go through the prompt pass's number format
  (single f16) like every longer one. Not taken up: the quiet step in front of the chunk and the
  prompt-end checkpoint — the floor of 44–48 ms at 15 tokens is 13 windows and steps.
  **Second run 2026-12-11 13:52–14:06 (`summary-2.txt`; 875 s, 0 kernel amdgpu lines), on the build whose
  `CHUNK_MIN` is 24: taken.** The six gates pass again (`header_points`, `parked_branch`, `spec
  cache_prompt_reset` / `slots` / `two_turns`, `tier handed_sessions`). Block F, the default against
  `PF_CHUNK_MIN=40` on that build: 26 / 30 / 34 / 38 new tokens 51.9 / 51.0 / 51.0 / 51.0 ms against
  62.5 / 70.5 / 78.0 / 86.1 at 65K and 58.7 / 57.1 / 56.9 / 57.3 against 68.7 / 76.8 / 85.4 / 94.6 at 250K;
  every other size within 0.9 ms of the first run's columns.
- [x] TT4 `host` **A long cold prompt takes checkpoints it then evicts.** Every 2,048 tokens: 122
  copies of 66 MB for a cold 250K prompt of which ≤ 24 stay (2.6 ms each, ≈ 0.3 s, 0.5 % of 54 s). Change:
  a request with more fresh tokens than 22 × 2,048 spaces its prompt checkpoints so that the slots are
  filled once; appends are untouched. Bar: edits 1–120K before the end re-read no more on the mean and at
  the worst (DC9's measure).
  **Closed 2026-12-11 on the replay, not built (`bench/results/TT-20261211/sim.py`, no card).** One cold
  prompt, today's rule against the fresh tokens in 22 equal parts: checkpoints taken 124 → 22 at 250K
  (99 → 22 at 200K, 64 → 22 at 128K, 31 → 22 at 60K), the worst edit better (14,053 → 12,245 extra
  tokens at 250K), but the mean worse at 250K / 200K / 60K (5,757 → 6,047, 4,739 → 4,858, 1,534 → 1,603;
  equal at 128K): today's thinning leaves the last 120K denser than the start, which is where edits
  fall. A spacing in multiples of 2,048 is worse still (6,099 at 250K, 2,089 at 60K). What it would save
  is 0.27 s of a cold 250K prompt served with the prompt cache — a prompt no session on record sends
  (appends stay below 45K fresh tokens, the bench tools take no checkpoints). Reopen with a plan that
  takes exactly the checkpoints today's rule would keep, if such prompts show up.
- [x] TT5 `host` → `card` `--preload`: the first request after a process start pays the load (1.47–2.2 s
  warm, 4.35 s with a cold page cache, L7). With the flag the engine thread loads at start; a refused load
  is reported and the first request loads as today. Default off — on the route the card is then taken
  from `llm up` on, the user's choice. Test: `load_ms` = 0 on the first request, `/health` at once as before.
  **Host part built 2026-12-11, card run open:** `--preload` (`server/src/args.rs`, `main.rs`),
  `Options::preload`, `engine_worker::run` serves once without a job before its loop; a load that no
  request waited for is no request's `load_ms`.
  **Card run 2026-12-11 (the same script): the first request of a server, 27 prompt tokens.** With
  `--preload` (model loaded in 1.55 s at start): 123.6 ms for the client, `load_ms` 0, first token after
  69.8 ms. Without: 1,697.5 ms, `load_ms` 1,574, first token 69.8 ms after the load. The flag is not on
  the route: the user's choice.

---

## DC — Deep context 128K–256K: prefill and decode for agent sessions (2026-12-10)

Agent sessions (Qwen Code on the 262144 route) grow by 2–10K tokens per turn, reuse ≈ 97 % of the prompt and
spend about half their time in prefill (G2c: 90 of 185 s). What counts there is the marginal cost of an
append and the decode round at depth, not the cold average on `long` / `long128k`. G2c (2026-12-09, a build
before F13 / F14 / D2), per request: append prefill 3,830–3,990 tok/s at 33–100K, 3,680–3,760 at 106–135K,
2,960–3,330 at 150–180K, 2,270–2,720 at 185–222K; round 8.0 ms at 10K → 9.4 at 100K → 9.9–10.1 at 185–222K,
drafts accepted flat (81–90 %) — the decode loss is kernel time, the prefill loss starts where the ring ends.
No prefill number above 131072 exists on the current build (N4); J2's "an append costs the same at any depth"
holds only to 123K on the untiered 131072 config. Carried to today's ≈ 0.2 ms per prompt token at 128K, G2c's
penalty (+0.12–0.17 ms per token at 220K) would put the marginal rate there at ≈ 2,700–3,100 tok/s (*est.*).
Findings from reading the code on 2026-12-10, nothing run; *est.* = estimate. Rule replays:
`bench/results/DC-20261210/ckpt_sim.py`, `ckpt_g2c.py`. DC1–DC2 measure; the boxes after them say what each
measurement decides.

- [x] DC1 `host` → `card` **Measure first** (takes N4's place). Host, every switch off by default:
  `prefill_profile` at `PF_CTX=262144` on `long250k` (it asserts 65536 | 131072, `tests/prefill.rs:356`), 3
  adjacent chunks per depth, the sampled chunks' selections dumped, a "recall" chunk of early text after a
  deep one (an agent re-reading an early file: upper bound of the cold share); `PF_TRACE=1`, one line per
  prefill submission (monotonic stamp, position, form, wall / submit / wait / tier copy / checkpoint /
  rerecord; marked above 100 ms); `round_profile --widths 2,3,4`, going upward without the reset and
  re-prefill per depth (`round_profile.rs:198-210`), ≥ 150 warm-up rounds when deep, the first 64 rounds
  after a prefill as their own curve (cold slots: what a 50–300-token agent reply sees). In-process runs
  export `PF_F16=f16` — without it they run split (`decode/prefill/format.rs:58-63`), not the served format.
  Card, one script beside the desktop (served 2,048-token chunks where they fit, else 1,024, labelled):
  drift probe `long` cold at start and end; a served server with `PF_TRACE`: `long250k` cold × 2 → marginal
  prefill curve 0 → 250K; `prefill_profile` per kernel at 102K / 110K / 164K / 205K / 246K; `round_profile`
  64K → 246K, `ATTN_SCORE_WIN=1` at 200K / 246K, `KV_SLOTS=0` against 4,096 at a fixed `KV_HOT=106496` (the
  slots otherwise change the ring, `attn.rs:243-252`). Decode is judged on round and kernel time, not on
  tok/s of a few seeds at temp 1.0; a stage's share = its ms per token × 2,048 against the served chunk.
  PCIe link speed / width and GTT recorded; `journalctl -k -o short-monotonic` beside the trace.
  **Done 2026-12-10 (`bench/results/DC1-20261210/`, `run.sh` + `summary.py`; 838 s beside a desktop of
  1,836 MiB, level `high`, PCIe 4.0 x16 at 16 GT/s, 0 kernel amdgpu lines; 2,048-token chunks fitted in every
  process; drift probe `long` 5,410 → 5,398 tok/s).** Host: `PF_TRACE=1` (`decode/trace.rs`: a line per
  chunk, checkpoint and form flip, `CLOCK_MONOTONIC` stamps, a chunk's wall split into commit, tier copies,
  flip, recording, submit, wait); `prefill_profile` `PF_RECALL=src` and `PF_SEL_OUT=dir` (a third, untimed
  pass, `Decoder::set_pf_sel_dump`, `examples/sel_trace.rs`'s format); `round_profile --widths --warmup
  --first --upward`. `ATTN_SCORE_WIN` at 200K / 246K was not repeated: N6 measured and took it.
  (a) Prefill per 2,048-token chunk, served form, long250k, 3 adjacent chunks per depth (ms; host reads =
  per pair of columns the union of both selections' cold cells, K and V, as `pf_attn_pair` reads them):

  | depth | wall | tok/s | `pf_attn_pair` | cold cells | host reads | score + top-k + union |
  | --- | --- | --- | --- | --- | --- | --- |
  | 100–117K (7) | 404–420 | 4,878–5,070 | 47–58 | 0–2.4 % | 0–0.85 GB | 26 (6.4 %) |
  | 162–166K | 559–590 | 3,470–3,664 | 185–216 | 17–20 % | 6.0–7.3 GB | 38 (6.5 %) |
  | 203–207K | 507–677 | 3,026–4,041 | 128–295 | 7–26 % | 2.8–9.5 GB | 45 (7.7 %) |
  | 242–246K | 558–590 | 3,469–3,670 | 173–202 | 10–21 % | 4.2–7.4 GB | 52 (9.0 %) |
  | recall at 247,808 | 1,062 | 1,928 | 676 | 68 % | 24.8 GB | 53 |

  **`pf_attn_pair` = 44.4 ms + 25.3 ms per GB read from host memory (r = 0.997 over the 17 chunks; 39.5 GB/s,
  above the link's 31.5, so some re-reads hit on-card caches).** Every other kernel stays within ±2 ms from
  100K to 246K. The cold share follows the text more than the depth (adjacent chunks at 203–207K: 7 / 13 /
  26 %); the recall chunk (the tokens from 4,096 read again at 248K) is the upper bound. A chunk's unique
  cold cells are 7–25× fewer than its host reads (0.38–0.57 GB at 205K, 0.99 GB on the recall chunk), a
  round's 2.0–3.6× fewer.
  (b) Served server (262144, `PF_TRACE`, long250k cold × 2): 3,665 / 3,658 tok/s over 250K (68.2 s); per 16K
  of depth 5,409 (0–16K) → 4,888 (96–112K) → 4,332 (112–128K) → 3,483 (128–144K) → 2,866–3,134 (144–208K) →
  2,414–2,536 (208–240K) → 2,111 (240–256K); the two requests within 1.9 % per bucket, ≤ 0.3 % above 112K.
  Host part of a chunk 1.9–2.6 ms (max 3.7), gaps between chunks 10 ms per request, tier copies 140 ms per
  250K, flips 0.2–0.5 ms, no marked line; the slowest chunks (952–1,080 ms at 243,712 / 247,808) are the
  same in both requests.
  `cache_prompt: false` takes only the end checkpoint (2.5–2.7 ms): prompt checkpoints are DC2's.
  (c) Decode, `round_profile` with one prefill 64K → 246K, 150 warm-up rounds per width (µs; kernels of the
  3-column window):

  | depth | window 2 / 3 / 4 columns | round, 3 | score | top-k | `attn_sparse` | `attn_promote` |
  | --- | --- | --- | --- | --- | --- | --- |
  | 64,000 | 6,659 / 7,392 / 8,819 | 8,243 | 265 | 163 | 369 | – |
  | 101,000 | 6,828 / 7,451 / 8,868 | 8,442 | 413 | 197 | 376 | – |
  | 110,000 | 7,084 / 7,594 / 9,211 | 8,634 | 323 | 309 | 500 | 35 |
  | 128,000 | 7,321 / 7,736 / 9,312 | 8,718 | 342 | 325 | 488 | 27 |
  | 164,000 | 7,175 / 7,928 / 9,181 | 8,847 | 390 | 291 | 536 | 104 |
  | 200,000 | 7,115 / 7,985 / 9,438 | 8,934 | 440 | 292 | 522 | 156 |
  | 246,000 | 7,231 / 8,112 / 9,465 | 8,957 | 500 | 309 | 541 | 226 |

  From 64K to 246K the 3-column window grows by 720 µs (+9.7 %): score +235, top-k +146, `attn_sparse` +172,
  promote +226. The first 64 rounds after each prefill run at the warm level (246K: 7,803 / 8,081 / 7,962 for
  rounds 1 / 2–8 / 17–64, warm 8,112). Without slots (`KV_HOT=106496 KV_SLOTS=0`) the window is +2.0 / +1.6
  / +3.8 / +5.0 % at 110K / 116K / 200K / 246K (`attn_sparse` 1,311 against 541 at 246K). FIFO simulation on
  the dumped selections (T3b's rule): 15 % of the selected blocks are cold at 205K / 246K; 4,096 slots miss
  14.8 / 13.2 % of them, 8,192 slots 7.7 / 7.7 %.
  Against the bars (each box below has its line): DC3 met, DC4 not yet, DC5 at the bar, DC6 not (closed), DC7
  not on this text, DC8 not in prefill, DC12 not reproduced; N7 answered.
- [x] DC2 `host` → `card` **Agent-session replayer** `tools/agent-replay.py` (standard library, HTTP from
  `soak.py`): Qwen Code's system prompt + 10 tools (`bench/workloads/qwen-toolcall.json`), scripted
  assistant turns, tool results cut from `long` / `long80k` / `long250k` with G2c's sizes (read_file median
  7K characters, 1–3 per turn), fixed seed, 8K → 250K; asserts `prompt_n` per turn, client-side TTFT beside
  the server's. Blocks on fresh servers: (A) append-only, `max_tokens 1` (the same tokens on every build) +
  TTFT floor: appends of 16 / 256 / 2K / 8K / 30K at 64K / 128K / 200K / 245K, fit TTFT = a(D) + b(D) · n;
  (B) decode probes at 64K / 128K / 200K / 245K + one 4,096-token decode at 245K; (C) edit → original pairs
  1K / 10K / 50K before the end of ≈ 200K; (D) a compaction at ≈ 222K and growth past 104K again. Server
  `timings` gain (additive): resume source (live / checkpoint / parked / reset), checkpoints and their ms,
  parked / unparked / swap ms, tier flips and their ms, `pre_ms` {resume, shortlist, suffix join}, slot
  promotions (delta of each cache's `attn_promote` `hand` counter) — the engine has most of it
  (`spec/stats.rs:31-37`), `server/src/worker.rs` `GenStats` drops it.
  **Done 2026-12-10 (`bench/results/DC2-20261210/`, `run.sh` + `summary.py`; two card runs of 1,224 s and
  130 s beside a desktop of 1,836–1,840 MiB, level `high`, 0 kernel amdgpu lines).** Host: the replayer (G2c's
  60 turns of tool results built in, text cut from long250k, `--dry` checks through `/apply-template` and
  `/tokenize` that each request extends the one before: 0 misses in 4 dry and 5 card runs); `timings` gain
  `resume`, `ckpt_n` / `ckpt_ms`, `flip_n` / `flip_ms` / `tier_ms`, `pre_ms` {resume, shortlist, suffix_join},
  `slot_promotions` (`spec::resume::begin`, `Decoder::tier_acc` / `slot_promotions`). Session gates on the
  tree, 9 of 9: `session_edge` parked_branch / park_refused (also tiered), `spec` cache_prompt_reset / slots /
  two_turns, `tier` handed_sessions / slots_equal_plain.
  (A) Appends to the live sequence, server TTFT (the client's first event 2–6 ms later):

  | depth | 61–63 tokens | 314–384 | 1.7–2.5K | 7.6–9.3K | 28.5–32.4K | slope (fit) |
  | --- | --- | --- | --- | --- | --- | --- |
  | 65,216 | 59 ms | 135 | 553 | 1,893 | 6,136 | 200 ms per 1K = 4,995 tok/s |
  | 128,455 | 65 | 138 | 448 | 1,850 | 8,281 | 255 = 3,928 tok/s |
  | 201,203 | 65 | 180 | 696 | 3,023 | 8,958 | 312 = 3,206 tok/s |
  | 247,245 | 68 | 215 | 985 | 3,666 | beyond the context | 410 = 2,440 tok/s |

  The floor (61 tokens, one chunk) is 59–68 ms at every depth, `pre_ms` ≤ 0.6 ms of it. The session's own
  turns (1–13K tokens each): 4,980–5,080 tok/s below 64K, 4,560–4,630 at 96–128K, 3,410–3,570 at 128–160K,
  2,870–3,030 at 160–224K, 2,510–2,600 at 224–256K (G2c, an older build: 3,830–3,990 / 3,680–3,760 /
  2,960–3,330 / 2,270–2,720). Checkpoints 2.6 ms each (median; p90 4.9, max 29.9), ≈ 1 % of a turn.
  (B) Decode probes (a request for a long prose answer, temp 1, fixed seed): 512 tokens at 65K 305.6 tok/s
  (round 8.14 ms, 82 % accepted), 130K 258.3 (8.55, 74 %), 200K 269.0 (8.70, 80 %), 245K 271.9 (8.96, 81 %);
  4,096 tokens at 245K 264.2 (9.02 ms, 77 %). Slot promotions of the trunk caches 0 / 120 / 224 / 538 per
  round, 726 over the 4,096-token answer (73 per layer and window). The first run's tool-call replies ended
  after 51–334 tokens (327–359 tok/s, 86–95 % accepted; `replay-B-toolcall.jsonl`).
  (C) Edit → original at 202K: the edit re-reads 1,905 / 19,340 / 58,901 tokens for a change 1.1K / 11.0K /
  52.8K before the end (+818 / +8,331 / +6,057 over the change, 0.8 / 6.6 / 19.0 s); the live sequence is
  parked first and the original comes back from the shelf with 1 token to decode (TTFT 81–85 ms).
  (D) Compaction at 224K: the summary request appends 52 tokens; the compacted prompt (30,926 tokens, leaving
  the old one at 10,535) restarts at the checkpoint at 8,192 (+2,343 tokens, 4.47 s) and parks the 224K
  sequence (54 ms) that nothing resumes; growth crosses 104K again with a 0.16 ms flip.
  Every request that cuts the live sequence back by ≥ 1,024 tokens parks it (27 parks): swap 9–79 ms, 425 ms
  at the first handover of host blocks (128K); with the prefix copied back the start costs 81–169 ms at
  128–247K. After a 512-token reply the previous prompt's end checkpoint is gone: a rewrite re-reads
  1,696–3,637 tokens instead of 1. A request with ≤ 1 new token waits for the suffix index: 8–10 ms at 65K,
  19 ms at 128K, 30–34 ms at 200–247K (70–75 % of its 41–44 ms TTFT); a prefill chunk hides it otherwise.
  GTT read 9.2–10.4 GiB inside every server (G3). Against the bars (each box has its line): DC7 not met
  (closed), DC8 not met (closed), DC9 met, DC10 not met (closed), DC11 met, DC12 not reproduced (closed).
- [x] DC3 **Prefill reads cold K/V cells over PCIe once per query pair, never staged.** `pf_attn_pair` picks
  host or ring per cell (`kernels/pf_attn_pair.comp:43-49`), has no slot fields (`decode/prefill/pair.rs:25-39`),
  and prefill never runs `attn_promote`: a 64-query round reads ≈ 32 × 730 blocks against ≈ 4.9K unique, at
  ≈ 28 GB/s. *est.* 55–270 ms of a ≈ 420 ms 2,048-token chunk at 248K; it matches G2c's +0.17 ms per token.
  J1 / F9 closed staging forms on cells in VRAM; host cells are 30× slower to read, so that verdict does not
  carry over. Test: DC1's curve and kernels; at ctx 131072 depth 126K, untiered / `KV_HOT=130048 KV_SHALLOW=0`
  (ring forms, nothing cold) / `KV_HOT=106496` / `KV_HOT=65536` → form overhead, cold cost, slope per cold
  cell; `kv_host` gains `pf_pair_host_vs_device` on DC1's dumped selections (does a block re-read by 32 pairs
  cost once in L2 or 32×). Bar: the cold part ≥ 10 % of a served chunk at 200K → kernel box: gather a round's
  (or chunk's) cold union into VRAM once, or promote it into the slots.
  **DC1: bar met.** `pf_attn_pair` = 44.4 ms + 25.3 ms per GB of host reads (r = 0.997, 17 chunks): the cold
  part is 84–250 ms = 17–37 % of a chunk at 203–207K, 23–27 % at 242–246K, 60 % on the recall chunk. Most
  re-reads cross the link (39.5 GB/s effective against its 31.5: at least a fifth hit on-card caches). The
  chunk's unique cold cells are 0.38–0.57 GB at 205K (≈ 14–20 ms at 28 GB/s) against 2.8–9.5 GB read now;
  a round's union is only 2.0–3.6× below the pair reads, so the gather belongs per chunk (per layer of a
  chunk), not per round. The 131072 runs of the test line are not needed for the bar; they remain the check
  of the kernel box.
  **Built 2026-12-11, the default (`PF_STAGE=0` = off; `bench/results/DC3-20261211/`, 1,050 s, 0 kernel amdgpu
  lines).** A deep chunk on a tiered cache scores and selects all its rounds first (`sel` holds every column,
  4.2 MB), then `pf_stage` (`kernels/pf_stage.comp`) copies each fully cold selected block host → card once
  per layer into a stage slot (claimed by compare-and-swap on a block → slot map, as `attn_promote` does),
  and `pf_attn_pair` reads a cold cell from its slot when it has one. The stage lives in the family region's
  room beyond the attention scratch (14,402 slots at 65536, ≈ 12.6K at 262144 with 2,048-token chunks): no
  memory more; a block without a slot is read from host memory as before. Same bytes, so the same bits:
  `prefill_stage_same_bits` (65536, ring 8,192, 9 chunks: 9 of 9 equal on / off, also with 600 slots where
  most blocks find none), `shallow_equals_ring`, `tier_equals_plain`, `prefill_attn_pair` pass.
  Per 2,048-token chunk on long250k (wall ms, off → on): 161–166K 573–608 → 447–452 (−22 … −26 %), 203–207K
  520–709 → 457–462 (−12 … −35 %), 242–246K 572–606 → 457–467 (−19 … −23 %), the recall chunk 1,097 → 505;
  `pf_attn_pair` 130–305 → 52–56 ms at every depth, `pf_stage` 11–23 ms. Through the endpoint, long250k cold
  × 2 per server (off / on / on2 / off2): **3,524 / 4,526 / 4,607 / 3,566 tok/s, TTFT 70.9 / 55.2 / 54.3 /
  70.1 s (+28 … +30 %)**.
  The first card run (2026-12-11 morning) page-faulted the card 13 times in 75 s and the kernel reset it:
  the stage's addresses were offsets in the scratch, never made addresses (`Stage::at`). Since then the gpu
  crate stops at the first page fault or lost device (`gpu::lost`, `VK_EXT_device_fault` after every run),
  checks every transfer against its buffer when it is recorded, and `Buffer::check_addr` guards addresses a
  kernel is given (the stage's).
- [x] DC4 **Prefill indexer score is O(depth) per round and reloads its queries per 32 blocks.**
  `pf_attn_score` reads the pooled keys once per round (16 MB per layer at 250K, 32× per layer and chunk),
  but every 32-block workgroup loads its waves' query tiles for all 8 k-steps (`kernels/pf_attn_score.comp:45-58`):
  ≈ 0.5 GB of L2 reads per round-layer at 250K against 16 MB of keys — and the reload sits inside the `KT`
  loop, which is why `KT > 1` never helped (F6b). The round chain score → wide1 → wide2 → union → pair →
  combine runs back to back, 320 times per chunk, on one scratch region (`decode/prefill/layout.rs:162-176`).
  *est.* 30–40 ms per chunk at 250K. Bar: score + top-k + union ≥ 10 % of a served chunk at 246K → queries
  resident in a workgroup across many key tiles; a round's score beside the previous round's attention.
  **DC1: not met yet.** Score + top-k + union 26 / 38 / 45 / 52 ms per chunk at 100–117K / 164K / 205K / 246K
  (6.4 / 6.5 / 7.7 / 9.0 %; at 246K `pf_attn_score` 33–35, top-k 14–15, union 3.6–4.0). Without DC3's cold
  part a 246K chunk is ≈ 440 ms and the three ≈ 12 % of it (*est.*): check again after DC3.
  **After DC3 (2026-12-11): bar met.** With the stage a 246K chunk is 457–467 ms and score + top-k + union
  52.7–53.6 ms of it, 11.4 % (`pf_attn_score` 34–35, top-k 14–15, union 3.7–4.2); 9.7–9.9 % at 203–207K.
  **Closed 2026-12-11, nothing taken (`bench/results/DC4-20261211/`, both forms bit for bit, 0 kernel lines).**
  (1) Queries resident across key tiles: `pf_attn_score` with each query fragment loaded once per k-step for
  all KT tiles (accumulators per tile, k in order): the same bits at KT 1 / 2 / 4 / 8 / 16 in
  `attn_score_mm`, but no faster — split, 30,720 blocks, µs per 64-column dispatch: KT 1 53–55, 2 58–61,
  4 216–219 (registers); at 16,384: 35–38 / 35–36 / 133–143. The query reload is not what limits it.
  (2) A round's score beside the previous round's top-k (staged chunks, the score array twice in the idle
  `part` region, no barrier between them): `prefill_stage_same_bits` passes, chunks at 162–246K −0.4 % on
  the mean (−0.8 … +1.0 %, one process each): inside the spread. Both reverted.
- [x] DC5 **The 104,448–131,072 zone pays deep forms early.** The slot cache takes ring bytes (122,880 →
  106,496 cells), so ring forms, the sliced top-k (one more dispatch and barrier per layer) and `attn_promote`
  start at 104,448, though one-pass top-k is exact to 131,072 (`attn/sparse.rs:10-24,107-129`,
  `attn/record.rs:294`); prefill pays the smaller ring and reads no slots. T3b: decode +3.5 % at 110K, prefill
  −1…−2 %. The ring forms also put the cold line 2,048 cells early (`attn.rs:268`, the kernels' `HOT_AHEAD`)
  where decode writes ≤ 4 cells ahead. Bar: prefill or decode at 110–128K ≥ 2 % slower than the shallow form
  (DC1) → top-k form switched at 131,072 on its own; promote only past the first cold block.
  **DC1: at the bar.** Prefill at 108–117K: the shallow form (`KV_SLOTS=0`, ring 122,880) 417–419 ms per
  chunk against 414–420 in the ring form (−0.7 … +0.4 %; ring `pf_attn_pair` +6–9 ms and top-k +2 ms, the
  rest of the GPU time gives it back). Decode, 3-column window: +2.1 % at 110K, +1.8 % at 116K (round +2.2 /
  +1.7 %, pooled 1.9 %): sliced top-k +102 / +97 µs, ring `attn_sparse` +127 / +115, promote +35 / +29,
  while the deep window score (N6) gives back 98 µs the shallow form does not use. The one-pass top-k alone
  is 1.2 % of a round in the 104–131K zone.
  **Taken 2026-12-11 (`bench/results/DC5-20261211/`, 735 s, 0 kernel amdgpu lines): the one-pass top-k up to
  131,072 cells in the ring forms too** (`AttnKernels::topk_one`, set by `tier_before` with the shallow
  rule's hysteresis at 131,072; `TOPK_ONE=0` = the sliced form whenever the ring forms run). The same
  selection, so the same bits: `tier_equals_plain` (its ring of 4,096 at 65536 now runs this form) and
  `shallow_equals_ring` pass; long128k through the endpoint the same text on 12 of 12 requests. Top-k per
  3-column window 303–321 → 207–221 µs, window −1.3 … −1.4 %, round −1.0 … −1.7 % at 110K / 116K / 125K
  (two processes each); long128k round median 8.63–8.74 → 8.53–8.58 ms, +1.6 … +1.8 % tok/s (off / on /
  on2 / off2). Promote only past the first cold block: not built, the ring form starts where cells turn
  cold.
- [x] DC6 **Decode: every window column and every draft scans all pooled keys.** `attn_score` reads 15.9 MB
  per layer and column at 248K (+159 µs from 2 → 3 columns, T4); `ATTN_SCORE_WIN=1` (one read for all
  columns, bit-identical) was never measured at 200K / 248K. Serving always computes 2 drafts
  (`spec/depth.rs:48`), each with the full-context indexer, and since 088b032 3 drafts / 4-column windows
  inside tool calls — a default chosen at 10K, where a column costs least. Bar: `ATTN_SCORE_WIN` window
  −1 % at 200K / 246K (Q6's rule) → endpoint and default when deep; the 4th column ≥ 15 % dearer at 246K than
  at 64K → endpoint A/B `--call-margins` / `--no-call-margins` on a deep tool-call probe.
  **Closed 2026-12-10 by N6 and DC1.** `attn_score_win` is N6's default beyond the shallow limit. The 4th
  column costs +1,428 µs of window at 64K and +1,353 at 246K (−5.2 %; +1,253 … +1,617 in between): not
  dearer when deep, no endpoint A/B.
- [x] DC7 **Decode slot path.** `attn_promote` runs in every deep submission even with nothing cold (31 / 107 /
  124 µs per window at 110K / 200K / 248K); `attn_sparse` reads the slot map and then V per cold cell as a
  dependent chain, twice per block (`kernels/attn_sparse.comp:58-74`), with `AHEAD` = 0, never measured on the
  ring form; FIFO without refresh, miss rate at depth unmeasured (T3b's simulation stops at 126K). Test: DC1
  (`KV_SLOTS` at a fixed ring), DC2's slot promotions on agent text, T3b's `simulate.py` on DC1's decode
  selections at 200K / 246K for 4,096 / 8,192 slots (8,192 does not fit beside the desktop). Bar: promote +
  slot reads ≥ 5 % of a round at 246K, or 8,192 slots halve the misses.
  **DC1: not met on long250k.** `attn_promote` 76–226 µs per window at 200–246K (226 = 2.5 % of a 3-column
  round), the slot path in `attn_sparse` ≈ 170 µs over the shallow form's ≈ 370 (*est.*): ≈ 4.4 %. The slots
  pay: without them the window is +3.8 / +5.0 % at 200K / 246K. Simulated 8,192 slots: misses 14.8 → 7.7 %
  at 205K, 13.2 → 7.7 % at 246K (−48 / −42 %), worth ≈ 50 µs a window (*est.*). The first 64 rounds after a
  prefill run at the warm level: cold slots cost nothing measurable. Open: DC2's promotions on agent text.
  **Closed 2026-12-10 with DC2, no change.** On the replayed session's long answers the trunk caches promote
  120 / 224 / 538 blocks per round at 130K / 200K / 245K and 726 over a 4,096-token answer at 245K (2–3× the
  ≈ 250 per round T3b's rule gives on long250k, *est.*), yet the served round at 245K is 8.96–9.02 ms, as in DC1's profile
  (8.96): no sign that the slot path takes more there.
- [x] DC8 **Form flips on the critical path.** Crossing 104,448, and back at ≤ 100,352, runs `rerecord_all`
  inside `tier_before` (`decode/tier.rs:185-190`) with an eager plain-step re-record; a cut back across the
  band (restore, compaction) flips twice in one request; a handed park / unpark re-records too. Untimed.
  Bar: ≥ 20 ms per flip (DC2's flip timings) → re-record lazily, wider hysteresis.
  **DC1:** a flip at 104,448 inside a prefill chunk takes 0.17–0.49 ms (`pf_trace flip`); windows and drafts
  re-record on first use, +0.4–1.4 ms on the first round after a prefill. Cut-backs across the band, parks
  and unparks are DC2's.
  **Closed 2026-12-10 with DC2, no change:** 7 flips in five servers, 0.16–0.53 ms each, the compaction's cut
  back from 224K to 31K (0.18 ms) and the growth past 104K after it (0.16 ms) included; a park's swap
  (re-recording with it) 9–79 ms, 425 ms only at the first handover of host blocks (DC10).
- [x] DC9 **Checkpoints: few restore points near the end, none at the header.** Prompt every 2,048 tokens,
  prompt end, generation every 256; 24 slots × 66 MB; eviction joins the two smallest gaps and protects only
  this request's pin and the newest (`spec/session.rs:170-186`) — a reply's checkpoints push out prompt
  checkpoints, the previous turn's pin is unprotected. Replayed rule: a change 1K / 10K / 50K before the end
  of a 200K prompt + 2K reply re-reads 11,584 / 11,584 / 54,592 tokens; grown sessions 1.5–12.5K / 12.5–17K /
  53–63K (≈ 3 s per extra 10K at depth). Normal turns lose only the token never fed (57 of 60 in G2c); this
  costs on rewrites (cancel and resend, result clearing, edits). G2c's compaction: system prompt + tools
  unchanged (same hash) end at ≈ 7.4K tokens, the lowest surviving checkpoint was 8,192 → restart at 0,
  30,438 tokens in 7.4 s, ≈ 7K of them avoidable (the next request's restart at 6,144 was Qwen Code
  rewriting its first user message). Test: DC2 (C), (D), resume points against `ckpt_sim.py`. Bar: ≥ 4K extra
  tokens in a case agents hit → keep a checkpoint at the end of the system message and the previous pins.
  **DC2: bar met.** A change 1.1K / 11.0K / 52.8K before the end of a 202K session re-reads 1,905 / 19,340 /
  58,901 tokens (+818 / +8,331 / +6,057 over the change: 2.8 s more at 11K); `ckpt_sim.py` gave 12.5–17K
  for the 10K case of a grown session. The compaction restarted at 8,192 against a divergence at 10,535
  (+2,343; system prompt, tools and task end there). A rewrite after a 512-token reply re-reads 1,696–3,637
  tokens instead of 1: the previous prompt's end checkpoint lost to the reply's (the smallest gap).
  **Built 2026-12-11 (`bench/results/DC9-20261211/`: `sim.py`, `run.sh`; 1,076 s, 0 kernel amdgpu lines).** Rules
  replayed on DC2's session first (`sim.py` reproduces DC2's 799 / 8,334 / 6,095 / 2,343): weighting the
  eviction by distance from the end helps at 11K but loses on the mean of edits 1–120K (5,153 against
  4,952); keeping the ends of the last two prompts and a checkpoint at the end of the system message gives
  4,541 and takes the rewrite and the compaction cases to 0, so that is built: `Session::pin` / `keep`
  (eviction never takes them), `Session::set_header` (the server passes the prompt's second
  `<|im_start|>`; a prompt chunk ends there and its checkpoint is kept). Session gates 9 of 9. Replayed
  (same blocks as DC2): a rewrite after a 512-token reply re-reads **1 token instead of 1,696–3,637**, no
  park, TTFT 15–42 ms instead of 0.71–1.21 s at 65–245K; edits 1.1K / 11K / 52.8K before the end +818 /
  **+5,899** / **+4,674** (DC2: +818 / +8,331 / +6,057). The replayed compaction now restarts at the header
  (4,893: +5,642 tokens; DC2 found 8,192 still there, +2,343, because this replay keeps the task text in
  the compacted prompt) — in G2c's real compaction nothing below 8,192 survived and it restarted at 0.
- [x] DC10 **Shelf / park.** One shelf place for a sequence longer than the ring; its first handover allocates
  2.9 GiB of host blocks (0.5 s, T5); every `cache_prompt: false` request — all bench tools — parks prompts and
  can push a live agent sequence off; a failed park loses the sequence (`spec/resume.rs:74-75`). Bar (DC2 C, D):
  a park that drops a sequence or costs ≥ 0.2 s after the first → keep the spare blocks; benchmarks never
  against the serving instance (route rule).
  **Closed 2026-12-10 with DC2: not met.** 27 parks, none refused or lost; swap 9–79 ms, 425 ms at the first
  handover of host blocks (128K, the blocks allocated). Not in the bar, seen on the way: every
  request that cuts the live sequence back by ≥ 1,024 tokens parks it, and at 128–247K the start then costs
  81–169 ms with the prefix copied back — also when nothing ever resumes the parked sequence (D's
  compaction, B's and A's rewrites).
- [x] DC11 **O(prompt) host work before every first token.** `shortlist_add` loops over the whole prompt, not
  the new tokens, with a linear `dirty.contains` over ≤ 8,192 slots and BAR writes (`spec/generate.rs:42-45`,
  `decode/shortlist.rs:88-113`); the suffix index is rebuilt over the whole prompt and joined before the first
  round (*est.* ≈ 28 ms at 250K). Records hint ≤ 7 ms at 128K. Bar: `pre_ms` or the TTFT floor a(D) (DC2)
  ≥ 10 ms at 250K → only the new tokens, an incremental index.
  **DC2: bar met by the suffix index alone.** `pre_ms.suffix_join` on requests with ≤ 1 new token (rewrites,
  a return from the shelf): 8–10 ms at 65K, 19 ms at 128K, 30–34 ms at 200–247K, 70–75 % of their 41–44 ms
  TTFT; behind a prefill chunk (≥ 40 new tokens) it is 0. `shortlist` ≤ 0.65 ms and a live `resume`
  ≤ 0.3 ms at 250K: the shortlist loop stays. The box: the request's suffix index kept with the session and
  fed only the new tokens.
  **Built 2026-12-11 (`bench/results/DC11-20261211/`, 0 kernel amdgpu lines).** The session keeps the suffix
  index of the last prompt (`Session::index_for` / `keep_index`): marks on the index (`SuffixIndex::mark` /
  `rollback`, an undo log of the overwritten map entries) bring it back exactly to the prompt's state after
  the generation fed it, and to the previous prompt's state for a resent or rewritten turn; a prompt that
  extends it is fed only its new tokens on the host thread as before; anything else is built anew. Unit
  tests: a rolled-back or extended index has the maps of a fresh one. `spec two_turns` passes. Replayed
  (blocks A and B): `pre_ms.suffix_join` 0.0 ms on every request; a turn resent at 65K / 128K / 200K /
  247K gets its first token after **8.8 / 9.1–9.5 / 9.6–9.8 / 9.7–9.8 ms** (DC2: 16.7–18.4 / 28.8–29.0 /
  40.6–42.2 / 41.5–43.8); appends unchanged.
- [x] DC12 **`Fence fallback timer expired on ring comp_1.x`** during deep prefills: the tool-calling set's
  60K case in both runs (20:14:46, 20:26:40, G1) and G2c's coding session (21:14:48, `G2c-20261209/kernel.log`);
  each can be a ≤ 0.5 s stall, never matched to a submission. Test: DC1 / DC2 trace stamps against
  `journalctl -k -o short-monotonic`. Bar: a line inside a request with a gap ≥ 0.4 s → find the submission,
  split it.
  **DC1: not reproduced.** No kernel line in 838 s with two cold 250K prefills, two upward 246K fills and
  three 248K profile passes; no chunk off its neighbours by more than its text explains (the slowest sit at
  the same positions in both requests). DC2's sessions are the next chance.
  **Closed 2026-12-10, not reproduced:** DC2 added five servers (≈ 9 min of deep agent traffic, 1,863 traced
  events) and 13 min of session gates with no kernel line and no marked event. If the line comes back, the servers' `PF_TRACE`
  stamps place it.

---

## SA — Serving audit of 2026-12-10 (outside review of 6f33a69: sessions, images, tokenizer cache)

Five findings, each confirmed in the code, fixed, and run on the card (`bench/results/AUD-20261210/`,
Q8_0 at 65536 for the tests, the server at 131072 with `--mmproj`, desktop 2,167 MiB, no kernel message).
Tests: `crates/engine/tests/session_edge.rs` (card), unit tests in `spec/{session,generate,images}.rs`,
`rejected_request_keeps_the_span_cache` in `server/tests/http.rs`. The existing gates on the fixed tree:
`spec` `cache_prompt_reset` / `slots` / `two_turns` (KV_Q8=1), `tier handed_sessions`, `vit_llm
image_prompt` — all passed.

- [x] SA1 **A request that shares a prefix with a parked conversation took the whole conversation off
  the shelf** (`resume` → `unpark_prefix` freed the cells and checkpoints beyond the prefix). Before, on
  the card: A 11,612 tokens parked, branch B reuses 4,096, the return to A reuses 4,096 of 11,611 and
  decodes 7,515 again (2.63 s). Now a request that leaves the parked sequence before the end of that
  sequence's prompt (and ≥ 1,024 cells before its end) gets the prefix copied (`Decoder::unpark_copy`)
  and the sequence stays: the return reuses 11,611 of 11,611 (prompt 0.016 s, swap 13 ms), also on the
  tiered cache (handed-over A: host → host copy, 5 ms), bit for bit as fresh runs. Through the endpoint
  at 131072: B reused 4,096, A again 11,621 of 11,622 (17.5 ms instead of ≈ 2.5 s), B again 6,743 of
  6,744. Two handed-over sequences cannot both stay (one set of parked host blocks): then as before.
- [x] SA2 **A prompt cancelled inside an image lost everything; the vision tower's use of the prefill
  scratch gave up the live sequence.** `Plan::keep` now keeps the cells up to the cancel also inside an
  image (image cells come from chunks, which leave no MTP catch-up), and `Tower::rows` moves the last
  chunk's hidden row out of the scratch (`Decoder::chunk_row_keep`) instead of `Session::clear`. Card:
  image at cells 1,754–2,343, cancelled at 2,048: the retry reuses 2,048 (the audit's probe: 0), logits
  bit for bit; a tower run in the scratch between cancel and retry (text at 1,024, image at 2,048): the
  same bits. Endpoint: text cancelled, then the text + a new image reuses 5,120; an image prompt
  cancelled and retried reuses 3,072.
- [x] SA3 **A warm image prompt near the context's end stopped the engine thread** (assertion "image cell
  outside a prefill chunk": the last chunk's padding to 64 passed the context from a start that is no
  multiple of 64). Chunks are now cut at a multiple of 64 when the last one would not fit (`chunk_len`);
  a start inside the context's last 63 cells with an image behind it decodes the prompt from 0. Card:
  warm start at 64,004, prompt end 65,480, image at 65,100: 64,004 reused, tokens as a fresh run,
  first-token KL 3.4e-8; start at 65,480 with an image behind: reused 0, decoded whole (22.6 s).
- [x] SA4 **A park that host memory refused had already released older parked conversations.**
  `Session::make_room` now plans its releases (`victims`), asks `Decoder::park_fits` and releases only
  then. Card (`set_park_keep` forces the refusal): the shelf still holds A, which returns whole.
- [x] SA5 **A rejected request replaced the tokenizer's span cache.** `PromptTokens::encode` returns the
  new spans as `Pending`; `chat` commits them after `chat_params` accepted the request, otherwise the old
  cache is put back. Host test: after a rejected 400 the first conversation tokenizes no span again.
- [x] SA6 `timings` carries `parked`, `unparked`, `swap_ms`; `total_ms` of a `cache_prompt: false`
  request includes parking the live sequence (12 ms for 11.6K tokens at 131072).
- [x] SA7 Follow-up run (`summary2.txt`, 141 s, no kernel message): the two image tests on the engine
  **before** the fixes (88c181a; the first run had skipped them, the worktree had no `refs/vision`).
  `image_cancel`: the retry reused 0 with the checkpoint at 1,024 held — SA2 confirmed. `image_near_limit`:
  the warm start at 64,004 got through on the old engine too (one quiet window of 4 cells changed the
  padding and the rest fitted), the start at 65,480 with an image behind it stopped with the assertion
  in `Plan::chunk` — SA3 confirmed for a start inside the context's last 63 cells; further back the old
  code could also run a window over image cells unnoticed, which the cut chunks now rule out.
  `image_near_limit` on the fixed tree with its corrected assertion: passed.

## DF — DFlash2 as a second draft source (user request 2026-12-10)

The user reopened DFlash2 on 2026-12-10 (decisions log) for Unsloth's GGUF drafters of 2026-12-09
(`unsloth/Qwen4-35B-A3B-GGUF`, `MTP/dflash-Qwen4-35B-A3B-{Q4_K_M,Q8_0}.gguf`, conversions of RadixArk's
drafter, Apache-2.0), with two conditions: MTP's gains stay, and every step is measured.
Read first: `bench/DFLASH2-FINDINGS.md` (the experiment of 2026-12-07 lost at 158–207 against 246–268 tok/s;
its code was never committed), C5 (a window column past 4 ≈ 2.0 ms; 8 columns ≈ 18.5 ms), Z1–Z6.

The arithmetic that shapes the section: MTP runs at ≈ 0.30–0.36 tokens/ms. A fixed 8-column window needs
≈ 6 committed tokens per round to tie; published acceptance on this model is 2.7–3.4 mixed, 3–5 code,
> 7 structured, ≈ 1.6 prose. So DFlash2 is a per-round choice with an adaptive verify width, never a
replacement: an extra column pays when its acceptance probability is above ≈ 2.0 ms × the current rate
(≈ 0.6–0.7). The accept rule does not change (Rules), so the text stays seed-identical with any source.
Drafter (RadixArk config): 5 layers, width 2048, FFN 6144, 16 query / 2 K/V heads of 128, causal, window
2048, block 8 (anchor + 7), features = the inputs of target layers 20/24/28/32/36 written into the
drafter's K/V, two-tap convolutions around attention and FFN, top-16 path selector of rank 256; embedding
and LM head are the target's.

- [x] DF0 `host` Files and header. Both GGUFs under `~/Downloads/Qwen4-35B-A3B-dflash2-unsloth/` with
  SHA-256, licence and notice; header dump with `tools/ggufdump.py` into `research/`; tensor list with
  formats against what the mat-vec kernels cover (F32, BF16, Q8_0, Q4_K, Q5_K, Q6_K).
  **Done 2026-12-10.** Q4_K_M 240,357,440 bytes, SHA-256 `6105d544…b8b4ca`; Q8_0 431,124,544 bytes,
  `641fb784…40546c`; the notice names RadixArk revision `162f0a55…` (the sidecar in `refs/dflash2/`),
  "converted to GGUF and quantized; not otherwise modified". Headers:
  `research/gguf-header-dflash2-{q4_k_m,q8_0}.txt`. Arch `dflash`, 81 tensors, the same shapes in both
  files: 32 F32 (norms, convolution bases) and 49 matrices — Q4_K_M: 45 Q4_K + 4 Q6_K (`attn_v` and
  `ffn_down` of blocks 2 and 4); Q8_0: 49 Q8_0. Every format has a mat-vec kernel. Metadata as expected:
  block 8, causal, sliding window 2048 on all 5 layers, target layers [20, 24, 28, 32, 36], convolution
  kernel 2 / group 16, selector rank 256 / top 16, RoPE base 1e7 over 128 dimensions, RMS ε 1e-6,
  logit scale 1, mask token 248077, no embedding and no head. `fc` is [10240, 2048] (5 × the target's
  2048); the selector tables are [256, 248320], one Q4_K super-block per token row.
- [x] DF1 `host` Loader and CPU reference. `crates/model`: `DraftConfig` and typed views of the second GGUF
  (`Config::from_gguf` stays `qwen4exp` only). CPU forward: `fc` + norm, K/V injection per layer, block
  forward `[anchor, MASK×7]` with both convolution sides, final norm, target LM head, top-16, selector
  scores, greedy walk. Algorithm from `~/llama.cpp-qwen4/src/models/{dflash,dflash2}.cpp` and
  `common/speculative.cpp` (MIT, attributed). Bar: features, logits and the chosen path match a dump target
  added to `~/llama.cpp-qwen4` on fixed inputs.
  **Done 2026-12-10.** `model::draft` (`DraftConfig` refuses any other shape, `DraftWeights`),
  `gguf::locate::dflash` (`AMD_DFLASH`), `reference::dflash` (`Dflash::{inject, block}`, `Lattice::walk`
  with the selector probability per proposal), taps in the target reference (`Trace::taps`),
  `tools/tensor-dump/dflash-dump` (public API of the CPU reference build, nothing added to that tree),
  `cargo test -p reference --release --test dflash` (34 s). Two prompts × two rounds × both files:
  - tap definition (stream mean of llama.cpp's `l_last-(N-1)` = its feature rows): 0.0; the reference's
    free-running taps are 1.3e-1 … 1.5e-1 from llama.cpp's (its Q8 activation rounding over 20–36 layers);
  - A, emulation + every layer forced from llama.cpp's `l_out`: injected K/V ≤ 9.4e-5, 68 block tensors
    worst 3.1e-3 … 5.7e-3 (Q8_0) and 9.5e-3 … 1.6e-2 (Q4_K_M), always an `ffn_out` (one flipped rounding
    step of the emulation; rows whose inputs agree to 1e-7 leave every stage at 1e-7), the 1,792 pair
    scores of a block within 5.7e-6, all 16 candidates of every row, the path equal 8 of 8;
  - C, f32 free-running: logits 2.5e-2 … 5.6e-2, 1–6 of 112 candidates differ, the path equal 8 of 8.
  Found on the way: llama.cpp keeps the drafter's windowed K/V in fp16 whatever type is asked for
  (attention 2.9e-4 off without that, 8.7e-6 with it); the convolution's row 0 reads zeros before the
  block, not the last verified token; block row i ≥ 1 is the i-th token after the anchor.
  Selector probabilities along the eight paths: first three proposals 0.83–1.00, rows 4–7 0.34–0.99.
  `./check.sh` passes.
- [x] DF2 `card` GPU drafter, parity only. Taps (mean of the 4 hyper-connection streams at the 5 layers)
  from step, window and prefill into a 2048-position ring; injection as a lazy batched catch-up (the MTP
  cache's pattern), so a round without DFlash2 pays only the tap copy. One command buffer per draft;
  existing mat-vecs at `NCOL` 8, the shortlist head and the margin sampler; new kernels only for the
  convolution mix, attention over ring + block, top-16 and selector scores; the walk on the host from one
  readback. Bar: logits and path equal DF1's reference; `./check.sh`.
  **Not built (2026-12-10): closed by DF3**, which measured acceptance with the CPU reference on engine
  taps instead and found no policy worth a GPU drafter.
- [x] DF3 `card` Shadow measurement — decides whether the section goes on. Serving stays MTP; the drafter
  runs beside it and its 7 proposals with selector probabilities go to `--round-log`. Offline replay
  against the committed stream: acceptance-length histogram per workload (copy, long, reason, 80K, 128K,
  qwen-toolcall, qwen-patch) and region, calibration of the selector probability, Q4_K_M against Q8_0,
  draft cost per kernel. With C5's column costs: projected tokens/ms per policy. **If no policy projects
  above MTP on any workload class, the section ends here with a second part in the findings file.**
  **Done 2026-12-10, and the section ends here** (`bench/results/DF3-20261210/`,
  `bench/DFLASH2-FINDINGS.md` second part). Done without a GPU drafter: `examples/dflash_taps` (card run
  19:31–19:37 from the desktop on the user's word for this session, 0 kernel amdgpu lines; plain steps
  with `Decoder::snapshots`, stream mean of the residual after layers 19/23/27/31/35) → `examples/
  dflash_replay` (CPU reference drafter at every generated position) → `tools/dflash-project.py` with
  Z6's round logs (the same text: lengths and seeds agree).
  - Engine taps against the CPU target reference over 32 positions: 5.6e-3 … 1.6e-2 (copy), 2.6e-2 …
    4.8e-2 (reason).
  - Leading proposals confirmed of 7 (Q4_K_M; Q8_0 +0 … 0.1): copy 1.99, reason 1.73, long 1.24, long80k
    1.28, long128k 1.15, qwen-toolcall 0.84 (0.59 inside calls), qwen-patch 1.07 (0.35 inside calls).
    llama.cpp's CPU drafter on its own features of the same text: 1.80 / 1.30 against 1.80 / 1.35.
  - Selector probability → confirmed: 0.5–0.6 41 %, 0.7–0.8 57 %, 0.8–0.9 69 %, 0.9–0.95 82 %, 0.95–0.99
    90 %, ≥ 0.99 97 %.
  - Costs today (Z6 logs): window 5.5 / 6.4 / 7.0 / 8.6 ms at 1–4 columns, MTP draft 0.77 ms, host 0.02.
  - Projection, tok/s (copy / reason / long / qwen-toolcall / qwen-patch), MTP 297 / 301 / 298 / 371 / 320:
    DFlash2 every round at a 1.2 ms draft ≤ 250 / 255 / 221 / 181 / 179; region gate: no region goes to
    DFlash2; draft first, then choose from the probabilities: 301 / 299 / 280 / 340 / 294 at 1.2 ms,
    314 / 312 / 293 / 354 / 307 at 0.8 ms, 270 / 265 / 248 / 306 / 265 at the 2.35 ms measured on
    2026-12-07; hindsight bound 346 / 347 / 329 / 388 / 344. A column at 1.0 ms instead of 2.0: 0–2 %.
  So a gain needs a draft ≤ 0.8 ms (MTP's two drafts: 0.77) and then is +4–6 % on copy / reason with −2 …
  −5 % on long and both tool-call workloads. Not above MTP on any workload class at a draft cost the
  kernels could reach → DF4–DF7 void.
- [x] DF4 (void, DF3) `card` Draft cost, target ≤ 1.2 ms (2.35 on 2026-12-07): quantised weights, shortlist head, fused
  convolution + norm, batched injection, one submission. One line per change: ms before / after, parity.
- [x] DF5 (void, DF3) `card` Windows up to 8 columns: `MAX_COLS`, the step-buffer layout, `cmd_win` / `cmd_winq`, the
  1..=4 assert. Bar: `window_vs_steps` and `mv_cols` bit-exact at 5–8 columns; measured ms per column;
  widths ≤ 4 cost what they cost today.
- [x] DF6 (void, DF3) `host` `card` Scheduler. `DraftSource::Dflash2`, a `spec::Config` field, `--dflash FILE`,
  `--dflash-policy off|auto|always`. Per round: suffix proposal, else MTP, else DFlash2 where the controller
  (region, running acceptance per source, DF3's thresholds) projects more tokens/ms; verify width = the
  prefix above the probability floor; the unverified tail of a fully accepted block is reused without a new
  draft. Round log, `/metrics` and `timings` name the source. CPU test: seed-identical sampling with the
  new source.
- [x] DF7 (void, DF3) `console` `card` Gates and benchmark. `spec_equals_plain` with the new source, `greedy_vs_reference`;
  `tools/bench-b7.sh` with policy off / auto / always against the engine's own last run, plus qwen-toolcall
  and qwen-patch; VRAM at 131072 and 262144 (Q4_K_M ≈ 250 MiB + ring against 360–420 MiB free at 262144;
  if the load is refused there the route keeps MTP only). **`auto` becomes the default only if it is ≥ MTP
  on every workload**; otherwise it stays a flag and the findings file says where it wins.
- [x] DF9 `card` Serving is what it was (user request after DF3: no drafter in VRAM, MTP as before, a quick
  speed check, then commit and publish). **Done 2026-12-10** (`bench/results/DF9-20261210/`, 20:42–20:43, 0
  kernel amdgpu lines): the engine and the server contain no reference to the drafter (only `model`,
  `reference`, `gguf::locate` and two examples do), the server's memory table is identical line for line
  to Z6's (weights 19,221.9 MiB, listed 21,198.5 MiB). Two servers of the serving configuration against
  Z6's three of the same afternoon, 5 seeds, warm, the same text on every request: copy 297.4 → 297.9,
  long 296.9 → 297.1, reason 300.0 → 300.2, qwen-toolcall 375.4 → 372.3 (369.2 and 375.5: the first
  server read 1.7 % low, the second as before), qwen-patch 332.4 → 332.2; mean −0.11 %.
- [x] DF8 Not built: MTP's first token as a second anchor for DFlash2 (DMTP, arXiv 2611.37561) needs
  retrained drafter weights. Note only, revisit if such weights are published for this model.

---

## L — Loose ends (before any speed work)

- [x] L1 `card` **GPU gates for a316a66** — no GPU run of that commit is on record. Shared expert unpack:
  `--test matvec mv_cols`, `--test moe moe_cols` + `moe_vs_reference`, `--test window window_vs_steps`;
  prefill scratch aliasing (`ys` = `x16p` | `x16p_lo`): `--test prefill prefill_vs_steps`, `prefill_pad`,
  `prefill_layers`, `prefill_mtp`; cache changes (park budget, `unpark_prefix`, cancel in the prompt,
  `cache_prompt: false`): `--test spec slots`, `two_turns`; then e2e `greedy_vs_reference`. Each on F16 and
  with `KV_Q8=1`, one process at a time with a VRAM wait. (old 8.4 "keep state when cancelled inside the
  prompt": the code is there, this run closes it.)
  **Done 2026-12-07 (01:55–02:21, from the desktop at level `auto`, 0 kernel GPU events; logs in
  `bench/results/L1-20261207/`).** The first run failed: `mv_cols` on `ffn_down_exps` — a shared expert's
  second and later columns were ≈ 1 ulp off the 1-column kernel on 75 % of the rows (max |d| 2.2e-7), i.e.
  the window was not bit-identical to plain steps since a316a66. Cause: the compiler contracted the products
  differently behind the `c < hits` branches. Fix: `precise` on the three sums of `mvr_q4_k.comp` (routed
  down 7.49 against 7.51 µs per layer; the 1-column output changes in the last bit too). `mvr_iq4_xs` was
  and is bit-identical. `mv_cols` now names the slots that differ instead of dumping both buffers.
  After the fix, F16 and `KV_Q8=1` alike: `mv_cols`, `moe_cols` bit-identical; `moe_vs_reference` 614 cases,
  out 5.5e-7; `window_vs_steps` 0 of 2,400 positions differ (window 5.65 / 6.98 / 8.23 / 10.04 ms for
  1 … 4 columns); `prefill_vs_steps` F16 KL mean 4.1e-4, top-1 127/128 (Q8_0 reported only: 6.1e-3,
  123/128); `prefill_pad` 0 of 330 differ; `prefill_layers` (scratch 518.5 MiB), `prefill_mtp` 138/144 pass;
  `slots` and `two_turns` 0 logits differing, drafts equal; `greedy_vs_reference` F16 768/768, worst KL 1.0e-3.
  `greedy_vs_reference` with `KV_Q8=1` is not a gate: it compares the Q8_0 cache with the F16 oracle and
  reported reason 242 + 13 near-ties + **1 "wrong"** (oracle margin 1.20), copy 256, code 255 + 1; the control
  build of f6f9fe1 on Q8_0 has the same error level (reason 245 + 11 near-ties with margins up to 0.44,
  logits rel-L2 median 7.3e-2 against 7.0e-2 now, worst KL 1.2e-1 against 1.1e-1) on a different greedy
  path. The Q8_0 quality gate is `q91b`; its `eq8` dumps predate a316a66 and this fix → rerun them in B7.
- [x] L2 `host` → `card` Cancel in the middle of a prompt: the only test cancels right after a restored
  checkpoint (`tests/spec.rs:714`). Add: cancel between two chunks of a fresh prompt, retry resumes at the
  last finished chunk, first-token logits bit-identical to a fresh run. (Report §1)
  **Done 2026-12-07:** part 2 of `--test spec slots` cancels a fresh 2,475-token prompt by timer after its
  first and after its second chunk (20 % / 60 % of the prompt time), depth 0 and 1, F16 and `KV_Q8=1`: the
  retry reuses 1,024 / 2,048 tokens without a restore (first token after 0.65 / 0.24 s, fresh 1.03 s), first
  logits 0 differing, tokens and drafts equal in all 8 cases. Logs: `bench/results/L2-20261207/`.
- [x] L3 `console` `SPEC_MODES=penalties tools/console-repro.sh` (repeat 1.1, frequency 0.2, presence 1.5:
  sampled spec = plain, with forced rejections). Also record draft acceptance under presence 1.5 — the
  non-thinking default; the drafts are greedy and know no penalty. (old 8.2)
  **Done 2026-12-07 02:49, from the desktop on the user's decision (`--desktop`, 1 run, level `auto`): passed,
  0 kernel GPU events** (`bench/results/console-repro-20261207-024906/`). Sampled spec = plain at depth
  1 / 2 / 3, each also with forced rejections, on reason and copy (192 tokens). Draft 1 accepted under
  the penalties **67 % / 68 %** (77/115, 78/114; 81 % without them), draft 2 26/63 and 28/65, draft 3
  8/24 and 8/25; tokens per round 1.67 / 1.88 / 1.92 (reason) and 1.68 / 1.96 / 2.00 (copy); depth 1 is
  the fastest here (213 tok/s against 189–195 at depth 2, in-process, short run). With L4 this closes
  old 8.2. The penalty costs about 13 points of acceptance → input for S2 / S3 (margins under penalties).
  This is desktop run 5 of this test: 3 resets, 2 passes (L10 unchanged).
- [x] L4 `host` `continuation_equals_llama_server`: start the CPU reference server on :8799
  (`TODO-history.md`, end of Phase 2) and run the 16 requests. Then old 8.2 is closed. (old 8.2)
  **Done 2026-12-07:** 14 of 16 equal at first; the 2 others were an assistant message without a `content`
  key (reasoning only), which llama-server refuses ("Assistant message must contain either 'content' or
  'tool_calls'!") and we continued. `prepare` now refuses it too, and a non-assistant message without
  `content`; `"content": ""` or `null` with reasoning gives the same prompt on both. The test has 20
  requests now (13 prompts, 7 refusals), 0 different; `-p server` 15 / 15. Old 8.2 still waits for L3.
- [x] L5 `host` Tool calls streamed incrementally: today a call is held back until `</tool_call>`, so a long
  `write_file` shows nothing until it ends (`server/src/text.rs`). Name and `index` first, argument deltas
  as they arrive; a call cut by the length limit must still end as content. (old 8.3)
  **Done 2026-12-07 (no GPU):** `server/src/text/call.rs` reads a call as it arrives when the request
  streams (`TextStream::incremental`); other requests keep the whole-call path (`text/tools.rs`). First
  fragment: `index`, `id`, name, `"{"`; then the text of the arguments — a value the schema types as a
  string is streamed escaped (held back: one newline and what may still become `</parameter>`), any other
  value goes out when it has ended. The pieces add up to the whole-call result for every split size
  (6 bodies). **Deviation from the box:** a call cut by the length limit ends as content only while its
  name is not out; after that the fragments cannot be taken back, so it stays an unfinished call (its
  arguments are no complete JSON, `finish_reason` "length"), and text between the elements that is not
  in the format is skipped instead of turning the call into content. `-p server`: 11 unit + 15 HTTP tests.
  Not yet seen by Qwen Code itself (its parser collects fragments by `index`; read, not run) → G2.
- [x] L6 `card` Run what 8.5 never exercised: `--idle-unload` (card free afterwards, next request reloads),
  a real refused load → 503 (card busy), and a desktop that grows after the load (the 1 GiB reserve is
  checked at load only). (old 8.5)
  **Done 2026-12-07 02:53 (two servers on :8095 / :8096 beside the desktop, router down, 0 kernel GPU
  events; `bench/results/L6-20261207/`).** `--idle-unload 15`: 21 s after a request `model_loaded` 0 and
  VRAM back at 1,462 MiB (23,306 loaded); the next request reloads in 1.58 s (first load 2.15 s). Refused
  load: a second server asked while the first held the card answers **503** "cannot load: heap Device: need
  20.097 GiB, only 1.062 GiB free in the budget", allocates nothing, and the same process loads (1.97 s)
  once the card is free. Growth after the load: `vram_probe 16 40 128` took 2 GiB next to the loaded engine;
  1.125 GiB fitted, the rest of **its** buffers went to GTT (+0.9 GiB), the engine kept its VRAM and its
  speed (281 tok/s before, 272 / 282 with the hog, 278 after; no hang). So a newcomer pays, not the
  engine — for a compute client; a compositor that grows was not provoked. Found on the way → L12.
- [x] L7 `sudo` systemd user unit for the server with `LimitMEMLOCK=infinity` (+ `DefaultLimitMEMLOCK` in
  `/etc/systemd/user.conf.d/`), then `mlock` the n-gram table so memory pressure cannot evict it (cold rows
  cost 0.4–1.0 ms per token). While there: cold-cache load time (`drop_caches`). (old 0.8, 8.7)
  **2026-12-07, half done:** the user installed `/etc/systemd/system/user@.service.d/memlock.conf`
  (`LimitMEMLOCK=infinity`) and `/etc/systemd/user.conf.d/memlock.conf` (`DefaultLimitMEMLOCK=infinity`);
  they apply after the next reboot / full logout (`ulimit -Hl` is still 8192). No new unit is needed: the
  server is a child of `llama-swap.service` and inherits the default. Code: `gguf::Model::lock` / `unlock`
  (`mlock` of the table's shard), taken by the engine worker on its own thread when the model is loaded and
  given back on unload (`--idle-unload`, `llm down`); without the limit it logs "n-gram table not locked"
  and goes on. Built, host tests pass, **not run yet. Open after the reboot:** `ulimit -Hl` = unlimited →
  one request → the "locked in RAM" line and `VmLck` ≈ 11 GB in `/proc/<pid>/status`, back to 0 after the
  unload; then the cold-cache load time (`! sudo sh -c 'sync; echo 3 > /proc/sys/vm/drop_caches'`).
  **Done 2026-12-07 11:56–11:59 (after the reboot, from the desktop on the user's decision, 0 kernel GPU
  events; `bench/results/L7-20261207/`).** The login shell on tty1 still shows `ulimit -Hl` 8192 (PAM, not
  systemd); the user manager, `llama-swap` and its children have `LimitMEMLOCK` unlimited. Route `amd-engine`
  through `llm up`: "n-gram table locked in RAM after 0.2 s", `VmLck` 11,250,256 kB. **Cold-cache load: 37.89 s**
  (first request after the reboot, page cache 2 GiB of 61, so no `drop_caches` was needed; warm 1.45–1.56 s).
  `--idle-unload 15` on :8095 (`systemd-run --user`, inherits the limit): `VmLck` 0 kB and VRAM back at
  1.86 GB after the idle unload, the next request reloads (1.45 s) and locks again (11,250,256 kB).
  Seen on the way: llama-swap's preload logged `failed to preload model amd-engine: status 404` at `llm up`.
  The preload sends `GET /` after `/health` (captured with a dummy upstream); the server now answers `/` like
  `/health` (`api.rs`, checked in `tests/http.rs`; a test router with the real binary preloads without the
  error). As designed, the preload only starts the process; the first chat request loads the model.
- [x] L8 `host` Benchmark hygiene: reset the shortlist ring per request or report warm reuse as its own
  condition (it survives `Decoder::reset()`); `--profile 0` when `--spec` is set; time to first token and
  total request time in the default bench TSV and in the server's `timings`. (old A9)
  **Done 2026-12-07:** `Decoder::shortlist_clear_ring` (free slots repeat
  slot 0 and are gathered again before the next draft); `bench` empties the ring before every request and
  session, `--warm-ring` keeps it, the TSV header says which; `--profile` defaults to 0 with `--spec`; the
  default TSV ends in `ttft_s`, `total_s`; the server's `timings` have `ttft_ms` and `total_ms` (prompt +
  generation, without queue and load). `-p server` tests pass. On the card (`bench/results/L8-20261207/`,
  131072 Q8_0, depth 2 without margins, level `auto`, 3 seeds × 256 tokens, desktop in use): cold and warm
  ring give the same `tok_hash`, rounds and accepted drafts for every seed (copy 140 / 143 / 139 of 231 /
  225 / 232, reason 154 / 138 / 136) and the same speed (copy 242.2 against 242.0 median, reason 239.0
  against 238.9) — on these prompts the ring's history does not matter; `ttft_s` copy 0.594, reason 0.225.
- [x] L9 `host` `tests/memory.rs`: size the Q8_0 serving layout from `AttnCache::bytes(ctx, true)` and the real
  prefill scratch instead of hand-computed F16 figures; fix its header. (old A8 remainder)
  **Done 2026-12-07:** the plan takes `AttnCache::bytes(ctx, q8)` and the new
  `Decoder::prefill_plan_bytes(ctx)` (the scratch layout without the allocation; 518.5 MiB = what
  `prefill_layers` reported from the card in L1). `--test memory plan_sizes` prints it without the GPU:
  serving 2.162 GiB per sequence (caches 1,584.0 MiB, scratch 518.5), parity 2.034 GiB (1,452.0 MiB).
  `full_footprint` rerun on the card with L6: serving 0.847 GiB free in the budget, parity 0.972 GiB,
  margin met, GTT +0 MiB.
- [x] L10 `console` (**parked by the user, 2026-12-07: not pursued now, kept in mind → section X**) GPU resets of `spec_equals_plain` next to the desktop (3 of 4 desktop runs, 0 of 2 console
  runs): `tools/console-repro.sh --gfx`, then the narrowing steps 2–5 in `TODO-history.md` (end of Phase 7).
  `sudo systemctl enable --now ~/AMD-Engine/tools/devcoredump-saver.service` first. User's decision whether
  to pursue; until then that test stays console-only. Related: Resizable BAR in the UEFI would lift the
  1 GiB host-visible heap.
- [x] L11 `host` `logprobs`, `/v1/completions`, `/props` — only if the Qwen Code session (G2) asks for them.
  G2's first session (2026-12-08, read-only task) did not: its 125 logged requests are 124 ×
  `/v1/chat/completions` and 1 × `/v1/models` (`bench/results/G2-20261208/requests.jsonl`). Stays open
  until G2's session with edits and shell commands has run; nothing to build before that.
  **Closed 2026-12-09, nothing built:** that session (G2, `bench/results/G2c-20261209/requests.jsonl`,
  Qwen Code 0.29.5 in `--approval-mode yolo`, edits, shell commands, one compaction) sent 61 ×
  `/v1/chat/completions` and 1 × `/v1/models`, no `logprobs` field. Reopen when a client asks.
- [x] L12 `host` → `card` The allocation guard of `Gpu::buffer` (`DEVICE_KEEP`) does not stop an overcommit:
  radv's budget rises with the process's own use and its "free" never fell below 0.82 GiB while the probe of
  L6 put 0.9 GiB into GTT (`bench/results/L6-20261207/hog.log`: VRAM stuck at 23.886 GiB, budget 1.06 →
  2.99 GiB). The check at load is right (1.062 GiB free reported, ≈ 1.1 real), so serving is covered; a
  process that keeps allocating is not. Take the bound from `mem_info_vram_total − mem_info_vram_used`
  (minus the visible window) next to the budget, and let `vram_probe` show the refusal.
  **Done 2026-12-07 12:03 (from the desktop on the user's decision, 0 kernel GPU events;
  `bench/results/L12-20261207/`).** `Gpu` finds its sysfs node through `VK_EXT_pci_bus_info`;
  `Gpu::vram_invisible_free()` = (vram_total − vis_total) − (vram_used − vis_used), and `budget(Device)` is
  capped at our usage + that. At load both agree (21.92 GiB free each, desktop at 1.75 GiB, 0.69 visible).
  L6's scenario again: engine loaded (1.58 s, cap passed; VRAM 23,650 MiB), `vram_probe 16 30 128` beside
  it: 3 × 128 MiB fit, the 4th is **refused** ("need 0.375 GiB, only 0.338 GiB free"); GTT stayed at
  0.144 GiB (L6: +0.9 GiB). Requests before / with / after the probe all served (193–204 tok/s, short
  stops at level `auto`, not a speed measurement). The visible window's use rose 700 → 845 MiB during the
  probe (desktop or kernel placement, not told apart). `--test device` (gpu) with the cap not rerun.

- [x] L13 `card` Cold load: read the weights with file reads on 4 streams straight into the staging buffers
  instead of copying from the mapping (`gguf::Model::read_at`, `Staging::upload_with`; `LOAD_MMAP=1` = the
  old path). From `research/06-below-the-engine-audit.md`.
  **Done 2026-12-08 21:20–21:40 (`bench/results/A1-20261208/`, desktop, level `high`, `kernel.log` empty).**
  Both shards dropped from the page cache before each cold load. Upload of 19.097 GiB, cold: 6.76 / 6.79 s
  (3.03 GB/s) → **4.33 / 4.33 s (4.74 GB/s)**; warm 1.72 / 1.66 s → 1.45 / 1.43 s (11.9–12.3 → 14.1–14.4 GB/s).
  Server "model loaded in", cold: 6.78 / 6.80 s → **4.35 / 4.35 s**; warm 1.65 → 1.47 s. Hash gate of all
  911 tensors on the card passes on both paths; `greedy_vs_reference` passes. Host only (`gguf` example
  `cold_read`): drive 6.3–6.7 GB/s direct, mapping 3.55 GB/s, 4 streams 5.86 GB/s. L7's 37.89 s after a
  reboot is not reproduced by a cold page cache alone (6.8 s with the old path): the rest of it was not
  the disk read. `tools/bench-b7.sh`, `bench-prefill.sh` and `console-prefill.sh` now hold an idle / sleep
  inhibitor (the desktop's idle daemon suspends after 30 idle minutes).

## B — Baseline and instrumentation (guide pp. 2–3, P0)

Nothing below this section counts as a gain unless it is measured against B7.

- [x] B1 `host` Results as JSONL with an environment block written by the runner, not by hand: git commit +
  dirty flag (exists), size + SHA-256 of both GGUF shards (cached by size and mtime), chat-template hash,
  kernel / Mesa / `linux-firmware` versions, power level (exists), CPU governor and EPP, context, KV format,
  sampling, seed list, speculation mode, VRAM and GTT before / after. For `examples/bench.rs` and for an
  endpoint runner inside the repo (today `~/Tiel/bench_request.py`; its rows carry no metadata).
  **Done 2026-12-07 (no GPU):** new crate `crates/benchrun`. `Jsonl::create` writes the block as line 1
  (`"type": "env"`), rows follow as they are measured (flushed per line), `end()` closes with VRAM / GTT,
  wall time and the summary. Block: argv, commit + dirty flag + dirty files, both shards' size + SHA-256
  (cache `~/.cache/amd-engine/sha256.json` by path, size, mtime; 513d029c… / 419b9385…, as in the route's
  notes), chat-template SHA-256 (50383841…), kernel, `pacman -Q` of linux / mesa / vulkan-radeon /
  linux-firmware(-amdgpu), VBIOS, PCI address, CPU driver / governor / EPP (one value or the distinct
  ones), VRAM / visible / GTT and power level (card found by vendor + VRAM size, not `card1`), and `run`.
  `examples/bench.rs` writes the JSONL beside its TSV (all three modes; `run` = ctx, KV, depth, margins,
  shortlist, ring, prefill mode, sampling, seeds, VRAM / GTT before and after the load, dispatches).
  `bench-endpoint` replaces `~/Tiel/bench_request.py` + its loop (same body, warm-up, copy / long /
  reason × seeds 1–5) for any route; it puts the server's `/v1/models` entry into `run.server` (through
  `/upstream/<model>/` on llama-swap), and the engine server now reports `meta.engine` there: KV format,
  depth, margins, shortlist, idle unload, binary path + mtime. `bench-env` prints the block alone (14 s
  for the first hash from the page cache, instant after). Checked against a mock endpoint (request
  body identical to the script's; 8 lines: env, 6 rows, end); **not yet run on the card** — the
  first real use is B7.
- [x] B2 `host` Statistics: median, p10 / p90 of tok/s and of the per-round latency next to min / max; rates
  count committed tokens only (check the server's `predicted_per_second` against that definition).
  **Done 2026-12-07 (no GPU):** `spec::Stats::round_s` = wall time of every round (draft + window) or plain
  step of the generation. The server's `timings` gain `rounds` and `round_ms` {min, p10, median, p90, max};
  `benchrun::spread` gives n / min / p10 / median / p90 / max (linear between ranks as numpy, unit-tested;
  the server uses the same definition). `examples/bench.rs`: per row the request's round spread; per
  prompt tok/s over the seeds and the round latency pooled over all rounds (console, TSV comment, JSONL
  `end`). `bench-endpoint`: tok/s spread and the median over requests of each one's round p10 / median /
  p90 (checked on a mock). **Rate definition checked:** the server's `predicted_per_second` =
  `tokens.len() / gen_s` — committed tokens only (rejected drafts never enter the sequence; the
  end-of-generation token counts), clock from the first round on; `--spec` in `bench.rs` is the same.
  llama-server counts the same tokens but starts its clock after the first (≈ 0.2 % in its favour at
  512 tokens); `bench.rs` without `--spec` follows llama.cpp (first token's step excluded).
  The median of an even count is now the mean of the two middle values (5 seeds: unchanged).
- [x] B3 `host` Workloads besides copy / long / reason: (a) real Qwen Code requests — one tool-call turn, one
  patch-generation turn — saved as replayable request JSON under `bench/workloads/` (capture them in G2 or
  from the server log); (b) prompts at populated depth 1K, 16K, 64K (`long80k`) and near 128K with room to
  generate. Reserved capacity is not context length.
  **Done 2026-12-07 (no GPU; `bench/workloads/README.md`).** (a) Captured before G2, without the model:
  `tools/capture-qwen-workloads.sh` runs Qwen Code 0.29.5 headless (`--approval-mode yolo`, the user's
  `~/.qwen` setup) against `tools/workload-capture.py`, a mock endpoint that records every request and
  answers the main turns from a script (run the tests, read the file, edit, rerun, summary) on a small
  Python project with one planted bug; Qwen Code ran the tools for real. Kept: `qwen-toolcall` (turn 1,
  10,542 prompt tokens), `qwen-patch` (turn 3, file and test output in the history, 12,557) and
  `qwen-memory` (8,413): **Qwen Code starts a managed-memory subagent after every answer, a sixth request
  with thinking on and its own system prompt** — for G2, a side query that leaves the live sequence on
  every turn. (Its provider entry's `baseUrl` beats `--openai-base-url`; a project `.qwen/settings.json`
  redirects it.) Recapture is identical apart from a workdir hash (±1 token). (b) `long128k`
  (`tools/build-long128k.py`: llama.cpp memory / KV cache / context source at 7466702 via `git show`, cut to
  127,998 rendered tokens, 3,074 of room at 131072); 1K / 16K / 64K are `copy` 1,307, `long` 19,505
  (instead of a new 16K file: the llama.cpp baseline has it) and `long80k` 65,291. `bench-endpoint
  --prompts` finds names in `bench/workloads/` (`.json` = replay with the protocol's sampling over it,
  `stream` dropped; `.txt` = one user message) before `~/Tiel/prompts/`, and records path, size and SHA-256
  of each in `run.workloads` (checked against the mock). `--test http bench_workloads`: the server takes
  all four at 131072 with the full 512 tokens of room. Not yet run on the card → B7.
- [x] B4 `host` Per-round host timeline in `spec::Stats`: PLE gather, step-buffer write, submit, wait, readback
  and compare, commit bookkeeping, stream enqueue (server). Today only draft / trunk / PLE wall time.
  **Done 2026-12-07 (code host-only; one card check from the desktop on the user's decision, level `auto`,
  0 kernel GPU events; `bench/results/B4-20261207/`).** `gpu::HostClock` (submit = fence + `vkQueueSubmit`,
  wait = fence spin, timestamp readback, runs; cumulative in `Gpu::run`), `decode::HostTimes` (step-buffer
  writes, shortlist syncs, sampler readback), and `spec::Timeline` in `Stats::host`: a `Probe` around every
  draft / trunk call books its wall time completely, the loop times PLE, params, compare, commit, stream
  (`on_tokens`, the server's enqueue), checkpoints; `other` = the rest (0.2–0.3 µs per round). Reported as
  µs per round in `bench.rs` (JSONL `host_us`, console, TSV comment), the server's `timings.host_us` and
  `bench-endpoint`'s summary. `bench.rs --no-span` runs without GPU timestamps, as the server does.
  **Numbers** (131072 Q8_0, depth 2 without margins, 3 seeds × 256, copy / reason, `--no-span`,
  `--no-prefill` because the desktop had grown to 2.1 GiB and the L12 guard refused the 812 MiB prefill
  scratch): round 9,295 / 9,194 µs = trunk wait 8,368 / 8,286 + draft wait 802 / 798 + **host 125 / 110
  (1.3 %)**: readback **60.6**, PLE 40.0 / 25.3, submit 21.2 (2 × ≈ 10.5), write 1.4, sync 0.6–0.8, params,
  compare, commit 0.1–0.2 each. GPU spans cost ≈ 50 µs per round of wait (span run: draft wait +25, trunk
  wait +27), their readback 0.3 µs. The host's wait exceeds the GPU's own span by ≈ 55 µs per round
  (≈ 27 µs per submission: launch and fence notice). Exactness: `tok_hash`, rounds and accepted drafts equal
  to a control build of 0f57174 with the same flags on all 6 requests; tok/s within noise (median copy
  230.1 control, 231.1 / 232.1 new; reason 250.6, 254.4 / 255.0). The readback finding → B10; PLE → Q5 now
  has a number (0.3–0.4 % of a round). The server's stream share is not measured yet (B7 / G2).
- [x] B5 `host` → `card` Expert-overlap telemetry, sampled: per layer the number of distinct experts over the
  window's columns (read the `ids` buffer back every Nth round). Never measured; it says what the shared
  unpack of a316a66 is worth and whether overlap can predict round cost (S3).
  **Done 2026-12-07 (card run from the desktop on the user's decision, 0 kernel GPU events;
  `bench/results/B5-20261207/`).** `Decoder::set_expert_log(n)`: every nth window with a sampler runs a
  second recording of the window that also copies each layer's `ids` (cols × 8 u32, after the MoE's
  barrier, before the next router) into a 5 KiB GTT buffer; all other windows run the unchanged commands.
  The read asserts 8 distinct ids < 256 per column. `spec::Stats::experts` = per sampled round cols, taken,
  distinct per layer, window and round wall time; `bench.rs --expert-every N` reports per prompt and width
  (console, TSV comment, JSONL row + summary; `Decoder::expert_bytes` = 1.704 MB per expert in every
  layer). Server not wired (no need yet). **Exact:** `tok_hash` equal to the control on all requests
  (depth 2 + margins at every 1 and every 16, depth 3 at every 1). **Cost:** every 1 ≈ +250 µs per round at
  depth 2 (40 copies into host memory; not visible at depth 3), every 16 inside the spread of two control
  runs. Runs: 131072 Q8_0, `--no-span --no-prefill`, copy / reason × 3 seeds × 256, level `auto`.
  **Numbers** (all rounds of every 1; copy and reason agree within 0.1):

  | cols | distinct / layer | uniform random would be | slot reads saved | expert MB per round shared / unshared | window µs per distinct |
  | --- | --- | --- | --- | --- | --- |
  | 2 | 12.7 | 15.75 | 20.6 % | 864 / 1,090 | 2.3–2.8 (r 0.25–0.38) |
  | 3 | 17.0 | 23.3 | 29.3 % | 1,157 / 1,636 | 2.1–2.5 (r 0.36–0.37) |
  | 4 (depth 3) | 20.6 | 30.8 | 35.6 % | 1,404 / 2,181 | 2.9 (r 0.34–0.76) |

  Adjacent tokens share far more experts than chance. Overlap is lowest in layers 0, 39, 14 (2 cols: 15.3 /
  14.6–14.9 / 14.1–14.5) and highest in 19, 24, 20 (10.9–11.5). **What a316a66 is worth:** 227 / 480 /
  777 MB fewer expert bytes per 2 / 3 / 4-column round, ≤ 0.25 / 0.52 / 0.85 ms at 918 GB/s. That is a
  bound: before the change the second read of an expert could come from cache. An A/B against the old
  kernel was not run. **Round cost:** the slope of 2.1–2.9 µs per distinct expert is near the 1.86 µs that
  1.70 MB costs at 918 GB/s. Within one width the p10 → p90 range of the per-round sum (≈ 90–150 experts)
  is worth 0.19–0.44 ms (2–4 % of the window), against +1.3 / +1.7 ms per added column. The ids exist only
  after the router has run inside the window, so S3 cannot use overlap per round: a constant per width
  (the table) is enough, and S3 needs no expert-union term.
- [x] B6 `host` Per-round speculation log (opt-in, JSONL): draft source, depth drafted, columns verified,
  accepted prefix, margins, draft / verify ms. Plus a shortlist-miss counter (target token outside the
  40,960 + ring list = a certain rejection). `SPEC_MARGINS=1` to stderr is all there is today.
  **Done 2026-12-07 (code host-only; one card check from the desktop on the user's decision, 0 kernel GPU
  events; `bench/results/B6-20261207/`).** `spec::Config::round_log` → `Stats::log`: one `RoundLog` per
  round and plain step (position, `DraftSource` none / mtp, drafts made / verified / accepted, margin of
  each draft, certain miss, draft / verify / round ms). `Stats::short_miss` is always counted: a rejected
  draft whose target token `Decoder::in_shortlist` does not hold, checked before the ring takes the
  round's tokens, so against the list the drafts came from. `spec::check_log` checks the log against
  the counters and tokens (entries, taken tokens, verified, accepted, misses, positions back to back).
  `spec_equals_plain` asserts it on every run, `bench.rs --round-log` on every request.
  Outputs: `bench.rs --round-log` → `<out>.rounds.jsonl`, `short_miss` in the JSONL rows and on the
  console. The server's `--round-log FILE` appends the same lines (plus time, prompt length, seed) and
  reports `timings.draft_n_short_miss`; `bench-endpoint` carries it into its rows. The `SPEC_MARGINS`
  stderr line is removed (the log has its fields). **Card** (131072 Q8_0, depth 2 + margins 0.5 / 1,
  copy / reason × 3 seeds × 256, `--no-span --no-prefill`): `check_log` passed on all 6 requests
  (734 lines = 734 rounds), `tok_hash` equal to the control, tok/s unchanged (median copy 244.0 log /
  243.4 control, reason 265.4 / 264.4). **Certain misses: 7 of 279 rounds with a rejection (2.5 %)** at
  the 40,960 shortlist + 8,192 ring: the shortlist costs little acceptance, and H2 now has its counter.
  The margin gate cut 51 % (copy) / 39 % (reason) of the rounds to one draft. Median verify 6.9 / 8.1 ms at
  2 / 3 columns, draft 0.79 ms.
- [x] B7 `card` **Frozen baseline on the current build.** Endpoint protocol, level `high`, empty VRAM, 5 seeds,
  512 tokens, all workloads of B3; cold prefill (`cache_prompt: false`), warm-prefix hit and decode reported
  apart; speculation off, depth 1, 2, 3 and the margin gate; VRAM with the desktop. Also the two-turn bench
  with an answer that ends by itself. This run closes old 5.8 (plain decode, % of the 918 GB/s roof),
  old 6.6 (long at depth 2, 80K depth) and old 6.8 (clean M1 / M2 checkpoint).
  **Done 2026-12-07 (card run from the desktop on the user's decision, level `high`, 0 kernel amdgpu
  messages; `bench/results/B7-20261207-150000/`, `tools/bench-b7.sh`, 1,367 s).** Build f9ff6ea + the
  `bench-endpoint --two-turn` mode below. One fresh server per configuration, 131072 ctx, Q8_0 K/V, 5 seeds
  × 512 tokens, temp 1.0, every cold request checked for `cache_n` 0 and the workload's rendered count.
  VRAM: desktop 1.88–2.12 GiB before the load, 23.55–23.72 GiB with the engine; GTT +60 MiB (no spill),
  1.6 GiB after the two-turn run (parked sequences on the host shelf). **This is the frozen baseline.**
  Decode tok/s, median (min–max) of 5 seeds; acceptance of drafts:

  | config | copy | long | reason | long80k | rounds ms (copy / long / reason) |
  | --- | --- | --- | --- | --- | --- |
  | off (plain) | 174.9 (174.9–175.0) | 163.6 (163.5–163.7) | 176.2 (176.0–176.4) | 153.7 (150.3–154.4) | 5.76 / 6.16 / 5.73 |
  | depth 1 | 241.1 (231.0–243.2) 82 % | 232.0 (221.8–236.9) 88 % | 231.9 (228.3–244.4) 80 % | | 7.69 / 8.20 / 7.64 |
  | depth 2 | 240.8 (229.0–246.4) 62 % | 240.0 (211.4–253.7) 68 % | 235.4 (212.2–246.6) 60 % | | 9.34 / 10.02 / 9.42 |
  | **depth 2 + margins 0.5 / 1 (serving)** | **246.1** (235.2–256.2) 75 % | **240.3** (228.7–253.1) 78 % | **242.1** (225.1–251.7) 69 % | **230.5** (225.0–238.4) 79 % | 9.02 / 9.82 / 9.12 |
  | depth 3 | 206.5 (190.2–208.5) 45 % | 205.6 (185.4–214.0) 50 % | 202.3 (184.2–218.0) 43 % | | 11.64 / 12.40 / 11.48 |

  Serving config, further workloads: `long128k` **202.2** (192.8–207.3, 73 %); `qwen-toolcall` 242.9
  (238.8–257.9, 81 %, a tool call after median 161 tokens), `qwen-patch` 239.4 (231.2–242.9, 78 %, tool
  call after median 242), `qwen-memory` 217.1 (210.4–227.0, 66 %, stops after median 177). Cold prefill
  (TTFT): reason 1,889 tok/s (224 ms), copy 2,274 (582 ms), long 2,401 (8.14 s), qwen 2,425–2,447 (3.5–5.2 s),
  long80k 2,308 (28.3 s), long128k 2,172 (58.9 s). `first_decode_ms` (end of prompt → first token) 7.7–9.6.
  Certain shortlist misses: 18 over the 40 serving requests. Host per round (serving): readback 54.8 µs
  (→ B10), PLE 23.5, submits 19, stream 2.6; the rest < 2.
  **Two-turn** (`--two-turn --n1 8192`, same server): `qwen-toolcall` turn 1 ends by itself with a tool call
  on every seed (median 161 tokens, 243.2 tok/s, TTFT 4.35 s cold); turn 2 = answer + the real `unittest`
  output: **10,702 tokens from the warm prefix (the whole turn-1 prompt and answer), ≈ 880 new, TTFT 430 ms**,
  224.1 tok/s (218.2–226.9, 71 %), again a tool call (median 223 tokens). `reason` turn 1 used all 8,192
  tokens on every seed (230.0 tok/s over 8K tokens, 69 %): its turn 2 reused 8,598 tokens (28 new, TTFT
  93 ms), 220.6 tok/s. Turn 2 decodes ≈ 8 % slower than a cold request at the same depth: lower acceptance
  (0.71 / 0.67) and generation checkpoints (`ckpt` 25.6 µs per round) — not investigated.
  **Closes old 5.8:** plain decode 174.9 / 163.6 / 176.2 tok/s = **54 / 50 / 54 % of the 325 tok/s roof**
  (3.08 ms at 918 GB/s, old 5.x) — the plain step is 5.73 ms against 3.08. **Old 6.6:** at today's costs
  the margin gate is best on every prompt (+5.0 / +8.3 / +10.2 tok/s over depth 1 on copy / long / reason), depth 2 without margins ties
  depth 1, depth 3 loses 35–40 tok/s; long at depth 2 240.3, 80K depth 230.5 (llama.cpp 131). **Old 6.8:**
  M1 and M2 reached on every prompt in a protocol-clean run, M2 even at 128K depth (202.2). M3 (250) is
  not reached through the endpoint (240–246); numbers match the pre-a316a66 runs (245.7 / 243.2 / 242.1)
  within the spread.
  Built for it (no GPU): `bench-endpoint` is now a module directory (`acc.rs` = one group's rows and
  summary, `two_turn.rs`); `--two-turn [--n1] [--tool-result FILE] [--followup TEXT]`, a cold-clearing
  request before every turn 1, turn 1 checked like a cold request; `bench/workloads/qwen-toolcall.result.txt`;
  checked on a mock endpoint (request sequence and cache flags) and against `amd-engine render` (turn 2's
  rendering keeps all 10,542 tokens of turn 1 as its prefix). Found on the way: `tools/lint-lines.sh` fails
  at HEAD — `crates/engine/src/spec.rs` has 481 lines (grown by B4–B6, not in the baseline) → split it
  before the next change there.
- [x] B8 `card` Profile of one verify round on that build, at 1K, 20K and 64K depth: time share of draft head,
  GDN, routed experts, shared experts, mixers, sparse attention, PLE, host sync (`window_profile`,
  `Decoder::set_span`, `DECODE_SKIP` ablation — per-dispatch timestamps overstate small stages), dispatches
  and barriers per group, bytes per committed token against the roof (960 GB/s spec = 3.2 GB per token at
  300 tok/s; measured stream roof 918). An RGP capture (`MESA_VK_TRACE=rgp`) only for a family the spans
  leave unexplained. **This profile orders sections H–R; reorder them by measured share.**
  **Done 2026-12-07 (card run from the desktop on the user's decision, level `high`, 0 kernel amdgpu
  messages; `bench/results/B8-20261207-153617/`, its README).** New `examples/round_profile.rs` and
  `Decoder::set_skip` (the old `DECODE_SKIP` env ablation as a switch that re-records; now also in the
  verify window, with MoE split into `routed` / `shared` and a `ple` family; default recordings unchanged)
  + `Decoder::window_launches`. Per depth: prefill of `long80k`'s prefix, then teacher-forced rounds
  (draft cols − 1 + window cols, all accepted) at 2 and 3 columns: untimed wall, GPU spans (host = wall −
  GPU of the same rounds), per-dispatch timestamps, expert log; then the ablation, every family in turn on
  24 earlier positions (one fixed position runs cache-warm: −0.4–0.8 ms, first run discarded).
  Family cost = full − without it; run-to-run noise ≈ ± 0.25 ms (mixers 0.70 vs 1.18 ms between the two
  runs), so families under 0.3 ms are inside it. **Shares of the round wall:**

  | depth / cols | round µs | draft GPU | routed | GDN | attention | mixers | LM head | sampler | PLE | shared | host |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | 1K / 2 | 7,652 | 428 (5.6 %) | 1,604 (21 %) | 1,634 (21 %) | 1,085 (14 %) | 1,004 (13 %) | 462 (6 %) | 149 | 60 | 62 | 222 (2.9 %) |
  | 1K / 3 | 9,447 | 846 (9.0 %) | 2,255 (24 %) | 1,837 (19 %) | 1,121 (12 %) | 1,101 (12 %) | 610 (6 %) | 204 | 165 | −95 | 261 (2.8 %) |
  | 20K / 2 | 8,461 | 506 (6.0 %) | 1,867 (22 %) | 1,874 (22 %) | 1,589 (19 %) | 1,184 (14 %) | 677 (8 %) | 182 | 108 | 332 | 176 (2.1 %) |
  | 20K / 3 | 10,064 | 1,010 (10 %) | 2,489 (25 %) | 2,101 (21 %) | 1,671 (17 %) | 1,409 (14 %) | 520 (5 %) | 111 | 74 | 20 | 212 (2.1 %) |
  | 64K / 2 | 8,554 | 560 (6.5 %) | 1,691 (20 %) | 1,712 (20 %) | 1,840 (22 %) | 1,065 (12 %) | 573 (7 %) | 189 | 131 | 157 | 184 (2.2 %) |
  | 64K / 3 | 10,525 | 1,098 (10 %) | 2,277 (22 %) | 1,859 (18 %) | 1,782 (17 %) | 971 (9 %) | 481 (5 %) | 158 | −7 | −205 | 218 (2.1 %) |

  Every family removed (all 629 barriers kept): 103–107 µs of a 7.5–9.2 ms window — barriers and
  dispatch count are still not the cost (945 / 949 dispatches at 2 / 3 columns). Host includes the spans'
  ≈ 50 µs (B4), so ≈ 130–210 µs net; PLE gather 15–29 µs. Families sum to ≈ 85–90 % of the window; the
  rest (embed, combines, final mixer) is not ablated apart. **Attention is the only depth-dependent
  family:** `attn_topk` 12 / 391–400 / 593–614 µs and `attn_score` 85 / 123–135 / 203–236 µs per round at
  1K / 20K / 64K (one workgroup per layer, K4; below 2,052 tokens every block is selected, Q2);
  `attn_sparse` stays at 360–378. In the draft step `attn_topk` grows 0 → 119–222 µs at 64K.
  **Weight bytes by class** (GB): routed experts 17.448, GDN 0.795 (qkvz `attn_qkv_gate` Q5_K 0.519 +
  `ssm_out` Q8_0 0.267), MTP experts 0.554, LM head 0.417, token embedding 0.350, mixers 0.326, attention
  0.316, shared expert 0.134, router 0.084, PLE 0.042, MTP dense 0.040. Dense read once per window
  2.113 GB; per draft step 0.140 GB (MTP dense + 8 experts + shortlist rows of the head).
  **Bytes per round** (dense + distinct experts, 12.8–13.2 / 15.8–17.4 per layer at 2 / 3 columns, +
  drafts; K/V and state not counted): 3.13–3.15 GB at 2 columns, 3.47–3.58 GB at 3 → **340–413 GB/s over
  the round wall = 37–45 % of the 918 GB/s roof.** Per family at 20K / 2 columns: GDN 0.795 GB in 1.87 ms
  (425 GB/s), routed + router 0.96 GB in 1.87 ms (515 GB/s), mixers 0.326 GB in 1.18 ms (276 GB/s,
  compute-bound), LM head 0.417 GB in 0.68 ms (615 GB/s), draft step 0.140 GB in 0.51 ms (275 GB/s).
  **Per committed token** at B7's serving mix (long: 2.36 tokens per round, ≈ half the rounds at 2 columns):
  ≈ 3.35 GB / 2.36 = **1.42 GB per token**, far under the guide's 3.2 GB budget for 300 tok/s; the
  bandwidth roof for that byte count is ≈ 650 tok/s. **300 tok/s at today's acceptance = 7.87 ms per round
  instead of 9.82 (−1.95 ms), i.e. ≈ 425 GB/s effective instead of ≈ 340** — the gap is kernel efficiency,
  not bytes. Sections below reordered by share: K (routed ≈ GDN ≈ 20–25 % each, attention 12–22 % rising
  with depth, mixers 9–14 %) → H (draft 6–10 %, LM head 5–8 %, sampler ≈ 2 %) → Q (PLE ≈ 1 %) → R
  (`gdn_delta_win` 340–400 µs ≈ 4 %).

- [x] B9 `host` Memory report at load: bytes per buffer class, heap budgets, checkpoint and parked bytes,
  scratch high-water mark. Answers the open "what are the fixed ≈ 500 MiB of the prefill scratch".
  **Done 2026-12-07 (no GPU; first real output with the next card run).** `Gpu::held(heap)`: the process's
  own tally per heap (live bytes, buffers, high-water mark) kept by `Gpu::buffer` / `free`, so arenas and
  staging count too. `Decoder::memory_report(&weights)` → `MemoryReport`: (class, heap, bytes) for weights,
  step buffer, decode / window scratch, GDN states, K/V caches, MTP cache, draft shortlist, snapshots,
  checkpoints (held and free), expert log, prefill scratch + its BAR buffers; the driver's budget per heap;
  the tally; park bytes per position; the prefill scratch by region. `lines()` prints it as a class × heap
  table (MiB) with "listed" against "process holds" (difference = staging and anything else) and the
  high-water marks. The server logs it after the load (`engine: memory …`); `examples/bench.rs` prints it
  and writes `run.memory` into its JSONL. Parked bytes are not a load-time quantity: the report gives the
  per-position cost (12.7 KB at Q8_0) plus the checkpoints a park takes along.
  First card output (C4's bench run, desktop at 2.1 GiB): weights 19,222 MiB device + 333 MiB BAR, K/V
  1,440 + MTP 144, draft shortlist 79, window scratch 16, GDN states 63; listed = process holds (20,966
  MiB device); device budget 21,661, free 696 MiB; BAR 102 MiB free.
  **The prefill scratch, by region** (`Decoder::prefill_plan(ctx, tokens)`, the plan the allocation uses,
  now with named regions; `--test memory prefill_regions` prints it without the GPU), 131072 ctx, MiB:

  | chunk | 64 | 256 | 512 | 1,024 (serving) | 2,048 |
  | --- | --- | --- | --- | --- | --- |
  | decoded weights / mixer input tiles | 98.0 | 98.0 | 98.0 | 98.0 | 98.0 |
  | family region (largest family) | 37.5 attn | 49.9 attn | 91.2 MTP | 182.5 MTP | 168.8 MoE |
  | residual + mixer partials + small + exact-mode | 5.7 | 16.4 | 30.7 | 59.2 | 116.2 |
  | **total** | **141.2** | 164.2 | 219.9 | **339.6** | 383.0 |

  **Answer:** the scratch is 339.6 MiB today, not the 518.5 of L9: `bc886e9` (prefill scratch aliasing,
  after L9) shrank it; same figure at HEAD before this change. What does not shrink with the chunk is
  ≈ 141 MiB: 98 MiB of decoded-weight tiles (2 × 49 MiB `W_BYTES`, f16 hi + lo operands), the attention
  family's floor (its 33 MiB round buffer: scores and partial sums share it, and the partials of 64 columns
  × 33 chunks of the 2,051 cells set its size, above the 8 MiB of scores at 131072) and 2.1 MiB of
  exact-mode inputs. The "≈ 500 MiB fixed" was the layout of 2026-12-05 (910 MiB total). **Found:** at
  1,024 tokens the unbatched MTP family sets the region (182.5 MiB against 99.4 for attention / MoE: it
  keeps 64 MiB of f32 concat inputs for the whole chunk); `PF_MTP_BATCH=1` (the default only above 1,024)
  would make it 279.6 MiB in all (−60 MiB of VRAM), if its prefill speed at 1,024 is equal — not measured.
- [x] B10 `host` → `card` Sampler readback (from B4): every draft and window column reads the whole 528-byte
  `SampleOut` (token, n, margin + 64 candidate ids and probabilities) from the BAR-mapped step buffer, ≈ 12 µs
  each, 60.6 µs per depth-2 round; the round uses only `token` and `margin`. Read the 16-byte head there and
  the rest only on request (tests, a future `logprobs`). Exact; expected ≈ −55 µs per round (≈ 0.6 %). Gate:
  `tok_hash` equal, `--test spec` sampled paths, B4's readback part ≈ 5 µs.
  **Done 2026-12-07 (card check from the desktop on the user's decision, level `high`, 0 kernel amdgpu
  messages; `bench/results/B10-20261207/`).** `sample::Pick` {token, n, margin} = the first 12 bytes of a
  `SampleOut`; `Decoder::window` and `Decoder::draft` return `Vec<Pick>` and read only those 12 bytes per
  column / draft; `Decoder::window_out(col)` / `draft_out(i)` read the whole struct on request. No caller
  outside the sampler's own test read candidates or probabilities. `Decoder::step` (plain decode, one
  read per token) unchanged. Unit test `pick_is_the_head`. **Gate** (control = 9856d79, same flags as B6:
  131072 Q8_0, depth 2 + margins 0.5 / 1, copy / reason × 3 seeds × 256, `--no-span --no-prefill`):
  `tok_hash`, rounds and accepted drafts equal on all 6 requests; **readback 52.4 / 54.9 → 7.1 / 7.3 µs
  per round** (copy / reason; ≈ 1.5 µs per 12-byte read instead of ≈ 12 per 528). Decode tok/s inside the
  run-to-run spread (median copy 233.1 → 234.5, reason 254.3 → 246.2: one seed's GPU wait, identical
  rounds); a 0.5 % gain is below what 3 seeds resolve. `spec_equals_plain` (sampled paths) not run: it
  refuses the desktop; this change only shortens a host read of the same bytes.

## S — Speculation scheduler (guide p. 4, P0)

Exact verification, the margin gate (`Config::margins`) and depth up to 3 exist. The guide's controller on
running averages was built and removed on 2026-12-06 (± 0.5 % against depth 1: an average does not predict
a single round; old 6.6). Do not rebuild it; the per-round signal is the top-2 margin of the draft head.

- [x] S1 `host` Depth policy as one type (off / fixed n / margins / adaptive) instead of `depth` +
  `margins`; request API and defaults unchanged; fixed 2 stays the fallback.
  **Done 2026-12-07 (no GPU).** `spec::Depth` {`Off`, `Fixed(n)`, `Margins([m1, m2])`} replaces
  `Config::depth` + `Config::margins` (`spec/depth.rs`): `drafts()` = drafts made per round, `verify(margins)`
  = drafts to verify given their margins, `Depth::SERVING` = margins 0.5 / 1, `Depth::FALLBACK` =
  `Fixed(2)`, `from_parts(n, margins)` maps the old pair (margins only with 2 drafts). `Adaptive` is left
  to S3, which defines it. Server: same flags (`--spec`, `--margins`, `--no-margins`) and the same
  `/v1/models` keys (`spec_depth`, `margins`); its options now hold one `Depth`. Unit test `policies`;
  server tests (scripted worker) pass. One edge changes, in `examples/bench.rs` only: `--spec 3 --margins`
  used to apply the margins in the last rounds, where depth clamps to 2; it is now plain `Fixed(3)`
  (tokens are unaffected either way). Before it: `spec.rs` split into `spec/stats.rs` + `spec/session.rs`
  (481 → 196 lines) and `sample::Pick` moved to `sample/pick.rs` (B10 had pushed `sample.rs` to 428);
  `tools/lint-lines.sh` passes again.
- [x] S2 `card` Depth 3 with a third margin stage at today's column cost (the last depth-3 number, 175–186
  tok/s, predates the per-column work; an extra column is now ≈ 0.9–1.7 ms). Depth 4 means `MAX_COLS` 5 in
  every multi-column kernel: build it only if gated depth 3 beats gated depth 2 on B7's workloads.
  **Done 2026-12-07 (card run from the desktop on the user's decision, level `high`, 0 kernel amdgpu
  messages; `bench/results/S2-20261207/`, README + `analyze.py`): gated depth 3 loses; depth 4 not built.**
  `Depth::Margins3([m1, m2, m3])`: draft j is verified while the margins of drafts 1 … j all reach their
  thresholds (the depth-2 rule one stage further; unit-tested equal to it at two drafts); `--margins` takes
  three numbers with `--spec 3` (server and `bench.rs`; a count that does not match the depth is ignored,
  as before). In-process bench, copy / long / reason × 5 seeds × 512, median tok/s:

  | config | copy | long | reason | rounds 1 / 2 / 3 drafts verified |
  | --- | --- | --- | --- | --- |
  | **depth 2 + margins 0.5 / 1 (serving)** | **245.5** | **239.0** | **242.0** | 1,524 / 2,026 / – |
  | depth 3 | 203.9 | 208.2 | 200.2 | – / – / 3,232 |
  | depth 3 + margins 0.5 / 1 / 1 | 229.3 | 221.4 | 220.8 | 1,499 / 953 / 994 |
  | depth 3 + margins 0.5 / 1 / 2 | 233.1 | 224.1 | 227.6 | 1,528 / 1,447 / 514 |
  | depth 3 + margins 0.5 / 1 / 4 | 234.8 | 227.3 | 232.4 | 1,530 / 1,838 / 150 |

  Why: the third draft costs ≈ 0.56 ms in every round (draft call 0.80 → 1.36 ms), and a verified third
  draft yields only +0.3–0.6 tokens (2.48 → 2.76–3.13 per round) for +1.9 ms of window (8.56 → 10.4–10.6).
  A replay of gates on the depth-3 log (reproduces gated depth 2 at 245.3 against 244 measured): the
  third draft made only in rounds that pass the two-stage gate, as its own submission, peaks at 236.5
  (m3 = 4); an oracle that knows when draft 3 is accepted and gets it for free reaches 251.2 (+2.4 %).
  Depth 3 pays only if a column gets much cheaper (section K) — rerun `analyze.py`'s replay then.
  The serving config stays depth 2 + margins 0.5 / 1. Found on the way: the first gated runs used a stale
  binary (`cargo clippy` / `--no-run` do not relink examples) and a back-to-back process start can fail
  the weight load with `OutOfBudget` while the driver frees the last process's VRAM: run scripts pause
  20 s between processes.
- [x] S3 `host` → `card` Margin → acceptance tables from B6's logs, per draft position and context bucket;
  per round pick the depth with the best expected committed tokens per measured round time, with
  hysteresis. No expert-union term: B5 shows it varies by only 2–4 % of a window within one width, and it
  is not known before the window runs. Measured headroom of a perfect
  predictor: ≈ 7–8 % over depth 1.
  **Closed 2026-12-07 by an offline replay (no GPU; `bench/results/S3-20261207/replay.py`): the controller
  is not built — the margin gate already gets what the margins carry.** Data: S2's depth-3 round log
  (3,232 rounds, copy / long / reason × 5 seeds × 512; its first two drafts are what depth-2 drafting
  makes, and all three were verified, so each draft's true acceptance is known), round time = draft call
  of two drafts + the measured verify time per width and prompt of the same build. Replayed tok/s (all
  prompts): verify 1 → 221.6, verify 2 → 235.6, **serving gate 0.5 / 1 → 240.6**, best fixed gate in
  hindsight 240.7 (0.5 / 1.25), per-prompt best gates in hindsight (the bound for context buckets) +0.0 /
  +0.0 / +0.6, other shapes (min, sum, m2 alone) ≤ 240.6, a 2-D margin table with the marginal-value
  rule (verify 2 iff P(both accepted) ≥ λ · Δt), cross-validated by seed: 239.8–240.1. **Oracle 256.1
  (+6.4 %)**: the headroom is real but the draft margins do not predict it. Hysteresis has nothing to
  hold on to: a round's outcome predicts the next one's barely (same outcome 0.55 against 0.51 if
  independent). What could: a signal from the target side before the window (none exists today) or a
  cheaper column (section K, then rerun the replay). Not covered: sampling with penalties (L3: −13 points
  of draft-1 acceptance; Qwen Code may send them) — replay a penalised log before trusting the gate
  there. C4's "source selection in the S3 controller" becomes a rule beside the margin gate.
- [x] S4 `host` Gate tests still missing: end of generation at each window column, a tool-call boundary inside
  a window, and a CPU unit test of the accept loop on small synthetic distributions (sampled output
  distribution equal to plain sampling).
  **Done 2026-12-07 (no GPU).** The round's accept rule and its draws are now pure functions in
  `spec/accept.rs`, called by the loop in place of its inline code: `verdict(drafts, samples, eog)` →
  taken tokens, confirmed drafts, the rejected sample (for the shortlist-miss count), end of generation;
  `column_draws(rng, cols)` (one draw per column from a copy of the request's generator) and
  `commit_draws(rng, n)` (advance by the produced tokens only). Tests: `end_of_generation_at_each_column`
  and `rejection_at_each_column` (depth 1–3, every column, the end token drafted or not);
  `sampled_speculation_equals_plain_sampling` — a synthetic 8-token target (distribution from the last two
  tokens, an end token) and a greedy drafter that is wrong every fifth position: speculation at depth 1, 2,
  3 produces exactly the plain sampled sequence for 200 seeds × 64 tokens (equal sequences, so equal
  distributions); it fails at once when `commit_draws` advances one draw too many (checked). Server:
  `tool_call_inside_a_round` — the scripted worker hands tokens over in groups of 1 … 4 (`Script::round`,
  as a round does), and a reply padded by 0 … 3 words puts `</tool_call>` and the end token at every
  position inside a group; both answer shapes give the same single call with the same arguments and
  `finish_reason` `tool_calls`. Card check (in C3's session): the refactored loop gives `tok_hash`,
  rounds and accepted drafts equal to B10's saved run on all 6 requests.

## C — CPU suffix drafter (guide p. 5, P0) — nothing of it exists

Coding turns repeat source, paths, patches and tool-call syntax; a suffix match proposes the continuation
for free and the trunk verifies it as it verifies MTP drafts.

- [x] C1 `host` Offline first, no engine change: replay saved token streams (bench outputs, B3 traces) and at
  each position take the longest earlier match of the last 3–8 tokens; report hit rate, match length and
  how many proposed tokens equal the produced ones, next to MTP's logged acceptance on the same positions.
  **Go / no-go for C2–C6 on real coding traces.**
  **Done 2026-12-07 (no GPU; `examples/suffix_replay.rs`, `bench/results/C1-20261207/`): go for C2–C4 on
  tool-calling sessions; little for chat and reasoning.** Traces: the user's local Qwen Code logs (with
  consent; aggregates only), 16 sessions, 235,266 produced tokens (thinking 21.6K, answer 36.9K, **tool
  calls 176.8K = 75 %**: the agent writes and edits files through calls), 527K context tokens, rebuilt in
  this model's chat format and tokenizer; nearly all from Qwen's cloud coder model (7 turns from this
  engine), no system prompt / tool definitions in the logs. Per produced position, longest earlier match
  of the last 3–8 tokens and the accepted length of its continuation (mean, cap 3 / 16):

  | | match ≥ 3 | ≥ 5 | ≥ 8 |
  | --- | --- | --- | --- |
  | tool calls | 77.4 %, 2.28 / 8.44 | 64.9 %, 2.47 / 9.53 | 54.9 %, 2.59 / 10.41 |
  | answer text | 40.4 %, 1.20 / 2.21 | 20.0 %, 1.47 / 3.06 | 9.3 %, 1.77 / 4.01 |
  | thinking | 31.5 %, 0.92 / 1.56 | 16.3 %, 1.18 / 2.17 | 11.9 %, 1.24 / 2.28 |

  Rounds (a proposal with match ≥ kmin verified, commit accepted + 1): **3 drafts (today's window), k ≥ 5:
  3.18 tokens per round, 17 % of rounds accept nothing, 53 % of produced tokens**; k ≥ 3: 2.80, 28 %, 67 %;
  k ≥ 8: 3.42, 12 %, 44 %. Wider windows (C5): 8 drafts 5.12, 16 drafts 6.58 tokens per round at k ≥ 5
  (23 / 27 % accept nothing). Per session (the six large ones): 18–80 % of positions with k ≥ 5, accepted
  1.5–2.6 (cap 3); sessions without tool calls 4–11 %. Against MTP serving rounds (≈ 2.3–2.4 tokens in
  ≈ 9.4–9.8 ms incl. a 0.86 ms draft), a suffix round of 3 drafts (≈ 10.4 ms at 20K, no MTP draft)
  commits ≈ 3.2 tokens: rough estimate **+10–12 % on tool-call-heavy sessions**, an upper bound — MTP
  is probably better than its average on exactly these copy-like positions. **Still to measure (card,
  with C3):** MTP's acceptance on the same positions (teacher-forced drafts over these streams).
- [x] C2 `host` Request-local index (rolling hash of 3–8-token suffixes or a suffix automaton), bounded in
  entries and search work, fed by prompt tokens and committed tokens only — never by rejected drafts.
  Optional per-session index for earlier turns; nothing across sessions.
  **Done 2026-12-07 (no GPU).** `spec::suffix::SuffixIndex`: one hash map per gram length 3–8 (hash of the
  gram → position of its last token, most recent wins); `feed(tokens)` is the only input (prompt and
  committed tokens; there is no API for drafts), `propose(max)` returns the longest suffix's gram length
  and up to `max` tokens that followed its earlier occurrence, `truncate(len)` for a request that resumes
  inside the old sequence (maps rebuilt lazily). The grams ending at the last token are indexed only on
  the next proposal, so the sequence never matches itself. Bounds: one entry per position and gram
  length (≈ 19 MB of host memory at 131,072 tokens), a proposal = 6 lookups + ≤ 8 token compares;
  **0.16 µs per token (feed + propose) at 131,072 tokens, rebuild of 65,536 tokens after a cut 5.0 ms**
  (`cost_at_full_context`, ignored test). Unit tests: longest-then-most-recent match, no self-match,
  bounds, feed after propose, truncate. `examples/suffix_replay.rs` now runs on it and prints the same
  C1 numbers byte for byte. The per-session index (earlier turns) is the same object kept in the
  `Session` beside the live sequence — wired with C3. Nothing across sessions.
- [x] C3 `card` Proposals through `Decoder::window` (it takes any tokens). The MTP cache must stay current
  when MTP drafting is skipped (catch-up cells: Q3 makes them cheap); PLE rows of the proposal are known
  before the submit.
  **Done 2026-12-07 (card session from the desktop on the user's decision, level `high`, 0 kernel amdgpu
  messages; `bench/results/C3-20261207/`, README + `analyze.py`): exact; +9.8 % on the tool-call
  workload, a loss on prose with short matches — the default stays off until C4.** `Config::suffix =
  Some(k)`: a round whose last ≥ k tokens occurred earlier verifies up to 3 proposed tokens instead of MTP
  drafts; the MTP block still takes its cache cell (`draft(.., 0)`, 0.40–0.49 ms; Q3 would cut that), the
  draws and the accept rule are S4's, so the tokens cannot change. `DraftSource::Suffix` in the round log
  (no margins), `Stats::suffix_rounds` / `suffix_accepted`, `--suffix K` in the server (`/v1/models`
  key `suffix`) and in `bench.rs`. **Exactness:** `tok_hash` equal to the serving config on all 15
  requests at k = 3, 5, 8; `check_log` passes on every request. Median tok/s (copy / long / reason ×
  5 seeds × 512, in-process; Qwen workloads through the endpoint × 5 seeds):

  | | copy | long | reason | qwen-toolcall | qwen-patch |
  | --- | --- | --- | --- | --- | --- |
  | serving (suffix off) | 242.8 | 240.9 | 242.9 | 244.7 | 240.4 |
  | suffix k ≥ 3 | 234.6 (20 % of rounds) | 221.7 (28 %) | 233.4 (15 %) | | |
  | suffix k ≥ 5 | 244.4 (8 %) | 233.2 (8 %) | 242.2 (4 %) | **268.8** (28 %) | 243.8 |
  | suffix k ≥ 8 | 248.5 (3 %) | 239.4 (1 %) | 242.3 (2 %) | | |

  Per round: MTP 2.11–2.26 tokens in 9.0–9.6 ms (0.24 tok/ms); suffix rounds 2.12 / 2.38 / 2.93 tokens in
  ≈ 11.0 ms at k ≥ 3 / 5 / 8 on the prose prompts (0.19 / 0.22 / 0.27 tok/ms) and **3.29 tokens in
  11.6 ms (0.28 tok/ms) on the Qwen workloads at k ≥ 5**. So a suffix round beats an MTP round only where
  copies are long: inside tool calls, not in thinking or prose — as C1's split predicted. C4 has to pick
  the source by context (inside a tool call, match length), Q3 makes each suffix round ≈ 0.4 ms cheaper.
  qwen-toolcall at k ≥ 5 is the first endpoint run above 250 (M3) in the protocol's sampling.
  Also checked here: **S4's refactored loop equals B10's saved run** (`tok_hash`, rounds, accepted drafts
  on all 6 requests).
- [x] C4 `host` → `card` Source selection in the S3 controller: suffix, MTP or none by expected tokens per
  round time; skip the MTP draft (≈ 0.5 ms each) when a productive suffix proposal exists.
  **Done 2026-12-07 (card session from the desktop on the user's decision, level `high`, 0 kernel amdgpu
  messages; `bench/results/C4-20261207/`, `analyze.py`): `--suffix auto` is the server default now.** No
  controller (S3): a rule from C1's replay and C3's costs. A 3-draft suffix round (≈ 11.0 ms) must commit
  ≥ 2.66 tokens to beat an MTP round (0.242 tokens per ms); the replay's committed tokens by region and
  exact match length k = 3 … 8: thinking 1.61 … 2.24 (never), answer 1.91 … 2.77 (from 8), tool calls
  2.18 … 3.59 (2.80 from 6). `spec::suffix::SuffixPolicy` = minimum k per `Region` (thinking / answer /
  tool call) + the ids of `<think>`, `</think>`, `<tool_call>`, `</tool_call>`; the region is the last of
  those markers in the sequence, prompt included (a thinking prompt ends inside `<think>`, thinking off
  renders an empty block). `SuffixPolicy::AUTO` = never / 8 / 6; `uniform(k)` = C3's flat rule.
  `Config::suffix: Option<SuffixPolicy>`; server `--suffix auto|K` (default auto) and `--no-suffix`,
  `/v1/models` reports the thresholds; `bench.rs --suffix auto|K` (default off: the in-process runner
  stays MTP-only unless asked). Unit test `regions`. **Card** (median tok/s, 5 seeds; tokens equal to the
  serving config on all 15 in-process requests):

  | | copy | long | reason | qwen-toolcall | qwen-patch | qwen-memory |
  | --- | --- | --- | --- | --- | --- | --- |
  | serving, MTP only | 247.4 | 241.2 | 238.7 | 245.6 | 240.4 | 214.4 |
  | `--suffix auto` | 235.8 | 239.3 | 243.5 | **270.1** | **252.3** | 214.6 |

  copy / long / reason: no suffix round at all (thinking, and no answer match ≥ 8 in 512 tokens); identical
  tokens, identical host time per round (PLE, compare, commit, readback within 1 µs) — the spread of copy
  and reason is the trunk's GPU wait between two runs (+284 / −138 µs per round), not the policy. Qwen
  workloads: suffix rounds **3.61–3.64 tokens in 11.6 ms (0.31 tokens per ms)** against MTP's 2.18–2.35
  in 9.5–9.7 ms; 30 % (toolcall) and 17 % (patch) of the rounds; qwen-memory (thinking side query) none.
  The region rule beats C3's flat k ≥ 5 on qwen-patch (+5.0 % against +1.4 %): no short-match rounds in
  thinking. Next for this path: Q3 (the MTP cache cell of a suffix round, 0.40–0.49 ms → ≈ 0.04).
- [x] C5 `card` Only if C1 shows many matches longer than 3 tokens: windows wider than 4 columns, with
  micro-benchmarks at N = 8 and 16 and cooperative matrices against multi-column mat-vec for large expert
  groups (guide p.8 table). Today every multi-column kernel asserts ≤ 4.
  **Closed 2026-12-07 by measurement (card micro-benchmark from the desktop on the user's decision, level
  `high`, 0 kernel amdgpu messages; `bench/results/C5-20261207/`, `project.py`): not built — at today's
  column cost an 8-column window gains nothing.** C1's condition holds: under C4's rule a suffix round
  commits 3.39 / 4.56 / 5.50 / 7.91 tokens with 3 / 5 / 7 / 15 drafts, and 6.23 with 7 drafts if only
  tool-call proposals with k ≥ 8 go wide (3.57 with 3). Cost: the mat-vec skeleton takes any column count
  (`NCOL` is a specialization constant; `MatVec` now allows 16, the decoder stays at `MAX_COLS` 4);
  `mv_cols` with `MV_COLS_MAX=16` (bit-exact checks pass) — dense mat-vecs of a window (30 GDN + 10
  attention layers, shared expert, router, LM head) **2.19 / 3.39 / 6.05 / 16.64 ms at 1 / 4 / 8 / 16
  columns**, +0.57 … 0.75 ms per column past 4 (rising: `attn_q` 31 → 67 → 219 µs, LM head 596 → 1,081 →
  1,990 µs) — plus ≈ 1.36 ms per column for the rest (routed experts, mixers, GDN recurrence, attention
  core; the measured 3 → 4 column step of 1.83 ms minus its dense part). An 8-column window ≈ 18.5 ms:
  a 7-draft tool-call suffix round = 6.23 tokens in ≈ 18.9 ms = **0.330 tokens/ms, the same as today's
  3-draft round (0.331)**; 5 columns would give 0.341 (+3 % on those rounds, < 1 % overall, for the
  same change to every multi-column kernel). Wide windows pay once a column costs ≤ ≈ 1.25 ms; then the routed-expert
  kernel also needs more than one 32-lane ballot for its 8 · cols slots (`inc/expert_slots.glsl`), and
  cooperative matrices become worth a look for the large expert groups. Rerun `project.py` with the
  verify times at 3 / 4 columns after section K.
- [x] C6 `console` Gate: `spec_equals_plain` with suffix proposals incl. forced wrong ones (greedy and
  sampled), cancellation, two sessions that must not see each other's index, CPU overhead, net tok/s on the
  coding traces. Reasoning text must fall back to MTP without loss.
  **Prepared 2026-12-07 (no GPU), to be run from a text console by the user:** `spec_equals_plain` now
  also runs every depth × forced-rejection × sampling mode with suffix proposals: `SPEC_SUFFIX` (default
  `3,auto`; flat k ≥ 3 gives the most suffix rounds, `auto` is the serving policy; `""` = MTP only); the
  forced rejection spoils suffix drafts like MTP ones, tokens must equal plain decoding, MTP drafts the
  reference pass; the report shows suffix rounds and accepted drafts per run. Run: log out of the compositor,
  Ctrl+Alt+F3, `~/AMD-Engine/tools/console-repro.sh` (≈ 3× the old runtime). Already settled elsewhere:
  sessions cannot see each other's index (it lives inside one `generate` call, built from that request's
  sequence), CPU overhead 0.16 µs per token (C2), net tok/s on the Qwen workloads +10 / +5 % with no loss
  on reasoning text (C4, Q3). Cancellation (added 2026-12-07 evening, compiled, not run): in the greedy
  runs with suffix proposals the request is stopped right after its first suffix round (sink returns
  false) and right before it (cancel flag); the kept tokens must be plain decoding's and a retry on the
  same session must reuse all of them and produce the rest, starting with that suffix round in the second
  case. Also the first `spec_equals_plain` on the new MTP block (M1 could not run it).
  **Done 2026-12-08 14:28–14:40, from the desktop on the user's explicit decision (not the console;
  `bench/results/C6-desktop-20261208-142849/`, `run.sh`, `test.log`, `verdict.txt`): 2 of 2 runs pass,
  0 kernel amdgpu lines, build 7798286, level `auto`, the desktop running.** 355 / 347 s
  per run (the MTP-only test took 116 s). Per run: prompts `reason` (407) and `copy` (1,307), 114
  speculative runs of 192 tokens (greedy, sampled, penalties × depth 1–3 × forced rejection × MTP only /
  `SPEC_SUFFIX` 3 / `auto`), every one equal to plain decoding; flat k ≥ 3: 374 suffix rounds over 36 runs
  with 377 accepted suffix drafts, among them forced-wrong ones. **Cancellation** (12 cases: both prompts ×
  depth 1–3 × stopped after / before the first suffix round): the kept tokens are plain decoding's, the
  retry reuses all of them (464 of 465 … 1,319 of 1,320 positions, the last one is the step it computes)
  and the rest equals plain; the second case resumes with the suffix round. `auto` makes no suffix round
  on these two thinking texts (6 times "not exercised"), and its rounds, acceptances and tok/s equal the
  MTP-only run of the same mode: reasoning text falls back to MTP without loss. The two runs printed the
  same rounds and acceptances line for line. This is also the first `spec_equals_plain` on the new MTP
  block. Desktop tally of this test now 3 resets in 7 runs (L10 / section X).

- [x] C7 `host` Build the suffix index outside the decode rounds. `SuffixIndex` hashes the whole prompt on
  the first `propose` (the first round in a region with a threshold): host time outside the booked parts
  33.8 µs per round (median over 60 requests) with a policy against 0.3 without (M2), i.e. ≈ 1–2 ms per
  request at 10–12K prompt tokens (0.2–0.3 % of a 640 ms tool-call turn) and ≈ 20 ms at 128K by C2's
  0.16 µs per token. Build it on a host thread while the GPU runs the prompt, or keep it in the `Session`
  and `truncate` to the reused prefix. Exact by construction; check with `text_hash` on M2's requests.
  **Done 2026-12-07 22:47 (one card check from the desktop on the user's decision, level `high`, 46 s,
  0 kernel amdgpu messages; `bench/results/C7-20261207/`, `check.py`).** `SuffixIndex::over(prompt)` runs
  on its own thread from the start of `generate_in` and is joined before the first round (inside the
  prompt time); the region is tracked over the prompt there. Its state is that of an index fed the same
  tokens (`over_equals_feed`: equal proposals at every length for 7 split points). Host cost of the build:
  2.12 ms at 12,557 tokens, 13.9 ms at 131,072 (`cost_at_full_context`). Against M2's `auto` run on the
  same 60 requests (65536 context, `--warm`): **same text and the same rounds (position, source, match
  length, verified, accepted) on all 60; host time outside the booked parts 33.6 → 2.0 µs per round; the
  first round outside thinking 11.98 → 9.84 ms.** Prompt time unchanged (2.8 ms even with one new token:
  the build ran beside it). Pooled tok/s 295.8 → 295.2 and 267.4 → 267.9: 2 ms of a ≈ 600 ms request is
  below the drift between two runs, the gain is the round. The session-kept index was not built: a cut
  inside the indexed part needs an exact undo ("most recent wins" overwrites the earlier occurrence), and
  the thread already hides the build wherever a prompt has GPU work.

## M — MTP update of 2026-12-07 (Qwen's new draft block)

- [x] M1 `host` → `card` **Take the update, gate it, measure old against new on one build.**
  **Done 2026-12-07 17:50–19:05 (card runs from the desktop on the user's decision, 0 kernel amdgpu messages,
  GTT flat; `bench/results/MTP-20261207/`, its README, `gates.sh`, `bench.sh`, `analyze.py`).** Qwen replaced
  the MTP weights without touching the trunk; Unsloth's `MTP/graft_mtp.py` (run unmodified, needs
  `huggingface_hub` < 1.0) downloaded only the 30 tensors `blk.40.*` (593,886,208 bytes at 19,155,584,096 of
  shard 1) and patched the file in place after a backup. Shard 1 is now `9ac1d6d2…bd1832` (= Hugging Face),
  byte-identical to the backup outside that range; header, tensor types and offsets unchanged, no code
  change. The llama.cpp route `qwen4-35b` reads the same file and gets the new block with its next load.
  **Gates** (F16 and `KV_Q8=1`): `mtp_vs_reference` 43/43 picks and equal drafts against the CPU oracle;
  `prefill_mtp` 140/144 and 144/144; `prefill_pad` 0 of 330; `two_turns`, `slots` pass. `spec_equals_plain`
  not run (console-only). **Exactness:** `tok_hash` equal on all 180 in-process requests, old and new block,
  every depth — the update changes speed only.
  **Endpoint, `tools/bench-b7.sh` twice on build c119e61** (new: `B7-20261207-181856`, old block through
  `AMD_ENGINE_MODEL`: `B7-20261207-184119`), median tok/s of 5 seeds, old → new:

  | config | copy | long | reason |
  | --- | --- | --- | --- |
  | **serving (depth 2 + margins 0.5 / 1, `--suffix auto`)** | 243.5 → **269.0** | 241.9 → **270.1** | 242.1 → **260.8** |
  | off | 175.5 → 175.4 | 164.0 → 164.0 | 176.9 → 176.7 |
  | depth 1 | 244.0 → 240.4 | 236.0 → 234.2 | 236.7 → 238.8 |
  | depth 2 | 248.2 → 265.3 | 246.1 → 269.1 | 242.7 → 264.0 |
  | depth 3 | 211.1 → 252.1 | 209.2 → 263.6 | 206.5 → 244.0 |

  Serving config elsewhere: long80k 232.3 → 260.0, long128k 206.9 → 237.1, qwen-toolcall 276.6 → **303.9**,
  qwen-patch 254.7 → 273.6, qwen-memory 217.5 → 228.0; two-turn qwen-toolcall 280.7 → 303.5 (turn 1) and
  252.2 → 258.0 (turn 2). Prefill and TTFT unchanged. **Acceptance per draft** (depth 3, all verified):
  draft 1 0.812 → 0.803, draft 2 after 1 0.530 → **0.802**, draft 3 after both 0.286 → **0.772**; a depth-3
  round commits 2.94 tokens instead of 2.37.
  **Depth (reruns S2 on the new block):** depth 2 + margins 268.0 / 263.1 / 260.8, depth 2 without 265.1 /
  269.2 / 264.1, depth 3 + margins 0.5 / 1 / 4 264.0 / 268.6 / 258.5 (in-process): all three inside each
  other's seed spread, so **the serving default stays depth 2 + margins 0.5 / 1**. Gated depth 3 no longer
  loses (S2: −4 to −5 %) but does not win: the third draft adds 0.50 tokens for +2.3 ms (draft 0.42 + column
  1.87), 0.22 tokens per ms against the round's 0.27. Depth 4 not built. The replay's oracle is 289.5 tok/s
  against 267.9 for the best gate (+8 %; S3 found the oracle not predictable from margins on the old block —
  not rechecked). **What it means for section K:** every ms taken off a window column now buys more; an
  ungated third draft breaks even at a column of ≈ 1.4 ms (0.50 tokens ÷ 0.27 tokens per ms − 0.42 ms of
  draft; today 1.87).
- [x] M2 `host` Suffix thresholds on the new block. An MTP round on the Qwen workloads now commits 0.255
  tokens per ms (old 0.238), suffix rounds 0.334 (0.326): the break-even of an 11.2 ms suffix round moves
  from 2.66 to ≈ 2.86 tokens. C1's replay had answer text from 8 matched tokens at 2.77 and tool calls from
  6 at 2.80 — both now just under it. Rerun `examples/suffix_replay.rs` for the per-k yields and move
  `SuffixPolicy::AUTO` (`spec/suffix.rs`, its comment still quotes 0.242) only if the endpoint confirms.
  Expected effect small (the marginal classes are a minority of the 281 suffix rounds).
  **Host part done 2026-12-07 evening; the decision needs one card run.** The replay does not depend on the
  MTP block and prints C1's table again: committed tokens of a 3-draft suffix round — answer k = 8+ 2.77
  (3,422 positions), tool call k = 6 2.80 (5,763), k = 7 2.91 (4,871), k = 8+ 3.59 (97,073). Against
  ≈ 2.86 the candidate is `[None, None, Some(7)]`, but both dropped classes miss the bar by 2–3 % on
  traces of another model, and they are ≈ 9 % of the positions under the rule: a gain of a few tenths of
  a percent at best, below the seed spread of an endpoint A/B. The logs of M1 cannot split suffix rounds
  by match length (no token ids, no k). So the round log now carries `match_k` (0 = MTP round) and
  `region` (`think` / `answer` / `call`, when a suffix policy runs) in the server and in
  `examples/bench.rs`, and `tools/suffix-by-k.py <rounds.jsonl>` prints tokens per ms per region and match
  length next to the MTP rounds of the same region. **Open (`card`):** the next `tools/bench-b7.sh` run
  gives that table for free; change `AUTO` only for a class that is below its region's MTP rate there.
  **Done 2026-12-07 22:25–22:35 (card runs from the desktop on the user's decision, level `high`, 0 kernel
  amdgpu messages; `bench/results/M2-20261207/`, its README, `run.sh`, `analyze.py`): `AUTO` stays never /
  8 / 6.** Instead of the region's average, each suffix round is held against the MTP time of **the same
  tokens**: four servers in turn (`--no-suffix`, `--suffix auto`, `--suffix 3`, `--no-suffix` again) on
  qwen-toolcall and qwen-patch × 30 seeds; speculation is exact, so all four give the same text on all 60
  requests (new `text_hash` in `bench-endpoint`'s rows) and the round logs tile the same positions; a
  round's MTP time = the MTP-only run's rounds over its positions, pro rata. Noise floor (second MTP run
  against the first): 1.0000 (95 % 0.9985–1.0020). New `bench-endpoint --warm` (`cache_prompt: true`: all
  but one prompt token reused, 3 ms of prompt time, a request ≈ 0.5–1 s) made 360 requests fit into 5
  minutes. **65536 context, not 131072:** beside a desktop of 2.04 GiB the 131072 load was refused 0.106
  GiB short (`refused-131072/`); the comparison is between rounds of one server, the absolute tok/s are
  not B7's. Suffix time ÷ MTP time of the same tokens (< 1 = the suffix round wins; rounds, tokens per round):

  | match | tool call | answer | thinking |
  | --- | --- | --- | --- |
  | 3 | 1.26 (216, 2.68) | 1.23 (29, 2.28) | 1.55 (110, 1.90) |
  | 4 | 1.02 (108, 3.31) | 1.38 (11) | 1.52 (51, 2.02) |
  | 5 | 1.27 (28, 2.64) | 1.96 (6) | 1.91 (51, 1.45) |
  | 6 | **0.86** (44 under `auto`, 3.93; 15 under k ≥ 3: 0.86) | none | 2.03 (32, 1.00) |
  | 7 | **0.86** (79, 3.96; 99: 0.84) | 1.57 (4) | 1.96 (28, 1.36) |
  | 8+ | **0.90** (906, 3.77; 949: 0.95) | 2.02 (11, 1.09; 10: 1.83) | 1.04 (16, 3.19; 95 % 0.89–1.28) |

  Tool calls: 6 is the right bar — k = 6 and 7 win by 14 % (intervals 0.83–0.88), more than 8+, where MTP
  is itself good (0.296 tokens per ms in calls against 0.248 in thinking); 4 is break-even, 3 and 5 lose.
  The replay's 2.80 tokens for k = 6 was the other model's traces: this model commits 3.93. Thinking: never
  is right at every length. Answer 8+: 11 rounds, and 8 of them are not answer text but **the round after
  `</tool_call>`**, which can only commit the end token (11.2 ms; an MTP round there 9.8); the 3 real ones
  accepted 0, 0 and 1 draft. Too few to move the bar: the class costs +0.13 % here and has no copy-like
  answer in these workloads. Endpoint, pooled tok/s (warm, 65536): MTP only 284.1 / 261.3, `auto` **295.8 /
  267.4 (+4.1 % / +2.3 %**; on the old block C4 had +10 / +5 %: MTP caught up), flat k ≥ 3 279.8 / 248.5.
  28.5 % of `auto`'s rounds are suffix rounds and commit 37 % of the tokens.
  Found on the way: (a) the end-token round → tried, exact, not kept (table "Tried and dropped");
  (b) the suffix index is built over the whole prompt inside the first round that may propose → C7;
  (c) `--suffix K` has no regions, its round log says `answer` everywhere (`analyze.py` takes the region
  from the `auto` run's round at the same position).
- [x] M3 `host` llama.cpp cross-check of the CPU oracle's MTP on the new block: `refs/mtp_{chat,code,text}`
  are dumps of the old block and their prompt ids were not stored. New dumps with
  `tools/tensor-dump/mtp-dump` (keep the old ones renamed), then `crates/reference/examples/mtp.rs`. The
  structure is unchanged, so this is a formality; `mtp_vs_reference` (GPU against the oracle) passed.
  **Done 2026-12-07 evening (CPU only; `bench/results/M3-20261207/`).** New prompts of 26 / 58 / 27 tokens,
  this time stored (`refs/mtp_*/ids.txt`, `prompt.txt`); the old dumps are `refs/mtp_*-20261204`.
  llama.cpp-rounding mode: **drafts 1–3 equal on chat, code and text**, catch-up argmax 26/26, 58/58,
  26/27, worst KL 2.9e-3. F32 oracle: drafts equal on all three, argmax 25/26, 58/58, 27/27, worst KL
  3.7e-2. Control, the old block on the same prompts: F32 worst KL 0.85 and the text drafts differ (as
  3.11 found on its chat prompt) — the new block is far less sensitive to activation rounding. The target
  rows `h_nextn` differ from llama.cpp's by rel. L2 0.10–0.16 in both modes and on both blocks (the dumps'
  `tgt_h.bin` are byte-equal old / new): a trunk-side difference that predates the update, not looked into.
- Stale and not ours to edit: the comment block of `~/.config/llm/llama-swap.yaml` (old hash, 246 / 243 /
  242 tok/s). The llama.cpp baseline of `research/00` (136 / 143 / 147) was measured with the old block;
  G4 reruns it anyway.

## K — GPU graph and kernels (guide pp. 7–8, P1; old 5.2, 5.4, 5.5, 5.7)

Measured lesson (old 5.2): a step with every kernel family removed and all 629 barriers kept takes
0.04 ms — dispatch count and barriers are not the cost; each mid-size mat-vec's own speed is. Fuse where a
profile shows a stage is bound by its start-up or its loads, not to lower a count.
Per layer today: mixer 2 dispatches, GDN 6, attention 11, MoE 12.
**B8 (2026-12-07) put this section first:** routed experts 20–25 % and GDN 18–22 % of a round, attention
12–22 % (rising with depth: `attn_topk` 0.4 / 0.6 ms at 20K / 64K), mixers 9–14 %. The round reads its
bytes at 37–45 % of the roof; GDN (425 GB/s) and the mixers (276) are furthest from it, the routed
experts (515) and the LM head (615) closest. Order by gain at the roof: K2 ≈ K3 > K4 > K5.
**K1 (2026-12-07) refined it: K2 → K6 (4-column dense shape, then the routed `mvr_*` kernels) → K3 → K5;
K4 first only for deep contexts.**

- Per-column cost is now also the gate for wider windows (C5): a column past 4 costs ≈ 2.0 ms (dense
  mat-vecs 0.6–0.75, the rest 1.36); suffix rounds of 8 columns pay below ≈ 1.25 ms.
- [x] K1 `card` Dispatch trace of one verify round (from B8): per group dispatches, barriers and µs for
  1 … 4 columns; pick the order of K2–K5 from it. **B8 gave 2 and 3 columns** (per-kernel µs and
  dispatches in `profile.jsonl`, `timed_us`; 945 / 949 dispatches, 629 barriers); 1 and 4 columns:
  `window_profile`. Barriers per family not split.
  **Done 2026-12-07 22:36 (card run from the desktop with M2, level `high`, 0 kernel amdgpu messages;
  `bench/results/K1-20261207/window_profile_groups.log`).** `Timings::barriers` (the recorder notes the
  barrier count at every timestamp; timed recordings only) and a group per timed operation from the
  recording order (`tests/window.rs` `groups`); `window_profile` prints per kernel and per group. ≈ 1.6K
  tokens of context, 65536 F16 K/V, GPU µs per window with timestamps (untimed wall 6.04 / 7.24 / 8.56 /
  10.30 ms):

  | group | 1 col | 2 | 3 | 4 | per added column | dispatches | barriers |
  | --- | --- | --- | --- | --- | --- | --- | --- |
  | MoE (routed 1,071 → 3,006, router + route + combine 572 → 805, shared 88 → 82) | 1,731 | 2,405 | 3,062 | 3,893 | 721 (49 %) | 480 | 240 |
  | GDN | 1,634 | 1,956 | 2,311 | 2,791 | 386 (26 %) | 180 | 150 |
  | mixers | 933 | 1,107 | 1,306 | 1,478 | 181 (12 %) | 163 (166 at 4) | 163 |
  | attention | 1,108 | 1,161 | 1,239 | 1,447 | 113 (8 %) | 110 | 70 |
  | LM head | 470 | 488 | 565 | 605 | 45 | 1 | 1 |
  | sampler | 86 | 130 | 134 | 177 | 30 | 3 (12 at 4) | 3 |
  | PLE | 70 | 77 | 88 | 94 | 8 | 3 | 2 |
  | **window** | **6,036** | **7,325** | **8,708** | **10,487** | 1,484 | 941 (953) | 629 |

  The split inside the MoE is soft: dispatches between two barriers overlap, a timestamp charges the
  time to whichever comes later (the shared expert's 200 dispatches show 88 µs). Dispatch and barrier
  counts do not grow with the columns (only the sampler's and one combine). **Order for the section:
  K2 (GDN, the largest group at 1–2 columns: `mv_q5_k` 806 µs, `gdn_delta_win` 267, `ssm_out` inside
  `mv_q8_0`) → the routed kernels `mvr_iq4_xs` / `mvr_q4_k` under K6 (990 → 2,983 µs, 664 per added
  column = 45 % of it; no K box named them) → K3 → K5; K4 first only for deep contexts (here top-k is 14 µs; B8:
  0.4 / 0.6 ms at 20K / 64K).** **The fourth column is dearer than the third: +1,289 / +1,383 / +1,779 µs
  for column 2 / 3 / 4**, and the surplus sits in the dense mat-vecs — `mv_q8_0` +81 / +110 / +274,
  `mv_q5_k` +169 / +223 / +284, `mv_f32` +54 / +44 / +126 (the attention group, whose own kernels stay
  flat, +53 / +78 / +208 through its projections) — not in the routed kernels (+626 / +679 / +688
  together). Same picture in three runs of the profile. M1's break-even for an ungated third draft is a
  column of ≈ 1.4 ms: a fourth column at the third's price would be there → K6, the 4-column shape of
  the dense mat-vecs first.
- [x] K2 `card` GDN (30 layers; qkvz Q5_K is 519 MB per token at 727 GB/s): min-term activation sums once per
  input instead of per row — written by the producer of x, one 16-byte load per unit (old A6; done for
  Q4_K in `mvr_q4_k`); `beta_alpha` inside the qkvz dispatch; conv + delta + gnorm in one tile-owning
  kernel. (old 5.2, 5.5)
  **Step 1 done 2026-12-07 23:00–23:05 except its endpoint number (card runs from the desktop on the
  user's decision, level `high`, 0 kernel amdgpu messages; `bench/results/K2-20261207/`, its README,
  `run.sh`): qkvz with the activations in registers, `kernels/mvd_q5_k.comp`.** The form of
  `mvr_iq4_xs` with real columns: a lane owns one sub-block (32 columns of K) of a row — five 16-byte
  loads, the four 5-bit quants of a word built in one shift / mask / or — keeps its 32 activations per
  column and their sum (the min term, old A6) in registers and walks down the rows; 2 waves per row, 4 row
  streams, halves joined through shared memory; `precise` sums, so a column is the same arithmetic at any
  `NCOL`. Step and window both use it (`MatVec::dense_rows`; `MVD=0` = the skeleton, `MVD_RPG` = rows per
  workgroup). **Gates:** `mvd_q5_k_host` (the kernel's arithmetic on the CPU against the f64 reference,
  no GPU: 1.4e-8); `matvec_all_types` qkvz 2.25e-8 (worst of all types 9.5e-8); `mv_cols` 2 / 3 / 4
  columns bit-identical to its 1-column calls, against the skeleton max |d| 1.4e-6 at |y| ≤ 2.19;
  `gdn_vs_reference` out 1.0e-6, state 1.2e-6; `window_vs_steps` F16 and `KV_Q8=1` 0 of 2,400 positions
  differ (run at 32 rows per workgroup; the rows' arithmetic does not depend on it).
  **Cold chain, µs per layer for 1 / 2 / 3 / 4 columns** (min of 25, three runs each within 0.6):

  | qkvz | 1 | 2 | 3 | 4 |
  | --- | --- | --- | --- | --- |
  | skeleton (`mv_q5_k`, 16 lanes per row) | 23.7 | 27.3 | 34.3 | 39.0 |
  | rows, 16 per workgroup | 21.6 | 23.1 | 25.3 | 28.6 |
  | rows, 32 | 23.3 | 24.1 | 23.6 | 26.4 |
  | **rows, 64 (default)** | **20.6** | **21.0** | **22.0** | **24.9** |
  | rows, 128 | 20.5 | 21.7 | 24.2 | 27.2 |

  One column 729 → 840 GB/s; an added column 3.6 / 7.0 / 4.7 → 0.4 / 1.0 / 2.9 µs. **Window (`window_profile`,
  two runs each, interleaved):** the kernel 808 / 977 / 1,194 / 1,478 → 710 / 736 / 749 / 964 µs; GDN
  group 1,632 / 1,966 / 2,316 / 2,798 → 1,527 / 1,716 / 1,874 / 2,287; all kernels 6,030 / 7,345 /
  8,635 / 10,470 → 5,940 / 7,143 / 8,229 / 9,999 (an added column 1,480 → 1,353); **untimed wall 5.97 /
  7.26 / 8.55 / 10.28 → 5.93 / 6.94 / 8.13 / 9.77 ms (3 columns −0.42 ms = −4.9 %)**. At 32 rows per
  workgroup `hc_up_q6_k` reads 345 → 420–453 µs for 1–2 columns and the 1-column wall gains nothing
  (5.93–6.06); not at 16 / 64 / 128 — not looked into.
  **Through the endpoint (23:11–23:18, `endpoint.sh`, `analyze.py`; same conditions):** first the gates on
  the shipped shape — `window_vs_steps` 0 of 2,400 positions differ, `greedy_vs_reference` 768 / 768
  argmax equal, 0 near-ties, worst KL 9.9e-4 — then four servers in turn on one build (`MVD=0`, new, new,
  `MVD=0`; serving config, 65536 context as in M2, `--warm`, 5 seeds; not B7's protocol, so compare
  inside the run). Both repeats give the same text on all 25 requests and tok/s within 0.3 %. Old → new,
  mean of the two servers:

  | | copy | long | reason | qwen-toolcall | qwen-patch |
  | --- | --- | --- | --- | --- | --- |
  | median tok/s | 250.6 → 261.0 | 257.6 → 266.5 | 253.3 → 254.2 | 293.8 → 305.6 | 271.5 → 282.2 |
  | pooled tok/s | 252.1 → **262.9** | 252.4 → **264.5** | 247.1 → **256.9** | 296.3 → **308.6** | 270.0 → **275.3** |
  | round, ms | 8.96 → 8.62 | 9.64 → 9.29 | 8.94 → 8.60 | 10.23 → 9.82 | 9.97 → 9.53 |
  | same text, old = new | 0 / 5 | 0 / 5 | 0 / 5 | 5 / 5 | 4 / 5 |

  **A round is 3.6–4.4 % shorter (trunk wait −0.36 … −0.48 ms), pooled decode +4.0 … +4.8 % on copy /
  long / reason and +4.2 % on qwen-toolcall.** The kernels sum in different orders, so sampled texts part
  (last bits of the logits): `reason`'s median of five other texts moves by +0.4 % only while its rounds
  (1,159 in both, by chance) are 3.8 % shorter; qwen-patch has one other text with fewer tokens per round
  (2.69 → 2.62), hence +2.0 % pooled against +3.9 % median. GTT grows by workload in all four servers
  alike (353 → 1,945 MiB: parked sequences and checkpoints, `Heap::Host`). The B7 protocol number
  (131072, cold) is not measured: the next `tools/bench-b7.sh` run gives it.
  **`beta_alpha` inside the qkvz dispatch: not built.** Its own dispatch runs beside qkvz (no barrier
  between them) and costs 0.4 µs per layer by timestamp (`gdn_vs_reference`, hot) — ≤ 12 µs per window.
  **conv + delta + gnorm, bound from the same profiles:** `gdn_conv_win` 62 / 91 / 114 µs and `gdn_gnorm`
  96 µs per window for 1 / 3 / 4 columns (≈ 160–215 µs, ≈ 2 % of a round) is all a fusion can remove;
  `gdn_delta_win` (261 / 410 / 484) is state traffic and arithmetic that stay. One kernel that owns a
  head needs 16 workgroups (q and k of a key head serve two value heads, and the conv window is committed
  in place) — too few for 96 compute units. Cheaper routes to the same end: (a) the conv as the epilogue
  of `mvd_q5_k` at 128 rows per workgroup (= one head: lane t then holds channel t exactly as
  `gdn_conv` does) — but 128 costs 2.2 µs per layer at 3 columns against 64, about what the conv
  dispatch costs; (b) the gated norm as the prologue of a rows-walking `ssm_out` kernel (Q8_0, K 4096: a
  lane owns one block = 32 channels, a head = 4 lanes), which is K5's register form for `ssm_out`
  (≈ 390 µs per window against a roof of 290) with `gdn_gnorm` folded in. (b) changes the summing order
  of the norm, so the plain step has to run the same kernel. Next: (b), measured on its own.
  **(b) measured 2026-12-07 23:39–23:49 (card run from the desktop on the user's go-ahead, level `high`,
  590 s, 0 kernel amdgpu messages; `bench/results/K2b-20261207/`, its README, `run.sh`): the fusion is
  dropped; the register form of `ssm_out` / `attn_output` alone takes 1.4 % off a 3-column window and
  passes every exactness gate. Default since the second run (below); K2 closed.**
  Built: `kernels/inc/rows_q8_0.glsl`, the row walk for Q8_0 with K 4096 — a lane owns one block (34 B,
  32 columns of K) of a row and keeps its 32 activations per column in registers; 128 lanes = 4 waves per
  row, one or two row streams (workgroup of 128 or 256 threads), 8 … 64 rows per workgroup; odd blocks sit
  2 bytes off the 4-byte grid, so a lane loads the 9 aligned words over its block and shifts by 16 bits
  where its block is even. On it `mvd_q8_0.comp` (a plain mat-vec; `MVD=q5_k,q8_0`, shape `MVD8_RPG` /
  `MVD8_WG`, default 16 / 256) and `gdn_out_q8_0.comp` (the gated norm as the prologue, the window's
  store copy as the epilogue: 5 dispatches and 3 barriers per layer instead of 6 and 4; a head = 4
  neighbouring lanes, y never written to memory, every workgroup computes it again from o and z).
  **Gates.** Host: `mvd_q8_0_host` 6.7e-9 against f64. Fused kernel, all 8 shapes (`gdn_out_fused`):
  4.2e-8 against the f64 norm + mat-vec, 2–4 columns bit-identical to 1-column calls, store exact.
  `mvd_q8_0`: `matvec_all_types` 1.0e-8; `mv_cols` at 4 shapes 2 / 3 / 4 columns bit-identical, against
  the skeleton max |d| 3.6e-7 at |y| ≤ 2.27 (`ssm_out` and `attn_output`); `gdn_vs_reference` out 1.0e-6,
  state 1.2e-6 (as before); `window_vs_steps` F16 and `KV_Q8=1` 0 of 2,400 positions differ;
  `greedy_vs_reference` 768 / 768 argmax equal, 0 near-ties.
  **GDN output (norm + mat-vec), cold chain, µs per layer for 1 / 2 / 3 / 4 columns** (min of 25):

  | | 1 | 2 | 3 | 4 |
  | --- | --- | --- | --- | --- |
  | `gdn_gnorm` + `mv_q8_0` (16 lanes per row) | 13.5 | 15.0 | 16.6 | 18.4 |
  | **`gdn_gnorm` + `mvd_q8_0`, 16 rows / 256 threads** | **12.8** | **13.6** | **14.8** | **16.0** |
  | fused, 8 / 128 | 12.0 | 13.8 | 15.4 | 16.6 |
  | fused, 16 / 128 | 12.0 | 13.5 | 15.4 | 17.4 |
  | fused, 16 / 256 | 12.0 | 13.9 | 15.8 | 18.5 |
  | fused, 32 / 256 | 11.7 | 13.7 | 15.3 | 17.2 |

  (fused 8 / 256: 12.2 … 20.9; 32 / 128: 15.5 … 23.9; 64 / 256: 16.8 … 27.8; 64 / 128: 27.3 … 42.1 —
  32 workgroups leave compute units idle.) The mat-vec alone (`mv_cols`): `ssm_out` 11.7 / 13.3 / 14.9 /
  16.6 → 11.1 / 11.9 / 13.1 / 14.2 at 16 / 256, 11.0 / 12.0 / 12.5 / 13.6 at 8 / 128, 10.8 / 11.3 / 12.5 /
  14.3 at 16 / 128, 11.4 / 13.2 / 15.5 / 15.3 at 8 / 256; `attn_output` (10 layers = 89 MB, inside the
  Infinity Cache: not cold) 6.4 / 8.0 / 10.2 / 12.3 → 6.4 / 8.2 / 10.0 / 11.6 at 16 / 256, **5.2 / 6.3 /
  7.8 / 9.2 at 8 / 128**, 5.3 / 6.5 / 8.2 / 9.9 at 8 / 256, 7.3 / 9.0 / 10.3 / 12.0 at 16 / 128.
  **Window (`window_profile`, two passes, 10 configs interleaved; µs per window by timestamps):**
  `ssm_out` 389 / 416 / 506 / 599 → 359 / 390 / 428 / 472 on `mvd_q8_0` (16 / 256), `attn_output` 135 /
  168 / 190 / 215 → 132 / 140 / 149 / 158; `gdn_gnorm` 97 at any column count. The fused kernel 432 /
  510 / 582 / 654 against 456 / 487 / 525 / 566 for the two dispatches on `mvd_q8_0`: **24 µs better at
  one column, 23 / 57 / 88 µs worse at 2 / 3 / 4** — a column of the prologue (o and z loaded and the norm
  computed in each of 128–256 workgroups) costs ≈ 2.5 µs per layer against 1.2 in the plain walk, more
  than the dispatch and barrier it saves. Untimed wall, 1 / 2 / 3 / 4 columns: old 5.91 / 7.02 / 8.03 /
  9.73 ms; **`mvd_q8_0` 5.87 / 6.94 / 7.92 / 9.52 (3 columns −1.4 %, 4 columns −2.1 %)**; fused without
  `mvd_q8_0` 0.998 … 1.013 of old at 3 columns over the four shapes, with it 0.991 … 1.014 (`choose.txt`).
  **Through the endpoint (`MVD=q5_k,q8_0` against the default, four servers in turn, 65536, warm, 5
  seeds; `analyze.txt`):** a round 1.2–1.5 % shorter on reason / qwen-toolcall / qwen-patch (trunk wait
  −0.10 … −0.15 ms), pooled decode reason 255.9 → 259.4 (+1.4 %), **qwen-toolcall 307.7 → 312.3 (+1.5 %,
  same text on 5 / 5)**, qwen-patch 274.8 → 278.7 (+1.4 %, 4 / 5). copy and long give other texts with
  other tokens per round (2.27 → 2.36 and 2.46 → 2.39), so their tok/s (+3.9 % and −1.8 %) are not the
  kernel; both repeats of each config give the same text on 25 / 25. During the first new server the
  card held 0.8 GiB more (22.5 → 23.3 GiB, the desktop): its copy rounds are 1.7 % longer than the
  second's.
  **Left open by that run:** (1) the distance to the oracle in `greedy_vs_reference` moved more than in
  step 1 — worst KL reason 9.9e-4 → 1.0e-2, copy 3.5e-6 → 1.5e-3, code 5.6e-5 → 1.2e-6; median logits
  rel-L2 copy 2.9e-4 → 3.1e-3 — and `attn_output` on the new kernel had only been compared with the
  skeleton on one layer; (2) 8 / 128 was the better shape in the cold chains and measured in the window
  only under the fused kernel.
  **Second run, 2026-12-07 23:59 – 2026-12-08 00:03 (same conditions, 238 s, 0 kernel amdgpu messages;
  `run2.sh`, `run2/`): both settled, `q8_0` is in the default `MVD` set at 16 rows / 256 threads
  (`MVD=q5_k` = the skeleton for the two matrices).** (1) `mvd_q8_0_layers`: the kernel against f64 on
  every matrix it serves, 4 columns (uniform, a few large activations, mostly zeros, small) × 2048 rows —
  30 `ssm_out` worst 8.8e-8, 10 `attn_output` worst 8.4e-8, the same digits at all four shapes (a row's
  arithmetic does not depend on the shape). `attn_vs_reference` (800 tokens) without and with the kernel:
  every printed number equal (out-vs-oracle 8.9e-5, gated 7.3e-5, the same 4,579 / 4,347 / 123 f16 cache
  entries off the rounded oracle). So no matrix is computed wrongly, and the greedy numbers are the
  trajectory: the sums differ in the last bits, somewhere a routing or top-k choice falls the other way,
  the recurrent state carries it (they moved as much between earlier builds: copy 1.2e-4 at L1, 3.5e-6
  at step 1). That last step is by elimination, the position of the change was not looked for.
  (2) Window, `MVD=q5_k,q8_0`, three passes interleaved with old (`run2/choose.txt`), untimed wall for
  1 / 2 / 3 / 4 columns: old 5.90 / 7.03 / 8.05 / 9.74 ms; 8 / 128 5.87 / 6.91 / 7.89 / 9.53; 16 / 128
  5.86 / 6.89 / 7.90 / 9.51; **16 / 256 5.84 / 6.91 / 7.92 / 9.54 (−1.6 % at 3 columns, −2.1 % at 4)**;
  8 / 256 5.89 / 6.98 / 8.03 / 9.56. 8 / 128 is 0.42 % under 16 / 256 with passes 0.05–0.14 ms apart:
  below the 0.5 % set beforehand, so the shape that ran the gates and the endpoint stays.
  **K2 as a whole:** a 3-column window 8.55 → 7.92 ms (−7 %) with step 1 and (b). Left for other boxes:
  `ssm_out` alone is at 11.1 µs per layer cold against ≈ 9.7 for its bytes (K6);
  `gdn_delta_win` 260–470 µs per window is state traffic (R1); the shared expert's Q8_0 mat-vecs (K 2048
  and 512: other shapes, 382–550 µs per window in `mv_q8_0`) are K5's.
- [x] K3 `card` MoE: `moe_route` writes the hit-list metadata the expert kernels need; shared expert gate / up
  on one activation load; `moe_combine` folded into the down epilogue. Dropped before: gate + up + SwiGLU
  in one kernel, route by rank. (old 5.2)
  From K6 (third run): the routed kernels are bound by their instructions (165 per row and wave for
  gate / up, of them 40 the dot), and the shared read lost only because its row loop computes all NCOL
  columns for every workgroup. One loop per hit count, chosen outside the row loop, keeps the sharing
  (−7 / −16 µs per layer at 3 / 4 columns in gate + up) without that: ≈ −22 % instructions at 3 columns
  by the block sizes. Gate: `mv_cols` (the same bits as the 1-column kernel).
  **Shared read with one row walk per hit count: built, exact, not faster — the default stays a read
  per column (card run 2026-12-08 01:35, from the desktop on the user's go-ahead, 56 s, 0 kernel amdgpu
  messages; `bench/results/K3-20261208/`).** `mvr_iq4_xs` / `mvr_q4_k` now take their row walk from
  `inc/mvr_*_walk.glsl`, instantiated for one and for two columns; `main` picks by the hit count outside
  the loop (1 → one column, 2 → two at once, 3 → two and then one, 4 → two and two; a second pass reads
  the rows again). Checked without the card (`tools/shaderstats.sh`): **the 1-column kernels compile to
  the same code as before, instruction for instruction** (plain steps and the default cannot have
  changed); row loop 165 / 189 instructions for one / two columns in gate / up; `mvr_q4_k` keeps 16
  waves per SIMD at every `NCOL`, `mvr_iq4_xs` 12 from `NCOL` 2 on (was 12 / 9 / 8). `mv_cols` with
  `MVR_DEDUP=1`: experts with 1, 2, 3 and 4 hits bit-identical to the 1-column kernel (the only gate
  that ran on this form). **Cold chains** (8 / 13 / 17 / 21 distinct experts, µs per layer, 1 … 4
  columns), a read per column → shared: gate + up 12.7 / 23.0 / 27.7 / 34.8 → 12.4 / 21.6 / 25.7 / 31.9
  (−6 … −8 %; the old shared form: 32.5 / 44.2 at 3 / 4), down 7.7 / 11.4 / 14.9 / 18.3 → 7.7 / 11.7 /
  14.6 / 17.2. **Window (`window_ab`, two processes), shared − base: +47 / +6 µs at 2 columns, +216 /
  +83 at 3, −38 / −80 at 4** (the old form: +100 / +430 / +570): the rule (3 columns at least 0.5 %
  shorter in both) fails, so no further gates and no endpoint run. The estimate above was wrong twice:
  the chains give a third of it, because with fewer instructions the kernels meet their memory floor
  (17 distinct experts = 18.9 MB of gate + up per layer in 25.7 µs = 736 GB/s; the instructions bound
  them only upward), and the window gives none of it at 2–3 columns — real rounds have ≈ 2 experts per
  layer that three columns share (B5: 12.7 / 17.0 distinct), whose workgroups take the second pass; why
  the window loses what the chain gains was not separated. The kernels stay behind `MVR_DEDUP=1`.
  **`moe_route` in one pass: built, exact, slower — dropped (second run 01:41, `run2.sh`, `run2/`; 42 s,
  0 kernel amdgpu messages).** Every thread read all 256 logits, counted those before its own in the
  order (logit descending, index ascending) = its rank, and took their maximum on the way; the sum of
  the exponentials as before: 3 workgroup barriers instead of 37. `moe_route_scan`: ids and weights of
  4 columns bit for bit on six logit sets (ties, all equal, ±0, wide), ids against a CPU sort. Alone in
  hot chains the round-by-round kernel takes **2.9 µs per dispatch, the one-pass form 5.4** (64 loads
  and ≈ 2,000 instructions per thread cost more than 34 barriers); window +142 … +325 µs at every
  column count in two processes. Removed from the tree (`run2/tree.patch`, `run2/window_ab.rs`). The
  5.2 µs that the per-dispatch timestamps show for `moe_route` are 2.9 when it runs alone: the kernel is
  116 µs per window (40 × 2.9), of which a dispatch floor of 0.8 stays.
  **Not built, bounded from the profiles:** the shared expert's gate / up on one activation load — the
  whole shared family costs 76–176 µs per window by ablation (K6, third run), a fused pair could save
  a part of that, with other result bits (its register form is K5's); `moe_combine` folded into the
  down epilogue — 88–107 µs per window by timestamps (2.4 µs hot per dispatch; timestamps overstate
  dependent small kernels, as they did for `moe_route`), and the down kernel's workgroups each own one
  slot, not the eight a combine needs. Both under 1 % of a window. **K3 closed without a gain:** the
  routed experts keep the form of K6 (a read per column), which reads its distinct bytes at ≈ 690 GB/s
  in the chains; what is left above their memory floor is ≈ 0.1–0.2 ms per 3-column window.
- [x] K4 `card` Attention: top-k is one workgroup (33–59 µs per layer, 10 layers per token) → select in
  parallel; `attn_combine` runs serially over the chunks (15–24 µs). (old 5.2)
  **Offline part, 2026-12-08 (no card time; `bench/results/K4-20261208/run.sh` is the card run).** Reading
  the first top-k: thread 0 walks the 256 bins of each of the 4 radix passes in a row (one shared load and
  a compare per bin, ≈ 33 µs already at nv 649 = old 5.2's number), every pass re-reads the scores from
  memory, and the 8-bit top digit puts nearly all keys into 2–3 bins (shared atomics on one address).
  The first combine walks the chunks twice with one dependent load per step. New forms, meant to give the
  same bits (same threshold key, same tie rule, same summation order): `attn_topk` loads each thread's
  contiguous ≤ 32 keys once into registers (nv ≤ 32,768 = context 131072, asserted in
  `AttnKernels::record_topk`; loads in groups of 8 under a workgroup-uniform condition, index clamped,
  since a guard per load compiled to a branch and a wait each), selects in 3 passes of 11 / 11 / 10 bits,
  finds the digit with a workgroup scan over the bins (thread t holds 2 bins), and compacts with one scan
  of the two counts packed in 16-bit halves. `attn_combine`: thread c loads chunk c's m and l, the
  workgroup takes the max, e_c goes to shared memory (−1 = empty chunk), and the sums run in chunk order
  with the acc loads 11 at a time (index clamped; 11 loads before the first wait in the compiled code).
  No spill (`tools/shaderstats.sh`: 96 VGPRs, LDS 9,216 / 3,072 B). The first forms stay as
  `kernels/xp_attn_{topk,combine}.comp` (`ATTN_XP=1`, `AttnKernels::with_xp`); decode and prefill record
  both through `record_topk` / `record_combine`. Test `--test attn attn_xp_same_bits`: top-k at nv 513 …
  32,768 × 7 score distributions (spread, 8 levels, all zero, few positives, ascending, descending,
  random bit patterns) × 1–4 columns, new = first form bit for bit = `top_k`; combine with 1 … 33 filled
  chunks (NaN in the empty ones) × 1–4 columns, bit for bit and against f64; then hot chains of both.
  Not built: a top-k across several workgroups — with the serial walk gone, one workgroup should be a few
  µs; only if the card says otherwise. Side note: `tools/lint-lines.sh` fails at HEAD on
  `crates/engine/src/matvec.rs` (405 lines, from K5), and `cargo fmt` reformats three of K5's files.
  **Card run 2026-12-08 14:53–15:05 (from the desktop on the user's go-ahead, level `high`;
  `bench/results/K4-20261208/`, `run.sh`). Stopped after the endpoint's second server by one display-side
  amdgpu line (`REG_WAIT timeout … dcn32_program_compbuf_size` + HDR metadata, no ring timeout or reset);
  the control servers new2 / old2 did not run.** **Bits:** 224 top-k cases (7 distributions × 8 positions,
  nv 513 … 32,768, × 1–4 columns) and 48 combine cases: new = first form bit for bit = the CPU rule
  (combine vs f64 1.7e-7). Gates with the new kernels pass with the earlier numbers: attention vs oracle
  (2600 tokens, 6038 active selections, 2 boundary swaps vs the oracle as in old 5.2), window = steps (F16,
  Q8_0), prefill = steps, greedy = oracle 768/768. **Hot chain, µs per dispatch at 1 / 4 columns** (three
  passes within 0.1): top-k nv 649: 25.9 / 39.7 → **9.6 / 8.3**; nv 5,000: 34.0 / 43.4 → **9.9 / 8.9**; nv
  16,383: 49.9 / 55.4 → **11.7 / 11.0**; nv 32,767: 92.5 / 94.4 → **16.4 / 15.8**; combine 14.1 / 16.5 →
  **3.4 / 3.5**. **Depth (`round_profile`, xp / new / new2 / xp2, µs per round, per-dispatch timestamps):**
  window `attn_topk` 379–393 → 138–139 at 20K, 600–627 → 163–167 at 64K; window `attn_combine` 158–168 →
  55–58; draft `attn_topk` at 64K 58 / 112–120 → 16 / 33 (2 / 3 columns). Window GPU per round −479 / −402
  µs at 20K (2 / 3 columns), −398 / −488 at 64K; draft GPU −28 … −93; round wall −428 … −566 µs.
  **Endpoint, 131072, warm, 5 seeds, old (`ATTN_XP=1`) → new, pooled decode tok/s:** copy 295.9 → 300.0
  (+1.4 %), long 273.8 → 297.6 (**+8.7 %**, round 8.72 → 8.03 ms), reason 276.2 → 283.7 (+2.7 %),
  qwen-toolcall 338.2 → 356.4 (+5.4 %), qwen-patch 300.1 → 317.9 (+5.9 %); same text on 25 / 25. One pair
  without the drift control, but the gain follows depth as the profile says. The new forms are the default.
- [x] K5 `card` Mixer remainder: ≈ 6.4 µs per `hc_down` dispatch that no longer moves with the dot; the pair
  costs 7.5 µs more than its parts (not understood); register form for `mv_q8_0` in the window (`ssm_out`,
  shared expert: 947 µs over 220 dispatches) and for `hc_up` Q8_0 / Q5_K.
  (`ssm_out` and `attn_output` done in K2 (b), `mvd_q8_0`; the shared expert's shapes remain.)
  From K6 (third run): the Q8_0 skeleton with K 2048 at half its lanes (8 for `attn_q`, 16 for the
  shared gate / up and `attn_k` / `attn_v`) takes 0.25 ms off a 4-column window and costs 0.05 ms at 1–2
  columns. Build it with two partial sums per lane, joined as the first xor-shuffle step does: the
  bits of the 32-lane tree, so the lanes may follow the column count (4 columns only).
  **Offline part, 2026-12-08 (no card time; `bench/results/K5-20261208/run.sh` is the card run).**
  (a) **The ≈ 6.4 µs per `hc_down` are memory round trips in a row.** Its compiled code
  (`tools/shaderstats.sh` with `SHADERSTATS_ASM`) waits `vmcnt(0)` 8 times in the prologue (the
  `if (comb)` around each 16-byte load of `outv` became one branch per load) and then once per row of the
  walk (one row requested ahead, ≈ nothing to compute in between); 44 workgroups of 8 waves are ≈ 2 waves
  per SIMD, so no other wave hides the latency. `hc_up_q6_k` does the same with its 4 rows (each row's
  loads wait for the previous row's shuffles and shared store) and its inject copy at the start (a wait
  for `fin` before the first weight load). New forms, same arithmetic term for term and in the same
  order: `hc_down_q8_0` loads all rows of its group (`RPG`, spec constant 2, `HC_DOWN_RPG`, default 6 =
  44 workgroups for 260 rows) and r / outv / gamma (outv from r's address when there is no combine) in
  one block, 42 loads before the first wait at one column; `hc_up_q6_k` loads its 4 rows and the
  epilogue's inputs before anything waits and copies the inject logits last. No spill at 1–4 columns
  (192 / 192 / 256 / 256 VGPRs for `hc_down` at 6 rows; 7 and 8 rows spill at 4 columns). The first
  forms stay as `kernels/xp_hc_*.comp` (`HC_XP=1`; `HcShape`, `Decoder::set_hc_shape`). Test:
  `--test hc hc_xp_same_bits` (fin, residual, mixed, inject bit for bit, 81 mixers × 1–4 columns ×
  combine × 4 … 8 rows per workgroup; then cold and hot chains of each form — the hot pair against its
  parts is the "7.5 µs more than its parts" question).
  (b) **Virtual lanes in the skeleton** (`VLPR`, spec constant 4 of `inc/matvec.glsl`): a lane stands in
  for VLPR / LPR lanes of the wider form, sums each one's units in that lane's order and joins them as
  that form's xor shuffles would. `virtual_lanes_host` (CPU, f32, 20,000 rows of mixed magnitudes): bit
  for bit. Side result of the same algebra: the plain 16-lane loop over a 32-unit row (aₗ + aₗ₊₁₆, then
  shuffles) already *is* the 32-lane form, so `attn_q` at 16 lanes has the bits of 32. `MV_NARROW`
  (syntax of `MV_RULES`) from `MV_NARROW_COLS` (default 4) columns on; gate `--test matvec
  mv_virtual_lanes` (each narrow shape's 1–4 columns = the own form's 1-column bits, then chains).
  `window_ab` runs the K5 configs by default (`AB_SET=k6` = K6's). Not built: the register form of
  `hc_up` Q8_0 / Q5_K — it serves only `output_hc` (once per window) and the MTP block's `hc_head`.
  **Card run 2026-12-08 02:02–02:03 (from the desktop on the user's go-ahead, 55 s, level `high`, 0 kernel
  amdgpu messages; `bench/results/K5-20261208/`, `run.sh`; a first start stopped after 14 s on a test bug
  — the MTP mixers are Q5_K — before any comparison failed).** **Bits:** 2,592 cases (81 mixers × combine
  × 1–4 columns × 6 / 4 / 5 / 8 rows) fin, residual, mixed and inject equal to the first forms; every
  `MV_NARROW` shape (11) at 1–4 columns equal to its own form's 1-column calls. **Cold chain, µs per
  mixer for 1 / 2 / 3 / 4 columns** (80 block mixers, minimum of 25, three passes within 0.15): first
  forms 10.4 / 12.2 / 14.8 / 17.0; new at 6 rows 8.6 / 10.7 / 12.9 / 14.5, **4 rows 8.4 / 10.1 / 11.9 /
  13.6**, 5 rows 8.6 / 10.4 / 12.5 / 14.0, 8 rows 9.0 / 11.0 / 13.4 / 15.6. **Hot chain** (one mixer ×
  100): part A 5.3 → 3.1 (6 rows) → 2.7 µs (4 rows), part B 3.35 → 2.75, the pair = its parts within
  0.1 µs in every form — TODO 5.5's "7.5 µs more than its parts" does not reproduce on this build.
  `MV_NARROW` chains (µs per matrix, own → narrow, 1 / 4 columns): `attn_q` 21.7 / 35.1 → 8×128 20.6 /
  26.6, 4×256 20.9 / 27.0, 8×256 20.5 / 28.0; shared gate / up and `attn_k` / `attn_v` 1.70 / 4.6 →
  16×64 2.05 / 3.4 (8×64 worse); shared down 1.54 / 2.6 → every narrow shape slower.
  **Window (`window_ab`, two processes, GPU µs, difference to base inside the rounds; base = new at 6
  rows):** base 5,873 / 6,862 / 7,521 / 9,022; first forms +70 / +69 / +69 / +132 and +76 / +58 / +32 /
  +138; 4 rows −43 / −103 / −91 / −4 and −65 / −128 / −86 / −124; 5 rows −26 … −148; narrowA (8×256,
  16×64) at 4 columns −63 / −144, narrowB (4×256, 8×64, shared down 4×256) −57 / −232. **The rule (first
  forms ≥ 0.5 % above base at 3 columns in both processes) failed: +0.92 % and +0.42 %**, so no gates and
  no endpoint ran. Noise of this A/B: narrowB runs base's kernels at 1–3 columns and shows +29 / −60 µs
  at 3. Second run prepared (`run2.sh`, `decide2.py`: base = 4 rows, against the first forms, 3 rows,
  narrowA / B, 16 rounds per process, the same rule).
  **Second run 02:06–02:11 (same conditions; `run2/`, `run2.sh`, `decide2.py`; a first start stopped after
  18 s: 16 rounds need more than the 6,000 prompt tokens `window_ab` took, now 12,000): the new kernels
  at 4 rows per workgroup and narrowB are the defaults (`HcShape::DEFAULT.down_rpg = 4`,
  `Shapes::DEFAULT.narrow`; `HC_XP=1` = the first forms, `MV_NARROW=` = no narrow shapes).** Window, GPU µs,
  base (new, 4 rows) 5,834 / 6,859 / 7,543 / 9,015 and 5,827 / 6,840 / 7,518 / 9,002; **first forms
  +146 / +117 / +155 / +253 and +123 / +121 / +152 / +253 (+2.0 % at 3 columns in both, +2.1 … 2.5 % at
  one)**; 3 rows −119 / −93 at 3 columns but +26 / +7 at one (rule: not adopted); narrowA at 4 columns
  −116 / −26 (fails), **narrowB −178 / −96 (−2.0 / −1.1 %)** — though in the chains its shared-down part
  (8 → 4 lanes) is slower at every column count (2.6 → 3.3 µs at 4); the rule took the list as written.
  The mixers' ablation cost: 856 / 776 / 903 / 1,061 and 723 / 760 / 887 / 930 µs (K6: 94 / 79 for the
  fourth column alone). **Gates with `HC_DOWN_RPG=4` and narrowB:** `hc_fused_vs_reference` 2.0e-7 /
  2.7e-7 / 3.7e-7 (as before); `hc_fused_cols` 16 cases bit-identical, cold chain 8.48 / 10.09 / 11.84 /
  13.60 µs per mixer; `window_vs_steps` F16 and `KV_Q8=1` 0 of 2,400 positions differ (windows up to 4
  columns: narrowB ran); `greedy_vs_reference` 768 / 768 argmax equal, 0 near-ties, worst KL reason
  1.0e-2, copy 1.5e-3, code 1.2e-6 — K6's numbers, the same bits. **The endpoint did not run:** the
  script's check stopped on two kernel lines at 02:10:59, "VM memory stats for a desktop client … is non-zero
  when fini" (a desktop client exiting; no reset, timeout or ring message). `run3.sh` = that endpoint part alone
  (old = `HC_XP=1` against the new defaults).
  **Third run 2026-12-08 13:26–13:30 (from the desktop on the user's go-ahead, 205 s, level `high`, 0
  kernel amdgpu messages; `run3.sh`, `run3/`): the endpoint, old = `HC_XP=1` against the new defaults,
  four servers in turn old / new / new2 / old2, serving config at 131072 (the load fitted beside the
  desktop), Q8_0 K/V, warm, 5 seeds.** The same text on 25 / 25 requests old = new, old = old2, new =
  new2, so tok/s compare directly (tokens per round equal per workload). Both servers of a kind pooled:

  | | copy | long | reason | qwen-toolcall | qwen-patch |
  | --- | --- | --- | --- | --- | --- |
  | pooled tok/s | 294.3 → **302.3** | 274.5 → **284.8** | 277.9 → **284.8** | 338.8 → **341.3** | 300.7 → **305.4** |
  | round, ms | 8.02 → 7.81 | 8.70 → 8.38 | 7.96 → 7.77 | 8.94 → 8.88 | 8.74 → 8.61 |

  **Pooled decode +0.7 … +3.8 %** (median new / old +1.7 … +3.5 %; trunk wait −0.13 … −0.32 ms per
  round). qwen-toolcall's small gain is new2 alone (336.9 against new's 345.7, a round 0.23 ms longer):
  drift between servers of the same build is that large there. Not B7's protocol (cold): compare inside
  the run. **K5 as a whole:** the mixer pair 10.4 → 8.4 µs per mixer at one column in cold chains, a
  3-column window −2.0 % in `window_ab`, 4-column windows another −1 … −2 % from narrowB; the "pair
  costs more than its parts" of old 5.5 does not reproduce. Not built: the register form of `hc_up`
  Q8_0 / Q5_K (once per window plus the MTP head), the shared expert's gate / up on one activation load
  (K3: under 1 % of a window).
- [x] K6 `card` Dense mat-vecs to the roof and the shape sweep per kernel (lanes per row, workgroup size,
  wave32 / 64, VGPR budget) at level `auto` and `high`. Reject shapes that spill. (old 5.5, 5.7)
  From K1: start with the 4-column form of `mv_q8_0`, `mv_q5_k`, `mv_f32` (the fourth column costs
  ≈ 0.4 ms more than the third; `RADV_DEBUG=shaderstats` for spilled VGPRs at `NCOL` 4), then the
  routed kernels `mvr_iq4_xs` / `mvr_q4_k` (664 µs per added column, ≈ 55 % of the roof on the bytes a
  second column adds).
  **Offline part, 2026-12-08 (no card time).** `tools/shaderstats.sh` (`crates/gpu/examples/shaderstats.rs`)
  compiles a kernel at a given shape on RADV's null winsys (`RADV_FORCE_FAMILY=navi31`: no hardware is
  opened, so it runs while the card is busy) and prints the driver's `shaderstats`. **No mat-vec kernel
  spills at any column count** (0 spilled VGPRs, 0 scratch bytes, wave32 and wave64): the dear fourth
  column is not a spill. VGPRs → waves per SIMD (wave32: 1,536 per SIMD in granules of 24, at most 16)
  for 1 / 2 / 3 / 4 columns:

  | kernel (shipped shape) | VGPRs | waves per SIMD | instructions |
  | --- | --- | --- | --- |
  | `mvr_iq4_xs` | 96 / 120 / 168 / 192 | 16 / 12 / 9 / 8 | 336 / 483 / 599 / 707 |
  | `mvr_q4_k` | 96 / 96 / 144 / 192 | 16 / 16 / 10 / 8 | 340 / 502 / 654 / 782 |
  | `mvd_q5_k` | 96 / 96 / 168 / 192 | 16 / 16 / 9 / 8 | 296 / 398 / 506 / 603 |
  | `mvd_q8_0` (256 threads) | 72 / 96 / 120 / 192 | 16 / 16 / 12 / 8 | 247 / 331 / 418 / 488 |
  | `hc_down_q8_0` | 96 / 96 / 192 / 192 | 16 / 16 / 8 / 8 | 560 / 824 / 1,121 / 1,393 |
  | `hc_up_q6_k` | 72 / 96 / 96 / 120 | 16 / 16 / 16 / 12 | 779 / 389 / 463 / 526 |
  | skeleton `mv_q8_0` (16 / 256, 32 / 64, 8 / 64), `mv_q6_k`, `mv_f32`, `mv_bf16` | 48 … 96 | 16 at every column count | `mv_q8_0` 497 / 717 / 802 / 982 |

  The register-form kernels hold 32 activations per column and lane, so their waves per SIMD halve by
  the third or fourth column; the skeleton's do not. Whether that costs time is the card's to say:
  `hc_down_q8_0` drops from 16 to 8 waves at the third column with no surplus in the K1 / K2b profiles,
  and `mvd_q5_k` pays +31 µs per window for 16 → 9 but +214 for 9 → 8. A column adds ≈ 100 instructions
  per row and lane group to a kernel of ≈ 300 (the dot of a column is already one `mul` + three `fmac`
  + one add per four weights): the surplus of the fourth column looks like the dense kernels leaving
  the bandwidth-bound regime, not like one defect. Not measured. (`hc_up_q6_k` compiles to 779
  instructions at one column and 389 at two — K5.)
  **Read from the records, to be measured:** the routed kernels cost 577 / 955 / 1,154 / 1,441 µs
  (`mvr_iq4_xs`) and 355 / 535 / 680 / 840 (`mvr_q4_k`) per window when they were built (old 5.5,
  2026-12-07 night, every column reading its eight experts itself), and 603 / 1,012 / 1,448 / 1,875 and
  377 / 615 / 820 / 1,111 since the shared read of a316a66 (`inc/expert_slots.glsl`: K2b profiles; other
  clock level and context, so only a lead). That commit was never A/B'd for speed (B5 says so), its
  kernels are the ones that fall to 9 / 8 waves, and their workgroups carry the `c < hits` branches
  although ≈ 70 % of them serve one column. `MVR_DEDUP=0` runs the 1-column kernel on 8 · columns slots
  again (the same bits: `mv_cols`).
  **Built for the card run (nothing changes a default):** the shape knobs are one struct,
  `matvec::Shapes` (`Shapes::from_env`; `MVR_RPG_IQ4` / `MVR_RPG_Q4K`, `MVR_DEDUP`, `MV_WAVE` = wave
  size of every mat-vec pipeline, `MV_WG`, `MV_RULES` = skeleton lanes × threads for single matrix
  shapes, beside the old `MVR`, `MVD`, `MVD_RPG`, `MVD8_*`); `--test mv_shapes` sweeps every kernel of
  the window in one process (cold chains, 1–4 columns, the window's column strides and far ones, the
  routed experts on id lists with 8 / 13 / 17 / 21 distinct experts as B5 measured);
  `bench/results/K6-20261208/run.sh` = sweep at `auto` and `high`, the picked shapes and the dedup in
  the window, gates and the endpoint on the winner.
  **Card run 2026-12-08 00:25–00:37 (from the desktop on the user's go-ahead, 667 s, 0 kernel amdgpu
  messages; `bench/results/K6-20261208/`, its README): the routed experts without the shared read are
  the default (`Shapes::DEFAULT.dedup = false`, `MVR_DEDUP=1` = a316a66's form); every other shipped
  shape stays.**
  **Routed experts.** Window (`window_profile`, three passes interleaved, level `high`), untimed wall
  for 1 / 2 / 3 / 4 columns: shared read 5.877 / 6.890 / 7.930 / 9.537 ms → **every column reads its
  experts itself 5.873 / 6.880 / 7.497 / 9.033 (3 columns −5.5 %, 4 columns −5.3 %)**. By timestamps:
  `mvr_iq4_xs` 602 / 1,010 / 1,458 / 1,876 → 602 / 987 / 1,240 / 1,507 µs, `mvr_q4_k` 381 / 620 / 825 /
  1,099 → 379 / 572 / 713 / 872, the routed group 1,064 / 1,710 / 2,305 / 2,998 → 1,061 / 1,641 / 2,002 /
  2,404; no other kernel moves. Cold chains on id lists with 8 / 13 / 17 / 21 distinct experts: gate + up
  12.7 / 22.3 / 33.7 / 46.8 → 12.7 / 23.1 / 27.7 / 35.5 µs per layer, down 7.7 / 12.5 / 16.4 / 24.7 →
  7.8 / 11.6 / 15.0 / 19.1. So the 2-column kernel of the shared read (12 waves per SIMD) costs what two
  reads cost, and the 3- and 4-column kernels (9 / 8 waves) cost more, although they read 480 / 777 MB
  less per 3 / 4-column round (B5). Why: third run, below. **Gates on `MVR_DEDUP=0`:** `matvec_all_types`
  worst 9.5e-8; `mv_cols` and `moe_cols` bit-identical; `moe_vs_reference` 614 cases, ids equal, out
  5.0e-7; `gdn_vs_reference` out 1.0e-6; `attn_vs_reference` (800 tokens) as in K2b; `window_vs_steps`
  F16 and `KV_Q8=1` 0 of 2,400 positions differ; `greedy_vs_reference` 768 / 768 argmax equal, 0
  near-ties, worst KL reason 1.0e-2, copy 1.5e-3, code 1.2e-6 — K2b's numbers, as they must be: the
  outputs are the same bits.
  **Through the endpoint** (four servers in turn, old / new / new2 / old2, serving config, 65536, warm, 5
  seeds; `analyze.txt`): the same text on 25 / 25 requests under both, so tok/s compare directly:

  | | copy | long | reason | qwen-toolcall | qwen-patch |
  | --- | --- | --- | --- | --- | --- |
  | pooled tok/s | 275.8 → **288.6** | 261.0 → **272.8** | 260.6 → **272.8** | 312.7 → **329.9** | 279.3 → **293.6** |
  | round, ms | 8.56 → 8.18 | 9.15 → 8.75 | 8.49 → 8.11 | 9.69 → 9.19 | 9.41 → 8.95 |

  **Pooled decode +4.5 … +5.5 %, a round 4.3–5.2 % shorter** (trunk wait −0.36 … −0.51 ms). Not B7's
  protocol (131072, cold): compare inside the run.
  **Sweep (`--test mv_shapes`, 231 shapes × 1–4 columns per level; `shapes.txt`).** Level: after the
  first two chains (clock ramp) `auto` and `high` give the same times within the noise and the same
  picks. Column strides: back to back (the window) against far apart changes nothing at 1–3 columns;
  at 4 columns the Q8_0 skeleton with K 2048 is 9–21 % slower back to back, the LM head 10–11 % faster
  at 2–4. Wave64: slower on the skeleton's small shapes and the head at their shipped lanes (router
  2.57 / 3.04 / 3.35 / 3.58, shared gate 1.91 / 2.93 / 3.88 / 4.69, head 468 / 522 / 608 / 687; best
  wave64 shape +8 … +44 % at 3 columns), `attn_q` equal up to 2 columns and slower at 3, gate + up ≈ 10 %
  slower without the shared read, down equal, the dense rows kernels faster (below); as one switch for
  all (`MV_WAVE=64`) the window is +0.7 % at 3 columns, −1.1 % at 4.
  Per kernel, µs per layer for 1 / 2 / 3 / 4 columns, shipped → best other shape:
  - Router (F32, 32 lanes / 64 threads) 2.38 / 2.70 / 2.84 / 3.03, LM head (32 / 256) 465 / 474 / 552 /
    653, `sh_down`, `beta_alpha`, both indexer projections: the shipped shape is the best at every
    column count (fewer lanes: router 3.7 at 16, 6.5 at 8; head 482 / 497 at 16 / 8).
  - `attn_q` (Q8_0, 8192 rows, 16 lanes) 21.5 / 22.3 / 24.4 / **34.7**; 8 lanes 21.0 / 22.5 / 24.4 / 27.9,
    4 lanes 21.9 / 22.7 / 24.2 / 25.1, 32 lanes 20.7 / 23.4 / 32.1 / 62.5. Shared gate / up and `attn_k` /
    `attn_v` (Q8_0, 512 rows, 32 lanes / 64 threads) 1.70 / 2.48 / 3.14 / **4.63**; 16 lanes 1.91 / 2.60 /
    2.70 / 3.34. **This is the fourth column of `mv_q8_0`**: it costs 0.8 µs more than the third in
    each of the 100 small dispatches and 8 µs more in each of the 10 `attn_q`, ≈ 165 µs per window (the
    profiles show 123). The Q8_0 skeleton falls off one column count earlier for every doubling of its
    lanes per row. Not changed: at 3 columns the gain is ≤ 0.44 µs per small dispatch
    against +0.21 at one column (every plain step pays that), `attn_q` gains only at 4, and other lanes
    sum in another order. For 4-column windows (C5, an ungated third draft): `MV_RULES=q8_0/2048/8192=
    8x256,q8_0/2048/512=16x64` is ≈ −0.2 ms per window by these chains, to be gated when that is built.
  - `mvd_q5_k` (64 rows per workgroup) 21.1 / 21.1 / 22.7 / 27.0; 16 / 32 / 128 rows are slower from
    the second column on (26.4 / 24.4 / 25.1 at 3); wave64 20.7 / 21.0 / 22.4 / 25.1. Its fourth column
    (+4.3 µs × 30 layers) has no shape that removes it.
  - `mvd_q8_0` (16 rows / 256 threads): `ssm_out` 11.2 / 11.9 / 13.1 / 14.3, `attn_output` 6.5 / 8.1 /
    10.1 / 11.7; 8 / 128: 11.0 / 11.9 / 12.4 / 13.6 and 5.3 / 6.4 / 7.9 / 9.3 — picked by the rule, in
    the window −22 µs = −0.2 % at 3 columns (K2b: −0.4 %), under the 0.5 % line again; 8 / 128 at
    wave64: 10.9 / 11.3 / 11.6 / 12.1 and 5.1 / 6.2 / 7.7 / 8.8.
  - Routed kernels, rows per workgroup: none beats the shipped 32 / 64 by the rule. Without the shared
    read at 3 columns: gate + up 30.6 / 28.0 / 27.7 / 27.6 for 8 / 16 / 32 / 64 rows (64 costs +21 % at
    one column), down 16.0 / 15.0 / 16.8 / 14.8 for 32 / 64 / 128 / 256 (256 costs +19 % at one column).
  **Second run, 00:41–00:42 (`run2.sh`, `run2/`; same conditions, 51 s, 0 kernel amdgpu messages), on
  the new default:** `mvd_q8_0` at 8 rows / 128 threads / wave64 (`MVD8_WAVE=64`) alone and with
  `mvd_q5_k` at wave64 (`MVD_WAVE=64`), three passes. By timestamps `mvd_q8_0` 490 / 528 / 576 / 630 →
  488 / 500 / 534 / 560 µs and `mvd_q5_k` 746 → 724 at 3 columns; the untimed wall does not show it —
  base 5.73 / 5.73 / 6.02 ms at one column and 7.30 / 7.34 / 7.87 at three over its passes (the desktop
  was in use: passes 0.38–0.57 ms apart), the two shapes 7.39–7.47 and 7.27–7.42. Neither passes the
  rule (0.5 % at 3 columns, not slower at one), so no gates ran and **both shapes stay unadopted;
  wave64 on these kernels has been timed but never compared with a reference**. An effect of ≤ 70 µs
  needs a quiet card (text console) or more passes than three.
  **Third run, 00:55–00:57 (`run3.sh`, `run3/`; same conditions, 52 s, 0 kernel amdgpu messages; timing
  only, no default changed): what the shared read paid for, and what the fourth column is made of.**
  New: `--test window_ab` (shape configs interleaved in one process through `Decoder::set_mv_shapes`,
  GPU span per window, the difference to base taken inside each of 10 rounds; then every family's cost
  per column count by ablation) — two processes agree within 5–15 µs on most cells and 50–70 on a few,
  where three passes of `window_profile` were 0.4–0.6 ms apart. Experiment kernels `xp_mvr_iq4_xs`, `xp_mvr_q4_k`,
  `xp_mvd_q5_k` and `--test xp_ladder` ran once and are not in the tree (sources in `run3/`): the
  shipped kernels with knobs that add one suspect at a time — `PAD` vec4 held in registers through the
  row loop (fewer waves per SIMD at the same work; control: the same loads not held), the NCOL-column
  code with one column in use, the ballot, the sharing. VGPRs of every variant: `run3/xp-stats.txt`.
  **(1) The shared read** (cold chains, µs per layer, gate + up at 3 / 4 columns of slots; `ladder.txt`):
  a read per column 27.5 / 34.5 → registers padded to the shared kernel's 9 / 8 waves 34.0 / 46.4, of
  which the padding's own loads are most (the same loads not held: 33.0 / 48.7 at 12 / 10 waves; held
  against not held at equal loads over the four paddings: +2.0, +1.9, +1.0, −1.0 µs at 3 columns, +0.8,
  +5.1, +3.0, −2.3 at 4) → **the NCOL-column
  code with every slot computing only its own column 39.3 / 59.6** → with the ballot 39.2 / 59.7 → with
  the sharing 31.9 / 43.6 (the shipped shared read: 32.5 / 44.2). Down: 14.9 / 18.4 → padded 16.8 / 21.8
  (not held 16.7 / 21.2) → 19.3 / 30.8 → 19.7 / 31.4 → 16.4 / 23.2. **So neither the waves per SIMD (0 … 5
  µs of gate + up's +12 / +25, ≤ 0.5 of down) nor the ballot (0) was the cost: it is the row loop of the NCOL-column
  kernel.** In the compiled code (`run3/blocks.txt`) that loop is one block without a branch — the
  compiler turned the `if (c < hits)` of every column into selects — of 165 / 205 / 243 / 276
  instructions for `NCOL` 1 … 4 (`mvr_q4_k`: 127 / 167 / 217 / 248): **every workgroup computes all
  NCOL columns of every row, whatever number it serves (≈ 70 % serve one).** Time follows the block:
  1.47 × / 1.67 × the instructions against 1.43 × / 1.73 × measured for gate + up. The sharing itself is
  worth −7 / −16 µs per layer (gate + up) and −3 / −8 (down), less than that loop costs. The routed
  kernels are therefore bound by their instructions, not by memory: at 4 columns 24 extra loads of
  cached activations per lane cost +14 µs, 1.67 × the arithmetic +25. A read per column in chains: gate + up
  12.6 / 23.1 / 27.5 / 34.5 — +10.4 / +4.5 / +7.0 per column for 256 / 512 / 768 / 1,024 workgroups of 8
  waves; steps at 384 workgroups (96 compute units × 32 waves) would fit that, not checked further.
  → K3: sharing with one loop per hit count, chosen outside the row loop (`hits` is uniform in a
  workgroup): by the block sizes ≈ −22 % instructions at 3 columns (say 11 experts with one hit, 5
  with two, 1 with three against 24 single reads); the registers of the widest loop then cost every
  workgroup ≤ 2 µs per layer. An estimate, not built.
  **(2) The fourth column** (`window_ab`, GPU µs per window, 1 / 2 / 3 / 4 columns, runs a / b): base
  5,971 / 6,950 / 7,704 / 9,266 and 5,982 / 6,858 / 7,727 / 9,280, **fourth column 1,562 / 1,554**.
  Differences to base inside the rounds:

  | config | 1 col | 2 col | 3 col | 4 col | fourth column |
  | --- | --- | --- | --- | --- | --- |
  | `lanes`: Q8_0 skeleton, K 2048, 8 lanes at 8192 rows and 16 at 512 (other bits: time only) | +48 / +51 | +55 / +59 | +14 / +9 | **−259 / −245** | **1,318 / 1,307** |
  | `w64`: `mvd_q5_k` and `mvd_q8_0` at wave64 | −1 / +6 | −10 / +9 | +15 / −12 | −100 / −86 | 1,507 / 1,509 |
  | `q8`: `mvd_q8_0` at 8 rows / 128 threads / wave64 | −13 / −10 | −44 / +9 | −60 / −111 | −92 / −89 | 1,581 / 1,559 |
  | `all`: lanes + w64 with q8's shape | +50 / +33 | −8 / −14 | −43 / −103 | −387 / −318 | 1,320 / 1,351 |
  | `shared`: the shared read again | +5 / −19 | +105 / +100 | +424 / +430 | +576 / +569 | 1,766 / 1,690 |

  The Q8_0 lanes alone put the fourth column under M1's ≈ 1.4 ms, but they cost ≈ 50 µs in 1- and
  2-column windows (the chains had said +21), so they have to depend on the column count — which a
  rule may only do if the bits do not: a lane that keeps two partial sums and joins them as the xor
  shuffle would (the first shuffle step pairs lane l with l ^ 16, the two halves one such lane holds)
  gives the 32-lane tree at 16 lanes' loads. → K5: that form, used from 4 columns on, with `mv_cols`
  as its gate. `mvd_q8_0` at 8 / 128 / wave64 is worth −60 … −110 µs at 3 columns and −90 at 4 (the
  second run could not resolve it), `mvd_q5_k` at wave64 only at 4; wave64 still needs its gates.
  By ablation (family = full − window without it; full 5,704 / 6,708 / 7,493 / 9,050 and 5,701 / 6,735 /
  7,455 / 9,041, columns 2 … 4: 1,004 / 785 / 1,557 and 1,034 / 720 / 1,586) the fourth column is routed
  496 / 519, attention 191 / 295, GDN 190 / 209, head 89 / 110, mixers 94 / 79, and ≈ 350–470 that shows
  only with the families together. The routed experts step 1,003 / 1,523 / 1,791 / 2,287: +520 / +270 /
  +500 (b: +565 / +180 / +520), the chain's pattern above — **the third column is the cheap one, not the
  fourth the dear one**; no shape of the sweep changes it. `mvd_q5_k`'s fourth column is not occupancy
  either: padded from 16 to 8 waves it loses ≤ 0.6 µs per layer at 1–2 columns (20.6 → 21.2, 20.9 →
  21.3) and 0.1–0.4 from 9 to 8 at 3, against +2.5 for the fourth column (21.9 → 24.4) at 9 → 8; at 6
  waves it loses 2–4.5.
  **K6 as a whole:** a 3-column window 7.93 → 7.50 ms (−5.5 %), decode through the endpoint +4.5 … +5.5 %,
  from one switch that leaves every bit as it was. At one column the dense mat-vecs read at 87–98 % of
  918 GB/s in cold chains (`qkvz` 21.1 µs for 17.3 MB, `ssm_out` 11.2 for 8.9, `attn_q` 21.5 for 17.8,
  head 465 for 417, router 2.38 for 2.1); what they cost above that is the columns. The fourth column
  now costs 1.54 ms (9.03 − 7.50; M1's line for an ungated third draft is ≈ 1.4): of it `mv_q8_0`'s
  share has a shape (third run: −0.25 ms, 1.31 ms left), `mvd_q5_k`'s +0.2 ms and the head's +0.1 ms
  are arithmetic per column that no shape removes, and the third column costs only 0.62 ms. Left for other boxes: the
  1-row / 64-row dispatches and the shared expert's shapes (K5), the routed kernels' own form (K3).
- [x] K10 `card` Instructions per weight in what the compiler makes of the window's mat-vecs (`tools/shaderstats.sh`
  with `SHADERSTATS_ASM`, RADV's null winsys, no card): the main row loop per 32 weights and lane.
  **`mvr_iq4_xs` (routed gate / up): 150 instructions (165 with `s_delay_alu`), of them 32 vector memory
  loads of the codebook** — `KV[nibble]` on a constant array becomes `s_getpc` + a buffer descriptor + one
  `buffer_load_b32` per weight (bit extract, shift by 2, load: ≈ 97 of the 150), against 2 loads of
  weight data. `mvr_q4_k` (routed down): 114, its nibbles extracted (`v_bfe_u32`) and converted
  (`v_cvt_f32_u32`) one by one where `mvd_q5_k` masks a word's four and converts bytes
  (`v_cvt_f32_ubyteN`). `mvd_q8_0`: ≈ 126, 17 of them the realignment of 34-byte blocks (→ K7);
  `mvd_q5_k` ≈ 106, at the float floor (≈ 2.5–3 per weight). No other window kernel keeps a table in memory.
  **Built 2026-12-08, both forms behind switches, the same bits:** `MVR_LUT` (spec constant 1 of
  `mvr_iq4_xs`): 0 = the constant array, 1 = `KV` in shared memory (16 floats, written by the first 16
  threads before the walk), 2 = a shared table of all 256 bytes (both nibbles per `ds_load_b64`, 105
  instructions and 16 shared loads instead of 32 memory loads); `MVR_Q4B` (spec constant 1 of `mvr_q4_k`):
  mask with `0x0F0F0F0F`, convert bytes (114 → 92 instructions). 1-column kernels at `MVR_LUT=0`,
  `MVR_Q4B=0` compile to the old code (336 / 340 instructions).
  **Card run 15:54–16:01 from the desktop on the user's word (`bench/results/K10-20261208/run.sh`, 462 s,
  desktop 1.8 GiB, 0 kernel amdgpu messages).** `--test matvec mvr_forms_same_bits`: every form against
  the first forms on all 40 layers' gate / up / down experts, 8 and 32 slots and the shared read at 2–4
  columns, shared and unique experts mixed: **600 cases bit-identical**. Cold chains, µs per layer at
  8 / 16 / 24 / 32 slots (3 passes within 0.15): gate `lut0` 8.42 / 10.70 / 14.49 / 19.26 → **`lut1` 7.20
  / 9.66 / 13.43 / 18.25** (−15 / −10 / −7 / −5 %), `lut2` 7.98 / 11.26 / 14.48 / 19.21 (fewer
  instructions, but slower than `lut1` from 2 slots on; bank conflicts of 32 lanes over 256 entries are
  the likely cause, not measured); up the same; down nibbles 7.33 / 10.79 / 14.57 / 17.89 → bytes 7.14 /
  10.54 / 14.21 / 17.50 (−2.5 %). `window_ab` (`AB_SET=k10`, two processes; base was `lut2` + bytes),
  gain over the first forms at 1 / 2 / 3 / 4 columns: **`lut1` + bytes +0.18 / +1.82 / +2.70 / +0.26 % and
  +0.31 / +1.09 / +2.96 / +1.94 %**; `lut2` + bytes −0.56 / +0.41 / +1.18 / −1.77 and −0.34 / −1.85 /
  +1.57 / −0.24; bytes alone +1.62 / +1.75 at 3. `decide.py` chose `lut1` + bytes; gates with `MVR_LUT=1`:
  `matvec_all_types`, `mv_cols`, `moe_vs_reference`, `window_vs_steps` (F16 and Q8_0 K/V),
  `greedy_vs_reference` pass. **Endpoint** (131072, warm, 5 seeds, old = `MVR_LUT=0 MVR_Q4B=0` / new /
  new2 / old2, the same text on 25 / 25 everywhere), pooled tok/s old, old2 → new, new2: copy 300.3, 302.1
  → 301.6, 306.7 (+1.0 %), long 294.7, 295.8 → 298.8, 299.0 (+1.2 %), reason 282.7, 287.0 → 290.4, 289.0
  (+1.7 %), qwen-toolcall 355.2, 359.8 → 362.9, 363.2 (+1.6 %), qwen-patch 315.2, 318.3 → 322.6, 323.1
  (+1.9 %); round on reason 7.83 / 7.71 → 7.62 / 7.66 ms. **`MVR_LUT=1` and `MVR_Q4B=1` are the defaults.**
  Lesson: a constant array indexed by a lane-varying value is a memory load per access on RADV; check the
  compiled code of every kernel that indexes one (prefill's `w16_iq4_xs` / `w16s_iq4_xs` and
  `unit_iq4_xs` use `KV` the same way, not examined).
- [x] K7 `card` Lossless repack at load (expert-major, aligned, scales apart) only where a micro-benchmark
  shows the native block layout is the limit: bit-identical values after the round trip, no second resident
  copy of the weights, cache keyed by model hash + layout version. (old 5.4)
  **Closed 2026-12-08 by the micro-benchmark: the native layout is not the limit, no repack is built.**
  The one layout cost on record is
  K10's: `mvd_q8_0` (`ssm_out`, `attn_output`; 40 matrices, 356 MB per token) loads 9 words per 34-byte
  block and shifts every other block by 16 bits. `kernels/xp_mvd_q8_0_rp.comp` = the same kernel
  (`inc/rows_q8_0.glsl` with `Q8_RP`) on a repacked matrix, quants `i8[rows][4096]` as an aligned
  plane and scales `f16[rows][128]` apart: 8 words and one 16-bit load per block, no shift, the same
  arithmetic. Compiled offline (`tools/shaderstats.sh`, whole kernel, wave32, 256 threads): 331 → 313
  instructions at 2 columns, 418 → 396 at 3, 488 → 473 at 4, VGPRs and waves unchanged; the shipped
  kernel's SPIR-V is byte-identical to HEAD's. `--test repack`: `repack_round_trip` (host, passes) and
  `mvd_q8_0_repack` (card): all 40 matrices repacked into a second copy for the test, bits against the
  shipped kernel at 1–4 columns, then cold chains of both forms. Script:
  `bench/results/K7-20261208/run.sh`. **Card run (desktop, level `high`, 1.9 GiB desktop, 0 kernel
  amdgpu lines; `repack.log`):** the repacked form is bit-identical on 160 cases (40 matrices × 1–4
  columns). Cold chains, µs per matrix (minimum of 25; 3 passes within 0.1), native → repacked: 1
  column 10.97–11.06 → 10.93–10.96, 2 columns 11.63–11.68 → 11.40–11.43, 3 columns 12.60–12.65 →
  12.36–12.41, 4 columns 13.83–13.86 → 13.57–13.73: **−0.1 µs at one column, −0.2 … −0.25 µs
  (≈ 2 %) at 2–4**, × 40 matrices ≈ 9–10 µs of a 7.5 ms window (0.13 %). That is below what the
  endpoint resolves and does not pay for a second on-disk layout, a cache keyed by model hash and a
  load path of its own. The other types have no layout cost on record (K10: `mvd_q5_k` at the float
  floor, Q4_K 144 B and IQ4_XS 136 B blocks are aligned, experts are already expert-major in the
  file); a repack of one of them needs its own measurement first. The experiment kernel and
  `--test repack` stay in the tree; nothing in the engine uses them.
- [x] K8 `host` A runtime switch and a plain path for every fused kernel (the fused mixer has none; routed
  experts have `MVR=0`, GDN / PLE windows `WIN_PLAIN`).
  **Done 2026-12-08.** `HC_PLAIN=1` (`HcShape::plain`, also
  `Decoder::set_hc_shape` inside one process): step, windows and the MTP block record the mixer through
  `Decoder::record_mixer` (`crates/engine/src/decode/mixer.rs`), which then takes the unfused kernels
  of old 4.6 — a copy of the residual, `hc_combine` in place on the copy, `hc_norm`, mat-vec, `hc_act`,
  mat-vec, `hc_mix` — column by column, each column on its own `HcScratch` (66 KiB per column added
  to the step and window scratch, 0.32 MiB in all). Not the bits of the fused forms (another order of
  the sums); windows and steps of the unfused form agree bit for bit. Host: build, clippy and
  `cargo test --workspace --release` pass. **Card (desktop, 65536, F16 K/V, 0 kernel amdgpu lines;
  `bench/results/K8-20261208/`, `run.sh` + one log per gate):** `--test window hc_plain_switch`
  (new): a step is 941 dispatches fused, 1,263 unfused; over 96 tokens the unfused logits are within
  1.1e-4 rel-L2 of the fused ones (bound 1e-3), 0 greedy picks differ, 39 unfused windows of 1–4
  columns = the unfused steps on every column. Default build `greedy_vs_reference`: argmax equal 256 /
  256 / 256, wrong 0. With `HC_PLAIN=1`: `window_vs_steps` 2,400 tokens, 1,423 windows, 0 positions
  differ; `greedy_vs_reference` argmax equal 254 / 256 / 255 with 2 / 0 / 1 near-ties, wrong 0, worst
  KL 1.1e-2 (fused 1.0e-2); `mtp_vs_reference` picks 43 / 43, drafts equal, worst rel-L2 1.7e-5. Cost
  of the unfused form in the same tests: generated token 5.16–5.18 → 5.68–5.82 ms (incl. logits
  download), 3-column window 8.88 ms. `spec_equals_plain` not run (console-only).
  Inventory of the other fused or batched forms and their plain paths (read, not run): routed experts
  `MVR=0`; dense mat-vecs with activations in registers `MVD=0` (or a list of types); GDN / PLE
  windows `WIN_PLAIN=gdn,ple` (1-column windows only); window score `ATTN_SCORE_WIN` (off = plain);
  first forms `HC_XP`, `ATTN_XP`, `ATTN_SPARSE_XP`; tiered attention `KV_SHALLOW=0` / `KV_HOT`; MTP
  cells `MTP_FULL_CELL=1`; prefill `PF_EXACT=1` (all GEMMs as f32 mat-vecs), `PF_MOE_MV`, `PF_INT2=0`,
  `PF_ATTN_WMMA`, `PF_F16`. Without a switch: `mtp_in` and the multi-column forms of attention and
  MoE in windows of 2–4 columns (their plain path is the step itself, which `window_vs_steps` compares).
  Found on the way, not from this change: `tools/lint-lines.sh` fails at HEAD
  (`crates/engine/src/matvec.rs` 405 lines, limit 400) and `cargo fmt --all --check` fails on
  `crates/reference/examples/bounds.rs`, so `check.sh` stops before clippy.
- [x] K9 `card` Integer dot products with int8 activations: a number-format change, behind `q91b`, last.
  **Closed 2026-12-08 by the micro-benchmark: integer dots do not buy time here, nothing enters the
  engine, `q91b` was not run** (speed first; the quality gate only if the speed is there). The toolchain has it: glslang 16.6 takes `GL_EXT_integer_dot_product`
  (`dotPacked4x8EXT` → `OpSUDot`), the device enables `shaderIntegerDotProduct` already, the card
  reports the packed 4×8 dots accelerated in every signedness, and ACO emits `v_dot4_i32_iu8` (null
  winsys). Candidate by P1 (5): the routed down projection, `mvr_q4_k`, where float arithmetic and
  conversions are 80 % of the row body. `kernels/xp_mvr_q4_k_i8.comp` (`inc/mvr_q4_k_walk.glsl` with
  `Q4_I8`, one column): a lane turns its 32 activations into int8 once (one scale per lane,
  max |x| / 127) and takes one integer dot per weight word; the min term keeps the float Σ x.
  Compiled: **row body 98 → 37 ops** (float 44 → 6, conversions 34 → 3), inner loop 157 → 96, but the
  whole kernel 287 → 386 ops: the quantisation is a prologue per workgroup, and a workgroup walks
  only 4 iterations at 64 rows — so the test also runs 128 and 256 rows per workgroup. The shipped
  kernel's SPIR-V is byte-identical to HEAD's. `--test int8dot mvr_q4_k_int8` (card): rel-L2 of the
  int8 outputs against the shipped kernel on uniform and on silu(a)·b inputs, then cold chains of
  both forms at 8–32 slots. Script: `bench/results/K9-20261208/run.sh`.
  **Card run (desktop, level `high`, 2.0 GiB desktop, 0 kernel amdgpu lines; `int8dot.log`).** Cold
  chains, µs per layer at 8 / 16 / 24 / 32 slots (minimum of 25; 3 passes within 0.1), float → int8:
  64 rows per workgroup (shipped) **7.26–7.33 / 12.73–12.78 / 18.73–18.78 / 24.17–24.34 → 6.72–6.82 /
  12.48–12.57 / 18.37–18.39 / 23.90–24.00** (−7 % at 8 slots, −1.5 … −2 % at 16–32); 128 rows 6.92 /
  13.78 / 20.35 / 25.41 → 6.81 / 13.18 / 19.5 / 25.0; 256 rows 8.97 / 13.19 / 18.93 / 26.14 → 8.36 /
  13.03 / 18.8 / 25.6. A row body of 37 instead of 98 ops saves 0.3–0.5 µs per layer: the kernel
  waits for its loads, not for its arithmetic (K6: the routed read at ≈ the roof in chains). × 40
  layers ≈ 12–20 µs of a 7.5 ms window, ≈ 0.2 %. **What the format costs:** rel-L2 of a slot's 2,048
  outputs against the float kernel over 1,280 products: uniform inputs median 6.6e-3, worst 1.9e-2;
  silu(a)·b inputs median 1.9e-2, 90 % 2.9e-2, worst 4.5e-2 — four orders above the 2e-6 of the float
  kernels, in every layer's MoE output. 0.2 % of a window does not pay for that, so no switch was
  built and the KL gate not asked. The dense kernels and the routed gate / up have less to gain (P1 (5),
  K6) and were not run. Not pursued; reopen only with a kernel whose time is its arithmetic. The
  experiment kernel and `--test int8dot` stay in the tree; nothing in the engine uses them. Not looked at: the routed
  gate / up (75 % of its body is the codebook, P1), the dense kernels (memory-bound at one column, K6).

- [x] K11 `host` → `card` The routed expert mat-vecs with their weight loads ahead (F28, 2026-12-09:
  a capture of `mvr_iq4_xs` and `mvr_q4_k` alone, `--test trace_chain mvr_chain`, one layer, read cold):
  50–65 % of a wave slot's time is one wait per block of a row — two or three `global_load`, then
  `s_waitcnt` for exactly those, ≈ 1.2–1.5 µs each — and 13–32 % of the slots are empty. The remedy of
  F25 (prefill expert GEMMs: −25 %, +8 % cold prefill): issue the next block's loads before the present
  block's arithmetic, with no load under a branch whose registers are copied at the join. Exact, so the
  gates are the bit comparisons (`mvr_forms_same_bits`, `window_own`), then the window and the endpoint.
  What it can return is open: these weights have to be read in any case (0.55 GB per column and
  token), and how much of the wait is latency and how much is traffic the capture does not say. Measure
  in `mvr_chain` first (1 and 3 columns), as F25 did in `exp_chain`.
  **Built and measured 2026-12-10 (`bench/results/K11-20261210/`, 0 kernel amdgpu lines): bit-identical
  and no gain — not adopted, `MVR_AHEAD` stays 0.** `inc/mvr_iq4_xs_walk.glsl`, `inc/mvr_q4_k_walk.glsl`,
  spec constant `AHEAD` (0 = the form before, unchanged in its instruction count: 346 / 326): the weights
  of 2 or 4 rows of a stream are loaded together (a row past the end from the matrix's last row, so no
  load stands under a branch), then the rows are computed; the compiled code issues 8 loads before its
  first wait. 96 VGPRs at one column as before, 120–144 at three (12 or 10 waves per SIMD against 16).
  `mvr_chain`, median µs per layer, two passes, the outputs' hash equal in every form:

  | | gate + up, 1 column | gate + up, 3 columns | down, 1 column | down, 3 columns |
  | --- | --- | --- | --- | --- |
  | AHEAD 0 (four runs) | 10.6–10.7 | 27.8–28.0 | 5.6 | 13.2–13.3 |
  | AHEAD 2 | 11.1, 11.1 | 27.2, 27.2 | 5.7, 5.7 | 13.2, 13.2 |
  | AHEAD 4 | 11.2, 11.2 | 27.8, 27.7 | 5.6, 5.6 | 12.9, 13.0 |

  +4 % at one column, −2.5 % at best at three: the wait F28 saw is the weights arriving, not a latency
  that overlapping hides — these kernels read their matrix once and are done. **What the capture does
  and does not say:** a wait on loads is a candidate, not a gain; F25's tiles were small and re-read
  per k-step (latency), these are the kernel's whole input (traffic). (The untraced timings of F28's run,
  23.0 / 65.7 µs for the same chains, were the disturbed ones.)
## P — Outside proposal of 2026-12-08: compiler, megakernel, own driver

A proposal to go below the engine (an AI kernel compiler and autotuner, a weight-major MoE megakernel,
hand-written RDNA3 assembly, a KFD / HSA runtime or an own driver), checked against the records. User's
decision: speed only — what can still move the endpoint, no compiler project. Its starting number (260
tok/s) was stale. Do not re-propose the rows marked "not pursued" without a new measurement.

| Proposal item | What the records say | Verdict |
| --- | --- | --- |
| Dump ACO code and stats | `tools/shaderstats.sh` (K6), used in K3–K6 and K10 | built; per-loop summary added in P1 |
| Hardware profile (RGP) | timestamps, spans, family ablation exist; no RGP capture on record | P2 with the ablation first, RGP only as P3 |
| Kernel autotuner / superoptimizer | `mv_shapes` (231 shapes), `window_ab`, `Shapes`, `decide*.py`; K6 found one switch, K2–K5 and K10 gained from new kernel forms, which a shape search does not contain | exists as a workflow; no generator crate |
| Weight-major MoE (MonoMoE) | = the shared expert read `MVR_DEDUP=1`: K6 5.5 % slower at 3 columns, K3 +0.1–0.2 ms; a read per column reads its 24 slots at ≈ the roof in chains | measured twice; reopen only for windows of ≥ 5 columns (C5) |
| MoE megakernel, persistent kernel | a dependent dispatch costs 0.52–0.80 µs (old 5.1, 5.2), a grid barrier inside a kernel 0.37–0.50 µs (spike C3): ≤ 0.1–0.27 ms per window over 629 stages, and only with the grid-wide spin barrier the rules forbid; spike C2 25.1 against 25.8 µs; three fusions dropped as slower | not pursued; stays in X |
| Graph compiler, static scheduling | one pre-recorded command buffer per step (old 5.3); host 1.3 % of a round (B4, B10) | built |
| INT4 / INT8 matrix instructions | no 4-bit cooperative matrix on RADV; int8 dot = K9 | K9; its ceiling per kernel is in P1 |
| Direct ISA, KFD / HSA, tinygrad AM, own driver | HIP launch 2.4–2.6 µs against 0.11–0.19 on Vulkan; ≈ 27 µs per submission + 21 µs of submit per round is all there is under Vulkan; AM needs the card unbound from `amdgpu`; this RADV build refuses `RADV_DEBUG=llvm` | not pursued |
| IREE, Mirage | know neither the GGUF block formats nor the window's bit-identity rules | not pursued |

- [x] P1 `host` Instruction classes of every window kernel's loops, from the compiled code.
  **Done 2026-12-08 (no card; `bench/results/P1-20261208/`, its README).** New `tools/asm-blocks.py`
  (per kernel case: whole kernel, every loop, the largest block of each inner loop — loads through
  pointers, table loads, shared-memory loads, waits, float, conversions, bit operations, scalar loads and
  scalar ALU, dual-issue pairs; `--against` compares two dumps) and `tools/shaderstats.sh window` = the
  66 cases a window runs in the forms it runs them (the default matrix lacks 19 kernels, ≈ 1.8 of 8.1 ms,
  and lists the routed kernels at 2–4 columns, which is the `MVR_DEDUP=1` form). The script reproduces
  K6 / K10's row body of `mvr_iq4_xs` at `MVR_LUT=0` (165 lines, 32 table loads, 5 waits).
  (1) **No other window kernel keeps a table in memory** — K10's lesson is closed for the window (prefill's
  `w16_iq4_xs` / `w16s_iq4_xs` / `unit_iq4_xs` not looked at). (2) **`attn_sparse`, score phase: per key
  block of 32 dims 878 ops, of them 264 float, 64 scalar loads of the query (the same for every lane)
  and 433 scalar ALU ops that build the 64-bit address of each of those loads** → P4. (3) **`sample_pick`
  spills 54 VGPRs (4,864 B of scratch)** — the kernel X1 (d) could not name; its loops are scalar walks
  (284–408 scalar ops, 32–94 branches each) → H3. (4) ACO forms dual-issue pairs in every kernel (10 in
  the routed gate / up row body, 39–61 in `mvd_q5_k`'s at 3–4 columns); without that scheduler its own
  throughput estimate is 6–8 % worse for the routed kernels and 13–26 % for `mvd_q5_k`, without the ILP
  scheduler its latency estimate 20–42 % worse for the rows-walking mat-vecs (estimates, not times).
  (5) Float arithmetic + weight conversions per row body, the part K9's integer dots would replace:
  `mvr_iq4_xs` 25 % of 154 ops (the rest is the codebook: 32 shared loads, 67 shifts and extracts),
  `mvr_q4_k` 80 % of 98, `mvd_q5_k` 63 / 78 % at 1 / 3 columns, `mvd_q8_0` 53 / 71 %, LM head 24 / 35 %,
  `attn_q` 37 / 41 % — K9 can do least for the routed gate / up. (6) Scalar work ≥ 30 % also in
  `ple_mix_win` (304 of 734 ops in its outer loop), `gdn_delta_win` (123 of 422), `attn_prep` (104 of 328).
- [x] P2 `card` Who owns the window time no family owns: full − the eight family costs − the empty window
  was 330 / 625 / 970 µs at 3 columns in three runs (`K6-20261208/run3/window_ab-a.log`,
  `K10-20261208/window_ab-{a,b}.log`), more than the "≈ 350–470 µs" K6 noted for the fourth column.
  **Done 2026-12-08 16:34–16:37 (step 4 of `bench/results/P4-20261208/run.sh`, from the desktop on the
  user's go-ahead, level `high`, 0 kernel amdgpu lines; its README): it is overlap, closed.** New
  `--test window_own`: per repetition full, empty, every family out, every family alone, the pairs
  routed + shared and GDN + mixers out, and three windows under the shared expert read; every row a
  difference inside one repetition, median of 64, two processes. At 3 columns own (full − empty) 6,798 /
  6,784 µs; what the removals save adds up to 5,913 / 5,844 (**left +871 / +891**), what the families
  cost alone to 7,695 / 7,679 (**−702 / −654**; −95 … −736 at 1 … 4 columns). A family costs more alone
  than its removal saves (routed 2,292 against 1,648, GDN 1,750 / 1,350, mixers 1,198 / 809, shared 397 /
  114, attention 1,360 / 1,247; head, sampler, PLE equal): dispatches of different families share a
  barrier interval, so a removal frees only what nobody else was running under. Routed + shared out
  together save 331–378 µs more than the two removals. Read ablation costs as lower bounds.
  **K3's open question:** the shared read (`MVR_DEDUP=1`) costs +241 / +243 µs (± 30–36) per 3-column
  window, all of it in the routed dispatches (`out` 1,862 / 1,916 against 1,648 / 1,660) — but alone the
  routed family costs the same under it at 3 columns (2,332 / 2,292 against 2,292 / 2,282) and less at 4
  (2,771 against 2,862–2,891): it loses only beside the other families. **ACO's schedulers** (16
  repetitions, no shader cache): without dual issue the 3-column window is +82 µs (+1.2 %), without the
  ILP scheduler +193 (+2.8 %); both are on, P1's estimates of 6–42 % were not times; under the 3 % rule.
- [x] P3 `console` RGP capture — **not run: P2 left no remainder** (rule of P2). If it is ever wanted: a
  chain test that uploads one tensor without the model load (pattern: `matvec_all_types`; the existing
  harnesses issue 382–1,600 submits after the load, a file each with `MESA_VK_TRACE_PER_SUBMIT=1`),
  instruction timing on the chain only, from the text console with the dump saver on (a driver path never
  run here), captures moved from `/tmp` under `bench/results/`.
- [x] P4 `card` `attn_sparse` score phase without the scalar address arithmetic.
  **Done 2026-12-08 16:23–16:34 (steps 1–3 of `bench/results/P4-20261208/run.sh`; its README): exact,
  faster in a hot chain, slower in the window — not adopted, the first form is the default.** The form:
  one query pointer per key block with constant indices behind it, the block's 32 key dims decoded
  first, then the 8 heads one after the other (a first try with the heads inside the dims spilled 207
  scalar registers). Compiled: the 8 key blocks unroll, the score phase is 2,802 ops instead of 8 × 878
  (−60 % executed instructions), 120 VGPRs, no spill. `--test attn_sparse attn_sparse_same_bits` (no
  model file): 72 cases bit for bit, chunk maxima vs f64 5.6e-7; `attn_vs_reference`, `window_vs_steps`
  (F16, `KV_Q8=1`), `prefill_vs_steps`, `greedy_vs_reference` pass with it. Hot chain 24.6–27.4 → 22.6–24.7
  µs per dispatch (−7 … −10 %). **`round_profile` at 20K and 64K, four processes: `attn_sparse` 359 → 403
  µs per round at 2 columns and 369–372 → 412–416 at 3 (+41 … +46, the same to the µs in both processes of a
  kind), draft +4 / +9, window GPU +14 … +117.** No endpoint run (`rp.py`). Why the window loses what the
  chain gains was not separated (the chain's cache is 4 MB and resident; candidates: the first form's
  scalar address work ran under memory waits, 2.2 × the code size). The form stays as
  `kernels/xp_attn_sparse.comp` behind `ATTN_SPARSE_XP=1` (`AttnKernels::with_forms`; the names were
  the other way round during the run). **Lesson, with K3 and P1 (4): fewer instructions by the compiled
  code and a faster hot chain do not predict the window; only the window does.**

## E — Outside proposal of 2026-12-08 (2): "certified lazy inference"

A proposal to do less arithmetic with exact certificates (upper bounds that prove a vocabulary row or a
group of indexer blocks cannot win, sampling inside the head, closed-form GDN recurrences, grammar-forced
tokens), checked against the records and, where the records had no number, measured on the CPU (E1, E2).
Nothing in it was measured on this engine. Do not re-propose the rows marked "not pursued" or "dropped"
without a new measurement. The two papers dated August 2026 (Bole, TreeWY) were not read.

| Proposal item | What the records and E1 / E2 say | Verdict |
| --- | --- | --- |
| Early exit | the proposal itself advises against it (MoE + state-space) | not pursued |
| Certified lazy LM head (Cauchy–Schwarz on the unread part of a row) | head 462–677 µs per round = 5–8 % (B8), the family closest to the roof; the sampler needs the exact top 64. E1: the best logit sits at a cosine of 0.145 to its row (17.5 of `‖w‖‖h‖` = 98), so the bound of the unread part exceeds every gap: with 3/4 of each row read 99.7 % of the rows survive against the 64th logit | dropped (E1) |
| Certified QSA block elimination (centre + radius per cluster) | score + top-k 402–423 µs per round at 64K = 5–6 % (K4). E1: keys have norm 13.2, groups of 4–32 a radius of 7–11, queries a norm of 12.2 per head: the bound discards 0.0–0.6 % of the blocks, at 103–127 % of the dot products | dropped in this form (E1); the dense form is Q6 |
| No ranking at ≤ 512 complete blocks | open box Q2 | planned before |
| FlashSampling (Gumbel-max inside the head) | the sampler is on the GPU (86–177 µs per window, ≈ 2 %), logits are never read back (528 B / 12 B per round); Gumbel noise is another draw than llama.cpp's chain with one mt19937 uniform, which `spec_equals_plain` and the accept rule rest on; top-p / min-p need the sorted set anyway | not pursued; what is left is H3 |
| Bole / TreeWY (closed-form GDN recurrence, tree verification) | windows are chains of ≤ 4 columns, the state is committed lazily without snapshots, `gdn_delta_win` 317–396 µs per round and flat | not pursued; R3 stays parked |
| Jump-forward decoding | no grammar in engine or server, tool calls are free text parsed afterwards: no token is forced, and a grammar would change the sampled tokens. The exact form is a verified draft = the suffix drafter. E2: inside tool calls 0.2–0.3 % of a workload's tokens come from one-token rounds | not pursued (E2) |

- [x] E1 `host` How much the proposal's bounds can discard, from the float oracle.
  **Done 2026-12-08 (no card; `bench/results/E1-20261208/`).** New `crates/reference/examples/bounds.rs`
  (`head` / `qsa`; every bound asserted ≥ the true value, 1e-5 relative slack) and `Trace::last_layer`
  (stop the reference after one layer: 9000 tokens through layer 3 in 57 s instead of 580).
  **Head:** 288 hidden vectors (`result_norm` of the first 96 tokens of `refs/q91b/{code,text,agent}.tok`,
  logits equal to the reference's), thresholds = the true best and the true 64th logit (no real pass knows
  them in advance). `‖h‖` 123, `‖w_i‖` 0.795, best logit 17.5 on average = cosine 0.145, best − 64th 7.7.
  Rows surviving with 256 / 512 / 1024 / 1536 of 2048 dims read, in stored order: 100 / 100 / 100 / 99.7 %
  against the 64th, 100 / 100 / 99.9 / 79.5 % against the best (median 93 %); head bytes read ≥ 94.9 % on
  average, no query under 75 %. With the dims ordered by `|h|` per query (the best a split can do, and not
  a storage order): 78.9 % survive at 1024 against the 64th, 0.64 % at 1536 → 89.5 % and 75.2 % of the
  bytes. Rule (half the bytes): not met anywhere.
  **QSA:** `refs/l9000` (layer 3, 2,250 blocks, the longest dump on disk; scores against the dump rel-L2
  3.3e-5), 111 query tokens, groups = 4 / 8 / 16 / 32 contiguous blocks and k-means clusters of 4 / 16.
  Oracle (blocks in groups whose true best score is below the threshold; no bound over these groups does
  better): 31 / 19 / 9 / 3.5 % at rank 512 of ≤ 2,250, and 91 / 85 / 76 / 64 % at the rank with a 64K
  context's selected share (3.1 %), 95 / 92 / 87 / 78 % at a 128K context's (1.6 %) — both ranks applied
  to this 9K context, not a long context. The proposal's bound `Σ max(0, q·c + r‖q‖)`: **0.0 % discarded**
  in every contiguous grouping, 0.4–0.6 % with k-means of 4 (`r‖q‖` ≈ 85–137 per head against scores ≤ 15).
  So groups without a winner exist at long context, but a norm bound cannot see them; a bound that could
  would have to follow the RoPE rotation per frequency pair, and its ceiling is the 0.2–0.4 ms of
  `attn_score` per round that Q6 attacks without a certificate.
- [x] E2 `host` Tool-call tokens that no draft covers. **Done 2026-12-08 from K10's round logs**
  (`bench/results/K10-20261208/new{,2}.rounds.jsonl`, region `call`). qwen-toolcall: 75 % of its tokens
  are inside calls; MTP rounds there take 2.97 tokens (220 of 224 rounds accept every draft), suffix
  rounds 3.79 (196 of 220); one-token rounds are 0.2 % of the workload's tokens. qwen-patch: 39 % inside
  calls, 2.96 / 3.75 tokens per round, one-token rounds 0.3 %. Nothing for a schema drafter to predict
  better; the limit inside calls is the depth (C5: wider windows wait for cheaper columns). The token ids
  are not in the log, so "template text" was not separated from values.

## H — Draft head and target head (guide p. 6, old 5.6)

Experiments A and B of the guide are built: 40,960 static ids + an 8,192-slot ring of context tokens,
rows gathered bit for bit, argmax fused (`sample_max1/2`), `--shortlist 0` = full head.

- [x] H1 `card` Share of the head in a draft step on the current build. If small, stop here (guide's rule).
  B8: the draft step's `mv_q6_k` (head shortlist rows) is 95 µs of 0.43–0.56 ms GPU per step (≈ 1 % of a
  round); the step's largest kernel is `mv_q5_k` (126 µs), and at 64K its `attn_topk` (119 µs per step).
  **Done 2026-12-08 without a new card run: today's `round_profile` of T3 has it
  (`bench/results/T3-20261208/rp-p131.jsonl`; 131072, Q8_0 K/V, shortlist 40,960 + 8,192, long128k,
  level `high`; the draft step's kernels have not changed since).** Per draft step, per-dispatch
  timestamps: `mv_q6_k` (49,152 head rows, 82.6 MB) **95 µs at 20K and 64K (125 at 126K at depth 1,
  95 at depth 2) of 385–416 µs of GPU per step = 23–25 %**; then `mv_q5_k` 87, `attn_sparse` 36,
  `hc_down_q5_k` 32, `mvd_q5_k` 29, `hc_up_q5_k` 22, `mtp_in` 19, `attn_topk` 14–23. The draft step
  got faster since B8 (0.43–0.56 → 0.39–0.42 ms), the head did not: it reads its rows at ≈ 870 GB/s,
  the roof. Of a round's wall that is **1.4 % with one draft (95 of 6,946 µs at 20K), 2.4 % with two
  (190 of 8,018)**. Small by the guide's rule: the read itself has nothing left, only fewer rows.
- [x] H2 `card` Shortlist size 16K / 24K / 32K / 40,960 against the miss counter of B6 and committed tok/s.
  **Not run, closed by H1's rule (2026-12-08).** Ceiling from H1: a shortlist of half the rows
  (16,384 + 8,192) saves ≈ 47 µs per draft = 0.7 % of a round with one draft, 1.2 % with two, before
  any miss — and 40,960 already has certain misses (B6: 7 of 279 rounds with a rejection). Reopen if
  drafts get deeper than 3 or the round much shorter.
- [x] H3 `card` Target sampler: 90 µs of bitonic sorts per round. Per-workgroup top-64 inside the head
  mat-vec, or a per-wave top-k and one merge. A split read of the head only if it stays exact. (old 5.6)
  From P1: `sample_pick` compiles with 54 spilled VGPRs and 4,864 B of scratch (4,043 instructions, its
  loops scalar walks of 284–408 scalar ops and 32–94 branches) — the spilling kernel of X1 (d).
  FlashSampling and a certified split read of the head were proposed on 2026-12-08: section E (the split
  read is dropped, E1).
  **Done 2026-12-08: selection instead of the two sorts, the same bits, the default now.** Where the time is (T3's profile of today, per-dispatch
  timestamps, per window): `sample_topk` 83–85 µs (61 workgroups, each a bitonic sort of 4,096 keys =
  78 stages with a barrier, to keep 64), `sample_pick` 43 µs (one more sort of 4,096 over the 3,904
  candidates, then the chain on lane 0), `sample_pen` 2–3: ≈ 130 µs, 1.8–2.0 % of a round. **Selection
  instead of sorting, exact** (`sample_top64` in `kernels/inc/sample.glsl`; `sample_topk_sel.comp`,
  `sample_pick_sel.comp`): a thread keeps its four keys in registers; the 64th largest of 256 bucket
  maxima (a bucket = 16 keys) is a threshold no key of the best 64 lies below, and only 64 buckets
  hold keys at or above it, so at most 1,024 candidates; they append themselves through an atomic
  counter and each counts the candidates above it — its rank, its place. The same 64 keys in the same
  places as the sort's, in 5 barriers instead of 78 and 19 KB of shared memory instead of 32. Bodies
  moved to `inc/sample_{topk,pick}_body.glsl`; the sort kernels' SPIR-V is byte-identical to HEAD's.
  **Switch: `SAMPLE_SEL=0` = the sorts (`Sampler::with_select`); the card run below was made with the
  sorts as the default and `SAMPLE_SEL=1`, the default was turned afterwards.**
  Host: `--test sample_select select_model` (the selection's steps on the CPU against a full sort, 26
  inputs incl. 0–1,025 keys, sorted runs, 64 full buckets on top: at most 919 candidates) passes.
  Card script `bench/results/H3-20261208/run.sh`: `select_equals_sort` (candidates and outputs byte
  for byte on 9 logit shapes × 5 parameter sets × 4 draws, then the sampler's GPU time at 1–4 columns
  per form), the gates with `SAMPLE_SEL=1`, old / new / new2 / old2 through the endpoint.
  **Card run 23:34–23:44 (desktop on the user's word, level `high`, 575 s, 0 kernel amdgpu messages;
  `bench/results/H3-20261208/`).** `select_equals_sort`: **180 cases, candidates and outputs byte for
  byte.** The sampler alone (hot, GPU span, 3 passes within 0.2 µs), sorts → selection: **102.4 → 66.9
  µs at 1 column, 142.6 → 79.3 at 2, 144.0 → 79.9 at 3, 184.2 → 92.4 at 4** (−35 … −50 %); per
  dispatch stage 1 41.1 → 13.3 µs, stage 2 60.4 → 52.7. Gates with `SAMPLE_SEL=1`: `head_and_sampler`
  (7 parameter sets × 440 tokens equal to the CPU chain, 0 at a boundary), `window_vs_steps` F16 and
  Q8_0 (0 of 2,400 positions differ), `two_turns`, `greedy_vs_reference` pass. **Endpoint** (65536 —
  the 131072 load was refused beside a desktop of 2,077 MiB —, warm, 5 seeds, old / new / new2 / old2,
  the same text on 25 / 25 everywhere), median tok/s: copy 306.3 / 309.3 / 307.1 / 299.0, long 298.0 /
  298.1 / 298.3 / 290.3, reason 299.8 / 300.3 / 300.4 / 293.7, qwen-toolcall 361.8 / 364.1 / 361.8 /
  356.2, qwen-patch 333.9 / 334.6 / 334.9 / 330.4. `old2`, the last server, ran 1–3 % under `old`
  on every workload (drift of the run, not the kernels), so the pooled ratio of `analyze.txt` (+0.8 …
  +1.8 %) overstates it: against `old` alone the new form is **+0.0 … +1.0 %** — the size of the
  −64 µs per 3-column window (0.8 % of a 7.6 ms round), which this endpoint run cannot resolve.
  Kept as the default because the bits are the same and the kernel time is not in doubt.
  **Left:** stage 2 is now the chain, not the selection (52.7 µs per dispatch on lane 0; it still
  spills 54 VGPRs with its `l` / `e` / `pr` arrays of 64 and sums in f64) — ≈ 50–80 µs per window, the
  next thing to take in the sampler if it is taken up again.

## Q — Long context: sparse attention and PLE (guide p. 9, P1)

Built: cells read in place with the Q8_0 decode fused into `attn_sparse`, contiguous pooled keys, an exact
selection per window column, the n-gram table read into the page cache at load.

- [x] Q1 `card` Indexer projections, score, top-k, sparse attention and combine timed apart at 1K, 16K, 64K
  and near 128K populated context (today: 2.6K only). B8 has 1K / 20K / 64K (per-dispatch, window of 2 / 3
  columns): `attn_topk` 12 / 391–400 / 593–614 µs, `attn_score` 85 / 123–135 / 203–236, `attn_sparse`
  360–378, `attn_combine` 138–164, `attn_prep` 43–59; near 128K is missing.
  **Done 2026-12-08 without a new card run: T3's `round_profile` of today has the missing depths on
  the current kernels (`bench/results/T3-20261208/rp-p131.jsonl`; 131072, Q8_0 K/V, long128k, level
  `high`; per-dispatch timestamps, µs per window over the 10 attention layers, 2 / 3 columns):**

  | populated | `attn_score` | `attn_topk` | `attn_sparse` | `attn_combine` | `attn_prep` | the five | family by ablation |
  | --- | --- | --- | --- | --- | --- | --- | --- |
  | 20,000 | 121 / 129 | 139 / 138 | 359 / 370 | 56 / 58 | 54 / 59 | 729 / 755 | 1,291 / 1,195 |
  | 64,000 | 237 / 264 | 165 / 163 | 359 / 368 | 56 / 58 | 53 / 60 | 870 / 912 | 1,411 / 1,391 |
  | 126,000 | 376 / 452 | 235 / 221 | 358 / 386 | 61 / 68 | 57 / 59 | 1,087 / 1,185 | 1,550 / 1,549 |

  1K: B8's row above (older kernels; top-k 12 µs). **From 20K to 126K the family grows by ≈ 0.26–0.35 ms
  per window, all of it score (+255 … +323 µs) and top-k (+83 … +96); sparse attention, combine and
  prep do not move with depth.** Since K4 top-k is 139–235 µs (B8: 391–614), score is the kernel that
  scales (Q6: it scans at the roof; its shared-read form waits for contexts above 131072). The family
  by ablation is 0.4–0.56 ms more than its five kernels: the projections (`attn_q` / `k` / `v` /
  `output`, indexer query; inside `mv_q8_0`, `mvd_q8_0`, `mv_f32`, which the profile does not split by
  layer kind) and the overlap P2 describes. Not timed apart: those projections.
- [x] Q2 `card` Below 2,052 tokens every block is selected: skip indexer query, score and top-k there; size
  the `attn_score` grid by position instead of the configured context (512 workgroups at 131072).
  ≈ 0.1–0.15 ms per token at short context. (old A7)
  **Closed 2026-12-08 by the micro-benchmark: neither part is built.** The step is one recorded command
  buffer, so a grid by position means recordings per grid size (T3's `tier_before` already drops the
  recordings on a change of form) — worth it only if the empty workgroups cost something:
  `attn_score`'s workgroups past the position exit at once. `--test attn_grid score_grid_cost`
  (synthetic keys, no model): hot chains of 10 dispatches at 1–3 columns, the score over the whole
  grid against a grid sized to the position (`record_score_grid`, the scores compared) and the
  top-k, at 1,000 … 126,000 in a 131072 context and … 250,000 in 262144. Script:
  `bench/results/Q2-20261208/run.sh`. For Qwen Code the skip below 2,052 tokens never applies (its
  first request is > 10K tokens); it would count for the short benchmark prompts (copy 1,307, reason 407).
  **Card run 23:47 (desktop, level `high`, 0 kernel amdgpu lines; `attn_grid.log`; the sized grid
  writes the same scores in all 36 cases).** µs per dispatch, minimum, whole grid → sized grid at
  1 / 2 / 3 columns, 131072: at 8,000 4.38 → 3.84 / 5.05 → 3.70 / 5.68 → 3.72; at 20,000 4.42 → 3.97 /
  6.74 → 4.75 / 8.28 → 6.18; at 64,000 and 126,000 equal within 0.3 (8.0 / 11.8 / 14.7 and 12.3 / 19.4 /
  26.8). 262144 the same (20,000: 8.81 → 6.17 at 3 columns; 250,000: 19.3 / 34.0 / 48.8 either way).
  **The empty workgroups cost 0.5–2.5 µs per dispatch up to ≈ 20K and nothing beyond: ≤ 5–25 µs per
  window (≤ 0.3 %), with a floor of ≈ 4 µs per dispatch that no grid removes** — not worth a
  recording per grid size. **The skip below 2,052 tokens** would save the score (4–5 µs) and the top-k
  (0.8–0.9 µs at 1,000: it already does nothing there) per layer, ≈ 55 µs per window plus the indexer
  query projection, ≈ 0.8 % — only on prompts under 2,052 tokens, i.e. the benchmark's copy and
  reason, never a Qwen Code request. Not built (the stop rule's copy-only gains). Seen on the way:
  from 2,051 on the top-k is 9–10 µs per dispatch at 131072 and 14–22 at 262144 for the same position
  (the sliced form: 16.7 against 8.8 µs at 20,000). The 262144 route does not pay that while shallow:
  `record_topk_tier` records the one-workgroup `attn_topk` there (T3); it pays it past the limit.
- [x] Q3 `card` MTP cache cells that only append K / V (projections + `attn_prep`) instead of the whole
  attention whose output is thrown away; ≈ 0.04 ms per round, needed by C3. Test across a 4-token pooling
  boundary and with forced rejections. (old A4; prefill already does it)
  **Done 2026-12-07 (pulled ahead of C5 by the user; card runs from the desktop on the user's decision,
  level `high`, 0 kernel amdgpu messages; `bench/results/Q3-20261207/`).** `AttnKernels::record_append`:
  the k / v / raw-key projections (the same `record_batch` calls as the full path) and `attn_prep`, whose
  cache writes (workgroups 16, 17, 22) read only those; the query workgroups write scratch nobody reads.
  The MTP block's `Cell` runs (catch-up cells after every window, the cell of a suffix round) use it;
  `Decoder::set_mtp_full_cell(true)` / `MTP_FULL_CELL=1` = the whole attention as before. **Gate**
  `--test mtp cache_append_equals_full`: depth 2 with forced rejections (48 of 94 drafts accepted, 47
  rounds, 396 positions across 99 pooling boundaries): MTP cache K / V cells, pooled keys and ring
  (838,400 bytes), tokens and every round's drafts bit-identical between the two recordings. **Speed:**
  MTP round's draft call 0.874 → 0.761 ms in-process (draft wait −72 / −143 / −87 µs per round on copy /
  long / reason; tokens equal to C4 on all 15 requests; median 244.3 / 244.0 / 244.2 tok/s against C4's
  247.4 / 241.2 / 238.7, inside the run-to-run spread); through the server with `--suffix auto`: a suffix
  round's MTP cell 0.641 → **0.239 ms** (round 11.60 → 11.21 ms), MTP draft 0.894 → 0.803 ms,
  **qwen-toolcall 270.1 → 275.0, qwen-patch 252.3 → 256.2 tok/s**. The rest of the cell call (≈ 0.24 ms:
  input norms, eh_proj over 4 streams, the mixer, three projections, prep) is the floor without a fused
  kernel. The first server run used a stale binary (`stale/`).
- [x] Q4 `card` How often two window columns select the same blocks; share cell loads between columns only
  while every column keeps its own exact set and mask.
  **Measured 2026-12-08 without a card run, the shared read not built.** T0's selection dumps
  (`bench/results/T0-20261208/sel-*.bin`: 384 teacher-forced steps per depth, 10 layers, 512 blocks per
  layer and step; a window's columns are consecutive positions) through
  `bench/results/Q4-20261208/analyze.py`, the same at 32K / 64K / 126K and in every layer:
  two columns have 57–58 % of a column's blocks in common, three 40–43 %, four 30–35 %; a read of the
  union instead of every column's set would skip **29 % of the block loads at 2 columns, 41–42 % at 3,
  49 % at 4** (per layer 38–47 % at 3). But the loads are not what `attn_sparse` costs: per window it
  takes 359 / 370 µs at 2 / 3 columns at 20K, 359 / 368 at 64K, 358 / 386 at 126K (Q1's table) — a
  third column adds 9–28 µs for its 10 × 1.1 MB of cells, so 42 % of them is ≤ 4–12 µs of a round
  (≈ 0.1 %), against a kernel that would have to keep a mask per column over a merged list. Not
  pursued; the overlap figure is there for section T (cold reads: a column's cold cells are mostly
  another column's too).
- [x] Q5 `host` PLE rows in decode: gather while the GPU runs the round (serial today, 0.02 ms warm), a small
  row cache keyed by row id. Low priority unless B4 shows more.
  **Not built, closed by its own condition (2026-12-08):** the gather is 13–15 µs per round with one
  draft and 21–23 µs with two at 20K–126K (`bench/results/T3-20261208/rp-p131.jsonl`, `wall_us.ple`)
  = 0.2–0.3 % of a round, the same as B4 / B8 (15–29 µs); the window's rows depend on the drafted
  tokens, so only a guess could be gathered ahead. Reopen if the host timeline shows more.
- [x] Q6 `card` `attn_score` nearer the roof, after Q1: it reads ≈ 4 MB of pooled keys per layer and column
  at 64K in 23–26 µs (≈ 170 GB/s, derived from K4's `rp-new`), and every window column reads them again.
  One read of each key for all columns (4 heads × ≤ 4 columns of queries in registers), the same products
  in the same order; K4's pattern (old form as `xp_attn_score` under `ATTN_XP`, `attn_xp_same_bits`,
  `attn_vs_reference`, `window_vs_steps`). Ceiling ≈ 0.2 ms per round at 64K (score 235–260 µs), about
  twice that near 128K (unmeasured). E1 closed the certified pruning of the same work.
  **Done 2026-12-08, not adopted as the default (desktop, level `high`, 669 s, 0 kernel amdgpu messages;
  `bench/results/Q6-20261208/`).** `kernels/attn_score_win.comp` (COLS = 1 … 4 as a specialisation
  constant: one grid for all columns, each key read once, the queries of every column in registers, the
  same products, reductions and sums) behind `ATTN_SCORE_WIN=1`; `attn_score` stays the default and the
  prefill's kernel. **Bits** (`--test attn attn_wide_same_bits`, synthetic keys, no model): 40 cases
  (10 positions up to 1,048,572 × 1–4 columns) bit-identical to `attn_score`, rel-L2 8.7e-8 against the
  f64 rule; gates with the switch on: `attn_vs_reference`, `window_vs_steps` (F16, Q8_0),
  `greedy_vs_reference`. **The premise was wrong:** in a hot chain `attn_score` with one column already
  reads the keys at the roof (12.0 / 19.4 / 35.7 / 66.8 µs per dispatch at 32,767 / 65,536 / 131,072 /
  262,143 blocks = 0.70–1.0 GB per ms; the "170 GB/s" above came from per-dispatch timestamps in the
  window, which overstate small kernels). What is left is the read shared between columns — µs per
  dispatch at 2 / 3 / 4 columns, old → new: 32,767 blocks 19.8 → 17.1, 26.9 → 23.7, 35.8 → 29.9;
  65,536: 36.5 → 30.8, 52.7 → 42.8, 68.8 → 54.6; 131,072: 68.8 → 58.2, 102.1 → 80.6, 139.1 → 104.2;
  262,143: 134.7 → 111.4, 192.3 → 156.7, 261.7 → 202.3 (−13 to −23 %; equal at 1 column and below 16K
  blocks). **In the window** (`round_profile`, 131072 Q8_0, four processes old / new / new2 / old2):
  window GPU +96 µs at 20K and −96 at 64K with 2 columns, −21 / −53 with 3 (−1.5 … +1.5 %, the score
  kernel's own timestamps +39 / +15 at 2 columns, −22 / −44 at 3): inside the spread and of both signs,
  so no endpoint run (the script's 1 % rule). The scan itself costs ≈ 0.27 µs per 1,000 blocks per
  layer and column: 10 layers × 3 columns ≈ 0.5 ms per round at a 262144 context, ≈ 1 ms at 524288 —
  take the form up again there (section T), where the chain's −20 % is ≈ 0.1–0.2 ms per round.
- [x] Q7 `card` Top-k beyond 32,768 blocks, for contexts above 131072 (section T needs it with Q2 and Q6).
  `attn_topk` keeps ≤ 32 keys per thread in registers and packs two counts into 16-bit halves. New
  `attn_topk_wide.comp`: histogram across workgroups, the same 11 / 11 / 10 radix passes, the same tie
  order (higher score, then lower block) and the same `sel` layout (u32[512] ascending, count at
  sel + 2048, column stride `TOP_BLOCKS + 4`); recorded only when the context is above 131072, so the
  131072 path keeps its bits and its speed. Gate: `attn_xp_same_bits`-style against the CPU rule
  (`tests/attn.rs` `scores_from`, `top_k`) up to nv 262,144 with ties. One script with Q6 and Q2: hot
  chains of score and top-k at nv 4K / 16K / 32K / 65K / 131K / 262K on a synthetic key buffer, 1–4
  columns, GB/s against the roof. Pooled keys stay F16 and linear in VRAM (176 / 352 MiB at 262144 /
  524288 for 11 caches; section T's budget does not need them smaller).
  **First form measured 2026-12-08 (`bench/results/Q6-20261208/`, same run): exact, too slow.**
  `kernels/attn_topk_wide.comp` = `attn_topk` with the keys read from memory in every pass and the two
  compaction counts scanned apart, one workgroup per column; `record_topk` takes it above 32,768
  blocks. 224 cases (7 distributions × 8 positions up to 1,048,572 × 1–4 columns) equal to the CPU
  rule, the 112 of them at ≤ 32,768 blocks bit-identical to `attn_topk`. µs per dispatch: 59 at 32,767
  blocks (`attn_topk` 16), 115 at 65,536, 265 at 131,072, 850 at 262,143, the same at 1–4 columns —
  ≈ 3.5 ms per 3-column round at a 262144 context. Open: the histogram and the compaction spread over
  workgroups (the scores of 65,536 blocks are 0.26 MB; a pass at the roof is under 1 µs).
  **Done 2026-12-08 (desktop, level `high`, 16 s, 0 kernel amdgpu messages; `bench/results/Q7-20261208/`).**
  `kernels/attn_topk_wide1.comp` (grid columns × slices of 32,768 blocks: each slice's own top 512 with
  `attn_topk`'s method, written in ascending block order over the head of its score slice — scores at
  [0, 512), block indices at [512, 1024); short slices pad with score 0 / index 0xFFFFFFFF, which only
  the last visible slice and those after it can need) and `attn_topk_wide2.comp` (the top 512 of the
  slices' candidates, whose order is the block order, so the tie rule carries over; ≤ 512 visible
  blocks → the identity, as `attn_topk`). Every block of the global top 512 is in its slice's top 512.
  `AttnKernels::record_topk` records the pair whenever the stride is above 32,768 (a multiple of
  32,768, ≤ 16 slices); **the score array is consumed**. Gate `attn_wide_same_bits`: 392 cases
  (7 distributions × 14 positions / contexts up to 1,048,572, among them small positions in large
  contexts × 1–4 columns) equal to the one-workgroup form and the CPU rule, 112 of them also
  bit-identical to `attn_topk`. µs for the pair, all columns: 14–15 at 4,096 blocks, 21 at 32,767
  (`attn_topk` 16), 23–25 at 65,536, 25–26 at 131,072, 25–27 at 262,143 — ≈ 0.25 ms per round over
  10 layers at any context up to 1M. Not run through a decoder: no cache above 131072 exists yet (T2).
- [x] Q8 `host` Where the selected blocks lie and what K/V bytes compress to, for section T.
  **Done 2026-12-08 (no card; `bench/results/Q8-20261208/`).** `bounds trace` (`crates/reference/examples/
  bounds.rs`): one reference pass over `refs/l9000` (9000 tokens, residual forced through layer 3, layers
  4–39 free, 560 s), all 10 attention layers, statistics over tokens 4500–8999; layer 3 equals the
  llama.cpp dump on 6,929 of 6,949 tokens (the known rank-512 swaps). **Depth is 9K: 512 of 1,125–2,250
  visible blocks are selected. T0 then measured 126K depth on the card: the LRU and turnover figures
  here are upper bounds as expected (there 1× / 2× / 4× hit 57 / 73 / 84 %, turnover 42–43 %), but the
  positional picture does not carry over — at depth the selection is far more recent (43 % within the
  last 4K tokens, 80 % within the last 65K), so a ring by position does better there than (1) says.**
  (1) **Selection is spread over the depth, not recent:** by age decile of the visible context, newest
  first, layer 3: 22 12 9 8 7 7 7 7 8 12 %; the other layers 16–20 % in the newest tenth and 7–12 % in
  each other. Selected cells within the last 512 / 1024 / 2048 / 4096 tokens: 14–18 / 22–29 / 37–46 /
  63–69 %. A ring of the newest 512 / 1024 blocks would hold 37–46 / 63–69 % of the selected ones,
  i.e. about its share of the context plus 10 points. (2) **It is sticky in time:** 112–147 of the 512
  blocks are new against the previous token's set (22–29 %), the union over 4 consecutive tokens is
  769–827 blocks, and an LRU over used blocks of 1× / 2× / 4× the selection hits 37–43 / 93–95 / 100 %.
  At 9K depth keeping blocks by use serves ≈ 94 % with 1,024 slots where a ring by position needs most
  of the context; T0's 126K numbers reverse that ranking (see section T), and they are the ones to use. (3) **Q8_0 cells do not compress:** 7.45–7.73 bits per code at order 0,
  7.26–7.62 per dimension, ideal saving of a cell 3.2–6.5 % / 4.5–8.7 %; `zstd -19` on whole planes
  3.3–5.9 %, `xz -9` 2.2–5.5 % (`compress.txt`, layers 3 / 19 / 39). Rule (15 %) not met → closed.

## T — Outside proposal of 2026-12-08 (3): context beyond 131072 with a tiered K/V cache

The proposal (HiSparse and others): the whole Q8_0 K/V history in system RAM, only a hot part in VRAM, up to
the model's 1,048,576. Checked on 2026-12-08: the nine cited papers and repositories exist, but their gains
are more concurrent requests on data-centre NVIDIA cards, none is a single-user decode result; the nearest
evidence is Strata's `--kv-resident` (`research/03` §730, `research/04` §392: RTX 4090, 172 tok/s at 126K,
173 at 252K, 150 at 504K, 129 at 1M; not run here). VRAM is what stops the context: the 11 caches take
1,584 MiB at 131072 and 470–657 MiB are free. K/V is 11,968 B per token over the 11 caches = 2.9 / 5.8 /
11.7 GiB of host memory at 262144 / 524288 / 1,048,576; the pooled keys (704 B per token) stay on the card.
Not taken from the proposal: a pager on the CPU (the selection exists only on the GPU inside the command
buffer: ≈ 11 more submissions per token), GVR (top-k is 16 µs per dispatch; the scan is what grows),
attention on the CPU (SplitVerify: level on 16 cores, needs a drafter's verify step), a compact key index
(keys are pooled already), lossless K/V compression (RAM is not short; ratio from the indexer session).

Design: K/V planes on the card become a ring of `hot` cells (`cell % hot`); a linear `Heap::Host` buffer
per cache holds every cell and `attn_sparse` / `pf_attn_q8` read a cold cell from it through its device
address — slower, never a fault, no read-back, the selection untouched. Completed cells are copied card →
host inside the token's command buffer before the ring overwrites them; a restore refills the overwritten
ring slots from host. Contexts ≤ 131072 keep today's kernels, bits and speed. `hot` out of today's
1,584 MiB after the pooled keys: ≈ 118K / 102K / 68K cells at 262144 / 524288 / 1,048,576.
Any context above 131072 also needs Q7 (top-k past 32,768 blocks) and Q2 (score grid and scratch by
position); both belong to the indexer work in section Q.
Q8 (CPU, 9,000 tokens) found the selection spread over the depth and sticky in time; T0 at 126,000
tokens found it more recent and less sticky than that (below), and a cold cell cheap: the ring (T2) is
the tier for 262144, the slot map (T3) an addition for 524288.
Q8 also closes lossless compression (zstd −19 saves 3.3–5.9 % of a Q8_0 plane).

- [x] T0 `card` What a cold cell costs and how many there would be, before anything is built
  (`bench/results/T0-20261208/run.sh`, one script; `--test kv_host kv_host_vs_device`, `--example
  sel_trace`).
  **Done 2026-12-08 (desktop, level `high`, 83 s, 0 kernel amdgpu messages).** The card's link is
  16.0 GT/s × 16 (PCIe 4.0 x16) at the card and both bridges.
  **Cold reads:** `attn_sparse` on a synthetic Q8_0 cache of 131072 cells in host memory (`Heap::Host`,
  read through the device address) gives the partials of the same cells on the card bit for bit. With
  512 blocks spread over the whole depth, a new draw per dispatch: 24.3 / 25.8 / 29.3 / 32.3 µs per
  dispatch at 1–4 columns on the card, 97.4 / 163.0 / 241.5 / 320.7 from host memory = **+72–74 µs per
  layer and column** (2.23 MB at 30–33 GB/s, the link's rate). With the 512 most recent blocks, which
  the columns share: 96–100 µs at every width — cells read by several columns cost once. Copies card →
  host / host → card: 14.6 / 18.2 GB/s at 1 MiB, 25.4 / 26.8 at 12 MiB (0.5 ms: the mirror of 1,024
  tokens of all 11 caches), 27.1 / 28.3 at 64 MiB.
  **Selections** (`long128k`, 320 counted teacher-forced steps per depth, 10 trunk layers pooled):
  share of selected blocks within the last H tokens at 126,000: 43.0 % (4K), 47.6 (8K), 52.4 (16K),
  60.3 (32K), 74.8 (49K), 80.3 (65K), 84.2 (82K), 93.3 (98K), 95.3 (115K); layers 56–67 % at 32K. At
  64,000: 24.6 (4K), 43.8 (16K), 72.2 (32K), 77.2 (49K). At 32,000: 38.1 (4K), 52.0 (8K), 68.3 (16K).
  Kept by use (LRU, a block enters when first selected), 1× / 2× / 4× / 8× / 16× / 32× the selection:
  57.5 / 73.4 / 83.6 / 90.2 / 95.6 / 96.3 % at 126,000 (57.9 / 75.2 / 87.6 / 95.2 / 98.1 / 98.1 at
  64,000); the last step is blocks never selected in the trace before, which no cache by use holds.
  Turnover 42–43 % of a step's blocks at every depth (Q8 at 9K: 22–29 %, and 93–95 % at 2×: depth
  changes both).
  **Reading:** everything cold = 10 layers × 73 µs ≈ 0.7 ms per token, ≈ −15 % at 128K (3.9 ms per
  token in B7); a ring over 45 % of the context (262144) leaves ≈ 23 % cold ≈ 0.16 ms ≈ −4 %; by use
  ≈ 4 % cold ≈ −1 %. At 524288 the ring holds 19 % of the context: ≈ 45 % cold ≈ −8 % (estimate, the
  trace ends at 126K). Decode predicted for 262144 before the score's growth ≈ 245 tok/s on B7's 255.5
  at 128K, ≥ 217 with every cell cold: **go**. The ring (T2) is enough for 262144; the slot map (T3)
  is worth ≈ 3 % there and ≈ 7 % at 524288. What decides the speed above 131072 is the score scan
  (Q6 / Q7), not the cold cells.
- [x] T2 `host` `card` Recency tier. `AttnCache` with `hot` and the host buffer, `bytes()` split by heap
  (`decode/build.rs`, `decode/memory.rs`, `tests/memory.rs` plan rows for 262144 / 524288); kernel forms
  of `attn_sparse`, `attn_prep` (ring write) and `pf_attn_q8` used only when the context exceeds `hot`;
  mirror copies in `attn/record.rs` and `decode/prefill/attn.rs`; ring refill on restore (`ckpt.rs`);
  the server takes `--ctx 262144`, then 524288. **Gate:** `KV_HOT=4096` at 65536 context with Q8_0 K/V
  bit-identical to the untiered engine in `window_vs_steps`, `prefill_vs_steps`, `greedy_vs_reference`,
  `two_turns`, `slots`, and `spec_equals_plain` (console); `q91b` unchanged; the 131072 serving config
  inside the noise of B7 on copy / long / reason / long128k.
  **Host and card gate done 2026-12-08, merged (c9193fe), results in `bench/results/T2-20261208/`
  (desktop, level `high`; the script's last check stopped on one display-side line, `REG_WAIT timeout …
  dcn32_program_compbuf_size`, after the fifth profile had written its file; no ring timeout, no reset).**
  Built: `attn_sparse`, `attn_prep` and `pf_attn_q8` with a second constant `HOT` (0 = today's code;
  otherwise the planes are rings and a cell more than `HOT` − 2,048 positions behind column 0 is read
  from the host planes `kh` / `vh`); `AttnCache { hot, host }`, `attn::kv_hot` (default ring above
  131072: 122,880 / 106,496 / 73,728 cells at 262144 / 524288 / 1,048,576, the card memory per sequence
  does not grow; `KV_HOT=n` for tests), `Decoder::with_tier`; `decode/tier.rs`: per cache group (trunk,
  MTP) what host memory holds (`m`) and which cells the ring holds (`lo .. hi`), mirror in grains of
  1,024 cells and refill after a cut back, both as one-off copies before the submission; park / unpark
  through the host planes. `--lib tier` (no GPU): a model of ring and host through 6,000 random chunks,
  windows with rejections, restores and park / unpark per ring size — it caught the first version
  (state = highest position written), which left stale slots after two cut backs in a row.
  **Gate:** `--test tier tier_equals_plain` (65536 context): prefill of 6,000 tokens, steps, 40 windows
  with wrong columns, checkpoint, 3,000 more tokens, restore, park / another sequence of 5,000 / unpark,
  MTP prefill and drafts — 136 logit rows of rings of 4,096 and 8,192 cells (Q8_0) and 4,096 (F16) equal
  to the plain cache bit for bit. `window_vs_steps`, `prefill_vs_steps`, `two_turns`, `slots` pass with
  `KV_HOT=4096 KV_Q8=1`; untiered `window_vs_steps` (F16, Q8_0), `prefill_vs_steps`,
  `greedy_vs_reference` pass. **Speed** (`round_profile`, 131072 Q8_0, base = fb535ef twice, tier twice,
  ring = `KV_HOT=32768` once): untiered window GPU −36 / −39 µs at 3 columns at 20,000 / 64,000 (no
  loss). Ring at 64,000 (≈ 30 % of the selected cells cold): window +431 µs at 2 columns, +810 at 3
  (7,330 → 8,142, +11 %), round wall +1.0 ms, `attn_sparse` 369 → 1,061 µs per 3-column window
  (≈ 23 µs per layer and column, T0's 73 µs × 0.3); at 20,000 (nothing cold) the ring form alone costs
  +91–95 µs per window in `attn_sparse`. A round's columns select mostly different cold cells, so a
  round pays ≈ 3 × T0's per-token figure: ≈ +0.55–0.65 ms per 3-column round at 262144 with the default
  ring (≈ −8 %), which makes T3 worth ≈ 0.5 ms there.
  **Through the endpoint 2026-12-08** (branch rebased on fe810ba = the sliced top-k; server `--ctx
  262144`; `bench/results/T4-20261208/`, 945 s, 0 kernel amdgpu lines; serving config,
  5 seeds `--warm` on copy / long / reason, 2 seeds cold on the deep prompts; median decode tok/s):
  131072, master / this tree untiered: copy 305.6 / 305.7, long 296.4 / 296.6, reason 298.9 / 299.0,
  long128k 299.7 / 300.9, the same text on 32 of 32 requests. **262144** (ring of 122,880 cells, K/V
  history 2,992 MiB of host memory, device free 419.5 MiB at load): copy 305.7, long 289.8 (−2.3 %),
  reason 298.3, the same text as at 131072 on 15 of 15; long128k 278.7 (−7.4 %; the same text as the
  131072 server on both seeds: cold cells and the sliced top-k are exact at depth); `long250k`
  (249,978 prompt tokens, `tools/build-long128k.py 250000`) 249.6 and 271.2. Prefill 2,483 tok/s over
  128K (131072: 2,469) and 1,926 tok/s over 250K (130 s).
  **Serving since 2026-12-08 (user):** the `amd-engine` route of llama-swap starts the server with
  `--ctx 262144` and Qwen Code's `contextWindowSize` is 262144; the server's default, the tests, gates
  and benchmarks stay at 131072.
  **Open:** `spec_equals_plain` with `KV_HOT` (console); a Qwen Code session past 131072 tokens (the
  memory side query parks and unparks the sequence every turn: through host memory with the tiered
  cache, not timed yet, T5).
  2026-12-08, later: the Qwen Code session past 131072 has run (G2: 124 requests up to 219,960
  tokens, nothing broke; managed memory is off, so no park / unpark happened). **What keeps this box
  open is `spec_equals_plain` with `KV_HOT` alone, a console run (the user's, as L10).**
  **Closed 2026-12-09 20:41–20:55: `spec_equals_plain` on the tiered cache, 2 of 2 parts pass, from
  the desktop on the user's explicit choice (not the console; `bench/results/T2-desktop-20261209/`,
  `run.sh`, `test.log`, `verdict.txt`; desktop of 1,882 MiB, level `auto`, 0 kernel amdgpu lines,
  tree 0a051dd + the test change below).** The test's own prompts (`reason` 407, `copy` 1,307 tokens)
  stay below the shallow limit of a ring of 4,096 (2,048 cells): with `KV_HOT` alone it would have
  run the plain kernels and passed without a cold cell. `SPEC_PROMPTS=name@n` now takes the first n
  characters of a prompt file, and the test refuses a tiered run whose prompt fits the ring.
  Run: 65536, Q8_0, ring of 4,096 cells, `long@20000` = 5,406 prompt tokens (past the ring, ≈ 3,300
  cells in host memory only, every run cuts the sequence back to 0), 192 tokens per run.
  **A, with 2,048 slots (T3's ungated form), 567 s:** greedy, sampled and penalties × depth 1–3 ×
  forced rejection × MTP only / suffix 3 = 36 speculative runs, each equal to plain decoding on the
  same cache, the drafts equal to the reference pass; 236 suffix rounds in the 18 suffix runs, the 6
  cancellation cases (kept tokens = plain, retry reuses 5,416 of 5,417 … 5,421 of 5,422 positions).
  **B, without slots (this box's form), 290 s:** MTP only, 18 speculative runs, all equal. A and B
  print the same rounds and acceptances line for line (slots change no token); plain decode at this
  depth 5.40 ms per token with slots, 5.75–5.81 without.
  What this run shows is speculation = plain *on* the tiered cache; that the tiered cache equals the
  untiered engine bit for bit is `tier_equals_plain` / `slots_equal_plain` (above and T3). The same
  prompt was not run untiered here. `tools/console-repro.sh` now passes `KV_*`, takes `SPEC_TIMEOUT`
  and logs the commit; `bench/results/T2-console-20261209/run.sh` is the same pair for a text console
  (not used). Desktop tally of this test: 3 resets in 9 runs (L10 / section X).
- [x] T3 `card` Only if T0 / T2 say cold reads cost too much: a slot map per cache (`u32[ctx / 4]`) for
  blocks kept on the card by use, not by age; a miss still reads host memory; `attn_sparse` logs missed
  blocks and the host promotes them between tokens (HiSparse; start at 2× the selection).
  **First step done 2026-12-08, no slot map yet (desktop, level `high`, 2,013 s, 0 kernel amdgpu lines;
  `bench/results/T3-20261208/`).** T2 used the ring forms and the sliced top-k at every depth of a
  tiered cache. Now a submission that ends at or below `attn::shallow_limit` (ring − 2,048 cells, at
  most 131072: 120,832 on the 262144 route) records the plain kernels of the 131072 path (`attn_prep`,
  `attn_sparse`, `pf_attn_q8` with `HOT` = 0, `attn_topk` over score arrays 65,536 blocks apart, a score
  grid of 32,768 blocks): no cell is cold there and slot = cell, the same bytes. `Decoder::tier_before`
  decides per submission (`attn::shallow_next`; back to plain only 4,096 cells below the limit) and
  drops the recordings on a change; `KV_SHALLOW=0` = T2's behaviour. **Gates:** `--lib tier` models
  the plain form too; `--test tier tier_equals_plain` (rings of 4,096 / 8,192 now change form on the
  way) and the new `shallow_equals_ring` (262144, ring of 122,880: plain forms = ring forms on 136 logit
  rows); `window_vs_steps`, `prefill_vs_steps`, `two_turns`, `slots` with `KV_HOT=8192 KV_Q8=1`;
  untiered `window_vs_steps` (Q8_0), `prefill_vs_steps`, `greedy_vs_reference`. **Profile**
  (`round_profile --ctx`, long128k, 3 columns, µs per window): at 20,000 / 64,000 the ring forms cost
  +305 / +213 against 131072 (`attn_sparse` +110 / +92, the sliced pair +99 / +96 over `attn_topk`) and
  the plain forms take all of it back (window 7,149–7,158 against 7,154; 7,352–7,403 against 7,355).
  At 126,000 (past the limit, both the same): `attn_sparse` 386 → 703–712, top-k 221 → 314–317, draft
  GPU 821 → 906–914 — but the window's span is not above the one 131072 run (8,054 → 7,999–8,013, round
  wall 9,227 → 9,072–9,119), so this profile does not show T4's −7.4 % at 128K. **Endpoint** (serving
  config, median decode tok/s; 131072 / 262144 ring forms / 262144 now): copy 305.4 / 304.1 / 305.8,
  long 297.3 / 289.2 / 294.3, reason 299.7 / 296.7 / 298.4, long80k 321.8 / 312.8 / 321.0 (−2.8 % →
  −0.3 %); the same text on 17 of 17 requests in every pair. **Slot map:** its ceiling at 126,000 is
  the +320 µs of `attn_sparse` per window (≈ 4 % of a round, by per-dispatch timestamps); not built —
  decide after the Qwen Code session past 131072 (G2). Not profiled at 200K / 250K.
  G2's session (2026-12-08): 246–254 tok/s in long replies at 120–220K context against 267 at
  65–120K: the slot map stays unbuilt.
  Ticked 2026-12-08 on that record: the condition of the box ("only if … cold reads cost too
  much") is not met at 262144. Reopen with 524288.
  **Reopened, built and gated 2026-12-09 on the user's word: the slot cache is the default above
  131072.** T4's profile put the
  cold reads at +0.79 ms of a 9.8 ms round at 248K. **The slot cache lives on the card alone**
  (`crates/engine/src/attn/slots.rs`, `kernels/attn_promote.comp`): per cache a block of `slots`
  blocks (hand, map `u32[ctx / 4]`, owner, K and V slot planes). After the top-k and before
  `attn_sparse`, in the same command buffer, `attn_promote` copies every selected block whose four
  cells are cold by `attn_sparse`'s rule and that has no slot from the host planes into the next
  slot (compare-and-swap on the map entry, one atomic counter: first in, first out; the block that
  held the slot loses its map entry) — and `attn_sparse` (third constant `SLOTS`) reads a cold cell
  from its block's slot when the map names one. No miss log, no host work between tokens, no extra
  submission; a slot holds the block's bytes, so nothing computed changes. The prefill does not give
  slots (its `attn_sparse` form reads them, `pf_attn_q8` reads host memory as before).
  **Why first in, first out is enough** (`bench/results/T3b-20261209/simulate.py` on T0's selection
  dumps, ring scaled to the share it has at 248K): at 126,000 a quarter of the selected blocks are
  cold; of those a slot cache misses 30.5 / 20.6 / 10.9 / 8.1 % with 1,024 / 2,048 / 4,096 / 8,192
  slots first in first out and 26.7 / 17.3 / 9.2 / 8.1 % least recently used (at 64,000: 4.0 % and
  3.4 % with 4,096; the floor is blocks never selected before in a trace of 320 steps).
  **Defaults:** `kv_slots` = 4,096 above 131072 (`KV_SLOTS=n`, a power of two ≥ 2,048; `KV_SLOTS=0` =
  the tiered cache without slots, the plain path of this box); the slots come out of the ring's bytes
  (17.3 MiB per cache): ring 122,880 → 106,496 cells at 262144 (524288: 90,112; 1,048,576: 59,392),
  so the shallow limit (T3's first step) moves from 120,832 to 104,448 cells and the ring forms start
  16K earlier. **Validity:** `Decoder::tier_before` keeps per cache group the cell below which
  blocks may have slots and empties the maps when the sequence is cut back below it or replaced
  (unpark); a restore above it touches no slotted cell. Host: build, clippy, `--lib tier`,
  `--test memory tier_sizes` (new ring sizes, card bytes per cache ≤ 131072's) pass; the old forms of
  `attn_sparse` compile to the same instruction counts (1,924 / 1,969). New gate `--test tier
  slots_equal_plain` (`KV_SLOTS=2048`, ring of 4,096 at 65536 against the plain cache: 16,000 tokens,
  160 steps and 40 windows that give out more slots than a cache has, a restore at 3,000 and another
  text from there). Card script: `bench/results/T3b-20261209/run.sh` (gates; `round_profile` at
  110,000 / 200,000 / 248,000 without and with slots; long128k and long250k through the endpoint
  without and with).
  **Card run 01:03–01:43 (desktop of ≈ 2.0 GiB, level `high`, 2,382 s, 0 kernel amdgpu lines;
  `run.log`, `summary.txt`).** Gates: `slots_equal_plain` — 380 rows equal to the plain cache bit for
  bit while every trunk cache gave out 7,952–11,972 slots of its 2,048 (blocks lost their slots four to
  six times over) and 1,184–1,913 after the cut back had emptied the maps; `tier_equals_plain` with
  2,048 slots (Q8_0 rings of 4,096 and 8,192, 136 rows each); `shallow_equals_ring` at 262144 with
  the default ring of 106,496 and 4,096 slots; `window_vs_steps`, `prefill_vs_steps`, `two_turns`,
  `slots` on a ring of 8,192 with 2,048 slots; untiered `window_vs_steps` (Q8_0) and
  `greedy_vs_reference`. **Profile** (`round_profile --ctx 262144`, long250k, without → with slots,
  µs per 3-column window): at 248,000 `attn_sparse` 1,180 → 534 + `attn_promote` 124, **round wall
  9,906 → 9,302 (−605, −6.1 %)**, draft GPU 952 → 911; at 200,000 `attn_sparse` 907 → 503 + 107,
  round wall 9,403 → 9,162 (−240, −2.6 %); **at 110,000, between the new shallow limit (104,448) and
  the old one (120,832), +298 (8,444 → 8,743, +3.5 %)**: the ring forms start earlier there
  (`attn_sparse` 379 → 498, the sliced top-k 303 against `attn_topk` 205, `attn_promote` 31).
  **Endpoint** (the route's server, cold, 2 seeds, the same text on 4 of 4): long128k 279.2 / 282.3 →
  286.4 / 290.5 tok/s (+2.6 / +2.9 %), **long250k 250.5 / 272.6 → 266.5 / 290.4 (+6.4 / +6.5 %)**;
  prefill 2,222 → 2,200 and 1,749 → 1,713 tok/s (−1 … −2 %: the prefill's Q8_0 kernel reads no slots
  and the ring is smaller; chunks of 512 tokens in this run, so not T4's 1,860). VRAM 23.55 GiB
  either way.
  **Not gated:** F16 cells with slots (the F16 half of `tier_equals_plain` did not fit beside the
  desktop; serving is Q8_0 and the F16 configuration is untiered), `spec_equals_plain` (console).
  2026-12-09 evening: `spec_equals_plain` with 2,048 slots on a ring of 4,096 passes (T2, part A).
  **What the run cost on the way** (`run-1.log` … `run-4.log`): four stops on card memory beside a
  desktop of 2.0 GiB, none in the slot cache — the F16 plain decoder at 65536; the prefill scratch
  for chunks of 1,024 tokens at 262144 (15 MiB over); and twice the second decoder of
  `shallow_equals_ring`, which found the first one's memory not yet returned. The tier tests now wait
  for the card's free memory to come back before they build the next decoder (`settle`), and the
  script prefills in chunks of 512 at 262144.
  The server binary of this run (built 00:43) also holds another session's uncommitted change to
  request preparation (`crates/server/src/api/prompt_tokens.rs`, `prepare.rs`, 00:33; in
  `tree.patch`): the same binary served old and new, so the comparison stands, the absolute numbers
  are that tree's.
  **Left open:** the 104–121K zone is ≈ 0.3 ms per round slower than before; slots for the prefill's
  `pf_attn_q8`; 2,048 slots with a ring of 114,688 was not measured.
- [x] T4 `card` Depth: decode and prefill at ≈ 200K and 256K populated (then 500K), GTT delta, B7 rules;
  G1's needle test at 256K (512K); a llama.cpp CPU reference at one deep position if RAM and time allow.
  On record so far: T2's endpoint run (long250k 249.6 and 271.2 tok/s, prefill 1,926 tok/s over 250K,
  the same text as 131072 on long128k) and G2 (246–254 tok/s at 120–220K). **Second part built
  2026-12-08, not yet run on the card:** `tools/needle.py` (a passphrase comment line at 90 / 50 / 10 %
  of a haystack cut from long250k's code to 32K / 64K / 128K / 250K tokens, one user message, greedy;
  pass = the passphrase is in the answer's content; `--dry` prints the 12 prompts' sizes) — also the
  needle half of G1 — and `bench/results/T4b-20261208/run.sh`: the route's server (`--ctx 262144`) on
  the current build, long128k and long250k with 2 seeds cold (decode, prefill, VRAM, GTT per request),
  the needles on the same server, then `round_profile --ctx 262144` on long250k at 200,000 and 250,000
  (per kernel; T3 left those depths unprofiled). The server refuses the load beside too much desktop
  VRAM (131072 was refused at 2,077 MiB today); the script then stops with that message. Not in the
  script: 500K (the route is 262144), the llama.cpp CPU reference.
  **Card run 2026-12-08 23:57 – 00:13 (desktop of 1,964 MiB, level `high`, 0 kernel amdgpu lines;
  steps 1 and 2, `run-1.log`).** The 262144 load fitted: device free 362.7 MiB after it; GTT 377 →
  3,418 MiB, which is the K/V history in host memory (2,992 MiB) and the staging, no spill (VRAM
  23.6–23.9 GiB, the same GTT on every request). **Endpoint, cold, 2 seeds:** long128k decode 278.8 /
  276.4 tok/s, prefill 2,517 / 2,470 tok/s; **long250k decode 250.3 / 272.6 tok/s (2.44 / 2.68 tokens
  per round), prefill 1,860 / 1,874 tok/s (249,978 tokens in 134 s)** — T2's first run had 249.6 /
  271.2 and 1,926. **Needles: 12 of 12 found**, each answer the passphrase alone after 73–509
  characters of reasoning (`needle.jsonl`): 32K, 64K, 128K and 250K tokens with the line at 90 / 50 /
  10 % of the haystack; at 250K the needle at 10 % lies ≈ 225,000 tokens back, far outside the ring
  of 122,880 cells, i.e. read from host memory. Their prefill of the uncached part: 2,650–2,710 tok/s
  at 32K, 2,530–2,630 at 64K, 2,370–2,500 at 128K, 1,730–2,020 at 250K; the prompt cache reused only
  2,048–16,384 tokens when the needle moved from 90 % to 10 % (the shared prefix) and half the prompt
  from 90 % to 50 %. **Step 3 did not run:** `round_profile` wants 968 tokens of text beyond its
  deepest point and long250k has 249,956 — the script now profiles at 200,000 and 248,000
  (`ONLY_PROFILE=1` skips steps 1 and 2).
  Second attempt 00:22 (`run-2.log`): refused cleanly at the profiler's prefill scratch, device
  heap short by 19 MiB (`OutOfBudget`: need 625.1 MB, free 605.8) beside a desktop of 2,119 MiB; the
  server of the first run fitted at 1,964. A third attempt at 1,980 MiB of desktop was refused the
  same way (free 603.3 MB): the profiler's own allocation is ≈ 21 MiB over what the card has left,
  whatever the desktop holds between 1.98 and 2.12 GiB (why the profiler needs more than the server
  was not looked into). Nothing ran, no kernel line.
  **Step 3, 00:24 (`run-4.log`, `rp-262.jsonl`; the profiler's prefill in chunks of 768 tokens, 246 s,
  0 kernel amdgpu lines; prefill to 200,000 in 94.8 s, to 248,000 in 122.9 s).** Per-dispatch
  timestamps, µs per window at 2 / 3 columns, 262144 with the default ring of 122,880 cells; the
  126,000 row is T3's 131072 run:

  | populated | window GPU | round wall | `attn_sparse` | `attn_score` | top-k | attention's five | draft GPU |
  | --- | --- | --- | --- | --- | --- | --- | --- |
  | 126,000 (131072) | 7,444 / 8,054 | 7,974 / 9,227 | 358 / 386 | 376 / 452 | 235 / 221 | 1,087 / 1,185 | 416 / 821 |
  | 200,000 | 7,523 / 8,364 | 8,182 / 9,466 | 777 / 910 | 468 / 593 | 297 / 293 | 1,644 / 1,912 | 468 / 925 |
  | 248,000 | 7,711 / 8,731 | 8,459 / 9,800 | 1,106 / 1,173 | 531 / 690 | 311 / 309 | 2,053 / 2,290 | 482 / 955 |

  **From 126K to 248K a 3-column round is 0.57 ms longer (+6 %), and attention is all of it:**
  `attn_sparse` +0.79 ms (the cold cells from host memory: 386 → 1,173 µs), the score scan +0.24,
  the sliced top-k +0.09; every other kernel is where it was (`mvr_iq4_xs` 1,134–1,217, `mvd_q5_k`
  727–733, head 505–507). The draft step pays the same reads: +67 µs per draft (`attn_sparse` 36 → 82).
  So what a slot map (T3) could take back at 248K is ≤ 0.8 ms of a 9.8 ms round (≈ 8 %), about twice
  its ceiling at 126K; the shared score read (Q6) ≈ 0.1–0.15 ms. Neither is built.
  **T4 closed on this:** decode, prefill and memory at 128K and 250K through the endpoint, the
  needles to 250K, the kernels at 200K and 248K. Not done and not planned here: 500K (the route
  serves 262144), a llama.cpp CPU reference at depth.
- [x] T5 `host` Sessions longer than `hot`: park by handing over the host buffer, unpark by a ring
  refill; `PARK_BUDGET` for such sequences; Qwen Code's memory side query (leaves the live sequence every
  turn, B3) must cost a ring refill only.
  2026-12-08: read, not built. Today a tiered `park` copies the cells host → host (`decode/ckpt.rs`:
  `tier_sync`, then `hk` / `hv` of every cache into a new host buffer — ≈ 2.4 GiB at 200K tokens, beside
  the 2,992 MiB of history planes, against a `PARK_BUDGET` of 4 GiB) and `unpark` copies them back; a
  handover has to change the planes' device addresses, which the recorded command buffers hold
  (`rerecord_all` after it). Nothing parks in the user's sessions since managed memory is off (G2: 124
  requests, one conversation), so there is no workload to time it on: build it when a session parks
  a sequence longer than `hot` again.
  **Built 2026-12-10 on the user's word; card run below**
  (`decode/ckpt.rs`: `park_for`, `park_handed`, `unpark_prefix`, `restore_from`; `decode/tier.rs`;
  `spec/session.rs`, `spec/resume.rs`; no kernel touched).
  - **Park** of a sequence longer than the ring (`Decoder::parks_handed`): the last cells are mirrored
    (`tier_sync`), the pooled keys are copied (64 B per token and cache), and the parked sequence takes
    the decoder's host blocks along. The decoder goes on with the spare blocks, new ones (budget
    check, `OutOfBudget` leaves everything as it was) or — `park_for` — those of the sequence that
    `unpark` brings back next, so a swap of two long sequences needs no third set. The caches get the
    new addresses and every recording is dropped (`rerecord_all`).
  - **Unpark**: the parked blocks take the decoder's place, the decoder's become the spare set, the
    pooled keys are copied back; the cells come back through the ring refill `tier_before` already
    makes (`tier_replaced`). Nothing else is copied.
  - **A request that leaves the live sequence inside it** (`restore_from` after such a park): the cells
    of the kept prefix are copied host → host into the decoder's new blocks — the prefix, not the
    sequence.
  - Sequences up to the ring's length park by the copy as before (a handed-over one holds whole
    planes whatever its length: 2,992 MiB for the 11 caches at 262144).
  - **`PARK_BUDGET`** (4 GiB) counts copies, pooled keys, checkpoints and tokens as before, not the
    host blocks of a handed-over sequence. Instead the shelf holds one handed-over sequence at most
    (`make_room` drops an older one; its blocks are the spare ones the park then uses), so the engine
    has two sets of host blocks at most: 2,992 MiB more host memory at 262144 from the first such
    park on, kept as the spare set while nothing is parked (`Decoder::host_spare_drop` frees it;
    nothing calls it yet). Before this a 200K sequence with 24 checkpoints was 2.4 GiB of cells +
    1.6 GiB of checkpoints: over the budget, so it would not have been parked at all.
  - Off the card: the tier's model test (`decode::tier::tests`) hands over at random lengths, goes on
    from a prefix or from 0 and brings the sequence back — every cell a kernel reads is the
    sequence's (ring 4,096: 94 handovers, 42 with a prefix; ring 8,192: 79 / 40); clippy and the
    workspace check are clean.
  **Card run 2026-12-10 00:56–01:15 (desktop of ≈ 2.06 GiB, level `high`, 1,150 s, 0 kernel amdgpu
  lines; `bench/results/T5-20261210/run.sh`, `run.log`).** Gates, all passed:
  - `handed_sessions` (ring of 4,096 at 65536, Q8_0; sequences of 4.5–4.8K tokens): seven requests,
    each equal to a fresh run over its prompt — first logits bit for bit, tokens, drafts — parked /
    unparked as scripted: B1 hands A over onto new blocks (15.8 ms for 748 MiB of blocks; 172 ms in
    the run before, whose blocks were new to the process), A2 swaps A and B without a third set
    (6.4 ms), S1 drops B and hands A over onto B's blocks (6.2 ms), A3 brings A back (0.5 ms), E1
    leaves A at 3,000 and starts from its checkpoint at 2,560 (prefix copied host → host, 3.9 ms),
    A4 swaps again (4.0 ms). Never more than two sets of host blocks.
  - `tier_equals_plain`, whose scenario now parks twice and goes on inside the parked sequence
    (`restore_from`): rings of 4,096 (handed over) and 8,192 (copied) = the plain cache on 146 rows,
    without slots and with 2,048; F16 cells not run (`TIER_Q8_ONLY`, as before).
    `shallow_equals_ring` at 262144 (146 rows); `two_turns` and `slots` on a ring of 8,192 with
    2,048 slots; `slots` untiered (Q8_0).
  **At depth** (`handed_depth`: 262144, ring of 106,496, long250k to 200,000 tokens in 89.6 s with
  chunks of 512; the step at 200,000 after each unpark gives the logits of the step before the park):

  | | first park (new blocks) | second park (spare blocks) |
  | --- | --- | --- |
  | park | 499.7 ms | 14.5 ms |
  | unpark + restore | 7.7 ms | 7.7 ms |
  | first step after it (ring refill, ≈ 1.2 GiB host → card) | 46.3 ms | 46.2 ms |

  A plain step there is 6.6 ms, a restore + step in place 9.2 ms. A parked sequence of 200,000 tokens
  holds 197 MiB (pooled keys and its checkpoint) beside the 2,992 MiB of host blocks; the process
  holds 6,181 MiB of host memory from the first park on (2,992 before), which the host heap granted
  beside `HOST_KEEP`. So a side query that leaves a 200K conversation and comes back costs ≈ 70 ms
  (14.5 + 7.7 + 46) once the second set exists, and half a second the first time. The copy form
  was never timed at this depth (it was over the budget there, see above).
  **Not done:** a real Qwen Code session with managed memory on (it is off in the user's settings,
  so nothing parks in practice); F16 cells; freeing the spare set while nothing is parked.

1,048,576 is no box: after T4, with the measured score scan (64 MiB of keys per layer and column there).

## W — Outside proposal of 2026-12-08 (4): less work per task, outside the engine

A report (`research/07-math-and-inference-outside-the-engine.md`) that proposes to finish a task sooner
by giving the engine less to do: smaller append-only tool results, a typed CPU math tool, a reasoning
effort per turn, a telemetry fix, and three research pointers. Nothing in it was run on the card; its
local numbers are recalculated from G2's request log (W1 repeats that). The measure is wall time per
correctly completed task. Do not re-propose the rows marked "not pursued" without a new measurement.
The eleven cited papers exist and carry the cited figures (W2, which lists what differs).

| Proposal item | What the records say | Verdict |
| --- | --- | --- |
| The G2 proxy loses `timings` | confirmed by reading: `bench/results/G2-20261208/proxy.py:89-91` takes one event that has `timings` or `usage`; the server sends `timings` on the finish chunk and `usage` on a chunk of its own after it (`crates/server/src/api/chat.rs:306-314`). G2's sentence "Streamed replies carry `usage` but no `timings`" is wrong about the server | W1 |
| G2 table (14.48M logical / 14.00M cached prompt tokens, 482,651 fresh, 168,463 of them and 66.1 s on the two requests after a clearing, 38,969 tokens in the five longest replies) | G2 has 66 of 446 s and 87,282 + 81,181 tokens; the other figures are not on record | W1 recomputes |
| Compact first tool results, full result behind an id | the tools are Qwen Code's own; size clearing is already off (threshold −1, G2); G2's log holds no message text, so the share of tool output in the fresh tokens is unknown | W3: Qwen Code does it by default above 25,000 characters; G2's tool output was whole files below that. No A/B |
| Typed CPU math tool | G2 contains no arithmetic; no fixture set exists; the report's break-even: avoided decode tokens / decode rate > CPU time + turn overhead + extra fresh tokens / prefill rate | W4: 12 calculations (≈ 200 tokens) in 151,058 generated tokens of 8 sessions. Not pursued |
| Reasoning effort per turn | the API has Off / Low / High / XHigh (`crates/template/src/lib.rs:13`, `crates/server/src/api/prepare.rs:53`), forced calls only without thinking (`prepare.rs:127`); Qwen Code sends one effort per session; the log does not separate reasoning tokens | not pursued (user, 2026-12-09) |
| Schema grammars (XGrammar-2) | section E: no grammar in engine or server, a mask changes the sampled tokens; E2: 0.2–0.3 % one-token rounds inside calls. The report itself asks for it only if invalid-call retries show up | not pursued |
| EquiForge (equality saturation over tensor algebra) | section P: no compiler project; its gains are on NVIDIA with generated kernels at a relative error of 0.01, which the bit-identity rules exclude; P4: only the window predicts the window | not pursued |
| AutoCache (222.6× cache compression) | Q8: cells compress by ≤ 6 %, K/V compression closed; a lossy live state touches sparse attention and GDN. Only a parked snapshot could use it | not pursued; reopen with T5 if restore time asks for it |

- [x] W1 `host` Telemetry first. Recompute the report's G2 table from
  `bench/results/G2-20261208/requests.jsonl`. A collector under `tools/` (from G2's `proxy.py`; the
  result directory stays as recorded) that keeps `timings` and `usage` each from its own event, plus
  message sizes per role and reasoning / content / call tokens where the stream shows them; an offline
  test with a synthetic finish event and usage event. Then prefill and decode come from `prompt_ms` /
  `predicted_ms`, not from whole request time. Correct G2's sentence.
  **Done 2026-12-08 (no card).** `bench/results/W1-20261208/recompute.py` over G2's log gives every
  figure of the report's table: 124 requests / 445.8 s inside them, 14.48M logical / 14.00M cached
  prompt tokens (96.7 %), 482,651 fresh, 168,463 of them (34.9 %) and 66.1 s (14.8 %) on requests 59
  and 88 (87,282 with 0 cached, 81,181 with 8,192 cached), 38,969 tokens (61.8 % of 63,084) in the
  five longest replies (15,129 / 9,330 / 7,469 / 3,557 / 3,484). 0 of the 124 log lines hold timings.
  `tools/qwen-proxy.py` (from G2's `proxy.py`, which stays as recorded): reads every event of the
  stream as it passes, `timings` and `usage` each from the event that carries it; of the request the
  characters per role, the tool list's size and `reasoning_effort`; of the reply characters and
  delta events of reasoning, content and call arguments, the number of calls, the finish reason.
  The stream shows no tokens per part (the server merges deltas), so the parts are shares of
  `usage.completion_tokens` by characters. `tools/qwen-proxy.py --self-test`: a synthetic stream
  with the finish event (timings) and the usage event after it, cut into chunks of 1 / 7 / 64 / 1,000
  bytes, a reply that is not streamed, and a request body — passes (it caught the first version,
  which decided "stream or not" on a first chunk of one byte). G2's sentence is corrected in its box.
  Not run against a live session: the next Qwen Code run (W3 / W5, G2's open session) uses it.
- [x] W2 `host` Read the eleven cited papers: each exists and says what the report says (Physical Cost
  of Context: −33.3 % logical prompt, +608.5 % uncached prefill, +36.9 % wall time; CoACT −33 % tokens;
  SymCode up to +13.6 points; Ares up to −52.7 % reasoning tokens; AutoCache 222.6×; PAL, Beyond
  Accuracy, Context Has a Price, LLMCompiler, XGrammar-2, EqiForge as cited). Note per row what differs.
  **Done 2026-12-09 (no card; abstract pages and the HTML versions fetched; of each HTML page the first
  ≈ 40,000 characters were read verbatim, what is marked "summary" below comes from a machine summary
  of the rest and is not confirmed).** All eleven exist under the cited addresses and every cited
  figure is in them. The report's version of 2026-12-09 (2522c7d) no longer cites Ares and
  LLMCompiler and keeps the effort on high; both were checked all the same. What differs, per paper:
  - *Physical Cost of Context* (arXiv 2610.34763; v1 26 Oct, v2 4 Nov 2026; NeurIPS 2026 workshop):
    −33.3 % prompt, +608.5 % uncached prefill, +36.9 % wall time are Table 2, policy **Mask-5** (tool
    outputs older than the last five replaced by a placeholder) against **Eager** (retrieval
    preloaded, full history), not against the plain agent; the paper has no "rolling" policy (that
    word is *Context Has a Price*'s). 100 SWE-bench Verified tasks, 32 calls at most, one trajectory
    per arm, no intervals on the three figures; v1 has the same numbers, so "November revision" marks
    nothing. Left out by the report: Mask-5 resolves 26 of 100 against 29 and **misses the paper's own
    quality gate**; energy proxy +125.6 %; the authors call the cause "consistent with" lost prefix
    reuse and name changed trajectories as a second one. Its Eq. 1 is the report's `U = P − C`.
  - *CoACT* (2607.02911, 3 Jul 2026): −33.0 % total tokens is the mean over three agent models
    against the uncompressed agent on mini-swe-agent (Qwen3.5-35B-A3B −36.0 %, Deepseek-v4-Pro
    −18.7 %, Gemini3-Flash −38.4 %); pass@1 57.0 → 60.5, 76.5 → 75.0, 73.5 → 77.5. The compressor
    is a trained Qwen3.5-4B, applied to the newest observation only, the history stays as it is.
    Sample of 200 tasks: summary only.
  - *Context Has a Price* (2611.22238, 17 Nov 2026): as cited. Its own masking rows: cost +116 % /
    +87 % with a cache at a tenth of the price, −19 % / −25 % without a discount (201 tasks).
  - *PAL* (2211.10435): as cited.
  - *SymCode* (Findings of EACL 2026, pp. 1489–1503): "up to 13.6 percentage points over baselines"
    is in the abstract (MATH-500, OlympiadBench among the benchmarks); which baseline and which
    models was not read — the PDF did not come through as text.
  - *Beyond Accuracy* (ACL 2026 long, pp. 7456–7477): as cited; its words are "token counts and
    toolcall counts fail to capture this real computational cost", the eviction is of the KV cache
    during the pauses a tool call makes, and its measure is prefill token equivalents.
  - *Ares* (2603.07915, 9 Mar 2026): "up to 52.7 %" fewer reasoning tokens against fixed high
    effort is the abstract's figure for TAU-Bench with the RL-trained router (476k against 1,007k
    tokens: summary only); the table's plain Ares row read verbatim is 652k against 1,007k (−35 %)
    at the same 54.8 % on Retail, and 36.0 against 38.0 on Airline. Agent gpt-oss-20b, router
    Qwen3-1.7B. It says the effort can change with the KV cache kept, and measures no cache hits —
    W5's first question is not answered by it.
  - *LLMCompiler* (2312.04511, ICML 2024): as cited (a graph of calls run in parallel; up to 3.7×
    latency, 6.7× cost against ReAct).
  - *XGrammar 2* (2601.04426, 7 Jan 2026; written without the hyphen): as cited; token-mask caches
    shared across grammars, compilation ≈ 10 ms against > 1,000 ms, within 6 % of unconstrained
    end-to-end latency.
  - ***EquiForge***, not "EqiForge" (2609.12330, 11 Sep 2026, "Unleashing the Power of Equality
    Saturation for Tensor Program Superoptimization"; spelling corrected here and in `research/07`):
    PyTorch → generated Triton kernels; mHC 5.84× over `torch.compile` and the rule
    `MatMul(X∘a, W) ≡ MatMul(X, W)∘a` read verbatim; NVIDIA A100 / RTX 5090 only and the relative L2
    tolerance of 0.01: summary only.
  - *AutoCache* (2612.03651, 2 Dec 2026): 222.6× is K/V and recurrent state together on Qwen3.5-9B
    "at comparable accuracy", no number given; "RULER at 32K" and "≈ 95 % of the uncompressed
    accuracy" are stated for the K/V-only figure of 291.1×. A storage ratio (original / stored
    bytes; 19.0× when the recurrent state is not compressed), decompression held to ≥ 10 GB/s.
  **For the boxes below:** nothing here changes a verdict of the table above. W3's premise is the
  best supported one (two papers, and both put the loss in the changed history, which a compact
  first result avoids), with the caveat that the 608.5 % is one model, one scaffold, one run per
  task. W5 has less behind it than the first report said: −35 % at equal accuracy on one benchmark
  read verbatim, on a 20B agent with a trained router.
- [x] W3 `host` → `card` Tool-result size. Offline: which settings or hooks of Qwen Code 0.29.6 can
  shorten a tool result before it enters the history (and keep it unchanged afterwards), and the share
  of tool output in the fresh prompt tokens of a session (needs W1's collector). Card A/B only if a
  mechanism exists and the share is worth it (10K fresh tokens ≈ 4–5 s at T4's deep prefill rates):
  full against compact results, same task, own cache state per arm, the 262144 route; fresh and cached
  tokens, recovery reads, time per successful task. Tasks: G2's read-heavy one, an edit-and-test one,
  one that crosses full compaction (both open from G2).
  **Offline half done 2026-12-09 (no card); closed without a card A/B: the compact first result is
  already what Qwen Code does where it can be done, and what G2 paid for was file text the task asked
  for** (`bench/results/W3-20261209/share.py`, `share.txt`).
  **Mechanisms, read in the installed bundle (`chunks/chunk-LBJDXM5T.js`, `chunk-U4NRTZSH.js`; the
  package says 0.29.5, G2's `qwen --version` said 0.29.6; none of it run):**
  - `tools.truncateToolOutputThreshold` (25,000 characters) and `tools.truncateToolOutputLines`
    (1,000): a longer result is cut once, when the tool returns — a fifth from the head, the rest from
    the tail, the whole output saved to a file in the project's temp directory and named in the
    result. That is the report's "compact first, full behind an id", and the history is not changed
    afterwards. `read_file` is exempt from the save-to-file gate (`GATE_EXEMPT_TOOLS`); whether the
    cut itself applies to it was not established.
  - `tools.toolOutputBatchBudget` (200,000 characters for one batch of results), and a cut by
    remaining context shortly before auto-compaction — the latter only while the threshold above is
    not set explicitly.
  - Hooks: `PostToolUse` can append `additionalContext` or stop the call, it cannot replace the
    result; `PreToolUse` can rewrite the call's input (`updatedInput`), e.g. force a `limit` on
    `read_file`. Nothing else shortens a result before it enters the history.
  - `read_file` keeps a cache per file: a repeated read of an unchanged file whose earlier result is
    still in the history returns a stub ("Wasted call — file … unchanged since it was last read", ≈
    60 tokens). A clearing of old results disarms it for the cleared files.
  **Share in G2** (124 requests, 482,651 fresh prompt tokens): 168,463 were the history read again
  after the two clearings, 7,506 the first request; of the other 306,682 nearly all is tool output —
  984,774 characters of results entered the history (request side, 121 of 123 batches) ≈ 304,000
  tokens (at `read_file`'s measured 3.24 characters per token; ≈ 63 % of all fresh tokens).
  `read_file` 87 % of it: 103 reads, 98 of whole files, median 2,412 and at most 4,970 tokens, no
  result above 16,500 characters — the 25,000 cut never fired. `grep_search` 10 % (≈ 1,200 characters
  each), the rest 3 %. The client stream (`qwen.jsonl`) holds only the display line of a grep or glob
  ("Found 8 matches"), so sizes per tool come from the proxy's request log.
  **Reading:** (1) the 31 identical repeated reads (87,608 tokens, a third of the read text; report
  §"Where the recorded coding session spent tokens") each came after a clearing; with the size
  clearing off since G2 the built-in stub answers them — the report's 86,244 tokens are a setting
  already made, to be confirmed in G2's open session, not an A/B. (2) What is left is whole source
  files of ≤ 400 lines that the task was to read; a lower threshold only cuts them head and tail
  (8,000 characters: −22 % of the read tokens on 51 results, fixed actions) and invites the read
  again with an offset. (3) Build and test output, where a compact first result does pay, is cut and
  saved by default at 25,000 characters; G2 ran no shell command, so there is no size on record.
  **Carried to G2's open session (edits and shell commands, through `tools/qwen-proxy.py`):** count
  the "Wasted call" stubs against repeated reads, the sizes of shell results and how many reach the
  25,000 cut, and the fresh tokens after full compaction. Reopen this box if shell output turns out
  to be a large share below the cut.
- [x] W4 `host` CPU math tool. First the share: generated tokens spent on arithmetic in a real session
  (none in G2). Stop if it is under the break-even above. Otherwise fixtures from this repo's own
  `analyze.py` results (ratios, medians, percentiles, GB / GiB), model alone against the tool, exact
  answers required, time per correct answer.
  **Share measured 2026-12-09 (no card), under the break-even by more than a factor of ten: stopped
  here, no tool, no fixtures** (`bench/results/W4-20261209/share.py`, `share.txt`; counts only, no
  session text is stored). Every Qwen Code session on record for the engine's model: G2 and the seven
  chat files under `~/.qwen/projects` (2026-12-06 … 12-09; one long game-code review of 34 turns and
  70,596 generated tokens, six short ones) — 173 turns, 151,058 generated tokens, 269,948 characters
  of reasoning and answers. Lines outside code fences that hold a calculation with its result
  (number, operator, number … = / ≈ / → number): **12**, 4 in G2 and 8 in the long session. The
  calculations themselves are 657 characters (0.24 % of the text, ≈ 200 tokens, ≈ 17 per
  calculation, e.g. a spawn budget `5 + 1*2.5 = 7.5`); the whole paragraphs they stand in are 2.4 %
  (≈ 3,450 tokens), an upper bound that counts all the surrounding reasoning as arithmetic.
  **Against the break-even:** a tool call is a turn of its own — G2's tool-call turns took 0.79 s
  (median), ≈ 200 tokens of decode at 250 tok/s, before the call's own arguments and the result's
  prefill. A calculation of ≈ 17 tokens costs ≈ 0.07 s done in the model's head; a call would have
  to replace ≈ 12 of them at once to pay, and the 12 on record are spread over two sessions.
  Limits: a pattern match, not a reading (it misses arithmetic done in words and counts a formula
  quoted from source with a number after it); no session here was benchmark analysis, the kind of
  task the report had in mind — that work is not done through Qwen Code on this machine. Accuracy
  (whether the 12 results are right) was not checked: the box asks for time per correct answer only
  past the share. Reopen if sessions with tables of numbers to reduce show up in the log.
- [x] W5 `host` → `card` Reasoning effort. Offline: whether a change of effort between turns changes
  the rendered prefix (`crates/template`) and so the cache hit; whether Qwen Code can set the effort
  per turn; the reasoning share of generated tokens (W1's collector). Card A/B only then: `high`
  against `low` on G2's task, same acceptance check, retries and escalations counted.
  **Closed 2026-12-09 on the user's word: not necessary, nothing built or run.** The effort stays on
  high for every turn. On record from the other boxes: the template takes the effort as a variable
  of the rendering (`crates/template/src/lib.rs:147`), whether a change moves the prefix was not
  rendered; visible reasoning was ≈ 51 % of G2's generated tokens (`research/07`); Ares measures no
  cache hits (W2).


## V — Vision encoder (user request 2026-12-09, after the Reddit feedback)

Image input through `/v1/chat/completions`. The tower is the unmodified Qwen3-VL ViT of
`~/Downloads/Qwen4-35B-A3B-mmproj-BF16.gguf` (903 MB, 27 blocks, width 1152, 16 heads, 2×2 merger → 2048;
`research/01` §13). Reference: llama.cpp's mtmd (`tools/mtmd/models/qwen3vl.cpp`). Constraints that shape
everything below: 0.36–0.66 GiB of device heap is free beside the text model, so the vision weights stay in
host memory and the activations alias the prefill scratch; a text-only sequence must run exactly the
pipelines it runs today (variants by specialization constant, created only with `--mmproj`); images enter
through prefill chunks only, as token 248056 plus an embedding overwrite; RoPE position ≠ cell index for
sequences with an image (image token i of an nx × ny grid at p: (t, y, x) = (p, p + i / nx, p + i % nx),
then p += max(nx, ny)). Defaults as the llama.cpp route: 1024 tokens per image. No http(s) fetch, no video.

- [x] V1 `host` Spec: `research/01` §13 rewritten from the verified reading (preprocessing, token order,
  vision RoPE, merger order, splice, positions), no [NV] left.
  **Done 2026-12-09.** §13.1 preprocessing, §13.2 graph and ggml numerics, §13.3 insertion.
- [x] V2 `host` Oracle dumps from llama.cpp CPU (`tools/tensor-dump/vision-dump.cpp` on `libmtmd.so` of
  `build-ref`): image embeddings and the logits after image + question for a set of PNG test images,
  `refs/vision/`.
  **Done 2026-12-09 (`tools/vision/refs.sh`, `tools/vision/images.py`; 41 s of CPU for the set).** Five
  synthetic images (768², 1000 × 620, 100 × 60, 1920 × 1080 at 1024 tokens, 300 × 900); tower dumps with
  f32 attention (patch embedding, layer 0 intermediates, every `layer_out`), logits for two prompts, and
  the same with flash attention. `pos.bin` confirms the advance by max(nx, ny).
- [x] V3 `host` CPU reference: `crates/vision` (config, weights, preprocessing: smart resize + Pillow-exact
  bicubic) and the fp32 tower in `crates/reference`; parity against V2.
  **Done 2026-12-09 (`crates/vision`, `crates/reference/src/vit.rs`, `--test vit`).** Preprocessing
  bit-exact: patch embedding 7.6e-8 against llama.cpp on all four images (up- and downscaled). With ggml's
  rounding emulated: every block from llama.cpp's input ≤ 2.6e-4, merger ≤ 6.8e-5; free-running embeddings
  5.1e-3–1.1e-2 (cosine ≥ 0.99994) — the floor is BF16 rounding flips, 1e-5 after one matmul. Plain f32
  against llama.cpp: 7.7e-3 / 1.9e-2 (cosine 0.99997 / 0.99982).
- [x] V4 `host` Text reference with images: embedding rows + (t, y, x) positions in `Reference::forward`
  (M-RoPE, PLE with 248056, MTP input, pooled indexer key); logits after an image prompt against V2.
  **Done 2026-12-09 (`Reference::forward_cells`, `ops::mrope_cache`, `vision::Layout`; `--test vit_llm`).**
  Against llama.cpp's graph tensors on text + 4 × 3 image + text, rounding emulated, every sub-block from
  llama.cpp's residual: embedding rows and PLE rows exact, Q / K after M-RoPE 1.3e-7 on image cells and on
  the text behind them, pooled indexer keys of image blocks 1.2e-8, worst residual 5.4e-4 (text-only
  parity allows 2e-3). Free-running logits, mean KL over the text cells: 2.7e-2 (12 image cells) and
  5.1e-2 (589); llama.cpp against itself with only the tower's K / V in f16: 4.7e-2 and 1.3e-1 — that is
  the scale of any end-to-end gate on these prompts (V8). Text-only results are unchanged by construction
  (`mrope_cache` with t = y = x is `rope_cache` bit for bit); MTP positions for image sequences are V6.
- [x] V5 `host` → `card` ViT kernels (`kernels/vit_*.comp`, `crates/engine/src/vit/`): patch embed, LayerNorm
  fused with the f16 pack, `gemm_f16` on f16 tiles prepared at load, bias + tanh GELU, bidirectional WMMA
  attention with vision RoPE and online softmax, merger. Per-kernel tests and the whole tower against V3.
  **Done 2026-12-09 (`bench/results/V5-20261209-124634/`, desktop, first run of the kernels, no amdgpu
  event).** `kernels/vit_{unfold,add,ln,gelu,qkv,attn}.comp`, `crates/engine/src/vit{.rs,/record.rs,
  /weights.rs}`, `--test vit` (`tools/vision/card-v5.sh`). `vit_attn` is single pass: one wave = 32
  queries of a head, keys in chunks of 64, online softmax, the output accumulators rescaled through LDS
  only when a row maximum moves. Against the fp32 reference: 6.7e-4 (12 tokens) to 3.5e-3 (1008 tokens)
  relative, cosine ≥ 0.999994; against llama.cpp CPU 0.8–2.0e-2, where llama.cpp's f16 attention is
  6.5e-3 / 9.9e-3 from its own f32 — the f16 operand format costs less than llama.cpp's. Test limit:
  1e-2 and cosine 0.9999. 1.8 M of 445 M weights fall in the f16 subnormal range (≤ 3e-8 absolute each),
  none overflow. Whole encode, wall time, median of 5:

  | image | tokens | weights on the card | streamed from host memory |
  |---|---|---|---|
  | 100 × 60 | 12 | — | 36.8 ms |
  | 300 × 900 | 252 | — | 57.3 ms |
  | 1000 × 620 | 589 | — | 113.9 ms |
  | 768 × 768 | 576 | 74.7 ms | 108.4 ms |
  | 1920 × 1080 at 1024 | 1008 | 173.2 ms | 206.3 ms |

  Streaming copies 0.89 GB per image: +33 ms whatever the size (27 GB/s; the profile charges it to the
  kernel recorded before each copy). Card memory: 1.5 MiB of parameters + 208 MiB of scratch for 1024
  tokens (to alias the prefill scratch, V6). Profile at 1008 tokens, weights on the card, 165 ms:
  `vit_attn` 107.4 (1.12 T MAC = 10.4 TMAC/s), `gemm_f16` 37.0 (1.7 T MAC = 46 TMAC/s), `vit_ln` 11.3,
  `vit_qkv` 4.7, `vit_gelu` 3.3. Open, for V8's speed round: `vit_attn` (the scalar softmax share, wave
  tile, the 72 → 80 padding), weights kept on the card as far as the free heap allows, `vit_ln`'s two
  barriers.
- [x] V6 `host` → `card` Engine: embedding input and M-RoPE variants, positions in `Session`, checkpoints,
  tier and slots. GPU logits after an image prompt against V4; resume, checkpoint, park / unpark, 262144.
  **Done 2026-12-09 (`bench/results/V6-20261209-130622/`, desktop, `tools/vision/card-v6.sh`, 65536 F16;
  three earlier runs stopped at host-side asserts, no amdgpu event).** A decoder built with
  `Decoder::with_vision` keeps `u32 [cell][4]` positions in the BAR (`decode/vision.rs`,
  `set_positions`) and builds `attn_prep` with `MROPE = 1` (`rope_table3`); nothing else counts in
  anything but cells. Image cells go through prefill chunks (`prefill_cells`): `pf_embed_rows` over the
  residual, `pf_mtp_in_rows` over the MTP input (both input paths), recorded for image chunks only.
  `spec/images.rs`: `Config::images`, positions, and identity — a session compares image cells by an id
  of the image, so the same image continues and another one does not. Deviation from the plan: with
  vision on, text sequences run the `MROPE` form too (one set of recordings); measured the same bits.
  - Image prompt against the fp32 reference (llama.cpp's rows): logits rel-L2 8.65e-5 at 26 cells
    (12 image), 4.5e-2 at 603 (589 image; the chunk's f16 GEMMs), same top-1 as reference and llama.cpp;
    the same with the GPU tower's rows. The last position is a near-certain token, so KL (≤ 2e-13) says
    little; the raw logits are 0.19–0.25 from llama.cpp's where the reference is too — not looked into.
  - 32 tokens, plain = speculative; drafts accepted 22 of 28 and 21 of 29.
  - Second turn: 33 of 45 and 610 of 622 cells reused with the same image, 0 with another (no
    checkpoint lies before cell 4 in these prompts); tokens as a fresh session.
  - Prefill chunks of 256 cells (`PF_MAX_TOK=256`, the image across three): the same numbers to all
    printed digits (that the chunks were split was not checked separately).
  - Text: 264-token prompt, prefill + steps + 16 speculative tokens, decoder with vision against
    without: logits bit-identical, tokens equal (`text_same_bits`). `window_vs_steps` 0 differing
    positions of 2,400; `prefill_vs_steps` KL mean 1.80e-3, top-1 126 / 128, Δ NLL +0.0016.
  Open: text speed with vision on (V8); the MTP context of image sequences has no reference of its own
  (its drafts are only ever proposals).
- [x] V7 `host` Server: `--mmproj`, `--image-min-tokens`, `--image-max-tokens`; `image_url` parts (data URI,
  base64), decode, `<|image_pad|>` expansion, image identity in the prefix comparison and the span cache,
  embedding LRU, `timings`.
  **Done 2026-12-09 (host; first card run is V8's).** `--mmproj FILE`, `--image-min-tokens`,
  `--image-max-tokens` (1024 / 1024). `api/images.rs`: `image_url` parts with `data:` URIs or bare
  base64 (PNG, JPEG, WebP, GIF, BMP through the `image` crate, new dependency; URLs are not fetched),
  preprocessing on the request thread, content id = FNV-1a of the pixels the tower sees, each
  `<|image_pad|>` of the rendered prompt expanded to the image's cells (a pad typed as text is a 400;
  the text span cache is untouched: it sees one pad per image). `tower.rs`: the tower beside the model
  — weights in host memory, scratch lent by the decoder's prefill scratch (`Vit::encode_in`,
  `Decoder::prefill_scratch`; a sequence with a live chunk row there is given up first), embeddings
  cached by content id (512 MiB). `timings`: `image_n`, `image_encoded_n`, `image_ms`. Without
  `--mmproj` nothing of this is built and an image part is a 400 as before. `--test http images`:
  cells, grids, ids, order, refusals, context overflow (19 of 19 server tests pass).
- [x] V8 `card` Gates and speed: tower and end-to-end KL against llama.cpp; encode ms at 256 / 1024 / 4096
  tokens, image prefill, decode with an image in context, A/B against the `qwen4-35b` route; text
  unchanged: exact tests bit-identical, `q91b` 7 of 7, `tools/bench-b7.sh` and `tools/bench-prefill.sh`
  with `--mmproj` set against the latest B7, device heap free after load as today.
  **Measured 2026-12-09 (`tools/vision/card-v8.sh`, `bench/results/V8-20261209-132818/`, desktop, level
  high, no amdgpu line; an earlier run, `V8-20261209-131409`, ended when a 1066-token image met a tower
  built for 1024 — the tower now takes what the prefill scratch holds and the API refuses more).**
  - Text at 131072, serving config, 5 seeds, medians, server without / with / without `--mmproj`:
    decode copy 309.2 / 309.4 / 304.6, long 300.5 / 300.0 / 298.3, reason 301.5 / 301.6 / 301.2 tok/s;
    cold prefill copy 2,630 / 2,611 / 2,613, long 2,754 / 2,755 / 2,738, reason 2,228 / 2,213 / 2,225.
    With the tower loaded every number lies between or within 0.2 % of the two plain runs except the
    407-token prefill (−0.6 %, +1 ms of TTFT; not looked into). Device heap free after load 873.8 →
    865.1 MiB, host memory −913 MiB.
  - Images through the endpoint (three test images at 1024 / 1024 tokens, greedy, thinking off):

    | | cells | encode | prompt | first request, wall | decode |
    |---|---|---|---|---|---|
    | engine 131072 | 1050 / 1108 / 1066 | 234 / 251 / 229 ms | 415 / 448 / 422 ms | 854 / 1,071 / 985 ms | 260–305 tok/s |
    | llama.cpp, the route's flags | 1050 / 1095 / 1053 | inside the prompt | 3,456 / 3,705 / 3,283 ms | 3,949 / 4,168 / 3,757 ms | 146–169 tok/s |

    The same request again: 1 prompt token, no encode (2.5–2.9 ms; llama.cpp 34 ms). A follow-up turn:
    25–26 prompt tokens, the image's cells from the session (57–65 ms; llama.cpp 104–106 ms).
    At 262144 (tiered cache; the tower's scratch 333 of the prefill scratch's 340 MiB) the same numbers
    within 2 %. The answers name the red rectangle, the blue ellipse, the yellow line and the stripes;
    the text is read as "AMD 7900" on two images and "AMD7600" on the 1920 × 1080 one — by llama.cpp
    too, on the same image.
  Open: the tower's speed round (`vit_attn` is 107 of 165 ms and runs at 10 TMAC/s; streaming the
  weights costs 33 ms per image), `q91b` with `--mmproj` (not a gate for prefill since 2026-12-09, and
  the text bits are the same), the full `tools/bench-b7.sh`.
  **Closed 2026-12-09.** `q91b` with `--mmproj` was not run: `text_same_bits` (V6) has the text logits
  bit-identical with vision on, so its numbers would be the ones on record. B7 protocol with `--mmproj`
  on every server (`B7_SERVER_ARGS`, `bench/results/B7-20261209-140633/`, 131072, level high, no amdgpu
  line, 1,180 s), median decode tok/s against the last full run `B7-20261208-010749` (a build before K5
  and later kernel work, so the difference is the build's, not the tower's; the tower's own cost is the
  A/B above): copy 287.0 → 307.7, long 269.0 → 299.4, reason 281.1 → 301.4, 80K 284.7 → 322.2, 128K
  255.5 → 303.4, qwen-toolcall 333.4 → 363.4, qwen-patch 308.1 → 336.8, qwen-memory 245.4 → 264.9;
  prefill on `long` 2,545 → 2,670, at 128K 2,282 → 2,409 prompt tok/s. `spec0` 186.3 / 181.6 / 188.3,
  80K 173.5; depth 1 264.4 / 260.6 / 258.6; depth 2 without margins 310.3 / 298.6 / 299.0; depth 3
  299.0 / 285.3 / 288.6 (copy / long / reason). Device heap free after load at 131072 with the tower:
  763 MiB.
- [x] V10 `card` The tower's speed round. First the split of `vit_attn`'s time (`--test vit attn_forms`,
  `tools/vision/card-v10.sh`: 4 / 8 key tiles per chunk, and ablations: no softmax arithmetic, no output
  products, keys always cached, score products only), then the form that follows from it; weights kept
  on the card as far as the free heap allows; `vit_ln`'s barriers.
  **First round 2026-12-09 (`bench/results/V10-20261209-133536/`, `…-133948/`; 1008 tokens, weights on the
  card).** Encode 173.2 → 133.5 ms, `vit_attn` 107 → 71 ms, by one change: the output accumulators share
  the scores' LDS (22 → 14 KB per wave). What the forms showed:
  - 8 key tiles per chunk: slower (121 ms; 16 score accumulators and 24 KB of LDS). 4 stays.
  - Ablations of the 71 ms: keys always in the cache 29.5 ms; no softmax arithmetic 39.5; no output
    products 37.3. The kernel is bound by reading K and V (each wave streams its head's 1.3 MB), then by
    the two product phases about equally; the softmax arithmetic is not the bottleneck it looked like.
  - Fewer heads per dispatch (the idea that 20 MB of live K / V thrash the cache): slower at every size —
    8 heads 75 ms, 4 heads 92, 2 heads 95, 1 head 157. Refuted; all 16 at once stays
    (`VIT_ATTN_HEADS`, `Vit::set_attn_form` remain for experiments).
  Not measured through the endpoint since (V8's 229–251 ms of encode are from before). Open: more queries
  per K / V load (4 query tiles per wave need 36 accumulators: over the registers as the kernel is
  built; or K / V tiles shared through LDS by the waves of a workgroup), the weights on the card as
  far as a reserve allows (streaming is 33 ms), `vit_ln` (11 ms).
  **Second round 2026-12-09 (`bench/results/V10-20261209-140545/`, desktop, level auto for the tests,
  no amdgpu line; the three forms are in `forms.patch` there and not in the tree).** Nothing of it is
  faster; the tower is as after the first round. 1008 tokens, weights on the card, every form inside
  the reference limit (3.46e-3):
  - `vit_ln` as one wave per patch (lane = column groups l, l + 32, l + 64 in registers, both sums one
    `subgroupAdd`, no barriers, no LDS): 11.3 → 18.6–19.2 ms, encode 133.5 → 143.4 ms. Reverted.
  - `vit_attn` with 2 / 4 neighbouring query waves per workgroup (to walk the same key tiles at the same
    time) and with the ten Q tiles in registers: 70.4–73.7 ms against 72.9–73.4, encode 140.8–144.3
    against 143.2 / 143.5 (all with the slower `vit_ln`). Inside the spread; keys always cached 29.2 ms
    as before. Waves of a workgroup do not share the K / V reads.
  - Streamed weights copied one product ahead (two slots, the copy behind the product's dispatches):
    170.7 → 170.8 ms at 1008 tokens, 55.7 → 55.7 at 252, the same bits. A copy does not overlap the
    kernels recorded before it; streaming stays 27 ms per image whatever the order.
  - Through the endpoint (measured with the slower `vit_ln`, so ≈ 8–10 ms above the tree's form): encode
    187 / 198 / 187 ms for 1050 / 1108 / 1066 cells at 131072, 186 / 196 / 187 at 262144 (V8: 234 / 251 /
    229), prompt 419 / 446 / 429 ms, again 2.6–2.8 ms, follow-up 57–65 ms.
  Closed. What is left costs card memory and is the user's decision: the weight tiles on the card under
  a reserve (763–767 MiB of device heap free after load at 131072 and at 262144 in this run, tiles
  849 MiB; at most 20 of the 27–33 ms of a first encode, taken from the margin the desktop grows into). `vit_attn` stays bound by reading K and
  V; a form that reads them less needs more queries per wave than the registers hold.
- [x] V11 `host` → `card` The tower's weight tiles on the card as far as the device heap, after the model
  is loaded, has more than a reserve free (user's decision 2026-12-09, knowing that it is taken from the
  margin the desktop grows into); the rest streamed as before.
  **Host side 2026-12-09 (built, 19 of 19 server tests; not run on the card: `tools/vision/card-v11.sh`).**
  `Vit::keep_on_card(budget)`: the matrices that fit, in tower order, in one device buffer filled by GPU
  copies from the host tiles (which stay whole in host memory); their products read them in place.
  Server: `--vision-reserve MIB` (default 256 = `DEVICE_KEEP`; a large value keeps everything in host
  memory), applied in `Tower::load` after the decoder has made every device allocation it ever makes.
  `--test vit card_part`: the same bits as streaming everything, encode ms by the share kept.
  **Measured 2026-12-09 (`bench/results/V11-20261209-143142/`, desktop of 1,771 MiB, no amdgpu line,
  91 s).**
  - `card_part`, the same bits at every share. Encode at 1008 tokens with 0 / 211 / 510 / 847 MiB on the
    card: 163.3 / 156.0 / 145.5 / 133.9 ms; at 252 tokens 55.2 / 47.7 / 37.3 / 26.5 ms.
  - Server, default reserve: 570 of 847 MiB on the card at 131072 (827 MiB were free), 592 at 262144
    (849 free); 256–257 MiB of device heap free afterwards. Encode through the endpoint 160 / 174 / 158 ms
    for 1050 / 1108 / 1066 cells at 131072 and 164 / 172 / 157 at 262144 (V10's run: 187 / 198 / 187, of
    which ≈ 8–10 ms were the `vit_ln` form reverted since); prompt 412 / 437 / 420 ms.
  - Text on that server (131072, 5 seeds, medians): decode copy 309.2, long 299.0, reason 302.8 tok/s,
    prefill 2,627 / 2,756 / 2,227 — B7 an hour earlier with everything streamed: 307.7 / 299.4 / 301.4
    and 2,566 / 2,670 / 2,168.
  - GTT. The kernel's counter read 1,555–1,572 MiB during that text against 1,073 in the B7 (VRAM
    24,014–24,113 against 23,505–23,592), which could have been 0.5 GiB pushed from VRAM to GTT. It is
    not (`tools/vision/card-v11-gtt.sh`, `bench/results/V11-gtt-20261209-143524/`, 17 s, no amdgpu line):
    a server streaming everything and one with the default reserve (495 MiB on the card beside a desktop
    of 1,845 MiB) show the same GTT at every step — 1,086 MiB once the model is loaded, 1,094 after an
    image, 1,234 after the next text request — while VRAM differs by the weights (23,538 against 24,010
    MiB); text 379 / 386 tok/s on both. The counter grows with what the server has done, not with where
    the tiles are. (Why it reached 1,560 after images + long prompts and 1,073 in B7 was not looked into.)
  Closed: on by default with a reserve of 256 MiB; `--vision-reserve 1048576` is the form before.
- [x] V9 `host` `amd-engine` route with `--mmproj`; README; decisions log.
  **Done 2026-12-09 (user).** `~/.config/llm/llama-swap.yaml`: the route starts with
  `--mmproj ~/Downloads/Qwen4-35B-A3B-mmproj-BF16.gguf` (262144, 1024 tokens per image); the binary was
  rebuilt after V10's change. README: the flag. Not run through llama-swap yet.

## AV — Video and audio input (user request 2026-12-09)

Asked for after section V: does the model take more than text and images, and if so, serve it.
What is known on 2026-12-09, by reading only:
- **Video: the model takes it.** The chat template has a `video` part (`<|vision_start|><|video_pad|>
  <|vision_end|>`, token 248057), the tower's patch embedding is a Conv3D with two temporal slices
  (`v.patch_embd.weight`, `.weight.1`; a still image feeds one frame to both, `research/01` §13), and
  press coverage of the release names text, image and video input (a web search, the model card itself
  not read). The reference build has the path: `tools/mtmd/mtmd.cpp` (`[QWEN_VIDEO]`: frames of one video
  merged in pairs) and `mtmd-helper-video-ffmpeg.cpp` (`MTMD_VIDEO`, needs the `ffmpeg` binary), so
  there can be an oracle. `research/01` has the video path as an outline only (§16, item 11).
- **Audio: no encoder in the files here.** The vocabulary has `<|audio_start|>` 248070, `<|audio_end|>`
  248071, `<|audio_pad|>` 248076 and four `tts_*` tokens, and the template renders an `audio` part, but
  `Qwen4-35B-A3B-mmproj-BF16.gguf` declares `clip.has_vision_encoder` alone and the search found no
  mention of audio input. Most likely vocabulary shared across the family. AV1 settles it.

Section V's constraints hold: weights and scratch inside V's budget, a text-only sequence runs exactly
today's pipelines, media enter through prefill chunks only, no http(s) fetch.

- [x] AV1 `host` What the release contains, from the upstream repository itself (model card,
  `config.json`, `preprocessor_config.json`, `video_preprocessor_config.json`, the list of weight
  files): input modalities, the video defaults (fps, frame and pixel limits), and whether any audio
  tower exists. **If there is none, audio ends here** with a line in the decisions log, and AV8 is void.
  **Done 2026-12-09 (read from `Qwen/Qwen4-35B-A3B`, revision c93e56b8; `research/01` §13.4): text, image and
  video; no audio tower, audio ends here.** `pipeline_tag: image-text-to-text`, "Causal Language Model with
  Vision Encoder"; `model.safetensors.index.json` lists 1,466 tensors — language model 1,101, `model.visual`
  333, `mtp` 31, `lm_head` 1 — and none for audio; `config.json` has no `audio_config`. The audio tokens exist
  only in the tokenizer and in the compatibility chat template. Video defaults: `video_preprocessor_config.json`
  has the pixel budget alone (4,096 … 25,165,824 pixels over all frames = at most 12,288 embeddings per video;
  the card recommends 469,762,048 for long videos), fps 2 and 4 … 768 frames are `Qwen3VLVideoProcessor`'s
  class defaults (transformers 5.26.0), `temporal_patch_size` 2.
- [x] AV2 `host` Video spec: `research/01` §13.4 from the verified reading of the HF processor and of
  mtmd — frame sampling, resize per frame under the video pixel budget, which two frames meet the two
  Conv3D slices, tokens per frame pair, an odd last frame, the text between frames (timestamps:
  `mtmd_video_template`), and the (t, y, x) positions of consecutive frame pairs and the advance of p
  after a video. No [NV] left, as V1.
  **Done 2026-12-09: `research/01` §13.4**, from mtmd and from upstream's `processing_qwen4.py`, transformers'
  video processor and `modeling_qwen4_moe.py`; sampling, stamps, sequence and positions are confirmed by AV3's
  dumps. In short: 2 frames per second, 4 … 768, `round(linspace)`; one frame size per video from the pixel
  budget; frames 2k / 2k + 1 meet `weight` / `weight.1`, an odd last frame is the still-image form; per pair
  `<%.1f seconds>` (the pair's midpoint, 6–8 tokens) + `<|vision_start|>` + nx · ny embeddings +
  `<|vision_end|>`; every pair is placed as an image, p += max(nx, ny).
  **Two things are not settled by reading, because llama.cpp and upstream differ** (§13.4's table): upstream
  keeps the template's `<|vision_start|>` / `<|vision_end|>` around the whole video, mtmd has nothing there;
  upstream hashes a video cell as `<|video_pad|>` 248057 in PLE, llama.cpp as 248056. The engine can do either
  (it writes the text and the cell's token itself). AV5 builds llama.cpp's form for the gates and keeps both
  as switches; which one is served is a question for AV6 / AV7.
- [x] AV3 `host` Oracle dumps from llama.cpp CPU (`tools/vision/refs.sh` pattern, `refs/video/`): tower
  embeddings, positions and logits after video + question for 2–3 synthetic clips (few frames, an odd
  frame count, one at the frame limit). First check that `libmtmd.so` of `build-ref` was built with
  `MTMD_VIDEO` and how frames reach it without ffmpeg (bitmaps marked `is_video`).
  **Done 2026-12-09: `tools/vision/refs-video.sh` (CPU, 116 s), clips from `tools/vision/clips.py`, dumps in
  `refs/video/`.** `build-ref` has `MTMD_VIDEO=ON`; the frames go in through mtmd's own decoder interface
  (`vision-dump --video FILE.rgb W H N FPS`: a decoder that hands out raw frames), so sampling, stamps and
  the pair merge are mtmd's, not the tool's — no ffmpeg, and therefore no scaled frames: every clip is at a
  size mtmd takes as it is. `embd.bin` now holds all media chunks of a prompt.

  | case | clip | sampled | cells (embeddings) | what it is for |
  | --- | --- | --- | --- | --- |
  | `pairs3`, `pairs3-v` | 160 × 96, 24 frames, 8 fps | 6 → 3 pairs of 5 × 3 | 80 (45) | pairs; `-v`: `patch_bias`, `inp_pos_emb`, `layer_out-*` per pair (`#k`) |
  | `odd5`, `odd5-v` | 96 × 128, 20 frames, 8 fps | 5 → 2 pairs + 1 of 3 × 4 | 71 (36) | the odd last frame, ny > nx |
  | `limit768` | 64 × 32, 800 frames, 2 fps | 768 → 384 pairs of 2 × 1 | 4,513 (768) | the frame limit, 3,745 logit rows |
  | `big4` | 384 × 256, 16 frames, 8 fps | 4 → 2 pairs of 12 × 8 | 219 (192) | the lower frame limit, a larger grid |
  | `pairs3-outer`, `big4-outer` | | | 82, 221 | upstream's wrapper around the video written into the prompt |
  | `pairs3-fa`, `big4-fa` | | | | flash attention in the tower: the oracle's distance to itself |

  Read from them: positions and stamps as §13.4 says. **The oracle is far from itself end to end:** the two
  tower forms give embeddings 0.5–0.9 % apart (as for images), and the logits after the video then differ by
  a mean KL of 0.53 (`big4`) and 0.85 (`pairs3`), top-1 equal on 26 of 35 rows — AV7's end-to-end threshold
  has to come from that pair, the tower gate from the embeddings. **And a hint on the wrapper question:** on
  `big4` the answer's first token is `<` (p 0.55, the model continues the stamps) in mtmd's form and
  `<think>` with upstream's wrapper; on `pairs3` it is `<think>` in both. Two clips, no generation.
  Not in the oracle: a clip that needs resizing (ffmpeg's scaler), the PLE token 248057 (llama.cpp cannot).
- [x] AV4 `host` CPU reference: `crates/vision` with two different frames in the patch embedding and the
  frame sequence; `Reference::forward` with the video positions; both against AV3.
  **Done 2026-12-10 (`crates/reference/tests/video.rs`, 66 s of CPU; `refs/video/pairs3-lf` added to
  `tools/vision/refs-video.sh`).** `vision::video`: `sample`, `frame_size`, `stamp`, `stamp_tokens` (no
  tokenizer needed: `<` 27, a token per digit, `.` 13, ` seconds` 6283, `>` 29), `preprocess_frame`;
  `Layout::cells(grid, token)` for a frame pair; `Vit::embed_pair` / `forward_pair` (first slice on the
  first frame, second on the second; no second frame = the still-image form).
  - `sequence_as_mtmd` (no model): all four clips — sampled frames, frame size, `media.txt`, the tokens
    around every pair and every cell's position equal the oracle's.
  - `tower_pairs`: the patch embedding of two different frames within 9.2e-8 of llama.cpp's
    (`patch_bias#k`), every block from llama.cpp's input ≤ 3.0e-4, merger ≤ 5.7e-5; free-running 3.9–6.7e-3
    with ggml's rounding, 4.5–7.6e-3 in plain f32; the odd last frame the same. The first frame in both
    slices is 0.66–0.80 from the oracle: the second slice does read the second frame.
  - `layers_after_video` (teacher-forced, the oracle's seven chunks of `pairs3`): worst residual
    1.3e-3, layer-3 q / k ≤ 2.4e-5, PLE rows equal, and with every layer forced the logits equal
    llama.cpp's to 1e-13 — positions, embedding rows and the PLE token of a video cell are right.
  - `logits_after_video` (free-running) is the weak check and says so: mean KL 1.05 (`pairs3`) and 0.89
    (`big4`) with ggml's rounding, 0.91 / 0.77 in f32, against llama.cpp's 0.85 / 0.53 to itself; the same
    in one chunk and in the oracle's chunks. The cause is the prompt, not the video: on the ten text cells
    before the first pair the reference's own two formats are up to 4.8 nats apart
    (`prefix_sensitivity`) — the model does not know what follows `user\n<0.` in mtmd's form.
    **For AV7:** an end-to-end KL gate on these clips cannot work; gate on the tower's embeddings and on
    the layers. And one more hint for the wrapper question of §13.4 (not a result).
- [x] AV5 `host` → `card` Engine: the patch-embed kernel with both slices (today (W0 + W1) · patch), a
  video's frame pairs through the tower in batches that fit the prefill scratch, `<|video_pad|>` rows
  and positions in `Session`, checkpoints and restore across a video. A text-only or image-only
  sequence must run the pipelines of today.
  **Done 2026-12-10 (`bench/results/AV5-20261210/`, three short card runs, 0 kernel amdgpu lines).**
  - **Tower:** `Vit::encode_pair` / `encode_pair_in`. `vit_unfold` takes a second frame (48 column groups
    per frame, K = 1,536) and the tiles hold one more matrix, `[W0 | W1]` (3.5 MB, behind the others); an
    image and an odd last frame keep matrix 0 (the summed slices) and K = 768. **An image is the same bits
    as before:** the embeddings' hash of the five image cases, both weight homes, equal on the tree
    without the change and with it. `--test vit_video`: the pairs of three clips against the fp32
    reference 7.3e-4 … 3.1e-3 (cosine ≥ 0.999995; against llama.cpp's CPU rows 4.5e-3 … 1.3e-2); one
    frame alone or the two swapped are > 5e-2 away. A pair costs 6–12 ms with the weights on the card,
    37–42 ms streamed (15 … 96 embeddings).
  - **Session:** nothing new was needed — to the language model a frame pair is an image: one
    `ImageCells` per pair, the stamps and delimiters between them text. `Plan` (and the reference's
    `embed`) now take cells of `<|video_pad|>` as well as `<|image_pad|>`, so both forms of §13.4 run;
    unit test `video_plan` (positions as `vision::Layout`, identity per pair, rows of a chunk across two
    pairs, no checkpoint inside a pair).
  - **End to end, `--test vit_llm video_prompt`** (F16 K/V, 65536, streamed tower; `pairs3` in both
    forms, `big4`): plain = speculative on 32 tokens; a second turn reuses the video's cells (87 of 99,
    89 of 101, 226 of 238); another second pair reuses 0 (≤ the cells before it: these prompts have no
    checkpoint before the pair); the logits of the continued session equal a fresh one's. Last-row KL of
    the GPU against the fp32 reference on the same rows: 2.8e-1, 6.3e-8, 3.6e-3 — with the reference's
    own two formats 3.6e-1 … 1.2 apart on that row, so no threshold is asserted (AV4's finding); with the
    GPU tower's rows 1.2e-1, 3.9e-1, 8.0e-1. `image_prompt` and `text_same_bits` pass as before.
  - **Not built:** batches of pairs. Every pair is one encode of its own (it fits the scratch like an
    image); a streamed encode has ≈ 30 ms of weight copies whatever its size, so a long video wants
    several pairs per pass — attention then has to stay inside a pair. AV7 measures first.
**AV6 and AV7 parked 2026-12-10 (user): this is a coding engine, and a video file needs a decoder (an
`ffmpeg` subprocess) that nobody who uses the repository should have to install. What is built stays
— the reference, the tower's frame pairs, the session in both prompt forms; a text or image request
does not touch any of it. To take it up again: AV6's two decisions (frames from the client need no
decoder; which prompt form), then AV7.**
- [ ] AV6 `host` Server: a `video` / `video_url` content part. **Decision for the user before building:**
  (a) a list of frames as image data URIs — no decoder, the client samples; (b) a video file as data
  URI or local path decoded by an `ffmpeg` subprocess, as mtmd does — a runtime dependency. Suggested:
  (a) first. Limits (`--video-max-frames`, tokens per frame) with the defaults AV1 finds; a prompt of
  n frames costs n / 2 × tokens per pair of context, so the limit is a context decision too.
  From AV1 / AV2 (2026-12-09): upstream's defaults are 2 fps, 4 … 768 frames and at most 12,288 embeddings
  per video, plus 8–10 text cells per pair (≤ 3,840 at 384 pairs). With (a) the client's frames carry no
  time: the part needs an `fps` (or the stamps) beside the frames — HF assumes 24 if it is missing. A second
  decision belongs here: the form of §13.4's table that is served (wrapper around the video, PLE token).
- [ ] AV7 `card` Gates and speed: tower and end-to-end KL against AV3, encode ms per frame pair and for
  a clip at the frame limit, text and image requests unchanged (bits and speed), `two_turns` across a
  video; then the `amd-engine` route, README, decisions log.
- [x] AV8 `host` Audio — **void 2026-12-09: AV1 found no audio tower upstream.** Was: only if AV1 finds one: convert it (the mmproj here has
  none), then spec, oracle, CPU reference, kernels and server part as V1–V9 did for vision. Write its
  boxes then, not before.

## F — Prefill toward 3,500 tok/s (research/09, 2026-12-09)

2026-12-12 · [R9700 prefill experiments](research/2026-12-12-prefill-r9700.md).
Long prefill measured 4,114 and 4,100 tok/s at 4,096 tokens per chunk against the
1,024-token snapshot’s 3,480. All 30 generations and 14 cache replays matched.
The 4,096-token benchmark matched all 4,352 residuals with the untiered cache
and 8,448 with a 4,096-cell ring, plus 16 following positions in each case.
At 262,144 context, two runs measured 4,115 and 4,105 long prompt tok/s
with matching generations and replays. Restoring at 249,856 tokens preserved
the logit hash across two switches. The 16-token GDN scan failed irregular split and sampled
output parity. Both remain in tuning builds. F12 is a hardware decision and F26
remains conditional on observed cold re-reads.

The boxes F1–F27 are in **`todo/2026-12-09-prefill.md`** (from `research/09` and, adjusted the same day,
`research/10`; its own lists say which are for 2026-12-09, experimental or later). Its first unchecked box
is the next prefill task; `TODO.md`'s rules apply there, except where that file's decision of 2026-12-09
replaces the quality gate for prefill.
Done 2026-12-09: F1–F5, F7 — single f16 and 2,048-token chunks are served, 4,086 prompt tok/s on `long`.
Done 2026-12-09: F6 — the indexer scores of a prefill round as one WMMA product (`pf_attn_score`, split
queries): 3,053 → 3,976 tok/s at 123K depth, `long128k` on the endpoint 3,322 → 3,800 prompt tok/s.
Done 2026-12-09: F23 — no conversation was continued after a process end in 4 days of sessions (0 s per
day of cold re-read): prompt state on disk (F26) stays unbuilt.
Done 2026-12-09: F17 — top-1 flips by the reference's margin: single f16 flips 4 positions above 1 logit of
3,354 against llama.cpp Vulkan (split 7; llama.cpp's two backends 12 between them); first tool calls equal
in all three formats; needles 9 / 9 / 8 of 9 (f16 found one and declined to repeat it).
Done 2026-12-09: F18 — no role carries the error of single f16: each of 12 roles alone moves the logits
4.6–6.2e-3 (mean KL) from split, all together 6.05e-3; F19 (mixed format) is void by that.
Done 2026-12-09: F20 (CPU, 6K depth only) — a block selection shared by a round of 64 prefill queries drops
160–227 of a query's 512 blocks (19–25 % of its attention weight), mean KL 6–7.5e-2; the union is 1,515
blocks. No approximate selection; F9 has to mask per query.
Done 2026-12-09: F24 — the expert kernels wait for their pair tiles: 46 / 61 / 73 % of a wave slot's time at
runs of 32 / 64 / 128 pairs is the wait for one tile's two global loads (240–470 ns each, one tile at a time),
the whole decode 23 / 12 / 7 %, the barriers 2–5 %; read from RGP captures with `tools/sqtt_read.py walk`.
Done 2026-12-09: F25, first piece — the expert GEMMs load their pair tiles ahead of the products
(`PF_EXP_AHEAD`, default 1): bit-identical, the two kernels 162.7 → 114.6 ms per 2,048-token chunk, cold prefill
through the endpoint 4,186–4,196 → 4,544–4,569 prompt tok/s on `long`, 4,077–4,093 → 4,397–4,414 on `long128k`.
Done 2026-12-09: F9 — void, no kernel: `attn_sparse` for a round of 64 queries costs 38 ms per 1,024 tokens
with the recorded selections and 33.8 ms with one selection for all 64; the reads are ≤ 11 % of it.

Done 2026-12-10: F15 — the dense product in other forms (128 × 256 and larger blocks, grid order, loads a
step ahead), all bit-identical: the blocks lose 5–8 %, loads ahead save ≈ 2 of 83 ms per 2,048-token chunk
(0.4 % of prefill); nothing adopted, `PF_GEMM_*` stay as switches.

Done 2026-12-10: F14 — the mixer's up product and its last part in one kernel (`pf_hc_upmix`, default;
`PF_HC_FUSE=0` = the pair): bit-identical, 25.3 → 13.8 ms per 2,048-token chunk, cold prefill 4,445–4,463 →
4,551–4,586 prompt tok/s on `long`, 4,292–4,316 → 4,395–4,431 on `long128k`. Its first form, with the grid
along the tokens, was 43 % faster alone and 1.5 % slower through the endpoint.

## D — What the Strata-7900XTX fork does that we have not tried (2026-12-10, for 2026-12-11)

The boxes D0–D6 are in **`todo/2026-12-11-strata-7900xtx.md`**: a HIP fork of Strata that reports 8,625
prompt tok/s on this card (IQ3_S weights, 16,384-token chunks; README only, nothing run here) against
our 4,551–4,586. Untried here: prefill attention with two queries per WMMA tile (D2, takes N2's place),
the GDN scan with its inverse computed ahead in 16-token chunks (D3, continues F21), and what larger
chunks would need in memory (D4, D5). D6 is a B7 protocol run of the current build. D0 comes first: the user
builds the fork here and measures it (it needs its own IQ3_S model files). Its first unchecked
box is the next task of that file.

Done 2026-12-10: F13 — gate + up + SwiGLU of the routed experts in one kernel (`gemm_expgu_iq4_xs`, default;
`PF_EXP_GU=0` = the three kernels): 86–90 → 62–65 ms per 2,048-token chunk, cold prefill 4,587 → 4,857–4,878
prompt tok/s on `long`, 4,424–4,435 → 4,703–4,706 on `long128k`. h is one f16 step off in 6e-5 of its
values; `prefill_vs_steps` KL mean 1.35e-2 → 1.83e-2 (recorded, not a gate); q91b not run with it.

## N — Outside proposal of 2026-12-09 (5): Basalt-inspired RDNA3 optimisation

A six-page handoff ("Basalt-inspired RDNA3 optimization", 2026-12-09; not in the repository), written
without access to this code: four workstreams from Basalt 0.7.2 and AMD's persistent-execution report —
B1 partitioned top-k, B2 device-planned MoE, B3 WMMA on the existing quants, B4 cross-layer persistent
execution — and a benchmark protocol. Checked against the records on 2026-12-09, nothing run. Do not
re-propose the rows marked built, dropped or not pursued without a new measurement.

| Proposal item | What the records say | Verdict |
| --- | --- | --- |
| B1 per-stage timing at 4K / 64K / 126K | Q1 (20K / 64K / 126K), T4 (200K / 248K, decode) | done for decode; prefill above 131072 → N4 |
| B1 partition-local exact top-k + merge, the same tie order | Q7: slices of 32,768 blocks + a merge, 392 cases exact with ties, 23–27 µs against 115–850 for one workgroup | built |
| B1 top-k below 32,768 blocks | K4: 391–614 → 139–235 µs per window | built |
| B1 index scoring, decode | Q6: one column scans at the memory rate; the read shared by all columns is exact, −13 … −23 % in a chain, −1.5 … +1.5 % in the window at ≤ 64K | not adopted; at 200K / 248K → N4 |
| B1 index scoring, prefill | F6: one WMMA product per round, 77 → 9 ms per 1,024 tokens at 123K, 3,053 → 3,976 tok/s | built |
| B1 pruning bounds | E1: 0.0–0.6 % of indexer blocks discarded | dropped (the proposal says so too) |
| B2 routing and expert ids on the device | old 5.3: no readback; host 1.3 % of a round (B4, B10) | built |
| B2 spill path: miss queue, residency map, experts yielding space to K/V | every expert is resident at 131072 and 262144; above 131072 the K/V history goes to host memory instead (section T) | no such path here; no box |
| B2 indirect dispatch for the work list | Q2: empty workgroups cost ≤ 0.3 % of a window | no box |
| B3 cooperative-matrix types of the driver | old 1.5: 16×16×16 only, s8 / u8 → i32, f16 → f16 / f32 | done |
| B3 IQ4_XS / Q4_K decoded in the kernel + FP16 WMMA, prefill | old 7.2–7.7, X1, F7: single f16 served, 2,736 → 3,830 prompt tok/s on `long` | built |
| B3 chunk sizes 512–8,192 | 512 / 1,024 / 1,536 / 2,048 measured, 2,048 served (F2, F3). 4,096 tested on R9700 with full and tiered caches in tuning builds | F8 |
| B3 token batch 1 … 16 in the verifier | windows of 1–4 columns (K1–K10); 8 columns cost ≈ 18.5 ms and gain nothing (C5); WMMA wastes 12 of 16 rows at ≤ 4 columns | built / measured |
| B3 int8 activations, decode | K9: −1.5 … −7 % per kernel = ≈ 0.2 % of a window, rel-L2 up to 4.5e-2 | dropped |
| B3 WMMA attention on the Q8_0 cache | old 7.7: `pf_attn_q8` correct, 37.8 against 39 ms — with 54 KB of shared memory; X1 (a) found later that more than 32 KB halves a kernel and never went back | → N2 |
| B3 integer (s8) cooperative-matrix products | never run here; one outside number (75.3 TOP/s against 84.8 TFLOP/s, `research/04`) | → N3 |
| B4 launches and barriers counted | K1: 941 dispatches, 629 barriers; old 5.2: every barrier with no kernel = 0.04 ms | done |
| B4 bounded fused segments | mixers fused (K5, kept); GDN norm + `ssm_out` (K2 b), gate + up + SwiGLU and one-pass route (old 6.6, K3) slower | built / dropped |
| B4 persistent kernel | section P: ≤ 0.1–0.27 ms per window, and only with the grid-wide spin barrier the rules forbid | not pursued; stays in X |
| Protocol: needles, tool parsing, greedy identity, MTP boundaries | G1, G2, `spec_equals_plain`, `prefill_mtp` | done |
| Protocol: tail marker, several needles in one prompt, multilingual / rare identifiers | not on record; G1 / T4's deep needles ran on 2026-12-08, before single f16 was the served prefill format | → N5 |
| Sources: Strata-rdna3, RDNA Boosts work log, Basalt-Ada, Basalt 0.7.2 source | `research/04` B7 has Basalt's older release from its pages only | → N1 |

Card work of N2, N3 (step 1), N4 and N5: one script and one ask.

- [x] N1 `host` Read the gfx1100 sources the proposal names and `research/04` lacks: Strata-rdna3
  (`nicejunjie/Strata-rdna3`: kernel fusion, WMMA), the RDNA Boosts work log
  (`stew675/llama-cpp-rdna-boosts`, `WORKLOG.md`: GDN, QSA, MMQ patches), Basalt-Ada
  (`KurrynDev13/Basalt-Ada`: MMQ benchmarks), and Basalt 0.7.2 (`jesdga95/basalt`, tag c696074: release
  notes, top-k, device plan). First whether each exists and under which licence (ideas only where it
  is AGPL). Result: a section in `research/04` marked as read, not run, and the kernel forms that are
  in neither "Already built" nor "Tried and dropped". Before N2 / N3: it can change them.
  **Done 2026-12-10: `research/04` §B12 (read through a fetch tool and in part, nothing run).** All four
  exist and are MIT. Basalt and Basalt-Ada are NVIDIA (Blackwell, Ada); Strata-rdna3 and the RDNA
  boosts are HIP on RDNA. **One form is in neither list** — a one-wave "skinny" GEMM for products of
  fewer than 32 columns — and its products are ≈ 8 of 448 ms here: no box. Everything else is built
  (expert GEMM decoded in the kernel, sliced top-k, device-side plan), dropped (gate + up + SwiGLU +
  down in one kernel; all loads first in the routed mat-vecs, K11) or an open box: F15 (their
  128 × 256, BK 32 GEMM), F8 / F16 (8,192-token chunks: Strata-rdna3 reports 6,994 prompt tok/s on one
  7900 XTX), F14, F21 (GDN in chunks on matrix instructions — `pf_gdn_delta` is the one prefill kernel
  the captures of F28 show to be arithmetic only). **For N2:** no source read describes its prompt
  attention kernel (Strata-rdna3's is "imported from xyzzing/Strata", not opened): N2 stands as written.
  **For N3:** Basalt uses int8 matrix products (W8A8, a scale per 32 activations) for the Q8_0
  projections of the prompt path and the RDNA boosts use WMMA iu8 in the verify mat-vec, neither with
  a rate on gfx1100; the only rate on record stays hipEngine's (75.3 TOP/s against 84.8 TFLOP/s, W7900).
  N3's step 1 (our own rate of an s8 product) stands and is the cheapest next step of this section.
- [x] N2 `host` → `card` Prefill attention on the WMMA kernel, under the shared-memory limit. What is left
  of prefill attention is `attn_sparse`: 38 ms per 1,024 tokens, flat with depth, bound by its
  arithmetic per (cell, head) (F9). `kernels/pf_attn_q8.comp` (`PF_ATTN_WMMA=1`) puts the integer cells
  into f16 products and was no faster with 54 KB of shared memory per workgroup (old 7.7; its own next
  steps were never taken: ablate the phases, shrink `tl`, 128 cells per workgroup). Host: the kernel
  below 32 KB, `tools/shaderstats.sh` for spills, and the ring / slot fields it lacks for the tiered
  cache (`decode/prefill/attn.rs`: the ring form falls back to `attn_sparse`). Card:
  `prefill_attn_wmma` against the f32 kernel, a chain in `f9_traffic`'s form, the profile at 6K / 123K,
  the endpoint old / new. Dropped below 3 ms saved per 1,024 tokens.
  **Closed 2026-12-10 by D2** (`todo/2026-12-11-strata-7900xtx.md`): the pair form of this kernel, 25.6 KB
  of shared memory, with the ring fields; 13.5–15 ms saved per 1,024 tokens.
- [x] N3 `host` → `card` Integer cooperative matrices (s8 / u8 → i32), which the driver offers and no kernel
  here uses. Step 1, a kernel test without the model: the raw rate of an s8 product against
  `gemm_f16`'s on this driver. Only if it reaches the f16 rate: (a) N2's kernel with the Q8_0 cells as
  the cache holds them and int8 queries (scale per 32 values on the i32 sums), (b) one Q8_0 dense
  product in `ssm_out`'s shape, weights read as they are stored. Prefill only: its quality gate is off
  (decision of 2026-12-09), `q91b` and `prefill_vs_steps` are recorded beside the speed. Decode keeps
  K9's verdict. Below the f16 rate: closed with our own number.
  **Step 1 run 2026-12-10 (`bench/results/N3-20261210/`, three passes, 0 kernel amdgpu lines): the s8
  product runs at the f16 rate — no faster. N3 closed on that.** `kernels/xp_gemm_i8.comp` is
  `gemm_f16.comp`'s loop with `int8_t` operands and i32 accumulators (RADV compiles it to
  `v_wmma_i32_16x16x16_iu8`; 168 VGPRs against 216); `--test i8_gemm`: 64 sampled cells of every case
  exact, both kernels on the same operands, median µs per dispatch and TMAC/s:

  | rows × K × tokens | f16 µs | TMAC/s | s8 µs | TMAC/s | s8 / f16 |
  | --- | --- | --- | --- | --- | --- |
  | 4,096 × 2,048 × 2,048 | 406–407 | 42.3 | 386–387 | 44.4–44.5 | 1.05 |
  | 2,048 × 4,096 × 2,048 | 414 | 41.5 | 390–391 | 43.9–44.0 | 1.06 |
  | 12,288 × 2,048 × 2,048 | 1,079–1,081 | 47.7–47.8 | 1,084–1,086 | 47.4–47.5 | 1.00 |
  | 2,048 × 4,096 × 4,096 | 803–805 | 42.7–42.8 | 750–760 | 45.2–45.8 | 1.06–1.07 |
  | 2,048 × 512 × 2,048 | 55 | 39.1–39.3 | 57–58 | 37.3–37.5 | 0.95 |

  The same as hipEngine's W7900 number (INT8 "is not a 2× compute path on gfx11"), now ours. With the
  rate equal, what an integer form could still save is the conversion in front of the product, and that
  is small here: (b) a Q8_0 dense product on the stored bytes saves `dq_q8_0`, 2.6 of 448 ms per
  2,048-token chunk, and its activations would still be packed (to int8 with a scale per 32 instead of
  to f16) — not built. (a) the attention kernel with the Q8_0 cells as stored belongs to N2: if N2's
  kernel is built, its operands can be int8 at no loss of rate; on its own it is no box.
- [x] N4 `card` Above 131072 on the current build, the unmeasured part of B1. (a) The prefill profile per
  kernel at 200K / 248K on the 262144 route: the last numbers there are T4's 1,860–1,874 prompt tok/s
  from before F6 / F7; `pf_attn_score`, the sliced top-k for rounds of 64 columns and the cold cells in
  `attn_sparse` have no number at that depth. (b) `ATTN_SCORE_WIN=1` against the default in
  `round_profile` at 200K / 248K, the depth Q6 left it for (T4: ≈ 0.1–0.15 ms of a 9.8 ms round).
  A measurement; a kernel box only for a stage with ≥ 5 % of a round or ≥ 10 % of a chunk.
  **Run 2026-12-10 17:12–17:33 (`bench/results/N4-20261210/`, one script with N5; desktop of 2,080 MiB,
  level `high`, 1,227 s, 0 kernel amdgpu lines; the 2,048-token scratch fitted in every process).
  Two stages are over the limit → N6, N7.**
  (a) `prefill_profile` (now takes `PF_CTX=262144`), served form, long250k, one 2,048-token chunk, ms:

  | depth | wall | tok/s | `pf_attn_pair` | routed experts | `pf_gdn_delta` | `pf_attn_score` | `attn_topk_wide1` |
  | --- | --- | --- | --- | --- | --- | --- | --- |
  | 122,880 | 455.0 | 4,501 | 81.1 (18 %) | 104.8 | 59.7 | 18.6 (4 %) | 7.1 |
  | 200,704 | 543.8 | 3,766 | 158.1 (29 %) | 102.2 | 58.0 | 27.8 (5 %) | 10.7 |
  | 245,760 | 594.3 | 3,446 | 203.2 (34 %) | 103.5 | 59.8 | 34.5 (6 %) | 12.6 |

  From 123K to 246K a chunk is 139 ms longer and `pf_attn_pair` is 122 of them (score +16, top-k +5.5;
  every other kernel within 1 ms, wall − GPU 3 ms: no host copy shows). The score and the sliced top-k
  stay under 10 %. Through the endpoint (N5's needles, cold part of the prompt): 4,717–5,171 tok/s at
  32K, 4,868–4,910 at 125K, 3,761 over a whole 250K (66 s) and 3,092 over its second half — T4 had
  1,860–1,874 at 250K before F6 / F7 / D2.
  (b) `round_profile` at 262144, default / `ATTN_SCORE_WIN=1` in four processes (base, win, base2, win2), µs:

  | depth, columns | window GPU base / base2 → win / win2 | round wall | score kernel |
  | --- | --- | --- | --- |
  | 200,000, 2 | 7,193 / 7,183 → 7,179 / 7,135 | 7,794 / 7,806 → 7,793 / 7,777 | 505 → 455 / 449 |
  | 200,000, 3 | 8,101 / 8,094 → 7,942 / 7,920 | 9,145 / 9,148 → 8,970 / 8,982 | 634 → 440 / 435 |
  | 248,000, 2 | 7,297 / 7,305 → 7,366 / 7,228 | 7,945 / 7,940 → 8,105 / 7,857 | 571 → 508 / 493 |
  | 248,000, 3 | 8,244 / 8,246 → 8,098 / 8,032 | 9,337 / 9,310 → 9,112 / 9,104 | 727 → 513 / 505 |

  At 3 columns the shared read takes 0.15–0.21 ms off the window and 0.17–0.23 ms off the round
  (−1.8 … −2.5 %) in both pairs; at 2 columns it is inside the spread (−0.2 … −0.6 %, one process
  +2 % on the wall). The score kernel is 7.8–8.8 % of a 3-column window there. Beside T4's table:
  `attn_sparse` at 248K is 506 / 531 µs (T4: 1,106 / 1,173), top-k 311, a 3-column round 9.3 ms (9.8).
- [x] N5 `host` → `card` The protocol's checks that no gate has, on the served format (single f16,
  2,048-token chunks, 262144). `tools/needle.py`: a marker in the last tokens of the prompt (the last
  partial chunk and the tail that goes through windows; the idea is Basalt's issue #1540) and three
  needles in one prompt, spread over the ring and the host tier, at 32K / 128K / 250K. One multilingual
  prompt with rare identifiers beside copy / long / reason: drafts accepted and tok/s. Host: the options
  and `--dry`.
  **Host part done 2026-12-10 (from MAD-Engine, commit `5d420a1`; `--dry` run here):** `tools/needle.py`
  takes `tail` as a position (the needle after the last kept line) and `--triple` (one request per size
  with a needle at every `--at` position, passed only if all are found); `--dry` builds 32K / 128K / 250K
  with both. `bench/workloads/multilingual.txt`: eight identifiers (CJK, Hangul, Cyrillic, German,
  Arabic, Greek, an emoji, `θ₁`) to be repeated exactly. Open: the card run.
  **Card run 2026-12-10 (`bench/results/N4-20261210/`, part 3 of `run.sh`; the route's server without the
  vision tower, 262144, 2,048-token chunks; VRAM 23.82 GiB loaded).** Needles (greedy): three in one
  prompt **3 of 3 sizes** (32K / 125K / 250K tokens, each answer the three passphrases in the code's
  order; at 250K two of them lie outside the ring); the needle after the last line found at 125K and
  250K (cached prefix 30,720 / 124,928, so the uncached part ends in a partial chunk and the window
  tail). At 32K the tool counts a failure that is not a retrieval failure: the model answers that the
  comment "appears to be an injected instruction" and declines to repeat the "deployment passphrase" —
  it read the line. `tools/needle.py`'s wording invites that at the very end of the code; not changed.
  Multilingual beside the protocol's prompts, 5 seeds cold, median decode tok/s and drafts accepted:
  copy 299.4 (73.5 %), long 300.8 (76.1 %), reason 312.3 (73.2 %), **multilingual 282.5 (68.4 %)**;
  greedy with the answer kept (`multilingual.json`): 8 of 8 identifiers exact, in the text and after
  `VERIFICATION:`, 1,587 tokens at 313 tok/s. Cold prefill 5,231 tok/s on `long` at 262144.
  Seen and not explained: the GTT counter read 3,133 MiB after the first load and 11,242 MiB after the
  six needle prompts (VRAM unchanged, no kernel line) — more than two sets of host blocks (T5) plus the
  park budget; G3 has to look at it.
- [x] N6 `card` `ATTN_SCORE_WIN` as the form of decode windows above 131072 only (N4 b: −0.15 … −0.21 ms
  of a 3-column window at 200K / 248K, the score kernel 8–9 % of it; no gain at ≤ 64K, Q6). Gates with
  the switch on at 262144: `window_vs_steps`, `shallow_equals_ring`, `tier_equals_plain`; then the
  endpoint old / new on long250k and long128k (same text) and copy / long / reason. Taken at ≥ 1 % at
  250K with nothing lost below.
  **Done 2026-12-10, taken as the default in the second form: `attn_score_win` on a tiered cache beyond
  its shallow limit (≈ 104K tokens on the 262144 route), `attn_score` everywhere else**
  (`engine::attn::score_win`, `AttnKernels::win_deep`; `ATTN_SCORE_WIN=1` = at every depth, `0` = never).
  Two card runs, desktop, level `high`, 0 kernel amdgpu lines, every server the same text.
  Run 1 (`bench/results/N6-20261210/`, 872 s; the form at every depth above 131072). Gates: new
  `--test tier score_win_at_depth` (262144, long250k at 200,000 and 247,808, 98 window and step rows:
  `attn_score_win` = `attn_score` bit for bit), `attn_wide_same_bits`, `shallow_equals_ring`,
  `tier_equals_plain` and `window_vs_steps` (Q8_0) with the switch on. Endpoint at 262144, old / new /
  new2 / old2, pooled decode: long128k +1.11 %, long250k +1.55 %, reason −0.01 %, long −0.83 % (one
  server low), **copy −0.57 % in both pairs** — lost below, so the form went behind the shallow limit.
  Run 2 (`bench/results/N6b-20261210/`, 773 s; the form as taken). `score_win_at_depth` with
  `ATTN_SCORE_WIN=0`, `=1` and unset: the same 98 rows; `shallow_equals_ring`. Endpoint:

  | workload | old / old2 tok/s | new / new2 | new / old | round ms |
  | --- | --- | --- | --- | --- |
  | long250k | 272.4 / 272.0 | 277.5 / 277.4 | **+1.94 %** | 9.206 → 9.031 |
  | copy | 299.9 / 299.8 | 299.9 / 300.0 | +0.03 % | 7.542 → 7.540 |
  | long | 298.1 / 297.9 | 298.3 / 298.5 | +0.14 % | 7.824 → 7.813 |

  Below the limit the recordings are the ones of before. For G3: every one of these servers read
  8.7–9.1 GiB on the GTT counter after one long250k session (3.1 after the first load in N5).
- [x] N7 `host` → `card` Why `pf_attn_pair` grows with the depth on the tiered cache (N4 a: 81 → 158 →
  203 ms per 2,048-token chunk at 123K / 201K / 246K, 34 % of the chunk; at 131072 prefill attention is
  flat with depth, F9). First where: the share of selected cells outside the ring per round at those
  depths, and the kernel's time with those reads ablated; decode's `attn_sparse` lost the same growth
  when the cold blocks got slots (T3: 1,173 → 531 µs). A kernel box from that.
  **Answered by DC1 (2026-12-10), no separate ablation:** the growth is the reads from host memory.
  Over 17 chunks with 0–68 % of the selected cells cold, `pf_attn_pair` = 44.4 ms + 25.3 ms per GB of
  cold cells read per pair of columns (r = 0.997); the cold share follows the text (7–26 % in adjacent
  chunks at 203–207K). The kernel box is DC3.

## J — Outside research note of 2026-12-10 (6): GDN fusions, indexer exactness, Sieve, routing prediction

A research note of 2026-12-10 (not in the repository), written without access to this code: seven items
from the RDNA Boosts releases r462–r466, the paper "Sieve" (arXiv:2612.11674), a routing-prediction paper,
vLLM's MTP changes and a warning about persistent kernels. Checked against the records on 2026-12-10; the
three sources it rests on were read (`research/04` §B13), nothing run. Do not re-propose the rows marked
built, dropped or not pursued without a new measurement.

| Note item | What the records and the source say | Verdict |
| --- | --- | --- |
| 1 Five GDN fusions (RDNA Boosts r465, PR #444; "+2.6 % on gfx1100") | K2: `gdn_conv_win` + `gdn_gnorm` are 160–215 µs per window (≈ 2 % of a round), all a fusion can remove; gated norm + `ssm_out` in one kernel built and dropped (K2 b: 23 / 57 / 88 µs worse at 2 / 3 / 4 columns); `beta_alpha` inside qkvz ≤ 12 µs per window; the conv as qkvz's epilogue costs what it saves. Two of the five (allocator hold, `concat_non_cont`) repair ggml's graph and have no counterpart here. Source: the maintainer did not reproduce the +2.6 %; plain decode +0.5–0.7 %, inside the spread | built / dropped; no box |
| 2 Incremental pooled indexer exact after an FMA fix (PR #458) | The pooled keys are incremental since the first version (`attn_prep.comp`: raw-key ring, a block pooled when it closes) and one kernel serves step, window, prefill and MTP cells, so their pool-against-chain mismatch cannot occur (`prefill_pad` 0 of 330 differ). The finding itself is in `research/04` §B12. Source: the pool gains nothing there (5,931 against 5,967 t/s). Not on record: whether RADV contracts `norm_rope`'s rotation (no `precise` on it), with 4,579 / 4,347 / 123 f16 cache entries off the rounded oracle in `attn_vs_reference` | built; → J3 |
| 3 Sieve: convert the union of the selected K/V once per append | Its baseline converts the whole FP8 cache per step; `attn_sparse` decodes only selected cells, in place. The statistics are measured (F9: the union of 64 queries is 11.9–14.9 % of their reads, a block serves 7.1–8.7 queries; Q4) and a read shared by the queries is void (reads ≤ 11 % of 38 ms). Not on record: what the Q8_0 decode costs inside `attn_sparse` (every query decodes its cells again), and append-only prefill as a workload | → J1, J2 |
| 4 Expert-routing prediction, prefetch of predicted experts | every expert is resident at 131072 and 262144; above that the K/V history leaves the card, not the experts (section T); weight prefetch was slower (old 5.2) | no box; only if experts leave the card |
| 5 MTP round without CPU sync between draft steps (vLLM #58449) | built: one cached command buffer per depth, each draft reads the pick before it on the device (`decode/mtp.rs`, old 5.3); host 1.3 % of a round; draft → verify needs the host for the PLE rows (Q5) | built; no box |
| 6 Persistent kernels: visibility of CPU writes, forward progress | section P: not pursued (≤ 0.1–0.27 ms per window, and only with the grid-wide spin barrier the rules forbid) | no box |
| 7 UnifiedKV, AtFree, Async Attention, "Cacheable by Design?" | several GPUs, a lossy context or another model | no box |

Card work of J1–J3: one script and one ask (`bench/results/J-20261210/run.sh`).

- [x] J1 `host` → `card` What Sieve's idea can be worth here: the cell decode inside `attn_sparse`.
  `--test f9_traffic` on a synthetic **F16** cache (`KVQ8 = 0`: no decode at all) beside its Q8_0 cache,
  the same recorded selections, 32K / 64K / 126K. The difference is every decode there is; a union form
  removes at most ≈ 7/8 of it (a block serves 7.1–8.7 queries) and pays a gather and a scratch of
  decoded cells. Closed below 3 ms per 1,024 tokens (N2's rule). Above it: a box for the union form
  (deduplicated on the card, decoded once per round, a mask per query — every query keeps its exact set).
  **Run 2026-12-10 (`bench/results/J-20261210/`, part 1 of `run.sh`; desktop, level `high`): closed, no
  box for a union form — cells that are already decoded cost more than decoding them.** `f9_traffic` with
  `F9_KV=both`: the F16 cache holds the Q8_0 cache's values (d · q as f16), so the kernel's sums are the
  same and only the decode and the bytes differ. ms per 1,024 tokens (16 rounds × 10 layers, best of 3
  passes of min-of-7 chains):

  | selection | Q8_0 32K / 64K / 126K | F16 32K / 64K / 126K |
  | --- | --- | --- |
  | recorded (union 3,923 / 4,219 / 5,076 blocks) | 38.1 / 38.7 / 37.6 | 46.8 / 46.9 / 45.7 |
  | one selection for all 64 queries | 34.0 / 34.1 / 34.1 | 36.3 / 36.2 / 35.8 |
  | 64 even draws over the depth | 41.8 / 43.6 / 52.5 | 50.2 / 64.8 / 82.7 |

  Without any decode the round is 8 ms (21 %) slower on the recorded selections and 2 ms slower even when
  all 64 queries read the same 512 blocks from the cache hierarchy: the decode costs less than the second
  byte per value. A scratch of decoded union cells is this F16 case plus a gather and a mask per query.
  Q8_0 repeats F9's numbers (38.2 / 38.1 / 37.8, 33.8 / 33.9 / 33.7).
- [x] J2 `host` → `card` Append-only prefill as its own workload (W1: 96.7 % of a session's prompt tokens
  are cached, ≈ 2.6K fresh tokens per request outside the two cold ones): 128 / 512 / 2,048 tokens
  appended to a cached 32K / 64K / 126K — ms per append, how it splits into chunks and the tail, and
  the profile per kernel at that depth. A kernel box only for a stage with ≥ 10 % of an append.
  **Run 2026-12-10 (`bench/results/J-20261210/`, parts 2 and 3 of `run.sh`; desktop, level `high`, 0
  kernel amdgpu lines): an append costs the same at any depth, and no stage is new — no kernel box.**
  The runner existed (`bench-endpoint --two-turn --followup`), so the host part was the script.
  (1) `prefill_profile`, served form (single f16, Q8_0 K/V, 131072, `long128k`), ms per chunk at 30,720 /
  63,488 / 122,880 tokens of depth and the largest stages at 122,880:

  | chunk | ms at 31K / 63K / 123K | tok/s | routed experts (`gemm_expgu` + `gemm_exp_q4_k`) | `attn_sparse` | `pf_gdn_delta` |
  | --- | --- | --- | --- | --- | --- |
  | 128 | 61.1 / 60.1 / 61.8 | 2,071–2,128 | 29.3 ms (47 %) | 5.0 (8 %) | 3.5 (6 %) |
  | 512 | 135.5 / 140.2 / 140.9 | 3,635–3,778 | 46.7 (33 %) | 19.4 (14 %) | 12.9 (9 %) |
  | 2,048 | 426.6 / 430.0 / 443.1 | 4,622–4,800 | 104.5 (24 %) | 75.4 (17 %) | 56.8 (13 %) |

  A short append is the routed experts: 128 tokens pick 1,024 (token, expert) pairs, so nearly all 256
  experts of every layer are read for about 4 rows each — 17.4 GB of weights, 19 ms at the roof of
  918 GB/s, 29 ms measured. That is bytes, not a kernel form. The stages above 10 % at 512 / 2,048 are
  the ones that have boxes (attention: N2; GDN: F21; experts: F24 / F25, done).
  (2) Endpoint, a user message of 150 tokens appended to a cached 19.5K / 65K / 128K (2 seeds each,
  cold turn 1 at 4,828–4,850 / 4,754–4,774 / 4,657–4,684 prompt tok/s): 89–91 / 97–98 / 97 ms of prompt
  time, **time to first token 97–98 / 105 / 105 ms**, decode after it 259–345 tok/s over 32 tokens. The
  appends of 512 and 2,048 tokens did not run: the script's own VRAM check stopped it while its server
  was up (fixed in `run.sh`); (1) has their cost. By W1's session (≈ 2.6K fresh tokens per request) a
  turn's prefill is ≈ 0.55 s at any depth; below ≈ 500 tokens the first 60 ms are the expert read.
- [x] J3 `host` → `card` (exactness, no speed) Whether RADV contracts the rotation of `norm_rope` in
  `attn_prep.comp` into an fma (disassembly). If it does: `precise` on it, and `attn_vs_reference`'s
  counts of cache entries off the rounded oracle before / after. Adopted only if they fall and
  `window_vs_steps`, `prefill_pad`, `greedy_vs_reference` and the kernel's time hold.
  **Void 2026-12-10, host only, nothing changed.** It is contracted: `SHADERSTATS_ASM=… tools/shaderstats.sh
  attn_prep 32 0 0 0` shows each rotated value as one `v_mul_f32` + one `v_fma_f32` (and
  `v_fma_mixlo_f16` where the result is stored as f16), in all four groups. But the rotation is not what
  separates the cache from the oracle: V is not rotated and differs as often as K (4,347 against 4,579
  entries, K2), so the distance comes from the sums in front of it; the oracle is llama.cpp's CPU build,
  which may contract as well; and the case RDNA Boosts repaired — two paths of one engine rotating
  differently — cannot occur with one kernel for every path. No card run.

## R — Recurrent state (guide p. 10, P1–P2)

Stage A is built: the window leaves the GDN state untouched, columns run in registers, one state read +
write per layer and round, the accepted prefix is committed by the next round.

- [x] R1 `card` From B8: state traffic and commit share of a round (`gdn_delta_win`, flush, checkpoints of
  2.6–3.9 ms every 256 tokens). B8: `gdn_delta_win` (state read + write + commit) 340–400 µs per round
  (≈ 4 %, flat with depth); checkpoints 25.6 µs per round in B7's two-turn run. Flush not timed.
  **Closed 2026-12-09 on B8's numbers (user): ≈ 4 % of a round is no share to build R2 for.** The flush
  stays untimed; time it if a profile ever shows state traffic growing with depth.
- [x] R2 `host` → `card` Only if R1 shows a real share: ReplaySSM on one GDN layer, CPU reference first (store
  recent inputs + an older checkpoint, rebuild the state; error growth over long sequences at intervals of
  2 / 4 / 8 committed steps), then all layers.
  **Void 2026-12-09, not built:** R1 shows ≈ 4 %.
- R3 (no box) Tree verification (TreeWY): parked — only with tree-shaped drafts, which nothing here plans.
  Proposed again on 2026-12-08 together with Bole (section E): same answer.

## G — Quality and release (guide p. 11, P2; old 9.2–9.6)

The logit gate exists (`--example q91b`). The guide's K/V precision experiment is done (old A8, 9.1b: Q8_0
costs ≈ 1.1e-2 mean KL against the float oracle; F16 does not fit at 131072).

- [x] G1 `card` Long-context checks: needle retrieval at 32K / 64K / 128K, and a tool-calling set. (old 9.2)
  Needle half done 2026-12-08 on the 262144 route (`tools/needle.py`, T4's run,
  `bench/results/T4b-20261208/needle.jsonl`): 12 of 12 at 32K / 64K / 128K / 250K with the needle at
  90 / 50 / 10 %, greedy, one haystack (llama.cpp source), one phrasing. Open: the tool-calling set.
  **Tool-calling set done 2026-12-09** (`tools/toolcalls.py` + `toolcalls_cases.py`, `--self-test`
  without a card; `bench/results/G2b-20261209/` first run, `G2c-20261209/` after the changes; the
  route's server: 262144, `--mmproj`, `PF_MAX_TOK=2048`). 23 cases in Qwen Code's request shape (its
  system prompt, ten tool schemas and reminder parts as captured; thinking on, effort high): reads,
  ranges, a Unicode path, three calls in one step, glob, grep, a regular expression, shell commands
  with quotes, background, files written character for character (code with backslashes, JSON, 151
  CSV lines), edits against a file in the history, a notebook edit, answers without a call, an
  answer from a tool result, a retry after an error, and a two-call step after 60,000 / 150,000
  tokens of an earlier tool result. Per case greedy not streamed, greedy streamed, 3 sampled seeds
  (1 at depth): 111 requests, 145 s. A reply is graded for form (listed tool, arguments one JSON
  object, required keys, no key outside the schema, types, enums) and then for the case's intent.
  **First run: 5 form errors, all one cause** — the model writes Python's `True` / `False` for a
  boolean now and then (`replace_all` = `True` in 4 of 5 runs of the edit-all case, once
  `record_as_artifact` = `False`) and the call parser passed it on as the string "True". Changed:
  a value the schema does not type as a string is JSON, else `True` / `False` / `None` as JSON's,
  else a string (`text/tools.rs` `json_value`, both the whole and the streamed parser; unit test).
  What the client sends back then renders as `true`, not as the model's `True`: the prompt cache
  misses from that token of the turn on. Of the 26 intent misses 25 were six cases of the set
  (one step asked where looking first is the better step; a prompt that gave a wrong string length
  and sent the reasoning to the 4,096-token limit) — worded again.
  **Second run: 20 of 23 cases pass on every run; form errors 0 of the engine's** (the one counted
  is a 151-line `write_file` cut at 4,096 tokens after 7,004 characters of reasoning, a sampled run).
  Intent misses 5: `shell-delete` 4 of 5 (told to delete a directory in one step, the model lists it
  first), `grep-regex` 1 (a sampled run asks `tool_search`). Greedy streamed = greedy not streamed in
  all 23 cases, both runs. Both deep cases pass on every run (the two calls, exact arguments).
  Not done: the same set on the llama.cpp route, so a miss with a good form is read as the model's
  choice, not shown to be one.
  **Kernel line, both runs, new:** `amdgpu … Fence fallback timer expired on ring comp_1.2.0` once per
  run (20:14:46, 20:26:40), each time 2–3 s before the end of the 60K case's cold prefill (60,185
  fresh tokens behind 10,240 cached, 15 s, 4,026 tok/s: near 60–65K tokens of depth by the clock, ±1 s).
  No ring timeout, no reset, the replies were right. In no earlier `kernel.log` under
  `bench/results/`. Not looked into: what the engine submits at that point (my guess, unchecked: the
  step where the prompt passes 65,536 cells).
- [x] G2 `card` A real coding session through Qwen Code (`qwen`); fix what breaks; measure what its side
  queries cost (each one that leaves the live sequence is a park / unpark or a prefill). (old 9.5)
  **One session 2026-12-08 (desktop, level `high`, 449 s, 0 kernel amdgpu lines;
  `bench/results/G2-20261208/`: `run.sh`, `proxy.py` logs every request, `analyze.txt`).** Qwen Code
  0.29.6 headless (`--approval-mode auto-edit`, `reasoning_effort` high) on the server at 262144, in a
  copy of `crates/{engine,server,gpu}/src` (567,891 characters): read every file, write
  `ARCHITECTURE.md`. 124 requests, all of the main conversation (managed memory is off in
  `~/.qwen/settings.json` since today: no side query, so no park / unpark — T5's question did not
  arise), context up to 219,960 tokens, 63,084 tokens generated, 1 s in total between requests; nothing
  broke. Replies of ≥ 200 tokens (generated / whole request time, a lower bound): 267 tok/s at
  65–120K context, 246 at 120–180K, 254 at 180–220K — no slow-down with depth that a slot map (T3)
  would have to repair. Tool-call turns: median 0.79 s. **What cost time:** Qwen Code's size clearing
  (`context.clearContextOnIdle.toolResultsTotalCharsThreshold`, 500,000 characters of tool results,
  reached at 166,750 tokens) replaced the 32 oldest tool results twice; the changed history was read
  again from the start (87,282 tokens in 34.2 s, cached 0; 81,181 in 31.9 s) = 66 of 446 s, and the
  document was written with 64 of the file reads cleared. The log has `usage` but no `timings`
  (corrected 2026-12-08, W1: the server does send `timings`, on the finish chunk; `proxy.py` kept only
  the last event, which is the `usage` chunk. `tools/qwen-proxy.py` keeps both). Open: a session with edits and shell commands; full compaction (auto at 222,822 tokens)
  was not reached. W3 (2026-12-09) hands that session three counts: repeated reads answered by
  the stub, shell result sizes against the 25,000-character cut, fresh tokens after the compaction. Since this session the size threshold is −1 (user): nothing is cleared before
  the compaction.
  **The session with edits and shell commands, 2026-12-09 (desktop, level `high`, 0 resets;
  `bench/results/G2b-20261209/` and `G2c-20261209/`: `run.sh`, `task.txt`, `sandbox.sh`, `analyze.txt`,
  `session.diff`, `NOTES.md`).** Qwen Code 0.29.5 headless in `--approval-mode yolo` inside bubblewrap
  (`sandbox.sh`: no `/dev/dri`, the home directory hidden, a copy of the repository writable, cargo
  offline with 12 jobs) on the route's server at 262144. Task: read every file of
  `crates/{server,engine,gpu}/src`, add `GET /v1/models/{id}` with a test, `cargo test -p server
  --test http` and `clippy` until clean, `cargo fmt`, `NOTES.md`.
  **What broke (first run, after 10 s and 8 requests):** the server answered 400 to a tool result that
  holds the text `<|image_pad|>` — `crates/server/src/api/images.rs` itself — since V7 counted every
  pad token of the prompt as an image; Qwen Code ended with exit 1. With or without `--mmproj`.
  Changed: the request's strings are rendered under a stand-in, so the pads of the rendered prompt
  are the template's (one per image part); the text is put back before tokenizing and a typed pad
  stays one plain token, as in llama.cpp (mtmd splits at its own marker) (`images::Shield`, unit test;
  `--test http images` with typed pads beside an image, in a call's arguments and in a tool result).
  **Second run: the task done in 194 s, exit 0.** Its own test and clippy clean, fmt clean, and the
  acceptance test appended afterwards (`accept.rs`: both paths 200 with the list's object, 404 with
  the error body, the list unchanged) passes on its tree. 61 requests, all 200, context up to
  223,366 tokens, 27,985 tokens generated, 185 s inside requests (prefill 90 s for 314,438 fresh
  tokens, decode 95 s), 8 s between them. Decode, replies of ≥ 200 tokens: 291 tok/s below 65K, 304
  at 65–121K, 269 at 180–223K (two replies, 8,713 tokens).
  **The compaction** came at 222,528 cached tokens: the summary request generated 8,503 tokens in
  32.0 s (268.6 tok/s), the next request had 7 messages and read 30,438 tokens with 0 cached (7.4 s),
  and the one after it 27,406 fresh of 33,550 (cached 6,144, 6.8 s): Qwen Code changed text near the
  start of the history once more (its user-role text grew by 8,916 characters between the two).
  ≈ 46 s in all. After it the session made 13 more file reads (real reads: the compaction drops the
  history the stub goes by).
  **W3's three counts:** repeated reads answered by `read_file`'s stub 0 (97 reads, none repeated
  before the compaction); shell results 11, median 1,016 and at most 5,897 characters, none near the
  25,000 cut (one `read_file` result of 25,062); fresh tokens after the compaction 57,844 in the two
  requests above.
  The session's change (48 lines in `api.rs`, 32 in `tests/http.rs`) is in `session.diff`, not in
  the tree: the user's call. Its builds did not show in the decode rates (8 s of tool time).
- [x] G3 `card` Soak: 2 hours of agent traffic; VRAM flat, host memory under the 4 GiB park budget + 24
  checkpoints, no desktop stutter, clean recovery from cancelled requests. (old 9.4)
  To look at here (N5, 2026-12-10): GTT 3,133 → 11,242 MiB over six long prompts that replaced each other at 262144.
  **Closed by user decision, 2026-12-13, with partial results.** Neither attempt ran
  for two hours. The original client stalled reading a stream. With the corrected
  client (`ac6af62`), the first 119 logged requests on the remote RX 7900 XTX included
  nine confirmed disconnects with nine successful retries and zero server failures.
  The last confirmed reply was at 957.6 s before SSH disconnected.
  At 262144 with vision, the first process had 3,770 MiB free in the host heap, below
  the 4 GiB reserve. The retry recorded 47 parking refusals and zero checkpoints by
  the 119th request. Desktop responsiveness was unobserved.
- [x] G4 `card` Final table against the baseline, both rerun with the same 5 seeds, per workload and context
  with the spread; into `research/00`. (old 9.3)
  **Void 2026-12-09 (user), not run:** no further comparison with llama.cpp — the engine is ahead on every
  measured point; the work is its own speed. Later numbers compare against the engine's own previous run.
- [ ] G5 `host` `amd-engine` as the default route once G1–G3 pass (G4 is void). (old 9.6)

## U — From experiment to installable engine (user request 2026-12-10, public issue #1)

Public issue #1: the benchmark could not be run from a clone (prompt files outside the repository, paths of
this machine, `--no-warmup` still read the warm-up prompt). The user's goal beyond the issue: an engine
other people can install and use. Scope decided 2026-12-10: the issue, the path from clone to first
benchmark, tests that pass on a clean clone, CI, a release. One model and one quant as before. Cards: the
weights alone take 19.2 GiB of VRAM and no path keeps part of them in host memory, so the 8, 16 and 20 GB
RDNA3 cards cannot load the model; the RX 7900 XTX is the verified card, other Navi31 cards with 24 GB or
more are accepted unverified.

- [x] U1 `host` Prompts in the repository — the six prompt files of the protocol (`copy`, `reason`, `long`,
  `long80k`, `novel`, `doc`) in `bench/workloads/`, byte-identical to the ones every earlier number was
  measured with; one lookup (`gguf::locate`: `AMD_ENGINE_WORKLOADS`, `./bench/workloads`, the checkout's
  `bench/workloads`) for the runner, `examples/bench.rs`, `round_profile` and the tests.
  **Done 2026-12-10.** `bench-endpoint` reads `novel.txt` only if a warm-up is sent, defaults to the
  server's port 8090 and has `--help`. Against a closed port: with and without `--no-warmup`, with
  `novel.txt` moved away and `HOME` unset, the run gets to its first request and fails on the connection.
- [x] U2 `host` One model lookup — `gguf::locate::model()` (`AMD_ENGINE_MODEL`, else `./models`, the XDG data
  directory, `~/Downloads`) in the server, the tools and all tests; tests that are not `#[ignore]`d skip
  without the model, the others fail with the paths tried. No `env!("HOME")` left.
  **Done 2026-12-10.** 56 files; the projector likewise (`AMD_MMPROJ`, else beside the model), the llama.cpp
  reference build of three parity tests through `AMD_ENGINE_LLAMA_REF`. `cargo test --workspace --release`:
  98 passed with the model and 98 passed with `AMD_ENGINE_MODEL` on a path that does not exist (before:
  `placement_plan`, `mvd_q8_0_host` and `mvd_q5_k_host` failed there). Server and CLI name every path they
  tried. Not changed: the card scripts under `tools/` keep `${AMD_ENGINE_MODEL:-$HOME/Downloads/…}`.
- [x] U3 `host` Arguments — `--model`, `--help`, `--version`; unknown flags refused (server, CLI); a bad
  `PF_MAX_TOK` is an error message, not a panic.
  **Done 2026-12-10.** `crates/server/src/args.rs`: the usage text, and a check of every argument before
  anything is read (`--context 65536` used to start a server at 131072; now exit 2 with the argument
  named). The CLI reads its command before it opens the model, so `--help` works without one.
- [x] U4 `host` Card selection — `--device` / `AMD_ENGINE_DEVICE`, required extensions named in the error,
  `--ctx 16384 | 32768` (unverified until U10).
  **Done 2026-12-10 (host side).** `gpu::pick`: without a selector the RDNA3 card with the most VRAM as
  before; with one (index or part of the name) any device, announced as unverified if it is not RDNA3 on
  RADV. "No device" lists what the loader offers. `VK_EXT_memory_budget` and `VK_KHR_cooperative_matrix`
  are checked before the device is created (the second was optional there, and the prompt pass then
  failed at its first pipeline). `--list-devices` here: 0 = the RX 7900 XTX, 1 = the CPU's graphics. The
  server starts at 16384 and 32768 (`/v1/models` reports the context); nothing was loaded on the card.
- [x] U5 `host` Wrong-file errors — quant types and shard layout checked when the model is opened; the MTP
  revision reported.
  **Done 2026-12-10.** `model::verify`: `Weights::open` refuses a file whose `general.file_type` is not 30
  or whose tensors are not 335 F32, 302 Q8_0, 81 Q6_K, 80 IQ4_XS, 48 Q5_K, 40 Q4_K, 24 BF16, 1 F16,
  1 IQ4_NL (the same in both revisions of shard 1; shard count and order were already checked by `gguf`).
  The MTP block is told from FNV-1a over `blk.40.nextn.enorm.weight` (8 KiB): `9181cb8636906810` = the
  update of 2026-12-07, `f102b983229b5157` = the original; `amd-engine info` prints it, the server reports
  it in `/v1/models` and says at start when it is not the update. No other quant of the model is on this
  machine, so the refusal has only been read, not triggered.
- [x] U6 `host` `LICENSE` and `THIRD-PARTY-NOTICES.md` (llama.cpp / ggml: ported code and the prompt texts).
  **Done 2026-12-10.** `LICENSE` = MIT with the public handle as holder; the notices carry llama.cpp's
  licence text for the ported code and for `long`, `long80k`, `long128k`, `long250k` (the last two were
  public without it). Strata and hipfire: ideas only, no source file names either as its origin.
- [x] U7 `host` README (requirements, model files with checksums, build, run, all flags, benchmark),
  `CHANGELOG.md`, `CONTRIBUTING.md`.
  **Done 2026-12-10.** README: the support statement (24 GB, why smaller cards cannot load), "Get the
  model" (source, sizes, SHA-256 of both shards and the projector, where the engine looks), the flags
  most needed and `--help` for the rest, "If it does not start", "Benchmark", "Tests". Not touched: the
  speed tables at the top (they predate F13 / F14 / F25 and still show the llama.cpp column; which
  numbers go there is the owner's choice).
- [x] U8 `host` CI — build and host tests on GitHub Actions. Needs a tree that passes `./check.sh`: at
  09c50bd `cargo fmt --check` fails on 11 files and `tools/lint-lines.sh` on 9.
  **Written and rehearsed 2026-12-10, not yet run on GitHub.** `.github/workflows/ci.yml`: job
  `build-test` (clippy, `cargo test --workspace --release`) and job `style` (file length, format). The
  steps of `build-test` in an `ubuntu:24.04` container on an export of HEAD, without GPU, Vulkan loader
  or model: 107 of 107 kernels compile, clippy clean, 100 tests passed, 95 ignored. Ubuntu's glslang
  15.1 fails on `xp_mvr_q4_k_i8.comp` (`GL_EXT_integer_dot_product`), so the job takes Khronos' 16.6.0
  release; README says so. `style` will be red until the 11 unformatted and 9 over-long files (F13,
  F14, F21 work, not section U's) are dealt with. Open: the first run on GitHub after publishing.
  **First run on GitHub 2026-12-10:** `build-test` green, `style` red at the file-length step on exactly
  those 9 files (the format step did not run). Dealt with: the 9 split without a change of code — child
  modules `attn/record/cols.rs`, `decode/ckpt/park.rs`, `decode/prefill/format.rs`, `gemm/mul.rs`,
  `matvec/reference.rs`, `vit/encode.rs`, the tier tests into `decode/tier/tests.rs`,
  `tools/sqtt_packets.py` (the walk's output on a saved capture is byte-identical),
  `tools/tensor-dump/vision-dump-hooks.h` (compiles) — and `cargo fmt --all`. `tools/lint-lines.sh`,
  `cargo fmt --all --check` and clippy pass; of the tests only the moved tier test was run (another
  session was building for a card run).
  **Done 2026-12-10:** published, the second run on GitHub is green in both jobs (`build-test` 2.5 min,
  `style` 18 s). `actions/checkout` v4 → v5 (the runner warned that v4 targets Node.js 20).
- [x] U9 `host` Publish, tag v0.1.0 (`publish.sh --tag`), answer issue #1.
  **Done 2026-12-10.** Published with `CHANGELOG.md` dating 0.1.0, `actions/cache` v4 → v5 as well (the
  same Node.js 20 warning); CI green on the published commit, then `publish.sh --tag v0.1.0 --push`.
  Issue #1 is answered by the owner, not from here (user, 2026-12-10).
- [x] U10 `card` Server start and one `bench-endpoint` run from a clean clone; one start with `--ctx 32768`.
  **Done 2026-12-10** (`bench/results/U10-20261210/`, beside the desktop at 1,907 MiB, clocks pinned): a
  clone of the tag v0.1.0 from GitHub, `cargo build --release --locked -p server -p cli -p benchrun`,
  `amd-engine info` finds the model. `--ctx 131072` and the README's benchmark line, rc 0, median decode
  / prefill tok/s over 5 seeds: copy 298.1 / 4,303, long 314.8 / 4,477, reason 283.1 / 3,529; round
  median 7.6–8.0 ms. `--ctx 32768` with the README's chat request: loads in 1.42 s, 200 tokens at 297
  tok/s, no kernel message. Seen on the way: (1) 32768 holds 20,673 MiB against ≈ 21,560 at 131072
  (weights are 19,555 of it, and 32768 takes the F16 K/V cache where 131072 takes Q8_0), so it leaves
  ≈ 0.85 GiB more to the desktop, not much more; (2) the README's request with `max_tokens` 200 ends
  inside the reasoning (`finish_reason: length`, `content` empty): an installer sees no haiku. Neither
  changed here.

## Z — Combinations of dropped items (user request 2026-12-10)

Every change was measured alone at the serving point (3-column window, "not slower at one column") and
dropped if it did not win there. This section asked whether dropped items win together or at another
operating point. Seven ideas from the records; two needed card runs, both closed. Raw data under
`bench/results/Z1-20261210/` and `Z2-20261210/` (READMEs there). Do not re-propose without a new measurement.

- [x] Z1 `host` → `card` The switches that get better with more columns, stacked, to make the 4th column
  cheap enough for depth 3. **Closed 2026-12-10.** Host replay (`Z1/replay.py`, MTP-20261207's depth-3 log
  with today's per-width window costs) promised +2 … +5 %; it overstates depth 3 by ≈ 2 points (checked twice,
  on the MTP build and on today's log). `MV_RULES`' 4-column list is already the default (narrowB, K5).
  Window (`window_ab AB_SET=z1`, 6 processes): only every-mat-vec wave64 takes 64–190 µs off a 4-column
  window (+175 … +225 µs at 3 columns); `MVR_DEDUP`, dense-only wave64, `ATTN_SCORE_WIN` are noise at 4
  columns, `MVR_AHEAD=2 / 4` slower (+110 / +160 µs). Today's 4th column 1.33 ms. In-process, 131072, 5 seeds,
  pooled: serving depth 2 + 0.5 / 1 301.7 tok/s; depth 3 −2.2 %; depth 3 + 0.5 / 1 / 2 −0.1 %; + 0.5 / 1 / 4
  −0.4 % (tok_hash equal). Depth 3 is still a tie; it needs a 4th column under ≈ 1.0 ms. `AB_SET=z1` stays.
- [x] Z2 `host` → `card` The next mixer's weights prefetched into the Infinity Cache beside stages that leave
  the bus idle (GDN delta rule, sparse attention, routing): old 5.2's premise changed with K5 (mixer chain
  8.4 µs cold against 5.45 hot). **Closed 2026-12-10, code reverted** (it is in `Z2/tree.patch`). Gates
  passed; window within ± 90 µs of base in 3 processes (bound ≈ 250–300); in-process with the attention
  prefetch copy / long / reason −0.1 / +0.1 / −0.1 % (base runs 0.2–1.6 % apart).
- Closed on the records, no run: per-width kernel forms (the forms that win only at 1 column are worth
  nothing: 7 of 4,027 serving rounds run one column, K10's log); a bundle of exact sub-noise gains (only the
  end-token cut, ≈ 0.1 %, is left); prefill items dropped under split operands (WMMA attention → D2, the
  two-product expert kernel → F13, dense products ahead → F15; the down kernel's 2-byte LDS stores already
  compile to `ds_store_b128`, `tools/shaderstats.sh gemm_exp_q4_k 32 0 1 0`); int8 dots with the shared
  expert read (the shared read does not pay even at 4 columns); per-kernel wave64 (wins only at 4 columns).
- [x] Z3 `host` Why the GDN family jumps at the 4th column (ablation: +359 … +389 µs, columns 2 and 3 ≈ free).
  **Done 2026-12-10, no card, no box.** By K6's per-kernel profile (`K6-20261208/run2/window_profile-base-c.log`)
  the group goes 1,815 → 2,163 µs from 3 to 4 columns; `mvd_q5_k` (qkvz, 30 layers) is 741 / 758 / 965 µs
  at 2 / 3 / 4 columns, +207 of the +348, the largest single excess of the 4th column (then `mv_q8_0`,
  the F32 router, `gdn_delta_win` +77). Not occupancy: VGPRs 96 / 96 / 168 / 192 (16 / 16 / 9 / 8 waves per
  SIMD), the waves drop at 3 columns where the time does not move. It is the crossover from memory to
  instructions: 17.3 MB per layer in 21.1 µs ≈ 820 GB/s at 1–3 columns; the inner loop is 290 → 345 ops
  (3 → 4 columns, `tools/asm-blocks.py`), +42 float ops per column per row and lane = 8 `precise` vec4
  dots + their adds, which the bit-identity with plain steps fixes (5 shuffles per column, the decode is
  shared). What is left to take is the overlap (27.0 µs against ≈ 21 memory / ≈ 18 issue): ≤ 4 µs × 30 =
  ≤ 0.12 ms of a 4-column window, with wave64 on this kernel at 4 columns only (K6: 25.1 against 27.0) about
  0.06 of that. The 4th column would stay ≈ 1.2 ms against the ≈ 1.0 depth 3 needs (Z1).
- [x] Z4 `card` Every mat-vec at wave64 in 4-column windows only (`MV_WAVE4`, `Shapes::wave4`; the routed
  kernels count 8 slots per column). 4-column windows run today in suffix rounds (tool calls) and would in
  depth 3. **Done 2026-12-10, taken as the default** (user: "if we get minimal gain we take it";
  `bench/results/Z4-20261210/`). Gates: `mv_cols`, `window_vs_steps` F16 and Q8_0 bit-identical. Window: 4
  columns −75 / −126 µs, other widths unchanged. In-process wave4 at depth 3 +0.4 … +0.6 % on every prompt.
  Endpoint, serving config, same text 25 / 25: qwen-toolcall pooled +1.0 % (round 8.45 / 8.35 → 8.31 / 8.32
  ms), qwen-patch +1.6 % by the ratio (old against new equal, old2 low), prose unchanged (no 4-column round).
  Depth 3 + 0.5 / 1 / 2 with wave4, one endpoint run: −0.8 / +1.0 / 0.0 / +1.8 / +0.4 % on copy / long /
  reason / qwen-toolcall / qwen-patch against depth 2; in-process +0.4 % — still not changed.
- [x] Z5 `card` Depth 3 + 0.5 / 1 / 2 against the serving depth 2 + 0.5 / 1 through the endpoint, three servers
  each, interleaved, on the Z4 build (`bench/results/Z5-20261210/`). **Done 2026-12-10: depth stays 2.** Pooled
  d3 / d2: copy −0.8 %, long +0.1 %, reason −1.0 %, qwen-toolcall +1.3 %, qwen-patch +0.1 % (spread inside a
  depth 0.1–1.0 %), mean −0.06 %; same text on every request. Depth 3 wins inside tool calls and loses on prose.
- [x] Z6 `host` → `card` Depth by region: MTP rounds inside a tool call at depth 3 + 0.5 / 1 / 2, elsewhere the
  serving depth 2 + 0.5 / 1 (`SuffixPolicy::call_depth`, `spec/generate.rs` picks the policy per round by the
  region before drafting; server `--call-margins`, `--no-call-margins`). Z5's round logs: depth 3 +9.8 / +9.9 %
  tokens per ms in `call` MTP rounds, −1.0 … +0.2 % in thinking, −2.3 … −2.6 % in answer text.
  **Done 2026-12-10, taken as the default of `--suffix auto`** (user: take a minimal gain;
  `bench/results/Z6-20261210/`). Endpoint, three servers each, interleaved: qwen-toolcall 369.5 → 375.4 tok/s
  (+1.6 %, spread 0.1 / 0.2 %), qwen-patch 329.4 → 332.4 (+0.9 %, spread ≤ 0.4 %), copy / long / reason
  0.0 / 0.0 / −0.1 % (their rounds are identical); same text on every request across all six servers.

## X — Later, parked, out of scope

- Parked, keep in mind (user, 2026-12-07): the GPU resets of `spec_equals_plain` next to the desktop (L10;
  5 desktop runs: 3 resets, 2 passes; 0 of 2 console runs; 2026-12-08 C6: 2 more desktop passes). The test stays console-only by default, the dump
  saver stays enabled; the narrowing steps are in `TODO-history.md` (end of Phase 7). Reopen on the next reset.
- Later: PM4 replay; wave64, persistent kernel, int8 KV with
  rotation, the desktop on the iGPU; the 12 open spec questions of `research/01` §16.1.
- [x] X1 **Optional — prefill speedup toward 3,500 tok/s.** Run this when prefill work is picked up again.
  **Picked up 2026-12-09 → section F** (`research/09`); the open items below continue there.
  **Closed 2026-12-09: the target is passed** — 4,086 prompt tok/s on `long`, 3,800 on `long128k` on the
  endpoint (F1–F7). The target since that day is ≈ 6,000 (decisions log); its boxes are F's, in
  `todo/2026-12-09-prefill.md`. What follows is the record.
  The 2026-12-07 cold-prefix rebaseline measured 2,204 tok/s at 19,505 tokens and 1,996 tok/s at
  127,998, with 1,024-token chunks and serving MTP. See `bench/results/prefill-20261207-125958/summary.txt`.
  The optimization sweep reached 2,769 tok/s with 1,536-token chunks and activation-only correction.
  That mode missed the MTP and Q8_0 reference gates. The 2,048-token split-heap experiment hit a
  compute-ring timeout and was removed. See `bench/results/prefill-optimization-20261207/summary.txt`.
  - Recheck the final scratch layout from a text console with full split precision and 1,536- and
    2,048-token chunks. Compare five cold `long` requests at each fitting size against 1,024. Record
    TTFT, decode throughput, draft acceptance, and VRAM/GTT. Run the F16 logits, MTP draft, and `q91b`
    gates before changing serving defaults.
  - **Done 2026-12-07 (steps 1 and 2 below; card runs from the desktop on the user's decision, 0 kernel
    amdgpu messages; `bench/results/X1-20261207/`, its README): exact weights in two products instead of
    three**, the default now (`PF_INT2=0` = the old kernels; `PF_INT2_OFF=gu|down|dense` one part).
    The idea of 7.7 taken further: wherever a weight is an integer an f16 holds exactly times a scale per
    row and block, only the activation is split, and the scale goes onto the accumulator in registers
    (component-wise cooperative-matrix multiply, the rows' scales loaded with stride 0 — both work on
    RADV). (1) Experts' down, Q4_K: integers sc · q per super-block × d, min term against sub-block sums
    of the input (`inc/gemm_expi.glsl`, `pf_subsum.comp`): 56.8 → 43.0 ms per 1,024-token chunk.
    (2) Experts' gate and up, IQ4_XS — which 7.7 ruled out — with the scale per 32-column sub-block and
    the bare table value as the operand (`inc/gemm_exps.glsl`): 104.4 → 72.9 ms. (3) GDN input, Q5_K:
    integer tiles decoded once per chunk, scale and min term per super-block, the sum kept in the output
    buffer (`dqi_q5_k.comp`, `gemm_f16i.comp`): 392.6 → 382.7 ms per chunk (3 alternating runs).
    **Chunk 427 → 374 ms with (1) + (2); endpoint, cold: long 2,372 → 2,619 tok/s (TTFT 8.23 → 7.46 s),
    copy 2,246 → 2,523, long80k 2,284 → 2,507, long128k 2,152 → 2,345.** Quality: q91b prefill sets
    (4,000 positions) final against llama.cpp Vulkan mean KL 1.41e-2, top-1 96.8 %, Δ NLL +0.0057 ± 0.0038
    (old kernels 1.42e-2, 96.5 %, +0.0077 ± 0.0035), every per-set criterion met incl. agent-deep top-1
    (97.4 %; the old path's 95.9 misses 96.6); `prefill_pad` 0 differ, `prefill_mtp` 144/144 and 139/144,
    `two_turns` on both caches and `slots` on Q8_0 pass; decode after the prompt unchanged (20 seeds).
    **Open (`run3.sh` there):** the endpoint with (3) included and three F16-cache gates on the final
    default (`prefill_layers`, the standard `prefill_vs_steps`, `slots`) — the desktop held 2.5–2.6 GiB
    and the load was refused; all three passed with (1) + (2).
    Found: (a) more than 32 KB of workgroup-shared memory halves a kernel's speed (35.8 KB: 67 ms, 19.5
    KB: 43 ms for the same work) — check `attn` kernels against it (`pf_attn_q8` has 54 KB); (b)
    `prefill_vs_steps` is one realisation per prompt: the old path itself misses it at 4,096 prompt tokens
    (worst KL 0.295) and its mean KL moves 4e-4 … 8e-3 with the prompt length — judge number formats by
    q91b; (c) the GDN input kernel gained only ≈ 10 % from a third fewer products: it is bound by operand
    loads; (d) one prefill kernel compiles with 54 spilled VGPRs (`RADV_DEBUG=shaderstats`, not
    identified). Not done: Q8_0 dense products (`ssm_out`; the form with a scale per 32 columns needs the
    running sums in registers, wave tile 2 × 2), the deep-context item, chunk sizes.
  - Later, not a priority (user, 2026-12-07): chunks of 3,072 and 4,096 tokens. Needs `PF_MAX` raised from
    2,048 first (`decode/prefill.rs`: the `pstep` layout, `pf_moe_sort`'s single workgroup, every buffer
    sized by it), then `tools/console-prefill.sh 3072 4096` from a text console (the script takes the
    sizes as arguments and skips one whose scratch does not fit). Why 4K and not the 32K ceiling Carnelian
    names: the scratch grows by ≈ 140 KB per token (estimate from the 1,024 and 2,048 layouts; ≈ 0.7 GiB
    are free beside the desktop, ≈ 2 GiB more from a console), a chunk is one uninterrupted GPU job
    (≈ 0.8 s at 2,048), and the gain is bounded by the per-chunk weight decode (≈ 74 ms, ≈ 17 % of a
    1,024-token chunk; 2,048 recovers about half). An expert reaches full 128-pair work items at ≈ 4K.
    Expected: 5–10 % on top of 2,048, not measured.
  - Implement the two-product Q4_K/Q5_K path from `TODO-history.md` 7.7. Start with the routed-expert
    down projection, then try the GDN input projection. Preserve the quantization scales and minimum
    terms, and check the product against the float reference before benchmarking the endpoint.
  - For deep contexts, profile and optimize exact index scoring and top-K with causal masking and the
    existing tie order. Recheck prefill and resumed-tail latency near 128K. Consider chunk-parallel
    GDN after the GEMM work and verify outputs and the final recurrent state across chunk boundaries.
  - Prior art read 2026-12-07 (source only, nothing run; MIT): `android-imdad/Carnelian@rx7900xtx`, a
    ROCm/HIP fork of Strata, claims 6,016 / 6,379 / 6,299 prompt tok/s at 4K / 16K / 32K on a 7900 XTX with
    this model (README tables; the repo has no raw result files for Qwen4). Where the 2.5× comes from, by
    evidence: (1) one FP16 product per multiply (`PF_F16=2`, accepted under a KL ≤ 0.016 check) where our
    serving mode computes three; (2) a fused expert kernel `native_h11p_kernel`
    (`engine/src/prefill/moe_fused_iq.cu`): 128 × 128 WMMA tiles, IQ4_XS / Q4_K decoded to FP16 in LDS
    inside the kernel, grouping by expert on the GPU, empty columns skipped — its commit `3f5d75803` moved
    the Q4_K down projection onto it (823 → 134 ms at 4K; 4K total 2,763 → 5,949 tok/s); (3) a fused WMMA
    kernel for hyper-connection down + inject (247 → 31 ms); (4) chunks up to 32,768 tokens (ours 1,024;
    ≈ 74 ms of our chunk is weight decode that does not shrink with it); (5) a dense GEMM of 128 × 256
    blocks, BK 32, 8 waves, LDS double buffer, K + 64 row stride against memory-channel camping (19 → 35
    TFLOPS at K 6144). Its GDN scan is sequential like ours (the chunked form gives +8 % and is off), PLE
    rows come from the host, MTP K/V only for the rows the drafter can still reach. Rough count: 6,000
    tok/s needs ≈ 34 TFLOPS of useful products; we deliver ≈ 21 (≈ 10 TMAC/s useful of 31 raw). So the
    gap is the number format first (our single-f16 runs reached 2,550–2,780 at 512-token chunks and failed
    the gate at a 1.6-logit flip), then chunk size, then kernel shape.
- Out of scope under the guide's constraint (p.1, p.11): a Q8_0 n-gram table, other quants, re-quantised
  or pruned experts, model training, an external draft model (reopened 2026-12-10 for DFlash2 only: DF).

---

## Already built — do not rebuild

| Item | Where |
| --- | --- |
| Report §1 cancel during the prompt keeps the finished prefix | `spec/generate.rs` (a316a66); verified by L1 / L2 |
| Report §2 parked conversations under a 4 GiB budget; partial hit copies only the prefix | `spec.rs` `PARK_BUDGET`, `decode/ckpt.rs` `unpark_prefix` |
| Report §3 prefill scratch: `x16p` / `x16p_lo` share `ys` (−94 MiB) | `decode/prefill/layout.rs` |
| Report §4 BPE with a ranked queue instead of a rescan per merge | `crates/tokenizer/src/bpe.rs` |
| Report §5, guide p.7: one expert unpack for all window columns that picked it | `kernels/inc/expert_slots.glsl`, `mvr_*.comp`; measured in K6: 5.5 % slower per 3-column window than a read per column, off by default (`MVR_DEDUP=1`) |
| `cache_prompt: false` honoured | `server/src/api/chat.rs`, `engine_worker.rs` |
| Guide p.4: exact greedy and sampled verification, margin gate, depth ≤ 3 | `spec/generate.rs`, `--test spec` |
| Guide p.6: shortlist draft head, context ring, fused argmax, full-head fallback | old 6.2, A5 |
| Guide p.7: pre-recorded command buffers, no descriptors, expert ids stay on the device (old 5.3) | `gpu/src/record.rs`, `decode/step.rs` |
| Guide p.7: fused gated-residual (hyper-connection) mixers | `hc/fused.rs`, old 5.2 / 6.6 |
| Guide p.8: multi-column mat-vec (1–4), activations in registers, required Vulkan features checked at device creation, prefill as tiled cooperative-matrix GEMM with tokens grouped by expert | `inc/matvec.glsl`, `mvr_*`, `gpu/src/lib.rs`, old 7.2–7.4 |
| Guide p.9: in-place K/V with fused dequant, contiguous index keys, exact selection per column, page-cache read of the n-gram table | `attn_sparse.comp`, `attn.rs`, `gguf/src/model.rs` |
| Guide p.10 stage A: lazy commit of the recurrent state | `GdnStore`, `gdn_*_win.comp`, old 6.4 |
| Guide p.11: logit gate, K/V precision experiment, f32 accumulation | old 9.1 / 9.1b, A8 |
| Batched router for the window (old 6.7) | closed: 79 µs per extra column |

## Tried and dropped — do not repeat (details in `TODO-history.md`)

| What | Result | Where |
| --- | --- | --- |
| Vision tower: `vit_ln` as one wave per patch; `vit_attn` with 2 / 4 query waves per workgroup or Q in registers; streamed weights copied one product ahead | `vit_ln` 11.3 → 18.6 ms; `vit_attn` and the copies inside the spread | V10, 2026-12-09 |
| Depth controller on running acceptance averages | ± 0.5 % against depth 1 | old 6.6, 2026-12-06 |
| Mesa main (27.0.0-devel, 5734e2284c92) instead of 26.3.1 | gates pass bit for bit; decode 0.7–0.9 % slower (306.9 / 297.9 / 299.7 → 304.7 / 295.3 / 297.5 tok/s, two runs each), 2-column window GPU +13…+143 µs at 20K–126K, prefill equal | L13's run, `bench/results/A1-20261208/` |
| Raised power cap, higher clocks, undervolt on the card | not measured: ruled out by the user (card lifetime) | `research/06`, 2026-12-08 |
| Second draft in its own submission when margin 1 is high | the submit costs what the unused draft does | old 6.6, 2026-12-07 |
| Gate + up + SwiGLU in one expert kernel | 647–673 µs against 577 | old 6.6, 2026-12-07 |
| `moe_route` by rank, or with fewer barriers | 13.6 / 9.8 µs against 8.0 | old 6.6 |
| Row-per-lane mat-vec | LM head 2,739 µs against 466 | old 6.6 |
| Prefetching the next mixer's weights | step 0.28 ms slower | old 5.2 |
| 64-weight units for IQ4_XS; unrolled K-quant decoders | slower | old 5.5 |
| WMMA sparse attention on the Q8_0 cache | correct, not faster | old 7.7 |
| Single-f16 expert GEMMs inside split prefill | fails the gate | old 7.7 |
| 16-byte LDS stores in the expert GEMM | no difference | old 7.7 |
| Dense prefill products on the expert kernels (weights decoded in the kernel, 128-token work items) | correct, not faster: 390.9 against 393.7 ms per chunk | X1, 2026-12-07 |
| Two-product expert kernel with 35.8 KB of shared memory (a whole super-block decoded at a time) | 67 ms against 43 at 19.5 KB | X1, 2026-12-07 |
| GDN gated norm as the prologue of the rows-walking `ssm_out` (one dispatch for two) | exact; 24 µs per window better at 1 column, 23 / 57 / 88 worse at 2 / 3 / 4: every workgroup computes the norm again | K2 (b), 2026-12-07 |
| IQ4_XS codebook as a shared table of 256 byte pairs (`MVR_LUT=2`) | exact, 105 instead of 145 loop instructions, but slower than the 16-entry shared table from 2 slots on (gate 11.26 against 9.66 µs per layer); window at 1 column −0.3 … −0.6 % against the first forms | K10, 2026-12-08 |
| No window column for a draft that is the end token, nor for the drafts behind it | exact (same text on 120 requests), the last round 9.82 → 8.85 ms (MTP) and 11.24 → 11.01 (suffix): ≈ 0.1 % of a tool-call turn, below the endpoint's drift (0.3 %); a round without drafts that goes on is in no gate. Patch: `bench/results/M2-20261207/eog-cut.patch` | M2, 2026-12-07 |
| Certified lazy LM head and certified QSA pruning (Cauchy–Schwarz / centre + radius bounds) | bounds far above every gap: ≥ 94.9 % of the head's bytes still read, 0.0–0.6 % of indexer blocks discarded | E1, 2026-12-08 |
| `attn_sparse` score phase with one query pointer per key block (60 % fewer executed instructions) | exact; hot chain −7 … −10 %, in the window +41 … +46 µs per round at 20K and 64K; behind `ATTN_SPARSE_XP=1` | P4, 2026-12-08 |
| Lossless compression of the Q8_0 K/V cache | 7.3–7.7 bits per code; zstd -19 saves 3.3–5.9 %, an ideal per-dimension coder 4.5–8.7 % | Q8, 2026-12-08 |
| `attn_score_win` as the window's default score kernel (one key read for all columns) | bit-identical, −13 to −23 % in a hot chain at 2–4 columns, but −1.5 … +1.5 % of the window at 20K / 64K (worse at 2 columns); kept behind `ATTN_SCORE_WIN` for contexts above 131072 | Q6, 2026-12-08 |
| Column-scaling switches stacked for depth 3 (`MVR_DEDUP`, wave64, `MVR_AHEAD`, `ATTN_SCORE_WIN` at 4 columns) | only wave64 helps at 4 columns (≈ −0.1 ms); gated depth 3 −0.1 % pooled against depth 2 + 0.5 / 1 | Z1, 2026-12-10 |
| Next mixer's weights prefetched beside GDN delta / sparse attention / routing (`WIN_PREFETCH`) | exact; window ± 90 µs, in-process ± 0.1 %; code reverted | Z2, 2026-12-10 |

## Where the open boxes of the old plan went

| Old box | Now |
| --- | --- |
| 0.8, 8.7 memlock, service unit | L7 |
| 5.2 fusion per layer type | K2, K3, K4, K5 (mixers done) |
| 5.3 replay of the launch sequence | built (one recorded command buffer per step) |
| 5.4 repack | K7 |
| 5.5 dense kernels, 5.7 shape sweep | K2, K6 |
| 5.6 LM head and sampler | H3 |
| 5.8, 6.8 checkpoints; 6.6 depth sweep | B7; S2, S3 |
| 6.7 batched router | closed, not our cost |
| A4 / A6 / A7 / A9 | Q3 / K2 / Q2 / L8 |
| 8.2 request mapping | L3, L4 |
| 8.3 tool calls | L5, G2 |
| 8.4 cancellation state | L1, L2 |
| 8.5 idle unload, VRAM guard | L6 |
| 9.2 / 9.3 / 9.4 / 9.5 / 9.6 | G1 / G4 / G3 / G2 / G5 |
| Phase 10 (5 items) | X |

## Decisions log (earlier rows: `TODO-history.md`)

| Date | Decision | Reason |
| --- | --- | --- |
| 2026-12-07 | New task list; the old plan frozen as `TODO-history.md` | user: collect every open task and the guide's findings, skip what is built |
| 2026-12-07 | Order: loose ends → guide P0 (baseline, scheduler, suffix drafter) → P1 kernels → P2 release | user |
| 2026-12-07 | L10 (desktop GPU resets) parked, not closed | user: done for now, keep in mind |
| 2026-12-07 | Sections reordered K → H → Q → R | B8: routed experts and GDN 18–25 % of a round each, attention 12–22 %, mixers 9–14 %, draft 6–10 %, LM head 5–8 %, PLE / state ≤ 4 % |
| 2026-12-07 | Depth stays 2 + margins; depth 4 not built | S2: gated depth 3 −4 to −5 % on every prompt; even an oracle third draft at no cost gives +2.4 % |
| 2026-12-07 | S3 controller not built; serving gate stays 0.5 / 1 | offline replay: tables, buckets and other gate shapes within ±0.3 % of the gate; oracle +6.4 % is not predictable from draft margins |
| 2026-12-07 | Suffix drafts built, default off | C3: exact; +9.8 % on qwen-toolcall at k ≥ 5, but −3 to −8 % on prose at k ≥ 3; source selection belongs to C4 |
| 2026-12-07 | `--suffix auto` is the server default (`--no-suffix` = MTP only) | C4: +10.0 % qwen-toolcall, +5.0 % qwen-patch, no loss and no suffix round on prose / thinking, tokens unchanged |
| 2026-12-07 | Q3 taken before C5; C5 measured, not built | user's order; C5: an 8-column window costs ≈ 18.5 ms, a 7-draft suffix round gives 0.330 tokens/ms against 0.331 with 3 drafts — wait for cheaper columns (K) |
| 2026-12-07 | S3 without an expert-union term | B5: overlap moves the window by only 2–4 % within one width and is unknown before the window runs |
| 2026-12-07 | Qwen's MTP update of that day taken (shard 1 patched in place, original kept); the rule "no download" stands otherwise | user; M1: +7.7 to +11.7 % on copy / long / reason through the endpoint, tokens unchanged |
| 2026-12-07 | Serving stays depth 2 + margins 0.5 / 1 on the new MTP block; depth 4 not built | M1: gated depth 2, plain depth 2 and gated depth 3 inside each other's seed spread; a third draft gives 0.22 tokens per ms against the round's 0.27 |
| 2026-12-07 | Baseline for later speed work = `bench/results/B7-20261207-181856/` | M1: B7's own run is on the old MTP block |
| 2026-12-07 | `SuffixPolicy::AUTO` stays never / 8 / 6 on the new MTP block | M2: per class against the MTP time of the same tokens — tool calls from 6 win by 10–14 %, 3–5 lose or tie, thinking loses at every length; answer 8+ has 3 real rounds |
| 2026-12-07 | Section K order: K2 → K6 (4-column dense mat-vecs, routed `mvr_*`) → K3 → K5; K4 for deep contexts | K1: GDN 27 % of a 1-column window, routed kernels 45 % of every added column, the fourth column +0.4 ms over the third in the dense mat-vecs |
| 2026-12-07 | Prefill experts and the GDN input run with exact weights in two products by default | X1: +10 % cold prefill through the endpoint, q91b at least as good as the three-product path on every set |
| 2026-12-08 | `ssm_out` / `attn_output` on `mvd_q8_0` by default; the GDN norm stays its own dispatch | K2 (b): −1.4 % of a 3-column window, rounds −1.2 to −1.5 % through the endpoint, exact on all 40 matrices; the fused norm + `ssm_out` kernel is slower from the second column on |
| 2026-12-08 | Routed experts: every window column reads its eight experts itself (`MVR_DEDUP=1` = the shared read of a316a66); all other mat-vec shapes stay | K6: 3-column window −5.5 %, endpoint +4.5 to +5.5 % with the same text on 25 / 25; the sweep of 231 shapes found no other shape that passes its rule in the window |
| 2026-12-08 | K3 closed without a change of default: the shared expert read with a row walk per hit count stays behind `MVR_DEDUP=1`, the one-pass `moe_route` is dropped | K3: both bit-identical; the shared read +0.1 to +0.2 ms at 3 columns in the window (−6 to −8 % in chains), the one-pass routing 5.4 µs against 2.9 |
| 2026-12-08 | Fused mixer kernels with every load issued before the first wait, 4 rows per `hc_down` workgroup (`HC_XP=1` = the first forms); narrow Q8_0 lanes from 4 columns on (narrowB, `MV_NARROW=` = none) | K5: bit-identical to the first forms and the own 1-column shapes; window −2.0 % at 3 columns; endpoint +0.7 to +3.8 % pooled with the same text on 25 / 25 |
| 2026-12-08 | C6 run from the desktop, not the console | user's explicit decision after the reset history was stated; 2 of 2 passed, 0 kernel lines |
| 2026-12-08 | Routed experts: IQ4_XS codebook in shared memory (`MVR_LUT=1`), Q4_K quants converted as masked bytes (`MVR_Q4B=1`) | K10: the same bits on 600 cases, a 3-column window −2.7 … −3.0 %, endpoint +1.0 … +1.9 % pooled with the same text on 25 / 25; the byte-pair table (`MVR_LUT=2`) has fewer instructions but is slower |
| 2026-12-08 | Outside proposal (AI compiler, MoE megakernel, own assembly / driver): speed only; megakernel, weight-major read, lower-level runtime and external compilers not pursued; P1–P4 added | user; the records bound each at ≤ 0.1–0.27 ms per window or show it measured slower (section P); P1 found the scalar address arithmetic in `attn_sparse` and the spilling `sample_pick` |
| 2026-12-08 | "Certified lazy inference" proposal: nothing built; Q6 added | E1: the bounds discard nothing (head ≥ 94.9 % of bytes, QSA 0.0–0.6 % of blocks); E2: 0.2–0.3 % one-token rounds inside tool calls; sampler and state already cost ≈ 2 % and ≈ 4 % |
| 2026-12-08 | Context above 131072 planned as a tiered K/V cache (section T): 262144 first, then 524288; the rule "65536 or 131072" stands until T2 passes its gate; `research/03`'s advice to skip KV streaming reversed | user approved the plan; VRAM is the limit (1,584 MiB of caches, 470–657 MiB free), Strata's numbers show it holding speed to 252K; T0 decides before anything is built |
| 2026-12-08 | The Qwen Code route serves 262144 (tiered K/V cache); tests, gates and benchmarks stay at 131072 | user, after T2's gate and the endpoint run: 131072 unchanged against master, 262144 exact on long128k, 305.7 / 289.8 / 298.3 tok/s on copy / long / reason, 278.7 at 128K, ≈ 260 at 250K depth |
| 2026-12-08 | P2 closed as overlap, P3 not run; P4 not adopted (`attn_sparse` keeps its first form) | P2: the families alone add up to 0.65–0.70 ms more than a 3-column window; P4: bit-identical but 41–46 µs per round slower in the window |
| 2026-12-08 | Indexer above 131072 (Q2, Q6, Q7) belongs to section Q; K/V compression closed | split with section T; Q8: selection is spread over depth but sticky in time (LRU of 2× the selection hits 93–95 % at 9K depth), cells compress by ≤ 6 % |
| 2026-12-08 | `attn_score` stays the default; `attn_topk_wide` needs a multi-workgroup form before any context above 131072 is fast | Q6: one column already scans at the roof, the window gains nothing measurable at ≤ 64K depth; Q7: 115–850 µs per dispatch at 65K–262K blocks |
| 2026-12-08 | Top-k above 131072 = a top-k per slice of 32,768 blocks + a merge | Q7: exact in 392 cases, 23–27 µs per layer at 65K–262K blocks against 115–850 for one workgroup |
| 2026-12-09 | Prefill work reopened as section F: chunk size first (2,048), then cheap switches, then attention; the number format stays | user; `research/09`: ≈ 81 ms of a 1,024-token chunk is fixed per chunk, the products are at the kernel form's peak |
| 2026-12-09 | Prefill: the quality gate (`q91b`, F16-cache logits) no longer blocks a change or a default, its numbers are recorded; target Carnelian's ≈ 6,000 tok/s by its means (single f16, 4K–32K chunks, fused expert and mixer kernels). Decode keeps its gates | user; `todo/2026-12-09-prefill.md` |
| 2026-12-09 | Prefill: 2,048-token chunks are not pursued (F3, F4 void, F8's estimate void) | F2: 375–377 ms per 1,024 tokens against 371–372 at 1,024-token chunks on the same build; the expert kernels cost 121 → 126 ms per 1,024 tokens, `research/09`'s 81 ms per chunk of fixed cost does not exist |
| 2026-12-09 | Prefill on single f16 operands is the server's default (`--prefill f16`; `split` and `dense` remain); batched MTP input is the default | user's decision of the same day (no quality gate on prefill); F5, F7: 2,736 → 3,830 prompt tok/s on `long`, 2,503 → 3,379 at 128K, mean KL against llama.cpp 1.41e-2 → 1.45e-2, the F16-cache logits gate misses (KL mean 1.35e-2, a flip at 1.35 logits), decode at 128K depth 305 → 286 tok/s in the one run |
| 2026-12-09 | The `amd-engine` route serves 2,048-token prefill chunks (`PF_MAX_TOK=2048` in its environment) | user; F3 with single f16: 3,829 → 4,086 prompt tok/s on `long`, 3,374 → 3,562 at 128K, logits bit-identical to 1,024-token chunks, decode unchanged, fits at 262144 with the image tower. This replaces the row above that dropped 2,048 (true for split operands only) |
| 2026-12-09 | Vision: the tower on the GPU with f16 operands, its weights in host memory and its scratch inside the prefill scratch; images through prefill chunks only; with `--mmproj` text runs the M-RoPE form of `attn_prep` too; the `amd-engine` route serves images | user (Reddit feedback); V5–V8: 133 ms per 1008-token image on the card, first image request 0.85–1.07 s against 3.8–4.2 s on the llama.cpp route, text logits bit-identical and text speed inside the run-to-run spread |
| 2026-12-09 | Vision: the tower's weight tiles go on the card as far as more than 256 MiB of device heap stay free after the model is loaded (`--vision-reserve`), the rest is streamed | user, knowing it is taken from the margin the desktop grows into; V11: 495–592 of 847 MiB on the card, encode 187 / 198 / 187 → 160 / 174 / 158 ms through the endpoint, the same bits, text speed and GTT use unchanged |
| 2026-12-09 | Device selection by RADV's family tag: Navi31 / Navi32 / Navi33 (vendor 0x1002), the largest device-local heap if there are several; `benchrun::card` = the AMD device with the most VRAM. Only the RX 7900 XTX has run the engine, budgets and numbers stay its 24 GB | found uncommitted in the tree, committed on the user's word; host check: builds, clippy clean, the loader lists `AMD Radeon RX 7900 XTX (RADV NAVI31)` beside the iGPU (`RADV RAPHAEL_MENDOCINO`, not matched), `benchrun::card` returns the 7900 XTX's sysfs device. `Gpu::new` on the card: with the next card script (`-p gpu --test device device_and_budgets`) |
| 2026-12-09 | New section AV: video input as its own task after vision, audio only if the upstream release has an audio tower (AV1). X1 closed (target passed, F continues toward ≈ 6,000); R1 closed on B8's ≈ 4 %, R2 void, R3 no box | user; the model's template and Conv3D patch embedding carry video and the reference build has the path, the mmproj here has no audio encoder |
| 2026-12-09 | Audio input ends: AV8 void. Video goes on (AV4) | AV1: the upstream release has 1,466 tensors, none for audio, no `audio_config`; the audio tokens are vocabulary only |
| 2026-12-09 | Prefill: the expert GEMMs load their pair tiles ahead of the products by default (`PF_EXP_AHEAD=0` = before) | F24: 61 % of a wave slot's time at the served run was the wait for one tile at a time; F25: bit-identical, +8.5 … +8.9 % cold prefill on `long`, +7.8 % at 128K |
| 2026-12-10 | Video input parked after AV5: no server part (AV6), no gates on the route (AV7); section N taken up instead | user: a coding engine does not need it, and file input would bring `ffmpeg` in |
| 2026-12-09 | No more comparisons with the llama.cpp route: G4 void, no baseline reruns. Speed work is measured against the engine's own last run | user: the engine is faster in every aspect, the focus is getting faster still |
| 2026-12-09 | Outside proposal "Basalt-inspired RDNA3 optimization" → section N: partitioned top-k, device-side routing and WMMA prefill are built; no box for an expert spill path (none exists: experts stay resident, K/V is tiered) or a persistent kernel (section P); N1–N5 added for what has no record | checked against Q1, Q6, Q7, K1–K10, F6, F7, F9, T4, P, old 1.5 / 7.7, nothing run: untried are `pf_attn_q8` below 32 KB of shared memory, s8 cooperative-matrix products, the prefill profile and the shared score read above 131072, tail-marker / multi-needle checks on single f16, and four sources not yet read |
| 2026-12-10 | Public support: RX 7900 XTX verified, other Navi31 cards with 24 GB or more unverified, smaller RDNA3 cards refused; `~/Downloads` stays the last place the model is looked for | section U: the weights need 19.2 GiB on the card and there is no host path for them; the served route starts without a model argument |
| 2026-12-10 | Research note of 2026-12-10 → section J: the five GDN fusions, the incremental pooled indexer, the on-device MTP chain are built or measured slower; no box for routing prediction or a persistent kernel; J1 (cell decode in `attn_sparse`), J2 (append-only prefill) and J3 (contraction in `attn_prep`) measured the same day, none leads to a kernel box | checked against K2, F9, Q4, Q5, T, P, old 5.2 / 5.3 and the sources themselves (`research/04` §B13): the +2.6 % of PR #444 was not reproduced by its maintainer, PR #458's pool gains nothing there, Sieve's baseline converts the whole cache per step, which this engine never did. J1: `attn_sparse` on decoded (F16) cells 45.7–46.9 against 37.6–38.7 ms per 1,024 tokens on Q8_0; J2: a 150-token append 97–105 ms to the first token at 19.5K–128K, 47 % of a 128-token chunk is the read of all routed experts |
| 2026-12-10 | The fork MAD-Engine (github.com/sxiii/MAD-Engine, read at `ad3bea8`; it changes no kernel) → taken: the host part of N5 and the `chunked_prep` column of the GDN probe (D3). Not taken: `--mtp-tail` (F27), the 4-bit K/V emulation (F22), its terminal HUD, `bench/s5_replay.py` | F27 and F22 are closed on its numbers (a loss; outside the kvq8 gate). Its replay of a `--spec 3` round log found no margin gate, static or by region, position or the previous round, that brings its 20K prose prompt from 284.6 to 300 tok/s (best 281.2; picking the width per round with hindsight 308.4), which is S3's verdict again: do not re-propose depth 3 by margin without a new signal. Its 456 tok/s on `copy` is this engine on another 7900 XTX with other prompt files |
| 2026-12-10 | Prefill attention with two columns per WMMA tile (`pf_pair_union` + `pf_attn_pair`, D2) is the default on the Q8_0 cache; `PF_ATTN_PAIR=0` = `attn_sparse`. N2 is closed by it | user: "if good accept as default". Cold prefill 4,874–4,923 → 5,199–5,244 prompt tok/s on `long`, 4,676–4,707 → 5,024–5,031 on `long128k`; q91b against llama.cpp Vulkan mean KL 1.39e-2 → 1.43e-2, top-1 96.8 → 96.5 %; decode medians over 20 seeds within −1.1 … +6.3 %. One rule set before the run was missed by one position (`prefill_vs_steps` on Q8_0: top-1 123 → 122 of 128) |
| 2026-12-10 | Section Z (combinations of dropped items) closed: depth 3 stays off, `WIN_PREFETCH` reverted, only `window_ab AB_SET=z1` kept (Z4 below adds `MV_WAVE4`) | user asked for combinations of no-gain items; Z1: gated depth 3 −0.1 % pooled at today's column cost, only wave64 helps the 4th column; Z2: prefetch ± 0.1 % in-process; the other five ideas closed on the records |
| 2026-12-10 | `MV_WAVE4=64` is the default: every mat-vec of a 4-column window runs at wave64 (`MV_WAVE4=32` = the form before); depth stays 2 + 0.5 / 1 | user: take a minimal gain; Z4: bit-identical (`mv_cols`, `window_vs_steps`), 4-column window −75 … −126 µs, qwen-toolcall +1.0 % through the endpoint with the same text, prose unchanged; depth 3 with it +0.4 % in-process and mixed (−0.8 … +1.8 %) in one endpoint run |
| 2026-12-10 | Depth stays 2 + 0.5 / 1 after Z5 | three servers each through the endpoint: depth 3 + 0.5 / 1 / 2 −0.06 % on the mean of five workloads (tool calls +1.3 %, copy −0.8 %, reason −1.0 %) |
| 2026-12-10 | `--suffix auto` includes depth 3 + 0.5 / 1 / 2 for MTP rounds inside tool calls (`SuffixPolicy::CALL_MARGINS`; `--no-call-margins` = off) | user: take a minimal gain; Z6: qwen-toolcall +1.6 %, qwen-patch +0.9 % through the endpoint (three servers each, spread ≤ 0.4 %), prose unchanged, the same text on every request |
| 2026-12-10 | Decode windows score with `attn_score_win` beyond the shallow limit of the tiered cache (the 262144 route past ≈ 104K tokens; `ATTN_SCORE_WIN=0` = the form before) | N6: bit for bit at 200K / 248K; long250k +1.94 %, copy / long unchanged through the endpoint; at every depth it cost copy 0.6 % |
| 2026-12-10 | DFlash2 reopened as a second draft source beside MTP (section DF); the decision of 2026-12-08 to drop it is lifted for Unsloth's GGUF drafters | user: optimise DFlash2 for this engine "without losing the gains we got from MTP", measure every step. MTP stays the default per round; DFlash2 serves only if it is ≥ MTP on every workload, DF3 can end the section |
| 2026-12-10 | Section DF ends at DF3: DFlash2 is not built on the GPU; MTP + suffix drafter stay the only draft sources | measured on the engine's own output: 1.1–2.0 of 7 proposals confirmed (0.35–0.59 inside tool calls), the same as llama.cpp's CPU drafter; no policy projects above MTP at a reachable draft cost (`bench/DFLASH2-FINDINGS.md`). Reopen only for new drafter weights or a temperature-0 default |
| 2026-12-10 | DC1 measured: DC3 (cold K/V cells read once per chunk) becomes the deep-prefill kernel box; DC6 and N7 closed; DC4 waits for DC3; DC2 is next | DC1: `pf_attn_pair` = 44.4 ms + 25.3 ms per GB read from host memory (r = 0.997), the cold part 17–37 % of a 2,048-token chunk at 205K and 23–27 % at 246K; the served marginal prefill falls from 4,888 tok/s at 96–112K to 2,111 at 240–256K; the 4th decode column is not dearer at 246K (−5.2 %); slots save 5.0 % of a window at 246K and cost nothing after a prefill |
| 2026-12-10 | DC2 measured: DC9 (checkpoints at the header and the previous pins) and DC11 (the suffix index kept with the session) stay open as boxes behind DC3; DC7, DC8, DC10 and DC12 closed without a change | DC2 on a replayed agent session: a change 11K before the end of 202K re-reads 19.3K tokens (+8.3K), a rewrite after a reply 1.7–3.6K instead of 1; a request with ≤ 1 new token waits 30–34 ms for the suffix index at 200–247K; flips 0.16–0.53 ms, parks 9–79 ms (425 ms at the first handover); slots on agent text no slower; no kernel line; marginal prefill of the session's turns 5,080 tok/s below 64K → 2,510–2,600 at 224–256K |
| 2026-12-11 | Prefill stages a chunk's cold K/V blocks once per layer (`pf_stage`, the default; `PF_STAGE=0` = off); the gpu crate stops at the first page fault or lost device | DC3: the same bits, long250k cold 3,524–3,566 → 4,526–4,607 tok/s through the endpoint, chunks at 160–246K flat at ≈ 450–465 ms; the first run's address bug had page-faulted the card into a reset, which the guard rail now cuts off at the first fault |
| 2026-12-11 | DC4 closed without a change | the bar was met after DC3 (11.4 % of a 246K chunk), but neither remedy moves it: queries held across key tiles are bit-identical and no faster (KT 2 +5 … +10 %), a round's score beside the previous top-k −0.4 % ± 1 |
| 2026-12-11 | Decode and prefill use the one-pass top-k up to 131,072 cells also in the ring forms (`TOPK_ONE=0` = off) | DC5: the same bits and text, round −1.0 … −1.7 % at 110–125K, long128k +1.6 … +1.8 % tok/s through the endpoint |
| 2026-12-11 | Checkpoint eviction keeps the ends of the last two prompts and the end of the system message | DC9: a rewrite after a reply re-reads 1 token instead of 1.7–3.6K (TTFT 15–42 ms instead of 0.7–1.2 s at depth), edits 11K / 53K back −2.4K / −1.4K tokens; a compaction that keeps more than the system message can restart lower than before |
| 2026-12-11 | The suffix index is kept with the session and extended (or rolled back to the previous prompt) | DC11: a resent turn at 247K 42 → 10 ms to the first token; the same proposals as a fresh index (unit tests) |
| 2026-12-11 | Section TT (time to first token, with an outside note): nothing of the note is built anew — exact checkpoints, the RAM tiers and the cache telemetry exist, Sieve and INT8 checkpoints stay closed, prompt state on disk (F26) stays parked, background prefill is not pursued | checked against DC1–DC11, T2, T5, J1, F23 and the code; the usage log still has 0 of 8 sessions continued after a process end (recount); Qwen Code sends whole requests, and parse + template + tokenize + queue are 3.3–6.4 ms |
| 2026-12-11 | Header checkpoints only where the system part is ≥ 1,024 tokens long, and at its real end as well as behind the tool list (`CKPT_HEADER_MIN=0` = DC9's rule) | TT1: the template's own system block put DC9's header 13 tokens into every prompt without tools (a plain chat from token 0 184 → 139 ms to the first token) and 3,301 tokens before the end of Qwen Code's system prompt (a second conversation 601–605 → 343–344 ms); the first cold request of a header pays one more chunk end, +47–52 ms of 2.07 s |
| 2026-12-11 | `CHUNK_MIN` 40 → 24: an append from 26 new tokens on goes through a prefill chunk (`PF_CHUNK_MIN=40` = before) | TT3: 26–38 new tokens 62–94 → 51–58 ms to the first token at 65K and 250K, no size slower, the session gates pass on that build; 16 loses 10–12 ms at 18 tokens |
| 2026-12-11 | `--preload` exists and is off; the route is not changed | TT5: the first request of a process 1,698 → 124 ms for the client; with it the card is taken from `llm up` on, which is the user's to decide |
| 2026-12-11 | TT4 (a long cold prompt takes only the checkpoints that stay) not built | replay: 124 → 22 checkpoints at 250K, but the mean edit re-reads 5 % more (5,757 → 6,047 tokens), for 0.27 s of a prompt no recorded session sends |
| 2026-12-11 | Section NR (needle retrieval, with an outside note): no fix in the engine and no serving default changed; the larger / adaptive top-k budget, F16 K/V and the prefill-format matrix are not built or run | NR2: 0 retrieval losses in 268 requests on the engine (4K … 250K) and 0 in 216 on llama.cpp, the only misses are refusals of the passphrase wording on both (2 against 3 of 60); NR3: the needle's blocks selected in 897 of 900 (step, layer) pairs on both, the secret's log-probability −0.58 … +2.01 nats from llama.cpp's (mean +0.15) |
| 2026-12-11 | Needle runs are an occasional extra (`bench/PROTOCOL.md`), not a check after every change | user: NR2 took 1.5 hours of card time; "hin und wieder" |
| 2026-12-11 | Outside brief (several agents, shader autotuner, CPU / host) → section MA: boxes MA1–MA4, KT1–KT3, HS1–HS2; nothing built. Batched rounds for two sequences are the one unbuilt item with a projected gain (≈ +26–28 % aggregate at 2 + 2 columns, *est.*); the tuner exists as a workflow and gets a single rerun; PLE overlap, memory locking and the staging path exist, the CPU expert path is void | checked against B4, B8, B10, K1, K6, C5, Q5, L7, L13, DC1, DC2, T5, Z1, the code, the request log (212 requests, never two sessions at once) and the machine (one NUMA node, the card's interrupt on CPU 0); the brief's ninfer figures are not on the page it cites |
| 2026-12-11 | MA1 measured: a window over two sequences costs +0.3–0.44 ms (bits checked); two agents on agent traffic would gain ≤ 6 % from shared rounds (bar 15 %), on prose +21 % (*est.*); today two agents take 114 s against 48 because one parked sequence is lost → MA5 before anything else of task A | `bench/results/MA1-20261211/`: `window_ab AB_SET=ma` twice, block G with 1 / 2 / 3 agents; solo rounds carry 3.24 tokens at 88 % confirmed drafts, so the window is already full |
| 2026-12-11 | Shared rounds measured as research (`pair_rounds`): two sequences at 2 + 2 columns give 382–400 tok/s together against 306–331 solo depth 2 in turn, +19.8 … +25.3 %, the same tokens; nothing of it serves | Research measurement with serving defaults unchanged. `bench/results/MA3r-20261211/`, three text pairs × two processes |
| 2026-12-11 | MA5: the shelf no longer counts the parked sequence that comes back beside the one that takes its place, and thins checkpoints before it releases a sequence — two agents 113.9 → 46.0 s, three 205.8 → 65.0 s, 0.4 % of the prompt tokens read again | `bench/results/MA5-20261211/`: `two_agents_alternate` bit-equal to fresh runs, block G; the single session unchanged |
| 2026-12-11 | MA2: `--seqs 2`, two sequences resident on the card memory of one; a turn of 70 tokens in a second conversation starts after 79–87 ms at 20–118K instead of 118–195 ms, two agents 46.1 → 44.8 s without a park; one agent alone 1.4 % slower on the smaller ring; default stays 1 | `bench/results/MA2-20261211/`: `two_resident` bit-equal to each conversation alone in four configurations, the same text on 15 / 15 at `--seqs 1` and 2, block G, `switch.py` |
| 2026-12-11 | MA3 built on the user's word: two jobs at once at `--seqs 2`, windows shared by two sequences (2 + 2), every job's tokens its own alone. Bar not met: two agents 44.29 s against 44.83 in turn (−1.2 %, bar −15 %); two clients with 512-token answers −6.0 %. Sharing the card from the first token was worse (46.5 s, 61.9 with pauses), so a short answer goes first and only a long one shares | `bench/results/MA3-20261211/`: `duo two_agents_equal_solo` in three configurations, the same text on 15 / 15 and 30 / 30, block G under three schedules; `spec_equals_plain` not run on the rewritten loop |
