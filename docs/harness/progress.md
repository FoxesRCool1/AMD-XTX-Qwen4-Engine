# Harness development record · 15 December 2026

**Resume here.** Read [the guide](README.md), [results and run log](results.md) and [benchmark manifest](measurements.json).
The original H00 records below predate the local `harness` branch.
The status and checksum comparisons show what changed since that snapshot.

```sh
git status --short --branch
git rev-parse HEAD
git status --short --branch | diff -u runs/decision/harness-evidence/raw/git -
sha256sum -c runs/decision/harness-evidence/implementation.sha256
./tools/decision/run audit --plan runs/decision/harness
```

The starting point was dirty private master
`a2c86ac2e42060ac59694a9cf8af319d99b92c78`. It already contained the
Swarm engine, Decision code, server options, profiles and unrelated changes.
Swarm remained uncommitted during the original measurements.
The later harness branch includes the integrated Swarm and Decision sources.
Do not treat HEAD alone as a reproducible snapshot. Keep the ignored raw
evidence in `target/harness-ref` and `runs/decision/harness` when cleaning
builds. The H04 executable and both reference clients are particularly
important. No reference was reconstructed from a later version.

A second local copy of the raw evidence, frozen clients, server and
benchmark runner is under `runs/decision/harness-evidence`, outside the
Cargo build directory. It is ignored by Git. This command regenerated the
same report byte for byte after the GPU and CPU runs ended.

```sh
AMD_HARNESS_RESULTS=runs/decision/harness-evidence/raw python3 tools/harness/report.py | cmp - docs/harness/measurements.json
```

**Next work.** [H20](../../todo/2026-12-15-harness.md) measures warm
prefix reuse after pin changes and `/btw`. Save a fresh baseline first.
[H19](h19.md) missed the 4K overhead target. It added round timings and
version 4 session writes. Preserve `target/h19` and the backup in
`runs/decision/harness-h19-evidence`. Back up closed sessions before
upgrading if they must remain accessible to an older binary.
Keep the [H16 editor](h16.md), [H17 turn closing](h17.md)
and [H18 repository tools](h18.md) off on both arms. H18 met its search
target but increased local rounds and prompt tokens. Preserve `target/h18`
and `runs/decision/harness-h18-evidence`. H17 met its completion targets
but increased failed tool calls on Gym. Preserve `target/h17` and
`runs/decision/harness-h17-evidence`, including the two comparison plans.
The [H15 comparisons](h15.md) cover quick, local and Gym.
The runner enables [H14](h14.md)'s `--stable-tool-results` on both
sides. The switch is off by default. Keep the ignored `target/h14`
and `target/h15` evidence, including the earlier readers and reports.
[H12](h12.md) covered the public comparison, editor fix
and operator package. Preserve the ignored `target/h12` evidence,
`target/h11/final-cli` and local backup in `runs/decision/harness-h12-evidence`.
The [H11](h11.md) release gate still reports
incomplete evidence. Private scoring requires an [independent operator](../decision/operator.md)
and one eligible candidate. Keep the controller, native backend, experimental
drafts, parallel reads and role workflow opt-in.
The [XTX recheck](long-decode.md) did not reproduce the original cold
long-prompt drop. The [paired workflow](results.md#paired-swarm-decoding)
now shares GPU windows. Broader timing evidence remains open. For CPU-only
development start with the [process tests and feature suite](README.md#cpu-checks). The
operator handoff remains separate. No approved release candidate exists.

The master was supplied as `~/Downloads/AMD-Engine-Harness-Codex.md`
without the 00 prefix. Read it in full. Applied the available Decision
Controller and Swarm supplements. The standalone 03 Instant Context and
04 Speculative Agent Execution files were absent. This record uses the
minimums in the master for those sections. Review the two files if supplied.
The R9700 candidate command stopped at SSH exit 255. The user explicitly
selected the local XTX. No rental comparison was made. For future sessions
check current authorization and AGENTS.md first.

## Phase matrix

Statuses apply to the stated evidence. Passing a development case does
not certify a release. Source names without a path refer to
[crates/agent/src](../../crates/agent/src). The [commands](results.md#reproduction-and-restart-commands) are grouped
by the same phase numbers. Use fresh output directories for new attempts.

| Phase | Status | Implementation and evidence | Remaining work or next check |
| --- | --- | --- | --- |
| H00 | passed | Original binaries, source manifest, CLI metadata and tokenizer hashes retained. Actual Qwen returned 712, called list_files with empty arguments and registered one disconnected stream. | Repeat H00 on the rental only if available and authorized. |
| H01 | passed | New agent crate, Cargo.lock, crates/cli manifest and main. One runtime, HTTP, replay and optional native transports. Concurrent replay replies stayed separate. Original info, tokenize, print-config and doctor worked without weights for the controller. | Recheck supported platforms outside Linux. |
| H02 | passed | backend.rs and wire.rs. Every byte split of a UTF-8 interleaved two-call event, incomplete SSE, whole-response validation, 400, 429, 503 and real cancellation. Non-streaming protocol and actual tool probe exercised. | More malformed server and long-stream fuzz coverage would be useful. |
| H03 | passed | workspace.rs, tools.rs and check.rs. Verified unchanged originals, symlink/path denials, stale version rejection, conflict preservation, bounded checks and namespace isolation. | Filtered source snapshot only. No multi-file apply transaction. Keep simultaneous writers out of the final version check and rename. |
| H04 | passed | runtime.rs and tools/harness/development.py. Frozen HTTP client resolved one external training task under the pinned grader. Process tests covered partial-call cancel, restart, unknown effect and restore. | Run a larger paired development sample before inferring solution quality. |
| H05 | passed | session.rs and history.rs. SQLite v1 to v2 migration, killed writer, empty suite rejection, foreign branch, explicit rerun and five-turn DE status test. Checks are scoped to the isolated tree. | Direct questions use a narrow phrase list. Unclear requests and changes to an external checkout need review. No human-rated DE/EN corpus. |
| H06 | passed | session.rs, session/{revisions,collection}.rs, history.rs, context.rs, runtime.rs, workspace.rs and CLI. Verified interrupted and damaged state recovery, branch ancestry, checked code import, decision provenance, retention and shared object counts. All 28 archived messages restored after collection. | Logical replay only. GPU checkpoint persistence belongs to H09. Collection requires an explicit command and keeps the event log. |
| H07 | passed | context.rs, context/{reduce,cache,recall}.rs, backend.rs and media.rs. Five rewrites preserved the correction, image and exact decision evidence. Both XTX prompt lengths recovered the unpinned codename. Verified rollback, open calls and archive retention separately. | One synthetic decision. Extraction and history lookup use English and German keywords. Unmarked answers can leave the active view. Rebuild costs are estimates. |
| H08 | passed | media.rs and document.py. DOCX table, PDF text and empty page, damaged signature, changed contents, duplicate image, missing projector and five live rewrites with vision. | OCR, arbitrary image crops, semantic retrieval and independent whole-document recall scoring are not implemented. |
| H09 | passed | backend/parity.rs, runtime.rs, session.rs, context/cache.rs, swarm/capacity.rs, server startup, API and engine_worker/snapshot, engine decode/ckpt and spec/session snapshots, tools/harness/{window,checkpoint}.py. All 16 text cases matched across three builds or transports. Local restart hits, misses, wrapped rings, cancellation and two-slot admission verified. | Keep HTTP default. Disk checkpoints are opt-in for one native text slot. Performance remains inconclusive. No smaller RDNA3 test host. |
| H10 | passed | swarm.rs, swarm/evidence.rs, session/workflow.rs, workspace.rs, CLI and tools/harness/{swarm_cases,roles}.py. Independent tests, feature checks, veto, corrections, conflicts and actual parent eviction verified. Paired bug and feature runs shared 176 and 172 windows. | Internal Python development controls only. Make and Node have suite-level evidence. No automatic promotion or independent quality estimate. |
| H11 | inconclusive | [D0–D9 audit, XTX controls and commands](h11.md). Agent experiments, runtime and server integration, offline retrain, one paired SWE-Gym development task and two native comparison rounds. | Shadow matched high on six complete validation blocks in two groups. No enforcement, early stop, learned eviction or default change. |
| H12 | blocked | [Development results, files and commands](h12.md). Public matrix, empty-file correction in tools.rs and workspace.rs, XTX demo and operator package checks. Four public tasks leave quality inconclusive. | Blind SWE-bench Live and Terminal-Bench require independent isolation and one approved candidate. Separate DE/EN follow-ups require consent and independent references. No private score. |
| H13 | passed | [Host census](h13.md) and [commands](results.md#h13-reproduction). tools/harness/{census,census_history,census_records,test_census}.py. All 977 tool starts and 50 reuses reconciled. JSON and Markdown matched across two hash seeds. | 77 H12 executions have counts only. Earlier flat records give bounds on failed rounds. Keep the original and fixed H12 baselines separate. |
| H14 | passed | [Same seed, same trajectory](h14.md) and [counts](h14.json). runtime/stable.rs and tools/harness/h14*.py. All five tasks repeated exactly across three HTTP and three native runs with the switch. Each baseline task produced six trajectories. | Token-budget local trials only. The task pipe has process replay coverage. H15 measures broader variation. |
| H15 | passed | [Paired checks](h15.md) and [results](results.md#h15-paired-checks). tools/harness/cohort*.py and gate*.py. Timing and agent A/A passed 5/5 each. Both faults detected 5/5. Exact quick 40/40, local 20/20 and final Gym 19/19. | One quick task reached fault injection. Earlier Gym comparisons matched 6/19 and 12/19. Check new tool output for other sources of variation. |
| H16 | failed | [Read-based editing](h16.md). Quick edits failed 0/10 and all four trials finished per arm. Local failures fell from 11/46 to 5/47. Zero stale writes observed. | 10.6% exceeded 10%. Local resolved 16/20 against the 19/20 target. Keep the switch off. |
| H17 | failed | [Closing interrupted turns](h17.md). All five interruptions closed and resumed. Answers rose from 33/47 to 47/47 with no unsupported claim in 15 budget reports. | H15 flagged Gym tool failures rising from 95/490 to 102/507. Keep `--close-turns` opt-in. |
| H18 | failed | [Repository search and reads](h18.md). Both search medians stayed below 51 ms. Local resolved 14/20 per arm and Gym matched 19/19. | Local requests per resolution rose from 11.71 to 12.71, median prompt tokens from 2,016 to 2,307. Keep `--repo-tools` opt-in. |
| H19 | failed | [Turn timing and shared state](h19.md). All nine cells matched traces. Maximum clock gap 0.44327%, write ratio 1.9233. H15 matched 47/47 pairs. | At 4K, time outside the model was 25.18%, 28.95% and 43.68% against 10%. The 100-file median rose by 4.78 ms. |

The [H00 step 11 recheck](h00-06/regressions.md) preserves the historical
results above. The later H17 Gym run still had 101/504 failed calls without
the command timeout. A later H19 run measured 64.46% outside the model at
4K and 20,000 files. The new local XTX comparison measured 65.25% and
67.29% in reverse order. Both missed the clock and write limits as well.
H12 remains blocked. Keep H16–H18 opt-in.

## Last verification

* [H19](h19.md#host-verification) passed 312 workspace tests with
  141 ignored, 38 default and 41 native/Blink release tests, and
  154 Python tests. All seven XTX guards had clean diagnostics.
  All 94 trials had valid grades. The [report](h19.json) reproduced
  the live comparisons and matched under two Python hash seeds.

## Earlier workspace verification

* [H18](h18.md#run-notes-and-verification) passed 308 workspace tests
  with 141 ignored, 34 default and 37 native/Blink agent and CLI tests
  and 149 Python harness tests. All 94 trials had valid grades. Three
  XTX guards returned clean diagnostics. The [report](h18.json) matched
  byte for byte under two Python hash seeds.

* [H16](h16.md#host-checks) passed 280 workspace tests with 135 ignored,
  34 default and 37 native/Blink agent and CLI tests and 109 Python
  harness tests. Four guarded launches had clean GPU diagnostics.
  Keep the private backup in `runs/decision/harness-h16-evidence`.

* [H15](h15.md#reproducing-h15) passed 273 workspace tests with 127
  ignored, 34 default and 37 native/Blink agent and CLI tests and 92
  harness tests. Four reports reproduced under two Python hash seeds.
  The 35 guarded launches had clean GPU diagnostics. Clocks returned
  to automatic control. Keep the ignored backup in
  `runs/decision/harness-h15-evidence` when cleaning builds.

* [H14](h14.md#reproduction) passed 273 workspace tests with 127 ignored,
  34 default and 37 native/Blink agent and CLI tests and 72 harness tests.
  All 60 XTX trials completed. After a host interruption, the runner
  verified 47 records and executed the remaining 13. Seven diagnostic
  logs were clean. Clocks returned to automatic control.

* [H13](results.md#h13-reproduction) passed 272 offline workspace tests
  with 127 ignored. Separate runs passed 33 default and 36 native/Blink
  agent and CLI tests, plus 64 harness tests including nine census tests.
  The two reports reproduced byte for byte with Python hash seeds 13
  and 47. This was host-only analysis of existing runs.

* [H12 host verification](h12.md#host-verification) passed 272 workspace
  tests with 127 ignored. Separate checks passed 33 default
  and 36 native/Blink Rust tests, 55 harness tests and 32 decision
  tests. The packaged adapters passed 19 tests with Harbor installed,
  including the three skipped in the decision environment.
* The [single-slot demo](h12.md#end-to-end-demo) produced the same
  checked diff on HTTP and native without Blink. The status question
  left all work counters unchanged. Prompt trajectories diverged.

* H10 passed 30 default and 31 native/Blink Rust tests across agent and
  CLI, plus 44 Python tests. The [XTX controls](h10.json) matched the
  previous bug-fix snapshots in all three modes. Serial and paired
  outputs matched on each task. The single agent finished first on both
  tasks. [Commands and failures](results.md#h10-reproduction).
* Formatting, line limits, targeted Clippy and Ruff passed. All 20 H10
  GPU diagnostics were empty and automatic clocks were restored.

* H09 on the local XTX matched all sampled logits bit for bit and reproduced
  tokens and drafts after restoring both full and wrapped KV caches. Fresh
  processes reused 3,862 and 31,863 tokens. Damaged, missing or incompatible
  state replayed successfully. Both [measurements](h09.json) and
  [commands](results.md#h09-reproduction) are separate from the frozen
  H00 report. All GPU diagnostic logs were empty and clocks returned to auto.
* Default agent and CLI tests passed 29. With native and Blink, the agent,
  CLI and server passed 129 with one ignored. Engine unit tests passed 64
  with 12 ignored, including the snapshot test run separately on the GPU.
  Python discovery passed 35. Formatting, line limits, targeted Clippy and
  Ruff checks passed.

* H07 passed 27 Rust tests in each build and 34 Python tests, including
  27 CLI process tests. On the local XTX all 28 manual controls matched.
  H06 answered `UNKNOWN` and H07 answered `MAPLE-472` at both lengths.
  After five automatic reductions H07 also recovered the corrected
  color and passed 30 controls. H06 stopped early in both automatic
  cases. All 19 completed pairs matched. See the
  [results and cache measurements](results.md#h07-reversible-context-compaction).

* H06 follow-up on the harness branch after `936246a` passed 23 Rust
  tests in each of two builds and 26 Python tests, including 19 CLI
  process tests. [Commands and scope](results.md#h06-recovery-and-retention).
* Full workspace run passed 247 with 126 ignored. The subsequent optional
  feature tests passed 14 including the updated role budget and Git test.
  All nine process tests, 16 decision tests and 18 multiagent tests passed.
* The same external development task resolved across clients. The
  separate native pair produced one shadow proposal and no override.
  Each grade had 40 tests and zero regressions. The later
  [public coding comparison](results.md#public-coding-comparison) completed
  20 pairs across HumanEval and sanitized MBPP. Blind scoring still
  requires the independent operator.
* Output hashes matched on all local server comparisons. The strict timing
  gate failed. The repeated long-prompt median was 1.57% below reference.
  No defaults were promoted. All 32 GPU diagnostic logs were empty.
* Controller validation was inconclusive. The diagnostic bundle is
  `runs/decision/harness/diagnostic`. Keep it local and outside release builds.

See [the measurements, failed experiments and exact commands](results.md).
