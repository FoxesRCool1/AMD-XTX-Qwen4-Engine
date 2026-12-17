# Terminal, settings and status · step 10

[Work list](../../../todo/2026-12-16-h00.md), 2026-12-16. The same 43 checks run
against the two pairs of release binaries, each with disposable projects and sessions.
The tests compare observable behavior with the required result. A missing new field
therefore counts as a failure even where state A already did the right thing internally.

| Build | T17, T20, T21, T23 | Real card |
|---|---|---|
| A `e57b2b8` | [14 passed, 29 failed](../../../bench/results/H00-20261216/status-a.jsonl) | No run of the new owner checks against A |
| `ef2cf45` | [43 passed](../../../bench/results/H00-20261216/status-10.jsonl) | [Three owner checks](../../../bench/results/H00-20261216/card-10.jsonl) on the local RX 7900 XTX |

## A command, a turn and a test have separate results

* T21 uses a passing Python suite, a failing assertion (test exit 1), and discovery
  of zero tests (exit 5 here). The agent command returned 0 for each report. Only
  the first had valid passing proof. A file edit or a new commit with identical
  contents made the earlier green record historical. F7 and JSON agreed.
* A symbolic Git HEAD used to remain identical across commits. A check now binds
  branch and resolved commit before and after the child, then rechecks them on
  status. Old Git records and unresolvable HEADs require a fresh check with a
  resolvable commit. Offline agent status remains restricted to saved state outside Git.
* A model claiming success during the reserved closing request cannot supply the
  factual report. Budget and blocked turns retain exit 0. Both human views label the
  incomplete turn. A cancelled request and a cut stream exited 2. A forced kill left
  the durable marker `unfinished`. Each retained an independent current green check.
  See the [script filter](../README.md#closing-an-interrupted-turn).
* In the 15 frozen sessions the expected F08 change is confined to the follow-up
  status after an error in `malformed-call`, `unknown-tool` and `cut-call`.
  [Comparison](../../../bench/results/H00-20261216/host-10/golden.log) uses the original recording.

## Readiness and VRAM

T17 observes both GETs, first the model listing and then health. Doctor and the
terminal send no inference request. The fixture varies loaded, pending, asleep,
stopped, refused and malformed responses. The probe describes the last observation.
A memory refusal is historical until a load succeeds. A generated answer is checked
separately. [Outages](../../../bench/results/H00-20261216/outage-10.jsonl) exercise
missing and hanging servers, cut streams, queue pressure, sleep and failure.

[Step 08](../../../bench/results/H00-20261216/card-08.jsonl) recorded only the shortfall.
In step 10 all three cases identified 20,959 MiB per process. Total VRAM use for the
native case went from 2,142 to 23,080 MiB, down to 2,130 after sleep, back to
23,080 after the first post-wake answer and down to 2,134 at exit.

F09 uses the local 35B model, 65,536 tokens and Q8 KV. Each case starts with a free
card and a second lazy test server. Its request must fail while the first process
holds the model. Compare the PID to the child handle, validate the executable,
size and release hint, then check the first process still serves or holds the model.
The test explicitly releases only its own worker. The second server must then answer.
The unrecognized executable is a renamed copy of the server, with real allocations.
No other user's processes are needed. PCI addresses and process IDs stay out of the
receipts. The [server guide](../../server.md) describes visibility limits.

## Editing and settings

T20 uses real PTYs with NO_COLOR, a two-row terminal, resize, combining marks, tabs,
wide characters, paste and backspace. The ASCII cursor disappeared in A because the
renderer measured combining marks before substituting question marks. The editor
keeps the original bytes. Escape sequences from tool and model text remain inert.

T23 rejects malformed and conflicting margins, duplicate options and unknown
preferences without rewriting the file. An explicit override can still replace a
profile default. Tests compare requested options, advertised preview and the
actual next HTTP request. Missing or contradictory advertised confirmations leave
the settings at their old values. Template acceptance alone leaves readback null.
The server reports named sources for common settings, including the tested context
and prefill overrides. Step 13 retains the broader environment inventory (F21).

## Regression checks

All [18 selected commands](../../../bench/results/H00-20261216/host-10/summary.jsonl)
returned zero, including the 26 portable cases and the queue tests. In the native
build the reference server was absent. The H18 search benchmark and LQ2 capture
remained ignored. The default agent and server tests reported 189 passed and the
same two ignored. All 20 H17 tests passed. No public CI run or performance claim.

## Repeat

Use the local model in the location configured by `h00_control_cli.MODEL`.
The portable run in CI omits checks requiring the model files or a local test sandbox.
Run the last command only on the free local XTX with the native build available.

```sh
cli=target/release/crimson
server=target/release/crimson-server
python3 -B tools/harness/h00_status.py "$cli" "$server" --out target/status.jsonl
python3 -B tools/harness/h00_run.py "$cli" --only outage
python3 -B tools/harness/h00_golden.py "$cli" --compare bench/results/H00-20261216/golden-a.json
python3 -B tools/harness/h00_status_card.py "$cli" "$server" target/native-blink/release/crimson target/card.jsonl
```
