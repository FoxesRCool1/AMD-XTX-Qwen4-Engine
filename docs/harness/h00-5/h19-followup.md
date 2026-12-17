# H19 after the format 7 integration checks

17 December 2026 · [Task and limits](../../../todo/2026-12-15-harness.md#c--speed-where-the-time-goes) · [Earlier candidate](followup.md#format-7-storage) · [Measurements and scripts](../../../bench/results/H00-20261216/h19-followup/)

**The time target is still missed.** The new default exceeds 10% outside the model in all three 4K cells. With optional Python preparation, the 100-file cell met the target twice. The 5,000- and 20,000-file cells missed twice. Write limits, trace parity and clock reconciliation passed. These checks cover the format 7 candidate with model switching. The original B and C decisions stand.

## What changes in ordinary sessions

* The [private copy](../../../crates/agent/src/check/staging.rs) still belongs to one writer. A new copy uses exclusive file creation under a pinned directory. On reuse, the [reader](../../../crates/agent/src/workspace/exact.rs) enumerates names, rejects duplicate or unexpected entries, opens each entry relative to its directory without following links and verifies the bytes against the saved SHA-256. A changed copy is discarded. Copy and inspection use at most 16 workers on large trees.
* A [current result](../../../crates/agent/src/session/evidence.rs) still requires the saved revision, branch head, Git identity, check artifact and live project. With 1,024 to 20,000 files, a matching staged snapshot, no omissions and no Git metadata, a complete match of all live entries can confirm the saved tree directly. Any difference falls back to the full workspace scan with its original filters and base-tree comparison. Both paths read file contents again. Size and modification time cannot prove equality.
* The SQLite connection reuses compiled statements for event, head and report writes and for the last completed revision. Each event still commits. Neither journal contents nor synchronization settings change. No session migration or prompt change is required by these optimizations.

## Optional Python startup

With `AMD_AGENT_PREPARE_PYTHON=1` and `--check python`, the [first request](../../../crates/agent/src/runtime/group.rs) in an eligible turn can start one fresh [Bubblewrap process](../../../crates/agent/src/check/prepare.rs) while the model works. This is limited to local tool execution with `run_check` advertised. Replay, remote tools and delegated roles are excluded. The process consumes CPU and memory even if the answer requests no test. The option defaults to off.

The process starts in a private tmpfs. A temporary CPython startup hook removes its file and search path, imports standard library modules and waits on a private pipe. Test discovery and project imports wait for normal tool validation, the committed start event and check staging. The holder compares the original directory identity to the current path. The sandbox also compares it to its read-only mount. A different staged path requires a cold run. A project name shadowing a preloaded module triggers a clean Python exec inside the sandbox. Each invocation gets a new process and tmpfs. Dropping an unused preparation kills the process group. Manual checks keep their ordinary launch path.

The opt-in path depends on the system CPython startup order. A preloaded interpreter can expose different module state to introspective tests. The local comparisons cover a shadowing module and a failing suite, without establishing universal equivalence for custom site hooks. No new packages, service, network access or changes to the host Python installation are needed.

## Measurement

The [unchanged workload](../../../tools/harness/h19.py) has one setup turn, then five measured turns per cell, each with a fresh check and a final answer. The first private copy counts. The independent chat clock includes all preparation, bookkeeping and output. The outside share is one minus summed server prefill and decode divided by summed chat time. Overlap can shorten the wait after dispatch. The tool column measures that remaining wait and execution, excluding staging. It cannot be used to infer CPU time saved by preloading.

The [comparison](../../../tools/harness/h00_followup_h19.py) checks each candidate against the archived C trace with the same model server and settings. The pre-change control is the separate post-step-30 build. Each guarded run uses the local RX 7900 XTX, 35B, Q8 KV, 131,072 positions, a 65,536-token hot region, 1,024-token prefill chunks and fixed high clocks. Run order was the prepared matrix, then separate 4K sweeps for the new default, the previous build and the prepared candidate. No build, test suite or other inference job ran alongside these measurements.

### Nine prepared cells

The 10% limit applies only at 4K. In all nine cells, every prompt, message, check outcome, usage record and individual input and cache count matched C. All 45 warm checks passed. There were 90 warm requests and ten setup requests. The setup at 128K with 5,000 files took two requests. The maximum clock discrepancy was 0.773%.

The write ratio uses the [original logical accounting](../h19.md#what-the-clocks-measure) for new immutable objects, events and timing JSON divided by new content. It excludes SQLite page overhead and transient copies. The separate journal adds 20,535–20,545 bytes per cell. All nine ratios are below 2. This does not measure total device traffic.

| Context | Files | Median turn, ms | Outside model | Write ratio | Clock gap, max | Result |
|---:|---:|---:|---:|---:|---:|:---|
| 4K | 100 | 194.49 | 9.71% | 1.9597 | 0.38% | Pass |
| 4K | 5,000 | 203.20 | 13.41% | 1.9544 | 0.37% | Fail on time |
| 4K | 20,000 | 227.79 | 24.26% | 1.9541 | 0.45% | Fail on time |
| 32K | 100 | 200.96 | 11.65% | 1.9600 | 0.48% | Pass |
| 32K | 5,000 | 281.85 | 13.05% | 1.9560 | 0.77% | Pass |
| 32K | 20,000 | 224.74 | 26.01% | 1.9540 | 0.39% | Pass |
| 128K | 100 | 236.10 | 16.70% | 1.9608 | 0.29% | Pass |
| 128K | 5,000 | 239.48 | 18.80% | 1.9713 | 0.29% | Pass |
| 128K | 20,000 | 263.22 | 28.14% | 1.9606 | 0.33% | Pass |

### Separate 4K runs

| Files | Previous client | New default | With preparation | Prepared outside, ms | Allowed, ms | Prepared median turn, ms |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 20.35% | 20.22% | 9.73% | 19.03 | 19.62 | 193.67 |
| 5,000 | 25.16% | 23.15% | 14.13% | 29.04 | 19.62 | 201.73 |
| 20,000 | 37.98% | 33.62% | 24.57% | 58.09 | 19.82 | 223.63 |

The first three measurements are percentages of elapsed time outside the model. The two millisecond budgets are means per prepared turn. The allowance is mean prefill plus decode divided by nine. The 100-file pass has only about 0.6 ms of margin. The earlier [dedicated control](../../../bench/results/H00-20261216/followup/short.jsonl) measured 20.37%, 25.12% and 36.76%. There is one separate sweep of the new default, so the small absolute differences at 100 files should be treated as noise.

At 20,000 files, the first copy took 79.99 ms with the old client and 63.66 ms with the new default. The following four validations took 16.53–18.76 ms and 11.32–11.85 ms respectively. The second prepared run still spent 21.81 ms per turn on staging alone, 13.80 ms in other work including live verification, 9.37 ms on the tool and 9.69 ms storing state. A faster interpreter alone cannot close a 38.27 ms gap. At 5,000 files the gap was 9.42 ms.

The [18 records](../../../bench/results/H00-20261216/h19-followup/cells.jsonl) retain separate per-turn costs and the original exclusive per-round breakdown. All 90 warm checks passed. All four guards ended with empty diagnostic files and automatic clocks restored. Each server reported that the host n-gram table could not be locked into RAM. No memory lock setting changed. Two earlier exploratory builds measured 10.65%, 14.64%, 25.00% and 9.63%, 13.42%, 24.61% at 4K. The tables use only the final client and its control.

**H19 remains open.** The next large-tree experiment needs to separate the initial materialization from the cost of reading every byte on subsequent checks. A replacement must preserve a read-only private copy, catch edits while the model answers and retain the independent wall clock. An earlier check result, a matching timestamp or a quiet file watcher cannot establish those properties.

## Verification

The [five new integration tests](../../../tools/harness/test_h19_prepare.py) cover waiting before dispatch, single use, no permission, turns without a check, replacement of damaged staged content, a live edit while the model answers, failed suites and module shadowing. Both tampering cases keep the original file length and restore its modification time. The old client failed the waiting-worker assertion. The new one passed all five. Rust tests also cover replacing a reserved directory, unexpected entries, symlinks and missing files.

The [host record](../../../bench/results/H00-20261216/h19-followup/checks.json) identifies the release client, the feature build and the checks. The default agent suite passed 146 tests and ignored two. The Python suite passed 198 and skipped two. The two ignored Rust fixtures ran separately with a private router and a generated 20,000-file project. Both Rust fixtures passed. Both Python cases passed with the Blink build and its local diagnostic bundle. The format 6 reopen fixture, ten live controls, 15 Golden sessions and 35 renders passed with only the established F03 and F08 allowances. All 19 storage checks passed, including 92 process kills and 92 injected ENOSPC failures during turn writes. These checks cover process termination and I/O errors, without testing physical power loss.

While the storage wrapper was running, adding an extra command group to its file caused an unintended second invocation of the search fixture after all 19 results had been written. The fixture refused the existing output directory. The finished wrapper assigns a fresh directory to each search run. The evidence uses a separate rerun of both optional Rust tests and both Blink cases.

## Repeat

Run from the H00 checkout. Keep private artifacts outside the source tree under `target` on ext4. Use the retained [previous client](../../../bench/results/H00-20261216/followup/builds.json), the [pinned server](step29.md#reproduction), the format 6 test binary, a cached Rust toolchain, local tokenizer, Blink diagnostic inputs, the sibling decision Python environment, working Bubblewrap, loopback, PTYs and process tracing. The two original project worktrees and the CI edit in the sibling are required for the optional [merge preview](followup.md#merge-preview).

```bash
set -eu
umask 077
d=bench/results/H00-20261216/h19-followup
r="$PWD/target/h19-repeat"
mkdir "$r"
cp target/step31/verified/after-cli "$r/before-cli"
ln -s "$PWD/target/step29/server" "$r/server"
cargo build --offline --locked --release -p cli
cp target/release/crimson "$r/candidate-cli"
for group in checks recovery extras; do
    bash "$d/host.sh" "$r" "$group"
done
PYTHONPATH=tools/harness python3 -B "$d/checks.py" "$r" >"$r/checks.json"
cargo fmt --all --check
tools/lint-lines.sh
cargo clippy --offline --locked -p agent --all-targets --all-features -- -D warnings
ruff check tools/harness/test_h19_prepare.py "$d/collect.py" "$d/checks.py"
ruff format --check tools/harness/test_h19_prepare.py "$d/collect.py" "$d/checks.py"
```

Only after [local XTX preflight](../../../bench/PROTOCOL.md), run the guarded sweeps on their own. The wrapper and offline collector both return 1 for the recorded misses. Require all 18 rows, review every reason and keep raw sessions and logs private. For this investigation the sweeps preceded the host suites. Reconciliation with Python hash seeds 13 and 47 produced identical files.

```bash
bash "$d/run.sh" "$r" >"$r/cells.jsonl" || test "$?" -eq 1
test "$(wc -l <"$r/cells.jsonl")" -eq 18
PYTHONPATH=tools/harness python3 -B "$d/collect.py" "$r" >"$r/recount.jsonl" || test "$?" -eq 1
cmp "$r/cells.jsonl" "$r/recount.jsonl"
bash bench/results/H00-20261216/followup/preview.sh h19-repeat/preview
```
