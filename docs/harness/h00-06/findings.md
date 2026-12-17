# Findings · state A

[Step 16 follow-up](step16-followup.md) covers the transcript cursor, workspace verification, Side controls and fresh XTX measurements.

Steps 02 and 03 of the [work list](../../../todo/2026-12-16-h00.md), 2026-12-16, revision `e57b2b8`.
Appendix A describes public `85d0351`. Every place it names was looked up again here by symbol.

**Evidence** is `read` (visible in the code), `run` (reproduced here), `record` (an earlier report
in this repository) or `CI`. The finding describes state A. [Fixed so far](#fixed): F06, F10, F12, F23,
F01 to F05, F07 to F09, F19, F20, F24 to F30, F33 to F39 and F41 to F48. T01 to T23 have run
([side effects](side-effects.md), [user work](user-work.md), [session store](session-store.md),
[processes](processes.md), [queue](queue.md), [status](status.md)).
[T24](t24.md) has partial coverage.
F01, F02, F04 to F13, F16 and F19 to F48 are backed by something executed for H00, the
rest by reading or earlier records. F24 and F25 were found in step 05, F26 to F28 in step 06, F29 to F32 in step 07,
F33 to F36 in step 08, F37 to F39 in step 10 and F40 to F41 in step 11.
F42 to F46 were found at [checkpoint 2](checkpoint2.md) on the later branch.
All fixes through checkpoint 2 are in both local branches, `feat/h00-harness`
and `harness`. F47 was found and fixed in [step 12](pruning.md) on `feat/h00-harness` only. F48 follows in the [step 11 retest](step11-followup.md) on the same branch. No public push.

## Step 16 test failures

These are test issues found after A. [Reproductions and fixes](step16.md#regressions-found-in-the-measurement-tools)
and [initial failures](../../../bench/results/H00-20261216/step16/earlier-failures.jsonl)
are separate from the product findings below.

| ID | Priority | Reproduction and effect | Resolution and scope |
|---|---|---|---|
| F49 | P2 | `c9315ca` · Observer can change a simulated token count in `h00_golden.session` when a check takes 100 ms. False golden mismatch | Fixed in `6c44e27`. `test_h00_golden.py` and 30 observer checks. Duration width fixed only for simulated rendering |
| F50 | P1 | `a59d184` · `cargo test --release -p cli --test agent retain_corrections_and_reject_bad_objects` stops before injecting damage because the state is packed | Fixed in `ec6da88`. T12 and Q-T05. Corrupt the selected projection under the original key |
| F51 | P2 | `7aebc73` · `h00_run.py CLI --only outage` can time out on close after the last text and before turn completion | Fixed in `89891eb`. T16–17. Require the completion notice before Ctrl+D. The exit deadline is unchanged |

## Places named in appendix A

| ID | Prio | Finding in A | Symbol and line | Evidence | Step, test |
|---|---|---|---|---|---|
| F01 | P1 | **A confirmed, wider than described.** With 32 waiting entries the limit is checked before local commands, so `/queue` cannot open. The same check blocks `/tools`, `/history`, `/status`, `/context` and the function keys that use them. It also runs before `submit_live`, so a typed `/stop`, `/steer` or `/btw` is refused. Esc and Ctrl+C still stop. With the queue panel open, `send` reports "Queue full" at any length. An approved review is pushed past the limit on purpose | `Ui::submit` `agent/src/ui/input.rs:52`, `Ui::send` `:144`, live path `:70`, review `:247` | run in a PTY with scripted replies and on the XTX, review by inspection | **Fixed** in [09](queue.md) · T19, Q-T04 |
| F02 | P1 | **B confirmed.** `git::watch` samples every 5 s while the terminal is open. It starts before the first frame and ignores a hidden Git field. Trusted projects add a full `git diff` each time. Without an HTTP server a connection is tried every 2 s without backoff, limited to 3 s per attempt | `git::watch` `ui/git.rs:63`, `session_loop` `ui.rs:238` and `:250-276`, `Engine::refresh` `control.rs` | run: 249 Git starts and 309 connections in 10 min, at most 3.2 s of CPU | **Fixed** in 08 · T16, T22 |
| F03 | P1 | **C confirmed.** `/clear` empties the active context and says what it keeps, without a path or size. `storage` lists bytes per file and one total for reclaimable bytes. It has no sums for protected or used data. Retained text, WAL and attachments appear only as file kinds | `chat_actions.rs:101`, `Inventory::record` `storage.rs` | read | **Fixed** in 07 · T11, T12 |
| F04 | P1 | **D confirmed.** The first write raises older databases to version 4 without a notice. No code creates a backup. Read-only commands keep the version, **but they can write**: `status` in a session directory without a database left an empty `history.sqlite` and failed with "no such table: active" | `Store::open` `session.rs:207-242` | read, the empty file by run | **Fixed**, empty file in 05, upgrade and copy in 07 · T12, Q-T05 |
| F06 | P1 | **E confirmed.** Two contracts share the name. Agent `--offline` allows direct status outside Git workspaces only. Server `--offline` allows inference on a numeric loopback address. The agent error names the server option, `help.txt` has half a line | `agent/src/lib.rs:239`, `startup.rs:57` | run | **Fixed** in 05 · T04 |
| F07 | P1 | **E confirmed.** `/health` is 200 while the model is not loaded, with `loaded` and `pending` in the body. The terminal connects through `/v1/models` and reads `/health` only for sleep and wake. A successful connection says nothing about readiness | `api/health.rs:5`, `control.rs:242` | run | **Fixed** in [10](status.md) · T17 |
| F08 | P1 | **E confirmed.** A turn closed with `--close-turns` ends the process with 0. Only `data.status.ending` shows `blocked` or `budget` | `agent/src/lib.rs:341-396` | run | **Fixed** in [10](status.md) · T21 |
| F09 | P1 | **F confirmed, documented behavior.** The host cache limit is no total RAM limit. Without `--idle-unload` the model stays loaded. A refused load names the missing memory, but not who holds it or how to release it | `args::wait_seconds` `args.rs:208`, `startup.rs:154` | run: 100 load cycles without growth | Measured in 08 · T22. Message **fixed** in [10](status.md) |
| F10 | P1 | **F confirmed.** `AMD_ENGINE_TEST_TOKEN_LOG` is compiled into every server. It writes reversible token IDs as soon as `--round-log` is also set. An inherited variable is enough, `--print-config` does not show it. The file has default permissions and no size limit | `write_rounds` `rounds.rs:57-69` | run with the model: 66 bytes for one answer, mode 0644 | **Fixed** in 05 · T08. Growth of the round log in 08 |
| F11 | P1 | **G updated.** H12 blocked. H16 16 of 20 against 19. H17 95/490 → 102/507, in the recheck 101/504. H18 11.71 → 12.71 requests. H19 25.18, 28.95 and 43.68 % outside the model at 4K, 64.46 % for 20,000 files in the later historical run, against 10 %. [Recheck](regressions.md) on the XTX reached 65.25 % and 67.29 % for 20,000 files | [Progress](../progress.md), `TODO.md` | archive and XTX | 11, 15, 29 |

## New in this step

| ID | Prio | Finding in A | Symbol and line | Evidence | Step, test |
|---|---|---|---|---|---|
| F05 | P1 | **H20 changed the session format without a new version.** `book` became a shared object, `user_version` stays 4. A version 4 build from before H20 (`15c0d39`) accepts the database. With five pins (`book` above 512 bytes) `status` still worked, the next `pin` stopped with "unexpected shared field". With one pin it read the session, and its own `pin` removed `book`: pin IDs, revisions and handled events were gone, both pin texts stayed. H20 was off in all runs. State A still read the large session afterwards | `FIELDS` `session/parts.rs:7`, `State::migrate_pins` `session/pins.rs` | run | **Fixed** in 07 · T12, Q-T05 |
| F12 | P1 | **CI is red for exactly this state.** One unit test sets a wait of zero and expects a timeout. The encoder thread can answer first. The failed step also skipped storage, PTY, H20, routing, multi-agent and soak checks, so none of them ran in CI for state A. Production is unaffected | `modes_budgets_exact_names_and_fallbacks` `routing/src/select.rs:211`, `Worker::ask` `routing/src/vector.rs` | CI, run: 1 of 400 on one core, 0 of 400 on two and on all cores | **Fixed** in `7de5d83` |
| F13 | P1 | CI never builds `native`, `blink`, `server/transfer-profile`, `moe-trace` or `qsa-trace`. All are free of clippy warnings today | `.github/workflows/ci.yml` | run: eight combinations | 16 · Q-T01 |
| F14 | P2 | CI starts on pushes to `main` and `master` and on pull requests. `harness` is covered only while its pull request is open | `.github/workflows/ci.yml` | read | 16 |
| F15 | P2 | Test programs CI does not run: `tools/harness/test_{census,decode,h12,h14,h15,h15_environment,h16,h17,h18,h19,quality}.py`, `test_cli.py` outside retention, `tools/decision/tests`, `tools/rdna3/test_matrix.py`, `tools/test_{long_quality,lq2,lq3,lq4,needle}.py`. Which of them need files outside Git is open | `.github/workflows/ci.yml` | read | 03, 16 |
| F16 | P1 | Parity tests return early when the model, `refs/` or `tensor-dump` is missing and count as passed. **At least 42 of 368** do so in a clone without them, which is also the situation in CI. With the inputs 41 of them run and pass | Among others `gguf/tests/real_model.rs:34`, `reference/tests/parity.rs:172`, `tokenizer/tests/vs_llama.rs:97` | run ([baseline](baseline.md#existing-tests)) | Counted by `h00_suite.py` since 03. CI in 16 |
| F17 | P1 | The evidence for E37–E56 comes largely from `cli/h20-demo`. The default build has no typed actions, no branch for a failed step, no bound commit or remote. `Plan` knows "after success" only. A saved step is free text that Main carries out with its normal tools | `live/plan.rs`, `live/demo.rs`, [H20 notes](../h20.md#append-integration) | read, record | Named in 11 · T24. Built as [H20e](../../../todo/2026-12-16-h20.md) after state B |
| F18 | P1 | The live driver passes `merge_target = false` to the router. Every free sentence with "push" or "release" ends in a question. The 60 context pairs test a value the product never sets | `Driver::receive` `live/delivery.rs`, `router::route` | read | Named in 11. Built as [H20c](../../../todo/2026-12-16-h20.md) |
| F19 | P2 | Malformed margins are accepted silently. `--margins 0.5,x,1` starts with `[0.5, 1.0]`. Three values with the default depth turn margins off without a message. `--call-margins` filters the same way | `startup.rs:126` and `:249` | run with `--print-config` | **Fixed** in [10](status.md) · T23 |
| F20 | P2 | Three places collect the output of a child process without a limit while reading: document parser (checked against 8 MiB afterwards), `git ls-files` and `diff`. Project checks do have a limit | `media.rs:9`, `workspace.rs:199` and `:375` | run: 61 MiB at most for a PDF, and the terminal stood still meanwhile | PDF **fixed** in 08 · T13. The other two are bounded by what they read |
| F21 | P2 | 48 environment switches change engine behavior, 12 the server. `--print-config` shows only some of them, without the source of a value | `scope-a.json`, `environment` | run for prefill overrides | Common sources in [10](status.md) · T23. Inventory in 13 · Q04 |
| F22 | P1 | **With the Q8 cache the last bits of a result depend on how the prompt is cut into chunks and on which attention path reads it.** Short contexts pair two queries in one tile, the ring path at 262,144 does not. Two gates compare exactly that and fail: `tier::shallow_equals_ring` at step 6000 and `prefill_pad` on Q8. No damage to the cache was seen. A cached and a cold run of one text can still differ, which matters for H20 comparisons and greedy tool calls. The existing opt-in `engine/causal-prefill` passes both gates. It stayed off on 12 December because it changed 15 of 15 sampled texts | `Pair` `engine/src/decode/prefill/pair.rs`, first failing commit `8e1e011` | run: the ring gate failed 5 of 5, passes with `PF_ATTN_PAIR=0` and with `causal-prefill` | Decision in 13 or 14, with the KL gate · Q-T08 |
| F23 | P2 | **A confirmed unload still held the control permit for a moment.** The worker sent the confirmation first and dropped the command afterwards. A `/resume` in between was refused with 503 "request queue full". Found while looking for tests like F12: the HTTP test for sleep failed in 143 of 8,000 runs under load, so CI could have turned red again. Over a real connection it never showed in 45,000 cycles | `run_loop` `server/src/engine_worker.rs:98` and `:120` | run: a test of the real worker loop failed in 142 of 180 runs | **Fixed** in `122cfd1` · T17 |
| F24 | **P0** | **Opening a project could start a program from its `.git/config`, without trust.** The agent lists files with `git ls-files`. If an object is missing in a partial clone, Git fetches it by itself, and the remote can be a command (`ext::`). A sparse index with a missing directory is enough. In a trusted partial clone the count of changed lines also contacted the real remote, every 5 s while the terminal was open. Needs a prepared `.git` directory, which `git clone` does not copy but an archive does | `Objects::scan` `workspace.rs:199`, `query` `ui/git.rs:5` | run: program started by `agent run`, 60 connection attempts in 8 s, all refused by the observer | **Fixed** in 05 · T04, T07 |
| F25 | P2 | A release bundle contains the home directory of the machine that built it, and with it the login name. The program also searches that directory for a model on every other machine. `pack-xtx.sh` remaps the paths of the compiler, but not `env!("CARGO_MANIFEST_DIR")` | `model_dirs` `gguf/src/locate.rs:33` | run: found in the bundle of 2026-12-15 | [Fixed in 30](../h00-5/step30.md#new-local-evidence), new XTX packages only |
| F26 | **P0** | **`agent apply` overwrote work of another program and reported success.** It compared the hash of the file and renamed its version over it afterwards. Whatever was saved, deleted or linked in between was gone, also the result of a second session. An editor that held the file open wrote into a file without a name. The guide asked users to avoid concurrent editors | `Objects::apply` `workspace.rs:316` | run: seven ways, each with the second program held at the rename | **Fixed** in 06 · T10 |
| F27 | P1 | Apply replaced the file with a new one that had only the mode of the old. Access list, extended attributes and a different group were lost | The same | run for access list and attributes, read for the group | **Fixed** in 06 · T09 |
| F28 | P1 | A killed apply left `.amd-agent-PID` in the project for good. Killed after the replacement, it could never be completed: each further apply reported a conflict with its own result. Most errors named neither the file nor whether it was written | The same, `Store::apply` `session/revisions.rs` | run: a kill at each step, five failing calls | **Fixed** in 06 · T10 |
| F29 | **P0** | **A damaged session was replaced by an empty one, and a read command deleted data.** With `history.sqlite` missing or empty, the next write created a new session and reported success. Earlier pins and turns were out of reach, and the next `gc --apply` deleted their objects. `status` removed a WAL beside an empty database, because SQLite does that when it opens the file | `Store::open` `session.rs:207-242` | run: `pin`, `gc` and `status` on eight kinds of damage | **Fixed** in 07 · T12 |
| F30 | P2 | `/sessions` left out a session it could not read and left `-wal` and `-shm` files in closed ones. Storage errors such as "No space left on device" named no place | `Store::sessions` `session/interactive.rs`, `Store::save` | run | **Fixed** in 07 · T12 |
| F31 | P2 | Each save reads and hashes every stored message again, so a turn gets slower with the length of the session: 36 ms per turn after 1,000 turns. Compaction bounds it in practice | `parts::list` `session/parts.rs:12` | run | 15, with the H19 times |
| F32 | P2 | On ext4 each small object occupies 8 KiB, one block for the content and one for the ownership mark in an extended attribute. 1,000 short turns have 6.7 MB of data and occupy 68 MB. `storage` shows both numbers since 07 | `artifact::mark` `artifact/src/lib.rs` | run | 15, with F31 |
| F33 | P1 | **A passing test run was reported as not passed.** Of each stream of a check only the first 512 KiB were kept. Python writes its verdict last, so with more output `valid` and `passed` were false, and the excerpt for the model came from the middle. Nothing said that output was missing | `output` `check.rs:46` | run: 2 MB on stderr | **Fixed** in 08 · T13 |
| F34 | P1 | **SIGTERM, SIGHUP or a closed window during a check blocked the session.** The check was dead, but stayed an "unresolved effect", and every further command refused until `/restore last`. Waiting entries vanished. At the prompt of `agent chat` Ctrl+C had no effect after the first turn | `Job::run` `runtime.rs:50`, `ui::run` `ui.rs`, `Lines::next` `experiments/draft.rs` | run: each signal in each phase | **Fixed** in 08 · T14 |
| F35 | P2 | **A hanging Git filter of a trusted project left two processes behind every 7 s** while the terminal was open. Only Git was killed. The branch was not shown any more either | `query` `ui/git.rs:5` | run: 14 processes after 35 s | **Fixed** in 08 · T14, T22 |
| F36 | P1 | **The server ended with 101 when its log could not be written**, on a full disk or behind a pipe whose reader has gone. The macros of the standard library panic. The client did the same with its output, as in `agent status \| head -1` | `eprintln!` and `println!` in `server`, `engine`, `gpu`, `gguf`, `agent`, `cli` | run: `/dev/full` and a closed pipe | **Fixed** in 08 · T13 |
| F37 | P2 | With combining marks in ASCII mode the cursor disappeared on a 6 × 2 terminal | `ui/render.rs` | PTY resize and paste | **Fixed** in [10](status.md) · T20 |
| F38 | P1 | An empty commit left a green check current because the symbolic HEAD still named the same branch | `session/evidence.rs` | local Git fixture with a passing check | **Fixed** in [10](status.md) · T21 |
| F39 | P2 | Unknown hidden fields and repeated session options passed silently. Engine status dropped the previous preview | `ui/preferences.rs`, `control.rs`, `lib.rs` | PTY, CLI and captured request | **Fixed** in [10](status.md) · T23 |
| F40 | P2 | H19 logical writes exceed twice the added bytes in all nine cells for both A and the candidate. At 4K and 20,000 files both also exceed the 2% clock reconciliation limit in both orders | `h19_report.py`, [runs](regressions.md#h19-on-the-rx-7900-xtx) | XTX | 15, 29 |
| F41 | P2 | Cancellation observer parsed an incomplete line in the worker log and aborted the 128K stress run | `h20_stress.py`, `test_h20_stress.py` | host and XTX | **Fixed** in [11](regressions.md) · T24 |
| F42 | **P0** | Live STOP was refused on a failed SQLite insert. A tool started and the queued job ran after cancellation | `live.rs`, `live/plan.rs`, `runtime.rs` | held HTTP and SQLite trigger | **Fixed** in `846fedc` · T15, E08 |
| F43 | **P0** | Without exchange or lease support, apply could lose an editor save and report success. Directory lock errors were ignored | `workspace/apply.rs`, `artifact/src/lib.rs` | concurrent editor, injected errors | **Fixed** in `3e3285a` · T10 |
| F44 | **P0** | The named draft fallback deleted a pre-existing .part file based solely on its name | `Place::draft` | refused nameless creation | **Fixed** in `3e3285a` · T10 |
| F45 | P2 | Intermittent writer conflict during apply recovery in parallel agent tests | `workspace/apply.rs::version` | 5 in 100 programs | **Fixed** in `3e3285a` · T10 |
| F46 | P2 | Offline help omitted the loopback address. Store fixtures parsed human status and passed the session twice | `help.txt`, `h00_store_*.py` | observer and PTY | **Fixed** in `846fedc` · T04, T11, T12 |
| F47 | P2 | Default and Blink builds declared a direct Tower dependency used only by native dispatch and the in-process test router. Unused arguments and lint exceptions made ownership harder to see. No observed change to user output | `agent/Cargo.toml`, `backend.rs`, [deletion log](pruning.md) | Depth-one Cargo graph on `7f753db` and forced lint checks | **Fixed** in `942f911` through `cf14a66` · Q03, Q-T01, Q-T10 |
| F48 | P2 | An oversized explicit Side output reserve silently shrank to the remaining context | `api/prepare.rs::chat_params` | HTTP regression and XTX boundary sweep | **Fixed** in `76b6c1a` · E14 |

## Update at B

The [restricted review](acceptance-b.md) keeps the original findings above
as historical evidence. F31 still exceeds 1.5× despite transient cursor reuse.
F32 now uses about 35.2 MB for the short workload. The packed estimate
requires a migration review in step 21. F40 meets the logical write limit
in all nine H19 pairs. Clock reconciliation and F11 timing remain open.
The 7/7 revision and 360/360 pin regressions pass on the final 35B build.
F22 stays opt-in pending the independent quality gate.

## Step 15 follow-up

[Format 6 and repeat measurements](step15.md) close F32 on both ext4
workloads. F31 still exceeds 1.5× despite the reduction in absolute latency.
The nine paired H19 cells meet the logical write limit and reconcile clocks
within 2%. F11 remains open for all three 4K time budgets.

## Step 30 review

[Current priorities and next checks](../h00-5/step30.md#priority-and-next-checks)
supersede the historical release status above. F40 meets the write budget
on B and fails in all nine C cells. The [C regressions](../h00-5/step27.md)
include M30 and Q-T10. Both corrections passed in the clean step 30 checkout.
The C tag and published code remain unchanged.

## Fixed

| ID | Change | Test | Before | After |
|---|---|---|---:|---:|
| F12 | Test only. An encoder that never answers replaces a real one with a wait of zero. The answers expected before that no longer depend on 250 ms | `modes_budgets_exact_names_and_fallbacks` | 388 of 12,000 failed | 0 of 48,000 |
| F23 | `Command::unloaded` returns the permit, then confirms. Both places in the worker and the test server use it | `a_confirmed_unload_has_returned_its_permit` | 142 of 180 failed | 0 of 900 |
| F23 | | `sleep_blocks_both_adapters_until_explicit_resume` | 143 of 8,000 failed | 0 of 24,000 |
| F25 | Portable lookup in `gguf::locate::build_checkout`, benchmark output and pack-time scan, local `cfab2d72fd42` | [Q-T10, two policies](../../../bench/results/H00-20261216/step30/cases.jsonl) | 6 of 6 programs in each C bundle leaked a private path | 0 of 6 per new bundle. Ordinary source builds retain discovery |
| F24 | `workspace::git` is the only way the agent calls Git. No lazy fetch and no transport, the second also for Git before 2.44 | `a_project_cannot_start_a_program_through_its_remote`, T04 and T07 in `h00_effects.py` | Program started | Not started, with each barrier alone |
| F10 | `--test-token-log FILE` replaces the variable. Needs `--round-log`, is shown by `--print-config` and at the start, creates the file with mode 0600 | `token_ids_need_the_option_and_stay_private`, T08 with the model | Written because of an inherited variable | Written with the option only |
| F06 | The refusal names its reason. Both helps and the setup guide describe both options. No limit was loosened | T04 | One sentence for every reason | Reason named in 7 of 7 cases |
| F04, part | Reading commands open the database without creating it | T03 | Empty `history.sqlite` left behind | No file |
| F26 | The new version trades places with the current one in one step (`RENAME_EXCHANGE`). What came out is compared, anything unknown goes back. One apply per directory at a time | `apply_keeps_other_versions_and_finishes_interrupted_work`, T10 in `h00_work.py` | Foreign version gone in seven cases | Kept in all, reported as a conflict |
| F27 | Owner, group, access list and attributes are copied before the exchange | T09 | Both lost | Equal |
| F28 | The draft has no name until it is complete. The next apply clears what is left and accepts its own result. Errors say "was not changed" or "was written, but" | T10 | 26 kill points leave a file or a lasting conflict | None |
| F03 | A new session, `/clear`, `storage`, `gc` and the help name the place, the size by kind and what stays. Nothing is deleted that was not deleted before | T11, compared with an own count of blocks | No path, no sums | Both |
| F04 | A checked copy of the database before the upgrade, a notice with source, target and way back, one transaction. Collection keeps the objects of the copy | T12 with four real older clients | No copy, no notice | The client of that time works with the copy |
| F05 | History format 5. Nothing else about the format changed | T12 | Pins dropped silently | Older clients refuse the session |
| F29 | The files are looked at before SQLite opens them. Data without its database is refused | T12, eight kinds of damage | New session, WAL deleted | No file changes |
| F30 | Unreadable sessions are listed as such. Closed databases are read without side files. Errors name the session | T12 | Hidden, files left | Shown, no files |
| F33 | The first and the last 256 KiB of each stream, a line in between and `left_out` in the result | `long_output_keeps_both_ends`, T13 in `h00_run.py` | 10 of 10 long outputs wrong | Right, 1 MiB kept |
| F34 | One place for all signals, `signals.rs`. The turn ends as after Ctrl+C, then the process ends with the same signal. The terminal prints what was not started | T14, 432 repeats | 7 checks fail | None |
| F35 | Git runs in its own process group, which is ended as a whole. Branch and changed lines are asked separately | T14, T22 | 3 left after 20 s | None, branch shown |
| F02 | Longer pauses while nothing changes, up to 60 s for Git and 15 s for a missing server, short again after a key. No Git for a hidden field | `quiet_or_slow_projects_are_asked_less_often`, T22 | 249 starts, 309 connections | 31 and 46 |
| F36 | The crate `stdio` replaces both macros. Lost log lines do not stop anything, lost results are an error with exit code 2 | T13, with the model as well | Exit 101 | Server answers |
| F20 | The parser runs beside the terminal. Reading stops at 8 MiB | T13 | 61 MiB, keys wait 1.6 s | 17 MiB, 3 ms |
| F01 | Local commands stay reachable. All waiting tasks use the same limit. Refused corrections leave the turn running and the draft intact | T19, Q-T04 in [step 09](queue.md) | 13 of 19 fail, also fails on XTX | 19 pass, also passes on XTX |
| F07 | Metadata-only availability in the terminal and doctor | T17 | Only the listing | Seven probe states |
| F08 | Durable turn outcome, separate from proof and exit | T21 | A green check could obscure an interruption | Budget, block, cut, cancel and hard kill distinguished |
| F09 | Local VRAM report, no automated action | T17 on XTX | Shortfall only | Three PIDs, allocations and release hints verified |
| F19 | Validate all margins and option conflicts | T23 | Six bad combinations accepted | All rejected |
| F37 | Wrap the displayed draft | T20 | Cursor clipped | Cursor visible |
| F38 | Bind to resolved Git commit and branch | T21 | Old green | Historical |
| F39 | Reject duplicates and unknown fields, retain confirmation | T23 | Silent override | Explicit error, profile defaults still editable |
| F41 | Read complete log lines and validate cancellation flags | T24 | Partial record raised KeyError | Two observer tests and 100/100 XTX cancellations passed |
| F42 | Revoke dispatch in memory before saving, check the stop in both cancellation loops | `h00_live_safety.stop` | 3 requests and 1 tool | 1 request and 0 tools, even on dual failure |
| F43 | Require the directory lock, lease probe and atomic replacement | `h00_work_guards.fallback_race`, `missing_guard` | Exit 0 and foreign save missing | Exit 2 and foreign save intact |
| F44 | Use exclusive creation without deleting a previous file | `h00_work_guards.foreign_part` | User file deleted | Preserved |
| F45 | Recheck a busy lease for up to 20 ms, require a clean probe before hashing | `apply_keeps_other_versions_and_finishes_interrupted_work` | 5/100 failed | 100/100 passed, open writer still refused |
| F46 | Restore help text, request JSON explicitly and select the PTY session once | T04, T11, T12 | Four failures | All passed |
| F47 | Gate Tower by native or test and remove confirmed unused inputs | `h00_features.py`, fresh workspace, both bundles, 15 frozen sessions | Direct in default, Blink and native | Direct only in native and tests, still transitive via Axum |
| F48 | Reject a Side reserve that cannot fit before admission | `private_side_requires_the_whole_explicit_output_reserve`, `h20_bounds.py --full` | HTTP 200 with 16 requested and 15 free | HTTP 400. Exact fits accepted, Main retained |

All 93 workspace test programs then ran 1,000 times on four cores and 300 times on one core without a model, as in
CI, without a failure. [Counts](../../../bench/results/H00-20261216/f12-repeats.jsonl). Two planted errors, a missing fallback and a
wrong reason, still fail the F12 test. Public CI has not run on these commits: nothing was pushed.

## User reports from appendix A

No download, update or model replacement in the two main binaries: static in step 02, observed in
[step 05](side-effects.md) with changed settings, wrong models and the real model.
The four other reports map to F02 (connection errors and repeats), F03 and F20 (growing output),
T14 and T22 (leftover processes, F34 and F35) and T09 and T10 (lost edits, F26). All of them have run,
see [processes](processes.md).
