# Checkpoint 2 · Data and permissions

The [step 11 follow-up](step11-followup.md) updates APPEND, pin accuracy and T24 hardware results.

16 December 2026 · [Work list](../../../todo/2026-12-16-h00.md) · [Results](../../../bench/results/H00-20261216/checkpoint2/)

**EINGESCHRÄNKT.** The default local build passes the P0 checks below.
The known data loss and authorization failures have regression tests.
Keep the H20 live router and GPU side path off by default. Automatic
feedback is unavailable and Git publication remains a demo-only fixture.
No clearance for untested H20 combinations, no release. Step 11 remains
open for the [quality and timing failures](regressions.md). Step 12 may proceed.

The local `harness` branch advanced from `667a4d3` through the work on
`feat/h00-harness`. The first comparison here used `36a071e`. No public CI,
model download or new GPU measurements. All fixtures used synthetic files,
local processes, loopback and disposable repositories.

## Results

The [initial failures](../../../bench/results/H00-20261216/checkpoint2/before.jsonl)
are the failed rows only. The table counts 225 passing case executions across
the builds indicated, including the second filesystem. Repeated host checks
and the Rust tests are separate.

| Area | Build | Passed | Evidence |
|---|---|---:|---|
| T04, T07 · F24, F46 | `3e3285a` plus final MCP fixture | 12 | [Project trust, no Git fetch, offline help](../../../bench/results/H00-20261216/checkpoint2/effects.jsonl) |
| T09, T10 · F26–F28, F43–F45 | `3e3285a` | 66 + 66 | [tmpfs](../../../bench/results/H00-20261216/checkpoint2/work.jsonl), [ext4](../../../bench/results/H00-20261216/checkpoint2/work-ext4.jsonl) |
| T12 · F29, F46 | `846fedc` | 13 | [Damage, WAL, full disk, 62 kill points and 62 space errors during a turn](../../../bench/results/H00-20261216/checkpoint2/damage.jsonl) |
| T11, T18 · F46 | `846fedc` | 6 | [Cleanup, locks, branches, retained files](../../../bench/results/H00-20261216/checkpoint2/cleanup.jsonl) |
| T14, T15 | `846fedc` | 33 | [Signals, terminal loss and restart](../../../bench/results/H00-20261216/checkpoint2/stop.jsonl) |
| T19 | `846fedc` | 19 | [Queue and STOP](../../../bench/results/H00-20261216/checkpoint2/queue.jsonl) |
| T15, T24 · F42 | `f2a59da` | 10 | [Live barriers](../../../bench/results/H00-20261216/checkpoint2/live.jsonl) |

The [clean host selection](../../../bench/results/H00-20261216/checkpoint2/host.jsonl)
at `f2a59da` passed 11 commands. [Rust](../../../bench/results/H00-20261216/checkpoint2/rust.jsonl)
had 222 passes, one missing reference server and two ignored cases, search
timing and LQ2 capture. The native/Blink selection includes the Git demo feature.
The CLI tests use the default release build. Diagnostic paths in receipts
are normalized. The T12 rows come from the damage group. The cleanup group
was repeated separately after correcting the PTY fixture.

## What failed and how to reproduce it

* **F42 · STOP lost on storage failure.** While waiting for the first
  response, queue work and reject the STOP revision with a SQLite trigger.
  The old driver returned on the error before cancelling. It issued three
  requests, started one tool and completed both steps. `846fedc` locks
  dispatch in memory first, clears waiting side questions, reports storage
  failures and checks the lock independently of the cancel file. The same
  run now makes one request and zero tool starts. A later successful
  settlement persists the stop. With persistent failure the stored plan
  still says started and pending. Restart refuses to resume it. A STOP
  cannot undo an effect that already started.
* **F43 · unsafe replacement.** Reject the exchange and hold the next
  rename while a second editor saves. The old fallback overwrote that
  save and returned success. With leases refused, the old path also
  detached a writer's file from its name. A failed directory lock was
  ignored. `3e3285a` returns an error before unsafe replacement in all
  three cases. New files can still be created without replacing a target.
* **F44 · draft collision.** Refuse nameless creation and place an
  unrelated file at the expected draft name. The old fallback deleted it.
  Exclusive creation now preserves it. A leftover named draft can require
  inspection after a crash. See the [operator instructions](../README.md).
* **F45 · intermittent writer conflict.** The parallel agent test
  program failed in apply recovery [5 times in 100](../../../bench/results/H00-20261216/checkpoint2/repeat.jsonl).
  A short-lived inherited writer is a possible cause. The writer was
  not identified. A busy probe now gets up to 20 ms of retries. Hashing
  requires a successful probe. An open editor still blocks replacement.
  The same program passed all 100 repeats after the fix.
* **F46 · contract drift.** The offline help again names the loopback
  address. Status readers request JSON explicitly. The terminal fixture
  supplies its session only once. The affected tests now reach their
  original assertions.

## T24 follow-up

The [updated 56 cases](../../../bench/results/H00-20261216/checkpoint2/t24.jsonl)
carry their source. Five scoped results below supersede the
[step 11 rows](t24.md), yielding 38 scoped passes, 12 open and six
unsupported. The [live fixture](../../../tools/harness/h00_live_safety.py)
runs in CI. The three sandboxed cases require bubblewrap.

| Case | Additional observation |
|---|---|
| E07 | A stopped check resumes after STEER. Its result precedes the correction, with one tool start. The earlier PTY cases cover complete and cut JSON before dispatch. |
| E08 | STOP while waiting for the first token and during a stopped check prevents queued work. The Rust test separately holds a routing decision. No live Blink head or GPU prefill measurement. |
| E10 | SIGKILL after two receipts leaves one pending step. The Rust test reopens SQLite and replays the same ID. It refuses a changed instruction or new authority and reserves the original step once. |
| E11 | SIGKILL after a real check or an explicitly allowed local MCP call leaves one tool start. Restart refuses the pending effect, with no tool reconnection or replay. The Git case remains demo-only. |
| E21 | With one side answer held, 100 submissions yield nine answers in order and 91 explicit refusals. Every ID is accounted for. |

Open hardware combinations include GPU retirement during compaction, delayed
fences on cancellation and allocation pressure. No inference about actual
power loss from SIGKILL. That test remains scheduled for step 27.

## Repeat

Use the repository root, an offline dependency cache, Python 3.12 or
later and a Linux test host with ptrace, bubblewrap and user namespaces.
For the host selection use a clean checkout and the existing local inputs.
The host runner records per-command and per-test outcomes.

```sh
cargo build --offline --locked --release -p cli -p server
c=target/release/crimson
r=target/checkpoint2-new
mkdir -p "$r/fs"
python3 -B tools/harness/h00_effects.py "$c" target/release/crimson-server --only T04,T07 --out "$r/effects.jsonl"
python3 -B tools/harness/h00_work.py "$c" --out "$r/work.jsonl"
TMPDIR="$PWD/$r/fs" python3 -B tools/harness/h00_work.py "$c" --out "$r/work-ext4.jsonl"
python3 -B tools/harness/h00_store.py "$c" --only damage,cleanup --out "$r/store.jsonl"
python3 -B tools/harness/h00_run.py "$c" --only stop --out "$r/stop.jsonl"
python3 -B tools/harness/h00_queue.py "$c" --out "$r/queue.jsonl"
python3 -B tools/harness/h00_live_safety.py "$c" --out "$r/live.jsonl"
python3 -B tools/harness/h00_suite.py . "$r/host" --inputs ../AMD-Engine \
    --only lint-lines,fmt,clippy,native-blink,cli-h20,h20-order,h20-client,h20-compaction,live-safety,h20-scorer,cli-status
```

For the 100-run check use the agent library test executable named in
`host/logs/native-blink.log`. Invoke it with `--quiet` and default parallelism
in a private HOME and TMPDIR, with AMD_AGENT_HOME there. Count nonzero
exits and retain the failing test names. Do not retry individual assertions.
