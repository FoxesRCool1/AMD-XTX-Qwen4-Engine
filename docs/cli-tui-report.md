# Agent CLI verification · 15 December 2026

**Release decision — BLOCKED for default use.** Keep `agent chat --tui` opt-in. The [operator guide](cli-tui.md) covers the working subset. PASS below applies to the named case and environment. FAIL identifies a missing requirement or a failed attempt. BLOCKED identifies missing external evidence. UNTESTED identifies a path without a test. No separate ZIP or priority matrix was available with the requested Markdown file. The P0 and P1 grouping below is conservative.

## Harness integration

The merge of `2de917d` with `61a8e31` passed 57 Rust tests across `agent` and `cli`. The opt-in 20,000-file repository search fixture passed separately. All 155 harness cases passed with Blink and a local CPU diagnostic. The seven local terminal and extension scripts, formatting, file length and Clippy passed. Clippy covered both the default and native plus Blink configurations.

The merged reader now checks complete-file visibility with `--repo-tools --edit-handles` too. [The H18 regression](../tools/harness/test_h18.py) exercises a cached page, two refused replacements and a successful full read and replacement. The R9700 results below apply to the feature build before integration. No new GPU timings were collected for the merge.

## Edge case fixes after `84061ad`

The CPU release build passed 53 Rust tests across `agent` and `cli`. The harness suite passed all 94 cases with `cli/blink` and a local CPU diagnostic bundle. The default build skipped the two Blink cases. Formatting, file length and Clippy passed, including Clippy with native and Blink features enabled.

The six CLI scripts and [the new regression suite](../tools/cli/regressions.py) each passed five consecutive runs. The tests cover partial and cached reads, omission and archive recovery, checked edits, private commands, late connections, settings review, skills, MCP failures and terminal restoration. The CRLF case applies the emitted patch with Git and compares file bytes. Esc interrupted a standalone check, a model tool call and automatic verification. Each session accepted the next message.

A separate Bubblewrap simulation exposed the loader through `/lib64` while masking its copy under `/usr/lib`. Python discovery and an isolated stdio MCP call passed. The Ubuntu rental lacks Bubblewrap, so the real sandbox tests ran on Arch. Ubuntu and Fedora sandbox execution still need confirmation.

### R9700 regression run

The local release client (SHA-256 `604e7ec81d13c4d290bfa04d6a9ea7f1bbaa9cac4dc46f9d5aa7d8591da7d43f`) used a private SSH tunnel to a dedicated offline worker at `7b7c111` on a cloud Radeon AI PRO R9700. Both Qwen4-35B-A3B UD-IQ4_XS shard hashes from the worker matched the expected SHA-256 values. It used the bundled IQ4_NL table, one slot, 131072 context, q8 KV and draft depth 2. Only synthetic projects and messages were used. RADV 26.0.8 reported a nonconformant implementation, the engine marked the card unverified and the host could not lock the n-gram table. Clock policy was `low`. This was a functional test.

- [Terminal](../tools/cli/hardware.py) passed changing effort, rejecting excess context, real tool calls, cancellation and status.
- [Live regressions](../tools/cli/hardware_regressions.py) passed with seed 11. The model tried to replace an 800-line file after seeing 100 lines. The read reported truncation and the write was rejected. A separate patch passed Python checks and Git reproduced the exact CRLF bytes. Fork, restore, compaction, omission, archive recall and garbage collection succeeded. Esc interrupted a running check and the next turn returned MAPLE without a restore.
- [Reviewed workflow](../tools/cli/workflow.py) passed with seed 12, including a four-role fix, five ordinary follow-ups, independent status during generation, undo, restore and cancellation. The tests and Git commands ran on the client.
- On the first run, the client sent the right skill on both `/review` requests but the model quoted an earlier answer. The revised instruction says that the current turn’s skill supersedes previous references. A repeat with release SHA-256 `92995d906bb37b80eb221d6ada71a23c71a5f914ec8dba34973fb8ef599bbef2` returned the expected three distinct values for `/run`, `/plan` and `/review`. A model proposal reached review without changing the engine revision. With thinking set to 2048, `/btw` returned 323 for 17 × 19 within its 1024-token limit.
- On the revised client, 20 alternating plain and TUI pairs matched on output SHA-256, prompt tokens, generated tokens, cache hits, draft tokens and accepted drafts. The diagnostic median decode loss was 0.06% with a 95% bootstrap interval of −0.20% to +0.43%. This meets the script’s 1% upper-bound check for this run. Individual timings varied widely. This run supports no performance comparison with the local XTX.

The final client also repeated the terminal, live regression and reviewed workflow tests successfully. To repeat the live regression, first reserve an isolated loopback worker following the [GPU protocol](../bench/PROTOCOL.md). Run `python3 -B tools/cli/hardware_regressions.py --port "$PORT"` with the release CLI, Git and working Bubblewrap on the client. This is a real-model test. For deterministic coverage use [regressions.py](../tools/cli/regressions.py) and [extensions.py](../tools/cli/extensions.py).

### Native R9700 checkpoint and sleep

After stopping the dedicated HTTP worker and confirming idle VRAM, the approved stripped native build (SHA-256 `cd66c54ebed6ce3f0b20331f3229ded2adc497a934dea9c8a52708b6ad7d4bfd`) ran directly on the same rental. It used a disposable project and session with `--backend native --checkpoint --close-turns --rounds 1 --effort off --seed 11 --per-call 512 --tokens 2048 --seconds 600 --spec 2 --ctx 131072 --kv q8 --seqs 1`.

- A real tool call exhausted the one-round limit. The event log showed a 647-token work prompt saving 74,401,252 bytes and a 117-token closing prompt with no checkpoint operation. The `native.ckpt` header held 646 tokens, the expected work prefix.
- After `/snapshot`, `/sleep` reported asleep with no pending work. VRAM fell from 22,651,047,936 bytes to its baseline of 59,916,288 bytes. The checkpoint SHA-256 stayed unchanged. `/wake` enabled the next request, which restored all 646 tokens, answered MAPLE and saved the next prefix.
- A fresh process in the same session loaded 954 prefix tokens from the 955-token follow-up and also answered MAPLE. Both native processes released their buffers. The temporary binary, session and run directory were removed. Final VRAM matched the starting level and the existing shared service stayed unloaded.

## Parallel development verification

These CPU-only tests used the sources committed as `7e6ddd6` without native worker features. The [adapter contract](cli-backend-contract.md) and [handoff](cli-integration-pending.md) describe what is available and give the commands to reproduce these checks. No cloud worker or local GPU was used in this phase.

| Case | Status | Evidence |
| --- | --- | --- |
| Source boundaries | PASS | Compared with `e0fff6c`. No net server, engine, GPU, decision, Swarm scheduler, cache or reduction changes. Shared agent integration remains listed in the handoff. |
| CPU release tests | PASS | 46 Rust tests across agent and CLI targets. Format, file length, Clippy on both packages with all targets and warnings denied, and diff checks passed. |
| Harness regressions | PASS | `python3 -B -m unittest discover -s tools/harness` ran 94 cases. 92 passed and two skipped. The shadow fallback case passed separately with `--features cli/blink` and a private loopback fixture. |
| Real Blink diagnostic | UNTESTED | The remaining skipped case needs an external `HARNESS_DIAGNOSTIC` bundle. No model or diagnostic download. |
| Replay and events | PASS | `controls.py` checked session controls, undo, ordered events and repeatable recorded text and usage. Rust tests exercised missing replies, non-monotonic clocks and a truncated stream. |
| Terminal | PASS | `terminal.py`, `dashboards.py`, `interactive.py` and a private tmux fixture exercised fallback, F2–F7, all five tabs, command search, displayed metrics, restored drafts, editor success and failure, queue changes, status during streaming, cancellation and shell restoration. |
| Control and extension fixtures | PASS | Local HTTP and isolated stdio cases passed. A template-only worker produced null readback. Missing advertised readback and a capacity mismatch left the previous setting intact. A matching fixture reported verified effort. |
| CPU responsiveness | PASS | `python3 -B tools/cli/measure.py --idle 0` used 300 and 600 scheduled chunks/s. For 200 inputs at each rate p95 was 17.26 and 16.78 ms. For 100 F5 opens p95 was 18.91 and 18.37 ms. Cold opens took 17.97 and 17.22 ms. These are PTY timings. This run skipped the idle measurement. |
| Current worker integration | BLOCKED | No production option readback contract, per-slot telemetry, scheduler lifecycle controls or current-client GPU measurements. Keep the TUI opt-in. |

## Earlier verification at client 01f04c7

The remaining sections record earlier experiments. Their server and hardware results apply only to the revisions identified below. The experimental server change was removed in `40e5766`. The current branch contains only the optional preview client.

### Provenance and environment

- U00 PASS. Started from local `harness` at `2eeb5392587602dbf7b06df911b57c7b05a6cfd9`. Created `feat/harness-cli-tui` with a separate Git worktree. Resource integrity was already merged. The checked patch and five reviewed new agent source files form effective baseline `e0fff6c8901103ad39f82e01012575d4904a2ed4`. Check with `git diff --stat 2eeb539..e0fff6c` and `git worktree list`.
- The original checkout advanced independently to `60aed06` with further open edits. Its branch, worktree diff and untracked checksums differ from the initial capture. The index was empty of staged changes at both observations. No rebase, merge, checkout, cleanup or push was applied to that tree. Newer RDNA3 and open harness work are outside these results.
- Client code under test was `01f04c73ab61b5e7e6d78cf6bafad1bf0dbfa0d9`. Release build with native and Blink support, SHA-256 `b632489be94b4fe5dc8e061dfe1eb2b17e7751a1ae144dc6a99194f4020658b8`. Arch Linux 7.3.6-arch1-2, Ryzen 9 7950X, Rust 1.99.1, Linux PTYs and a private tmux 3.8 server. Default and limited-host probes used the same binary. A one-core affinity limit simulates reduced parallelism only.
- GPU tests used the requested cloud Radeon AI PRO R9700, GFX1201, 31.9 GiB, Ubuntu Linux 7.0.0-48-generic, Mesa RADV 26.0.8, CPU quota 8.9 cores, no cgroup memory ceiling reported. The driver reports a nonconformant test implementation and the engine flags this card as unverified. The server warned about host memory locking. No energy or power claims. No XTX measurement in this run.
- Automatic approval review rejected uploading a local executable because it could disclose private project code. No executable or source was sent. The existing remote server `7b7c1112c46b` ran on a dedicated loopback port. A private SSH forward carried synthetic test prompts and tool results only. The client, session database, sandbox and Python tests ran on Arch. The remote server SHA-256 was `a386ef1932373e0303e26304ad1e520b64b37a0ab37c8ab5be20bb62d7de075d`. The remote worker used the existing verified Qwen4-35B-A3B UD-IQ4_XS pair, bundled IQ4_NL n-grams, one slot, 131072 context, q8 KV, depth 2, offline mode and 180 s idle unload. No model or dataset download.
- Baseline PASS. Cargo metadata, both help outputs, a plain replay, host logs and hardware transcripts remain local under ignored `target/log`. The original client test suite ran 45 tests with two skips. The cloud baseline answered READY, used list_files and read_range to find MAPLE, then returned status at unchanged head 19. Disconnect and resume had process coverage. A physical pre-change terminal interruption was UNTESTED. The baseline client SHA-256 starts with `94ddcef45e21`.

### Architecture and inherited gates

`crates/cli` dispatches into `agent`. Chat, plain mode and JSON share `Chat::execute`, `Job`, the policy and the SQLite store. A bounded Tokio channel feeds the terminal or JSON event adapters. The server owns template validation, scheduling, GPU allocation and checkpoints. The terminal does no allocation planning. Read-only inspection uses the existing index and rechecks positive proof against artifacts, branch and files.

Crossterm 0.29 (MIT, Rust 1.63) provides terminal I/O. Unicode segmentation 1.14 (Rust 1.85), Unicode width 0.2.3 (1.66) and futures-util 0.3.34 (1.71) allow MIT or Apache 2.0. The poll reader retains simultaneous resize and key readiness. The renderer wraps a bounded log, paints dirty frames at a 17 ms minimum interval and sleeps otherwise. Ratatui, Nucleo and Syntect were deferred in favor of a small viewport, substring filters and plain code text. Full highlighting and fuzzy search remain open.

These are capabilities inherited from the [harness inventory](harness/progress.md). PASS here means the component exists with the listed existing evidence. It does not certify fresh hardware parity for every historical workload.

| Case | Status | Evidence and next check |
| --- | --- | --- |
| H01 | PASS | Agent entry and HTTP, replay, native adapters. Run B and C below. |
| H02 | PASS | SSE and whole replies, truncation, cancellation and decoding. Run A and G. |
| H03 | PASS | Filtered object snapshot, isolated edit and sandbox policies. Run C and H. |
| H04 | PASS | Tool groups, interrupted writer and restart tests. Run H. |
| H05 | PASS | Direct status and new check routes, stale proof and five later turns. Run H and W. |
| H06 | PASS | SQLite revisions, branching, history and collection. Run H. |
| H07 | PASS | Tokenized compaction, archives, rollback and recall. Run H and W. |
| H08 | PASS | Bounded documents and image path. Run H and A. New live vision use is UNTESTED. |
| H09 | PASS | Existing native checkpoint and prefix reuse paths. Run A. New hardware restart parity is UNTESTED. |
| H10 | PASS | Four-role workflow and veto. Run H and W. |
| H11 | BLOCKED | Shadow mode only. Prior [controller comparison](harness/h11.md) was inconclusive. Run H for available host cases. |
| H12 | BLOCKED | Independent isolation, holdouts and candidate selection remain external. Follow [H12](harness/h12.md). No training or new quality score. |

### Earlier reproduction commands

Run at repository root with the toolchain and dependencies already installed. Leave off `--offline` on Cargo commands if provisioning a separate build environment. The PTY, loopback and sandbox probes require ordinary Linux terminal, socket and user namespace access.

```bash
# A
cargo fmt --all --check
tools/lint-lines.sh
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo clippy -p cli -p agent --all-targets --features cli/native,cli/blink --locked --offline -- -D warnings
cargo test --workspace --release --locked --offline
cargo test -p agent -p cli -p server --release --locked --offline --features cli/native,cli/blink
git diff --check e0fff6c
# B
cargo build --release --locked --offline -p cli --features native,blink
export HARNESS_CLI="$PWD/target/release/amd-engine"
"$HARNESS_CLI" agent --help
# C
python3 -B tools/cli/controls.py
# T
python3 -B tools/cli/terminal.py
python3 -B tools/cli/interactive.py
taskset -c 0 prlimit --as=268435456 -- python3 -B tools/cli/terminal.py
python3 -B tools/cli/tmux_check.py
# M
python3 -B tools/cli/extensions.py
# H
python3 -B -m unittest discover -s tools/harness
# P
python3 -B tools/cli/measure.py
```

Set `TMUX_BIN` to an absolute path if tmux is outside PATH. The test here used the extracted Arch package. CI runs C, both standard PTY scripts and M. Its stdio case reports BLOCKED if Bubblewrap cannot create a private user namespace. Both transports ran locally. No CI workflow was dispatched.

For G, W and D use an already supervised private worker after the [local checks](../bench/PROTOCOL.md). The scripts never launch, unload or stop a worker. Supply the actual loopback port. D uses the same server and executable for opposing sides of each pair. The fixed prompt and all sampling overrides are in [hardware.py](../tools/cli/hardware.py). W runs a disposable Python project with 8192 tokens, 32 rounds, 180 seconds and effort off.

```bash
PORT=8090
# G
python3 -B tools/cli/hardware.py --port "$PORT"
# D
python3 -B tools/cli/hardware.py --port "$PORT" --pairs 20
# W
python3 -B tools/cli/workflow.py --port "$PORT" --seed 12
python3 -B tools/cli/workflow.py --port "$PORT" --seed 11
```

### Earlier P0 checks

| Case | Status | Evidence and next check |
| --- | --- | --- |
| U00 host limits | PASS | T ran at full CPU affinity and under one CPU with 256 MiB virtual memory. G and W used one slot. |
| U01 chat and fallback | PASS | T checked real PTY startup, replay and streamed reply display, no escape or status decoration on pipes, restored termios and JSON. C checked schema, ordering, errors and private reasoning exclusion. |
| U01 event isolation | PASS | A rejected duplicates, wrong session, revision and branch, and marked a gap for resync. Text is backpressured. The UI retains at most 20000 lines or 8 MiB and 32 tool entries. |
| U02 editing | PASS | T exercised Unicode, paste, F5, numeric edit and Esc preserving draft, copy mode, 120×40, 80×24, 60×20, 10×3 and shell return. A covered grapheme edits, modal cancellation and resized anchors. T also tested a failed editor, key remapping, status during an active stream and queue reorder, delete and edit. One test incorrectly synchronized on a draft still visible behind a dialog. After waiting for the transcript to return, 15 consecutive standard PTY runs passed. Five queue and editor repetitions passed. |
| U02 resize issue | FAIL | An early reader lost a key during SIGWINCH. The level-triggered reader replaced it. P passed the reruns below. |
| U03 timing | PASS | A separates 494 tokens in 2 s from 220 rounds and 4.3 s wall time. Results are 247 tok/s, 110 rounds/s and 114.88 end-to-end tok/s. No rate when usage and prediction counts disagree. |
| U04 control integrity | PASS | C covered atomic rejection, duplicate confirmation, stale head, rollback and direct German questions. M showed a model plan and apply request left revision zero until a user confirmed it, then the next request carried low effort. |
| U04 experimental server preview | PASS | At `01f04c7`, A included `session_preview_uses_chat_validation_without_worker_jobs`. The HTTP fixture returned validated capacity, effort, budget, temperature and output. Invalid output failed without a worker prompt. |
| U04 deployed preview | BLOCKED | G can test legacy template acceptance and a real follow-up. The experimental server was unavailable on the R9700. Full readback needs explicit support from the worker owner. |
| U05 session and file safety | PASS | C covered names, session switching, spaced snapshot paths, traversal denial, clear, stale undo, checkout conflict and inverse edit. H covered resume, altered evidence and recovery. No original file was replaced. |
| U06 skills | PASS | M verified manual selection with automation off, blocked silent reuse of a changed file and excluded a manual skill from automatic activation. |
| U06 MCP | PASS | M exercised real stdio and Streamable HTTP discovery, JSON and SSE, explicit startup, result paging, timeout, cancellation, refreshed lists, revocation and reconnection. Exactly one of 100 schemas reached the fixture. The byte tokenizer measured 3619 before and 3822 after with the optional control tools enabled. These are fixture units. |
| U06 credentials | BLOCKED | M rejected a marked sensitive argument. Opaque secrets cannot be classified reliably. Limit use to credential-free local tools. |
| U07 context | PASS | A verifies 46 Ki active plus 4 Ki reserve needs at least 18 Ki reduction for a 32 Ki limit. H covers protected state, archive, rollback and restore. C verifies stale result removal is refused. The numerical boundary is a unit fixture. |
| U07 evidence | PASS | W asked after five messages and compared all counters. A second CLI read current proof while a request remained pending, then cancelled it. H covers stale proofs and explicit reruns. |
| U08 rejection | PASS | Two seed 11 attempts returned a maintainer veto. No candidate was accepted. The repeat checked the unchanged parent and a separate single-agent fix passed its own tests. A veto counts as a failed reviewed fix, never as success. |
| U09 quality | BLOCKED | H ran the unchanged available local checks. No independent live holdout grading was available. The arithmetic repair probe measures workflow behavior only. |
| U10 build | PASS | A passed formatting, file-length lint, both Clippy invocations, 293 workspace tests with 137 ignored and 149 native/Blink tests with one ignored. Counts overlap. H ran 94 with one skip. B built the executable. |
| U10 platform | UNTESTED | T is automated PTY and tmux coverage. A human terminal session, unambiguous Ctrl+5, interactive SSH terminal, Windows and target XTX verification remain open. |

### Earlier latency and resource checks

P uses a loopback SSE fixture. It emits 10000 history lines, calls the real list_files tool and delivers timed text chunks while both clients are busy. It resizes the PTY and waits for each changing draft and the last F5 option. These are scheduled chunks per second and monotonic times to PTY bytes. Physical display latency and simultaneous independent tool producers are UNTESTED. The host status probe runs an additional process against the live session. It includes startup and JSON parsing. The separate index probe reads the SQLite report. This fixture has no positive test proof to revalidate.

| U09 case | 300/s | 600/s | Status |
| --- | ---: | ---: | --- |
| 200 edits, p95 ms | 16.52 | 16.08 | PASS under 30 |
| First F5, ms | 18.99 | 18.33 | PASS |
| 100 F5 opens, p95 ms | 18.96 | 18.35 | PASS under 50 |
| 200 index queries, p95 ms | 0.29 | 0.28 | PASS |
| 200 busy status commands, p95 ms | 2.57 | 2.56 | PASS under 10 |
| Private memory delta, KiB | 1536 | 1476 | PASS under 100 MiB |
| Peak RSS delta, KiB | 1540 | 1480 | PASS |
| Missed draft markers | 0 | 0 | PASS for this run |

Idle PASS. P observed zero additional process CPU ticks over 60 seconds after warm-up in a non-Git project. This is below the 1% threshold at the available clock resolution. Private memory grew from 1608 to 2608 KiB and peak RSS from 11352 to 12360 KiB. Private memory is a snapshot from smaps_rollup. Peak RSS is VmHWM. [Original PTY samples](../bench/results/CLI-20261215/pty.jsonl) include all timings. The status watcher in a large trusted Git repo is UNTESTED.

Decode is reported only when server predicted_n matches completion_tokens and predicted_ms is positive. Newly processed prompt tokens use prompt_n and prompt_ms. Cached tokens, draft acceptance numerator and denominator, visible text arrival, and request wall time remain separate. Last-completion metrics update on usage, never by estimating the rate from painted characters. The Swarm report divides the shared generated-token delta by workflow wall time.

D discards the warm-up from the statistics, alternates plain-first and TUI-first, and pairs seeds 1–20 at effort off, 512 maximum output and server sampling defaults. Each pair must have equal text hashes and matching new, cached, generated, draft and accepted counts. It measures 100 × (1 − TUI rate / plain rate) per pair. The interval is a percentile bootstrap of 10000 median resamples with seed 11. No outliers were removed. The three initial development builds had 645 cached, one new prompt token and 40 output tokens per warm request.

| R9700 development sample | Matched pairs | Median loss | 95% interval | Status |
| --- | ---: | ---: | --- | --- |
| [First client](../bench/results/CLI-20261215/r9700-first.jsonl) | 20 | −0.040% | −0.294% to +0.411% | PASS |
| [Poll reader](../bench/results/CLI-20261215/r9700-poll.jsonl) | 20 | +0.053% | −0.415% to +0.384% | PASS |
| [Preview client](../bench/results/CLI-20261215/r9700-preview.jsonl) | 20 | +0.060% | −0.062% to +0.300% | PASS |

These snapshots are separate experiments. They do not form one pooled sample. The poll binary SHA-256 starts with `4bd8ad1d30a5` and the preview client with `a7dc845cd107`. Per-pair losses reached 19.95% in the poll run. The median criterion alone does not bound individual stalls. No speedup claim. The observed performance level during the final cold load was low. No clocks were changed or pinned. The measurements are specific to this one warm short prompt on the rental. Long prompts, cold startup cost, performance with another active model, multiple slots, other cards and release-grade XTX comparison remain UNTESTED.

### Fresh server run on client 01f04c7

U10 G PASS. The cold start took several minutes before the first tool result. F5 changed auto to low. The worker accepted the new template, a combined 256k plus high request was rejected and low remained selected. The next live reply used list_files and read_range on synthetic note.txt. The three requests processed 644, 806 and 1046 prompt tokens with 0, 643 and 805 cached. Esc interrupted a separate stream. Direct status returned unverified.

U09 D PASS for the short diagnostic. All 20 [final client pairs](../bench/results/CLI-20261215/r9700-verified.jsonl) matched on output and work counts with the same warm cache shape. Median loss was −0.181%, 95% interval −0.401% to +0.346%. Median rates were 237.94 plain and 237.85 TUI tok/s. Individual losses ranged from -16.98% to 19.99%. A second calculation from the raw decode durations reproduced the interval. This passes the upper bound criterion and is consistent with zero effect.

U08 and U10 W PASS. Seed 12 completed the [reviewed repair](../bench/results/CLI-20261215/workflow.json) in a single slot. The independent test failed on the original code. Six tests passed on the candidate and the integrated check passed. The role counters recorded 2079 generated tokens in 39.87 seconds of common workflow time. The five subsequent turns did not delegate. The status question kept head 110 and counters unchanged. After saving revision 111, lowering the cap to 65536 and setting low effort, manual compaction reduced the rendered input from 1110 to 948 tokens. Restore appended revision 114. Engine undo returned to effort off and the original window. A separate process read valid evidence during an active request and cancellation succeeded. The source checkout of the disposable project retained its original contents.

Both supervised cloud workers were stopped by their own launch guards and both tunnels closed. After each run the observed device memory returned to the initial 59916288 bytes. The rental itself and unrelated processes were left alone. Local proof and synthetic samples contain no private prompts or access details. The remote test directory contains server diagnostics.

### Earlier open scope and P1 checks

| Case | Status | What remains and how to inspect |
| --- | --- | --- |
| U02 rendering | FAIL | Literal Markdown, colored line markers and raw patches. Full syntax highlighting, rich Markdown and native clipboard integration remain open. Try T then `/diff` and `/copy`. |
| U02 task control | FAIL | Alt+Enter stops then queues a priority correction. No mid-turn replacement or concurrent model-backed side generation. Use T and `/queue`. |
| U02 keyboard | UNTESTED | Successful editor handoff and terminal-specific extended keys need hands-on testing. Use Ctrl+E and Ctrl+5 in the demo. F5 and `/engine` passed. |
| U03 telemetry | FAIL | Last usage, token rates and available cache statistics only. No validated energy, temperature, live VRAM power attribution or per-slot hardware occupancy view. Inspect `/status`. |
| U04 model and profiles | FAIL | Discovery uses the existing supported-pair resolver. An 8B swap, ranking, live KV changes, shared-worker unload and automatic delegation are unavailable. Inspect `/model`, `/engine capabilities` and `/profile`. |
| U04 native sleep | UNTESTED | HTTP refusal is deliberate. Verify `/snapshot`, `/sleep`, `/wake` and device memory only on an isolated native worker. |
| U05 attachment UX | FAIL | No OCR, clipboard capture or universal page-cost preview. Try `/attachments` and H. |
| U06 extensions | FAIL | Explicit list refresh, manual reconnection and local credential-free deployments only. No general background subscription, complete error dashboard or lazy skill-resource browser. Run M. |
| U07 prompt attribution | FAIL | Admission uses the rendered prompt. Per-category estimates count four bytes per token. Skill cost is a subset of system cost and MCP delta a comparison. No exact decomposition of template overhead. Inspect F3 after G. |
| U08 scheduling | FAIL | Serial one-slot roles and reviewed merges exist. Pause, takeover, reassignment, lower-independence budgets and automatic profile routing are unavailable. Run W and inspect F4. |
| U09 palette | FAIL | Recent actions, search, scopes and selected disabled reasons exist. Some slash commands and argument-level restrictions still use help and host validation. Compare Ctrl+P with `/help`. |
| U10 release | BLOCKED | Require the missing P0 platform and safety evidence plus a current-server hardware run before considering a default change. Full P1 is incomplete. |

For MCP the project uses a small bounded client built on its existing Hyper and Tokio stack. The [official Rust SDK](https://github.com/modelcontextprotocol/rust-sdk) was considered. The implemented subset follows the [2025-06-18 lifecycle](https://modelcontextprotocol.io/specification/2025-06-18/basic/lifecycle) and [transport definitions](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports). The client limits responses to 1 MiB, catalog entries to 512 and an individual schema to 16 KiB. Approval binds the server, config, schema and exact arguments. Project grants also require a trusted project and isolated stdio. No remote authentication or full protocol conformance claim.
