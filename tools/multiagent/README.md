# Multi-agent release checks

Use a fresh dedicated server on loopback for each test. The tests fill contexts,
drop streams and saturate the request queue. They send synthetic text and the
repository's `long250k` workload. Keep them away from a server handling real
conversations. Each test checks the configuration and refuses a server that has
already accepted chat requests.

The clients use Python 3.10+ and the standard library. Run them from the repository
root. Each prints JSON Lines on stdout and exits nonzero on failure. Save the output
and server log with the binary hash. Check the kernel log for GPU errors after each
test. Stop on a reset or timeout.

## Separate release build

In a fresh checkout of the candidate revision with the toolchain and dependencies
available, run the following commands. For a working copy with new source files,
copy all build inputs, including untracked sources, into a separate directory first.
A build of HEAD alone will omit uncommitted changes.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
cargo build --offline --locked --workspace --release
server="$CARGO_TARGET_DIR/release/crimson-server"
sha256sum "$server"
python3 -m unittest discover -s tools/multiagent
```

Start one server in that shell with the indicated options. Run the corresponding
client in a second shell, then stop the server. All examples use the default
loopback address and port 8090. The clients accept `--port` if needed.

| Test | Server command | Client command |
|---|---|---|
| One resident | `"$server" --ctx 262144 --kv q8 --host-cache-budget 12` | `python3 tools/multiagent/pressure.py` |
| Two residents | `"$server" --ctx 262144 --kv q8 --seqs 2 --host-cache-budget 16` | `python3 tools/multiagent/pressure.py` |
| Exact boundaries | `KV_HOT=4096 "$server" --ctx 65536 --kv q8 --host-cache-budget 4` | `python3 tools/multiagent/edges.py` |
| Disconnects and saturation | `KV_HOT=4096 "$server" --ctx 65536 --kv q8 --seqs 2 --host-cache-budget 4` | `python3 tools/multiagent/chaos.py --rounds 3` |
| Sustained churn | Same as disconnects, fresh process | `python3 tools/multiagent/soak.py --pid SERVER_PID --minutes 120` |

`KV_HOT=4096` is a test override. It forces tiering and frequent ring crossings on
small prompts. The default 65,536 configuration splits the untiered context into
two 32,768-token seats. Check the actual per-seat size at
`/v1/models → data[0].meta.engine.seq_ctx`.

## Resident rotation

Use a fresh private directory and a fresh server for each run. These checks
exercise cached text on an RX 7900 XTX. The diagnostic log contains reversible
answer tokens. Use synthetic data, keep it private and omit the diagnostic
flags for throughput tests.

```sh
umask 077
logs=$(mktemp -d)
printf '%s\n' "$logs"
set -- --offline --device '7900 XTX' --experimental-seqs --seqs 3 \
    --ctx 32768 --kv q8 --kv-hot 16384 --spec 2
"$server" "$@" --print-plan
```

If the plan fits, start the server in the same shell.

```sh
"$server" "$@" --round-log "$logs/rounds.jsonl" \
    --test-token-log "$logs/tokens.jsonl" --test-schedule
```

In a second shell, set `logs` to the printed directory. Run exactly one
client against this fresh instance.

```sh
python3 tools/multiagent/rotation.py --token-log "$logs/tokens.jsonl"
```

This compares individual greedy responses with simultaneous streams. It
checks stable slot IDs, progress before the first finish, pair rounds, no
parking, first-logit hashes and committed token IDs. Repeat with `--sample`
for independent seeded sampling, or `--spec 0` on the server to disable MTP.
Omit `--token-log` on the client when testing a server without diagnostics.
That checks visible text and progress only.

Then run `python3 tools/multiagent/resident_queue.py` against another fresh
instance. It holds readers open, saturates the HTTP queue, cancels waiting
and active jobs and checks replacement order, surviving streams and drain.

Repeat with `--seqs 4 --kv-hot 12288` and `--seqs 5 --kv-hot 10240`, checking
the plan each time. For these modes `--ctx` is the allowance for **each**
slot. The [server guide](../../docs/server.md#rotating-resident-sequences)
covers the 64K option and the memory budget.

For an exact capacity check, run the following client on a fresh instance
with the same private diagnostics. It measures each rendered input using
`/tokenize` and reserves 64 positions for output. It compares a cold group
with individual retries and a warm group. The trace must show the expected
local positions, complete token IDs, matching first logits and a stable
seat for every request. An early EOS fails the capacity check.

```sh
python3 tools/multiagent/resident_context.py --token-log "$logs/tokens.jsonl"
```

For the boundary sweep, plan and start a fresh instance with `--kv-hot 4096`
and add `--edges` to the client command. This places the first decode step
one token before, on and one token after each of the first three ring
boundaries. Without a private log the client checks visible answers,
cache reuse and occupancy only.

## What to look for

- **Pressure.** Each large prompt is its own cold greedy control. Responses
  must match on every return. With one resident, A → B → A → B should restore
  both conversations. A third, unrelated C takes B's place and parking B evicts
  A. With two residents C displaces A to the shelf. Both A and B should still
  resume with one prompt token to decode. A higher host cache cap is needed in
  the two-slot example to accommodate the extra resident planes and checkpoints.
  Add `--overlap` on the two-slot run to send a 12K child while the
  parent generates, then retry with both conversations resident. The test
  checks that both requests are in flight, that they use different seats,
  and that the replies match single-client controls.
  See the [measured cases](../../research/2026-12-12-multi-agent-cache-audit.md).
- **Boundaries.** Parking becomes worthwhile at 1,024 positions. A retry can
  restore from a checkpoint when it saves at least 1,024 positions. The last
  generated token has yet to enter KV and the final prompt token is decoded
  again. The test accounts for both offsets. A sequence exactly as long as
  the hot ring is copied. One position longer requires a handover.
- **Disconnects.** The 55K prompt must still be in prefill at the server's
  three-second SSE header deadline. Its retry must reuse exactly the number
  of tokens reported as decoded. Two active streams hold both seats while
  twelve more clients arrive. Six more fit and six receive HTTP 503. The test
  closes the six queued streams and then both active streams, checks the queue
  drains, and compares retries and a surviving request with greedy controls.
- **Soak.** Use the PID of the dedicated server. Linux `/proc` supplies RSS,
  anonymous memory, threads and file descriptors. Pass `--device` with the
  DRM device sysfs directory to include VRAM and GTT for the whole card.
  `--idle-file PATH` checks for a `1` before each request or pair. While
  waiting, the process keeps the model loaded and sends no new requests.
  `--idle-timeout SECONDS` sets the maximum wait (default 120). A timeout
  exits with an incomplete result. The duration excludes those pauses
  and five warmup cycles. Each cycle includes both parking
  and eviction, restores, and two concurrent budgeted requests. The server
  must stay loaded. Comparisons use the first and last fifth of measured
  cycles. The test flags more than 128 MiB of median anonymous or host cache
  growth, eight extra file descriptors, four extra threads, a drop in median
  paired throughput over 20%, or an increase in median cycle time over 25%.
  These are regression thresholds. Inspect the series for slower leaks and
  check for other system activity. Fewer than 20 measured cycles only checks
  the workload and counters.

## SWARM experiment

Use the same fresh, dedicated loopback process and XTX safety checks above.
Build from a snapshot of the actual working tree. Keep the two GGUF shards,
native MTP, Q8, prefill format and chunk size fixed. Check model metadata after
loading. Stop the load on memory pressure, GPU reset or ring timeout. Record
host RAM, swap, VRAM and GTT, clock settings and kernel messages separately.
The clients have no model lifecycle or process management privileges.

```sh
python3 tools/multiagent/swarm_probe.py --self-test
python3 -m unittest discover -s tools/multiagent

# Choose just one mode per dedicated process. Omit AMD_SWARM for the control.
KV_HOT=4096 AMD_SWARM=shadow "$server" --preload --ctx 65536 --kv q8 --seqs 2 --host-cache-budget 4
# In another shell, one trace per launch.
python3 tools/multiagent/swarm.py --live --mode shared --parent 6024 --child 1536 --append --hints > shadow.jsonl
```

Repeat with `AMD_SWARM=on` and `--hints --strict-parent` for the candidate.
For the control leave out `--hints` and `--strict-parent`. Shadow runs the
existing scheduler. Its proposal for each step uses the actual control state.
When a proposed seat differs, the following park and restore diagnostics
describe the seat actually used. Timestamps on prefix copies add measurement
overhead to hinted runs. The production default ignores the request extension.

### Request and lifetime

The experimental server accepts the following optional chat field for
cacheable text. Use a fresh unsigned 64-bit workflow number per run and a
single uppercase ASCII letter per branch. The client must still send the
intended history. Each completed request returns a generation number under
`timings.swarm`. For example, a child can refer to an earlier parent
generation and release an acknowledged worker in the same request.

```json
{"swarm":{"workflow":7,"branch":"C","soon":false,
          "parent":{"branch":"P","generation":1},
          "finished":[{"branch":"B","generation":3}]}}
```

Use `previous` for the preceding generation of the same branch. Set `soon`
when a return is planned. On the common parent, `fork_at` is the number of
shared rendered token IDs, bounded by the shortest prompt length minus one.
The server validates actual reuse separately. It can save one earlier
checkpoint at a natural prefill boundary. References expire after five
minutes or replacement. `finished` accepts up to eight references and only
affects the current decision. A hint never grants access to a cache or
cancels a request. Unset `AMD_SWARM` and restart to remove all experiment
state. The clients can run without `--hints`.

The diagnostic fields `original_seq` and `proposed_seq` show the route
comparison. See `skip`, `fallback`, `retain` and the actual `cache_events`
for park decisions. `replay_ms` estimates reread cost from prior prompt
work. `victim_ms` sums that estimate for known returning victims of the
proposed park. `copy_gpu_ms` is measured inside `copy_wall_ms`. Do not add
them. `checkpoint_bytes` is the size of one slot.

### Cache traces

| Trace | Options for swarm.py |
|---|---|
| One completed worker, one seat | `--mode exchange --parent 7900 --child 5400 --width 1` |
| Worker comes back | Same with `--return-b`. Try one seat, then two with `--width 2` |
| Independent handed histories | `--mode independent --parent 6000 --child 512 --width 1` |
| Paired generation | `--mode compact --parent 2700 --child 1536 --output 384` |
| Long parent, worker and interloper, then rotating children | `--mode handover` on a 262144 server with adequate memory and the default ring |
| Append-only tool result | Add `--append`. Only the last parent request changes |

`--width 1` serializes dispatch. Set `--seqs 1` separately to test one
physical seat. `--order ABC` changes the return order of the three children.
Use `swarm_probe.py --live` for the original synthetic stress script, which
uses approximate word counts. The extended client uses `/apply-template`
then `/tokenize` on the rendered string, verifies the server usage, and logs
hashes and counters. It reserves output before dispatch. The append reserves
a fixed local result handle and the next output before the children run.
`tools/agent-replay.py --block H --agents 2 --gen 4 --out FILE` runs the
compact control with the append. This adapter requires a live local server.

For streamed traces, the first nonempty reasoning or content delta and the
first visible content have separate clocks. The server coalesces early deltas.
Gaps between those payloads are not per-token timings. `new_suffix` is measured
relative to the prior rendered prompt. The server may also reuse confirmed
generated tokens. `prefix_n - cache_n` is the checkpoint gap. Compare
`response_sha256` for matching input hashes across trials. Use the ignored
`engine --test swarm` tests for bitwise tokens and first logits on the same
kernel path. A shared round is charged to both requests, so halve the sum.

### Small coding control

`python3 tools/multiagent/swarm_task.py --arm direct` searches a finite
comparison grammar without a model. The live variants use the same local
two-file quota fixture, grammar and red/green checks. Each uses a fresh server.
Run `--live --arm solo`, `--live --width 1`, `--live --width 2` and
`--live --width 2 --hints` for A–D. Only D needs `AMD_SWARM=on`.
The graph allows five calls and up to one retry each for the implementation
and test, each capped at 128 tokens. Solo allows a first call and one
correction, each capped at 448 tokens. Both have an 896-token upper bound.
The output limits are ceilings. Compare actual token counts and success
rates too. `--tool-delay` simulates an asynchronous wait in seconds.

Every attempt uses the same versioned inputs. Generated edits and tests are
restricted to validated data. There is no shell tool. The coordinator stages
edits in temporary copies and checks the base, file scope and merge again
before accepting review. The live checkout stays outside these copies.
The fixture is a harness smoke test. It cannot establish coding quality.

Capture stdout in a new JSONL file per process. Report incomplete or failed
runs separately. For five alternating matched runs of B–D and optionally A,
pass verified paths in trial order to
`python3 tools/multiagent/swarm_report.py --screen FILE...`.
The screen resamples five paired differences exhaustively. Use
`swarm_report.py FILE...` for individual traces including failed attempts.
For synthetic replays use `swarm_report.py --compare BASE.jsonl TRIAL.jsonl`
to check the plan, input and response hashes and generation lengths.

### Further SWARM checks

`swarm_edges.py --live` takes one of the following modes per fresh server.
Keep Q8, native MTP and the same two GGUF files. Pass `--hints` only with
`AMD_SWARM=on`. The client checks repeated replies and writes hashes.

| Mode | Server settings | Test |
|---|---|---|
| `--mode isolation` | `KV_HOT=4096 --ctx 65536 --seqs 2 --host-cache-budget 4` | Establish four uncached controls for conflicting versions of the same file. Interleave them and inject a stale and an unknown release. |
| `--mode lengths` | `--ctx 262144 --seqs 1 --host-cache-budget 12` | Park after 131,071, 131,072 and 131,073 confirmed positions, then compare each return. |
| `--mode budget` | `--ctx 131072 --seqs 1` | Rotate five independent 25K prompts. Vary `--park`, `--park-budget` and `--host-cache-budget` one at a time. |

For the following three commands, use a separate preloaded loopback server
each time with `KV_HOT=4096 --ctx 65536 --kv q8 --park 3 --park-budget 4
--host-cache-budget 4`. Use one seat for the first command and two for
the other two. Repeat with `AMD_SWARM=on` and client option `--hints`.

```sh
python3 tools/multiagent/swarm_cancel.py --live --mode restore
python3 tools/multiagent/swarm_cancel.py --live --mode pair
python3 tools/multiagent/swarm_callers.py --live
```

The restore case fills three parks including a handed parent, starts a
long sibling and closes its stream after the SSE header deadline. The
cached and freshly read counts must show progress before disconnect,
with zero generated tokens. This tests cancellation during prefill after
a restore has finished. The pair case checks the surviving request and
both retries against separate cold controls. The hinted run requires a
positive shared round count.

The caller check sends five engine source files to the dedicated local
server. Use the same source snapshot for every arm. Four questions share
the file prefix. Each asks for all direct callers of one function in
those files. The checker validates the hand-reviewed answer sets with a
fixture-specific scan before dispatch. It records hashes, missing and
extra counts, and the number of exact answers. The process can complete
even when the model gives a wrong answer.

### Historical comparison regressions

`swarm_cases.py` requires the original private Git history. It reads a
specific pre-fix blob and checks its SHA-256. No working-tree files are
applied or reverted. Each trial builds a private integration directory
under `target` and removes it on exit. To exercise the checker without
starting a server, run both direct controls.

```sh
python3 tools/multiagent/swarm_cases.py --case context --arm direct
python3 tools/multiagent/swarm_cases.py --case projector --arm direct
```

For live trials use `--live --case context --arm serial --seed 1` and
repeat for `projector`. The live arms are `solo`, `serial`, `pair` and
`hints`. Use a fresh two-seat server per trial with the isolation settings
above. Enable the policy only for the hints arm. Each arm has the same
896-token ceiling and uses temperature 0.25. A failed solution has a
summary with `verified=false` and a nonzero process exit.

Each task asks for a choice among three fixed one-line changes and three
fixed regression inputs. The checker runs the historical reader and
comparator against generated benchmark metadata. It tests that the new
case fails on the original code and that all five checks pass on the
integrated copy. No model-generated program text is executed. The graph
uses separate implementation and test branches, allows one retry per
child and sends the verified diff through review and a parent tool turn.
These cases measure constrained repair and test selection. They do not
represent open-ended coding tasks.
