# Step 16 · Format 6 checkpoint

[Step 16 follow-up](step16-followup.md) covers the transcript cursor, workspace verification, Side controls and fresh XTX measurements.

16 December 2026 · [Work list](../../../todo/2026-12-16-h00.md) · [Measured cases](../../../bench/results/H00-20261216/step16/results.md) · [Machine comparison](../../../bench/results/H00-20261216/step16/comparison.json)

**Restricted fallback for the tested default path. Full H20 release blocked.**
The local B candidate is `ec6da88` (`h00-b-rc2`). It has the runtime from
`a59d184`. The [earlier RC1](acceptance-b.md) remains available at
`h00-b-rc1`. RC1 cannot open a format 6 database. To go back, close the
writer and use the [verified pre-upgrade copy](../README.md#going-back-to-an-older-client).
A session created directly in format 6 has no older copy.

The full decision remains open. E26–28 and E35–36 need positive feedback
or the combined tests. Keep automatic review transfer disabled. Keep H16–18
and the F22 experiment off. Do not treat the restricted checkpoint as clearance
for a model switch. The [case register](../../../bench/results/H00-20261216/step11-followup/t24.jsonl)
distinguishes 45 scoped passes, five open and six unsupported cases.
A scoped pass covers only the path named there. H12 still lacks independent
references. Physical power loss belongs to step 27.

## What was rerun

The [host commands](../../../bench/results/H00-20261216/step16/host.jsonl)
include the [empty-target run](../../../bench/results/H00-20261216/step16/clean.jsonl).
The two [package checks](../../../bench/results/H00-20261216/step16/bundles.jsonl)
required 13 members, matching input files, checksums, revision strings and test
listings for each wait mode. F25 remains a release task. All runs were local.
The public workflow has not run. The [CI change](../../../.github/workflows/ci.yml)
checks the five old formats, the missing database in an empty workspace, corrupt
packed state during collection and the timing boundary in the golden fixture.
It also prints the [complexity summary](../../../bench/results/H00-20261216/step16/complexity.md).
No length baseline, runtime package or production dependency changed.

All 60 commands returned zero. The [selected per-test results](../../../bench/results/H00-20261216/step16/regressions.jsonl)
distinguish the changed fixtures and Rust skips. The workspace passed 396
tests with one missing drafter, two unavailable reference-server tests and
143 ignored tests. Native/Blink passed 232 with one unavailable reference
server and two ignored. Of 172 Python tests, 170 passed in the default
build. The two shadow checks skipped there passed with Blink and the
diagnostic bundle.
Three Harbor tests still require a pinned environment. No ignored or
skipped test contributes to the pass count.

The [observer](../../../bench/results/H00-20261216/step16/control.jsonl) passed
30 controls. The [15 golden sessions](../../../bench/results/H00-20261216/step16/golden.log)
matched A with real tokenization after the existing F03 and F08 allowances.
[Mutation](../../../bench/results/H00-20261216/step16/mutation.log) changed only
MAX_OUTPUT to 32,768 in a disposable copy. The published output range changed
and the unmodified independent vector still required 262,144.

The [matrix](../../../bench/results/H00-20261216/step16/results.md) covers
342 checks across the 24 T cases. Counts can overlap across IDs. T05
used a fresh offline build with its own registry and
network namespace. T09–10 include competing writes and interrupted apply.
T11–12 and T18 include the five pre-upgrade clients, WAL recovery, failed writes
and interrupted collection. T22 covers 100 local cancellations and a hanging
Git filter. The [30-minute GPU run](processes.md) is older and shorter than
the original multi-hour goal. Six new T24 process cases cover crashes, STOP
and Side admission. They do not fill the missing positive feedback cases.

The [build hashes](../../../bench/results/H00-20261216/step16/builds.json)
distinguish the runs. Initial T01–12 and T18–21, T23, the observer, live
safety and mutation used builds from `c9315ca` and `7aebc73` with the same
production sources. The CLI test rebuild changed the revision string during
the storage sweep. The RC2 build repeated the host suite, packages, golden
sessions, T13–17, T22, growth and native comparison. The T17 driver correction
is in `89891eb` after the candidate. No production code changed in step 16.

## Regressions found in the measurement tools

[Earlier failures](../../../bench/results/H00-20261216/step16/earlier-failures.jsonl)
are retained separately. The fixes preserve the original assertions.

* **F49, P2, golden counts.** At `c9315ca` the observed red check reported
  437 simulated tokens against 436. One extra digit in the duration crosses
  the fixture's four-byte boundary. The 99/100 ms regression demonstrates
  this without scheduling delays. In `6c44e27` only the golden server renders
  a stable two-digit duration for admission and usage. Original requests,
  real tokenizer checks and the comparison of non-timing fields remain intact.
* **F50, P1, integrity test.** Both fresh checkouts failed at the loose-file
  lookup in `retain_corrections_and_reject_bad_objects` before corrupting
  anything. The test in `ec6da88` selects the main head, changes a pin in
  exactly one packed row under the old digest and requires recall to fail.
  The payload is still valid JSON. The CLI uses the existing rusqlite version
  as a test-only dependency. The old-client tests still cover loose objects.
* **F51, P2, PTY shutdown.** The out-of-memory refusal case timed out in
  terminal cleanup. The responder can print its last text before the UI
  accepts Ctrl+D. The corrected probe waits for “Turn finished” in all
  three recovery paths. The original three-second exit deadline still applies.
  Two outage sweeps passed before repeating the entire process suite.

## Architecture and XTX comparison

[Architecture](architecture.md) covers entry points, ownership, the
[removal decisions](pruning.md) and deliberate duplicate implementations.
The machine comparison includes both complete directed workspace and estimated
module graphs. Top-level module totals are unchanged since RC1.

| Metric | A | Format 6 B |
|---|---:|---:|
| Production Rust files / estimated code lines | 326 / 53,154 | 343 / 55,121 |
| Workspace normal / development / build edges | 35 / 7 / 0 | 41 / 7 / 0 |
| Agent modules / estimated edges / largest component | 26 / 125 / 21 | 30 / 146 / 22 |
| Server modules / estimated edges / largest component | 11 / 18 / 2 | 10 / 20 / 2 |
| Engine modules / estimated edges / largest component | 14 / 34 / 8 | 14 / 34 / 8 |
| Exact / normalized Rust duplicate groups | 28 / 74 | 23 / 71 |
| Maximum cognitive complexity | 44 | 31 |

The six runtime edges all point to stdio. The additional rusqlite test edge
is external to the workspace. CLI entry fell from 323 to 78 Clippy lines,
server startup from 357 to 95 and session opening from 156 to 34.
Workspace scan moved to its own module, from 79 lines (complexity 10) to
61 (6). T09–10 check edits during verification. The collector grew from
112 (15) to 166 (20). It now traces packed rows and loose files against
different lifetimes, including each backup. Keep retirement and packed
deletion in the same transaction. Before changing that boundary, repeat
the deletion interrupts and five-client rollback. The agent's large
component still spans live state, chat and tools. Recheck it before
changing ownership in step 17. File counts include moves and added checks.

On the local RX 7900 XTX, [24 native records](../../../bench/results/H00-20261216/step16/native.jsonl)
cover rejection, growth, pressure and both fork orders at 4,095, 4,096 and
4,097. All scored differences were zero. The only change from RC1 was
the free-memory reserve for the capped pressure probe. The same three
extensions were refused and four pages released, with the original seat
restored. The [18 bitwise cross-build comparisons](../../../bench/results/H00-20261216/phase3/cross-build.json)
are earlier evidence. Engine, GPU and kernel sources are unchanged since RC1.

A second workload occupied the GPU after the native tests. The guard
refused the next run before server startup. Pin revisions and the 360-answer
series remain [RC1 evidence](acceptance-b.md#pin-fidelity). No fresh
endpoint speed or full kernel sweep is claimed. For the cold endpoints
on a free card run `python3 -B tools/harness/h00_card.py "$out/src" "$out/card"`.
For the supported GPU suite run
`python3 -B tools/harness/h00_gpu_tests.py "$out/src" "$out/gates.jsonl"`.
Keep the console-only reproduction separate.

The [step 15 XTX comparison](step15.md#h19) supplies the A/B timings for
the same runtime. All nine pairs matched outputs and passed the clock and
write limits. The earlier 2.27% clock discrepancy belongs to RC1.
The 4K overhead was 19.98–39.53% against a 10% limit, confirmed in reverse
order. The strict rerun of the archived inputs returned 1 and reproduced
the JSON byte for byte. No throughput gain is claimed.

Two new ext4 sweeps with the loopback fixture exceeded the F31 limit of
1.5×. The median of 20 turns at 1,000 divided by the median at 100 was
1.9390× and 2.0955× for text, 1.8341× and 1.5238× with attachments.
F32 passed at 1.0010–1.0960× allocated over logical bytes.
[First run](../../../bench/results/H00-20261216/step16/growth.jsonl) and
[repeat](../../../bench/results/H00-20261216/step16/growth-repeat.jsonl)
were after the host suite, while another workload occupied the GPU.
Treat these as local observations. No model was used in the growth fixture.

## Repeat

Use the local cache, the existing references and the five old clients
from [step 15](step15.md#repeat). Start in the development checkout with
loopback and user namespaces available. Use a fresh directory per run.

```bash
set -eu
out=$(mktemp -d "$HOME/h00-16.XXXXXXXX")
mkdir "$out/home"
export TMPDIR="$out/home" CARGO_NET_OFFLINE=true
git worktree add --detach "$out/src" ec6da88
test ! -e "$out/src/target"
python3 -B tools/harness/h00_suite.py "$out/src" "$out/host" --inputs "$HOME/AMD-Engine" \
  --only style,features,rust,build,integrity-fast,architecture,storage-upgrade,storage-missing,cli-controls,cli-terminal,h20-routes-hash,h20-scorer,cli-retention,cli-dashboards,cli-interactive,cli-h20,h20-client,h20-order,h20-compaction,live-safety,h20-oracle,cli-regressions,cli-extensions,tune,multiagent,soak,harness-all,long-quality,needle,rdna3,build-decision,decision,build-routing,tool-routing,build-demo,h20-git-demo,build-blink,cli-blink,build-again
python3 -B tools/harness/h00_quality.py "$out/src" --summary "$out/complexity.md" >"$out/quality.json"
python3 -B tools/harness/h00_duplicates.py "$out/src" >"$out/duplicates.json"
python3 -B tools/harness/h00_duplicates.py ../AMD-Engine-h00-a >"$out/duplicates-a.json"
python3 -B tools/harness/h00_model.py "$out/src" >"$out/model.json"
cargo build --manifest-path "$out/src/Cargo.toml" --locked --offline --release -p cli -p server \
  --features cli/native,cli/blink,server/blink --target-dir "$out/blink"
cli="$out/src/target/release/crimson"
server="$out/src/target/release/crimson-server"
python3 -B tools/harness/h00_control.py "$cli" --out "$out/control.jsonl"
python3 -B tools/harness/h00_effects.py "$cli" "$server" --checkout "$out/src" \
  --blink "$out/blink/release/crimson" "$out/blink/release/crimson-server" --out "$out/effects.jsonl"
for name in work queue live_safety; do
  python3 -B "tools/harness/h00_$name.py" "$cli" --out "$out/$name.jsonl"
done
python3 -B tools/harness/h00_status.py "$cli" "$server" --out "$out/status.jsonl"
python3 -B tools/harness/h00_run.py "$cli" --only output,stop,outage,long --out "$out/run.jsonl"
python3 -B tools/harness/h00_store.py "$cli" --old target/old --only cleanup,damage,upgrade --out "$out/store.jsonl"
python3 -B tools/harness/h00_store.py "$cli" --only growth --out "$out/growth.jsonl"
python3 -B tools/harness/h00_golden.py "$cli" --compare bench/results/H00-20261216/golden-a.json
git -C "$out/src" status --porcelain
```

For packaging use [both wait modes](pruning.md#repeat) inside this checkout.
For Q-T06 use the [isolated mutation](acceptance-b.md#repeat-on-the-same-host).
For Q-T08 and pin revisions follow the [preflight and guarded commands](step11-followup.md#repeat),
adding `4095 4096 4097` after `--pressure --reject`. Only run on the free
local XTX. For F31 use the growth command above. For H19 repeat
`python3 -B tools/harness/h19_report.py target/step15/h19 target/step15/h19/live`.
For the open feedback cases first implement the typed return path and
independent positive controls. Until then rerun the available negative
checks with `python3 -B tools/harness/h00_live_safety.py "$cli"`.
Rebuild the archived overview with
`python3 -B bench/results/H00-20261216/step16/review.py`.
Exit 1 is expected for the measured performance failures.

## Five user-facing risks and decision

1. Untrusted Git configuration could start a program. T04 and T07 cover the guarded project path.
2. Apply could overwrite concurrent changes. T09–10 require conflict detection and preservation.
3. Damaged histories could appear empty. T11–12 cover explicit failure, backup and recovery.
4. STOP and terminal loss could leave work running. T14–15 and live controls cover interruption and restart.
5. The full queue blocked its own controls. T19 keeps editing, stop and the draft available at capacity.

**H20 remains blocked for unrestricted use.** The tested default path is a
restricted local fallback. No automatic feedback, public release or adapter
migration was enabled.
