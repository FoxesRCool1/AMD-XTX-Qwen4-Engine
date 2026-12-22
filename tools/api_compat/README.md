# API regression tests

Keep the public HTTP contract independent of GPU scheduling. Start from a
checkout that includes reasoning usage, per-request slot assignment and
the final Messages usage update. Build tests into a dedicated Cargo target
directory. The default test level needs neither a GPU nor model weights.

Use synthetic conversations, inert tool definitions and generated images.
Never replay a private request. Keep execution logs outside the source tree.
A scripted cache count tests accounting only. Check actual reuse, concurrency,
cancellation and vision separately on the local server.

## Contract sources

* [Chat Completions](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create)
  defines finish reasons, parallel calls and the optional usage chunk with
  empty choices. [Structured Outputs](https://developers.openai.com/api/docs/guides/structured-outputs)
  defines schema enforcement separately from extracting JSON.
* [Messages](https://platform.claude.com/docs/en/api/messages/create)
  distinguishes a matched stop sequence from the natural end of a turn.
  Keep [tool errors](https://platform.claude.com/docs/en/agents-and-tools/tool-use/handle-tool-calls)
  associated with the corresponding tool use.
  [Streaming](https://platform.claude.com/docs/en/api/messages-streaming)
  uses indexed blocks, partial JSON strings and cumulative final usage.

Verify the wire first. SDK accessors and stream accumulators may expose
different fields. Treat each of those observations separately. A failure
after HTTP headers must remain a terminal error even when some text arrived.

## Run the suite

Run from the repository root with the project's Rust and shader build
prerequisites, Python 3.12 or newer and permission to bind a local TCP
socket. The CPU runner needs only the Python standard library. The fixture
binds an ephemeral port on `127.0.0.1`. It is an ignored integration test
that the runner invokes explicitly. It never loads a real model.

```sh
python3 -B tools/api_compat/run.py
python3 -B tools/api_compat/run.py --full
```

The first command is the pull-request check. It pairs 51 scripts across
JSON and SSE. The second runs all 2,304 IDs. CI uses it on main and master.
Run the full matrix before release. Both commands also execute focused
Rust cases and evaluator self-tests. Pass `--out NEW_DIRECTORY` to retain
a run at a chosen location. Each run requires a fresh directory. The
default is under `target/api-compat`. Add `CARGO_NET_OFFLINE=true`
when Rust dependencies are already cached.

`cases.py` freezes the request, generator input, required capabilities and
expected result per case. The full set has 576 IDs per API and transport,
3,456 client turns and 576 intentional disconnects. The worker must observe
the disconnect. The peer in a two-client disconnect case must finish.
The fixture uses the real tokenizer with a byte vocabulary and real template,
image preprocessing, HTTP handlers, parser and response encoders. It supplies
the generated token IDs, cache counters, timings and failures. Budget
cases check the forwarded budget and a scripted forced close. The suite
does not measure throughput, train the model or exercise a GPU scheduler.

A run fails on absent IDs, ambiguous completion, mismatched counts, unexpected
HTTP status, SDK failure or unverified cancellation. `expected.jsonl` and
`results.jsonl` cover HTTP. The `fixture-` files map extra IDs to exact Rust
tests, assertions and `fixture.log`. `sdk-expected.jsonl` records client cases.
`sdk-coverage.csv` reports per-client outcomes. An unavailable requested SDK
is `BLOCKED` and causes a nonzero exit. Unselected levels have zero counts.
The manifest, report and handoff include the revision, result and rerun
command. The offline audit expects the same revision and fixture inputs.

## Official SDKs

Tested with Python 3.12.12, Node.js 26.13.1 (native TypeScript execution),
npm 12.2.3 and TypeScript 6.0.3. Install into a separate directory. Add
`--offline` to the uv and npm install commands for a populated local cache.

```sh
SDK="$(mktemp -d)"
mkdir -p "$SDK/sdk-ts"
uv venv --python 3.12.12 "$SDK/sdk-py"
uv pip install --python "$SDK/sdk-py/bin/python" -r tools/api_compat/sdk/requirements.txt
cp tools/api_compat/sdk/package*.json "$SDK/sdk-ts/"
npm ci --ignore-scripts --no-audit --no-fund --prefix "$SDK/sdk-ts"

RUN="$SDK/release"
python3 -B tools/api_compat/run.py --full --sdk-root "$SDK" --out "$RUN"
python3 -B tools/api_compat/audit.py "$RUN"
```

Use these exact base URLs. `PORT` is the ephemeral fixture port. Test clients
run with a temporary home, a dummy key, an exact POST target and zero retries.
The suite records synthetic bodies and the server request ID. It never copies
credential headers.

| Client | Version | Base URL | `crimson` in final stream helper |
| --- | --- | --- | --- |
| Python `openai` | 3.68.0 | `http://127.0.0.1:PORT/v1` | Absent |
| Python `anthropic` | 0.84.0 | `http://127.0.0.1:PORT` | Absent |
| TypeScript `openai` | 6.47.0 | `http://127.0.0.1:PORT/v1` | Present |
| TypeScript `@anthropic-ai/sdk` | 0.91.1 | `http://127.0.0.1:PORT` | Absent |

Each client runs JSON and SSE for plain text, user stop, thinking, warm
usage, a tool call, a follow-up carrying the actual call plus an inert error
result, and an invalid limit. All four clients retain final usage and the
opted-in diagnostics on individual finish chunks or `message_delta` events.
Read those events before using the final helper. For raw access the tests
use an HTTPX response hook or a cloned Fetch response. Messages helpers can
filter `ping`. Check live progress on the raw stream. The runner compares
the parsed objects, the reconstructed final response and the wire separately.
For a reported regression, first add a failing minimal fixture to the
appropriate Rust test module and register it in `checks.py`. Include an
evaluator mutation when the failure escaped detection.

## Checking the examples

With a completed SDK run, verify the normalized default and diagnostic
responses in [the API guide](../../docs/api-compatibility.md).

```sh
python3 -B tools/api_compat/examples.py "$RUN" --check
```

Omit `--check` to refresh only the example section from an audited run.

## Local device acceptance

Follow the local GPU admission, model, memory and fault checks in
[the project rules](../../CLAUDE.md) and [the benchmark protocol](../../bench/PROTOCOL.md).
The caller owns the exclusive reservation, server process, monitoring and
cleanup. Use a private, freshly started loopback server and a fresh output
directory per mode. Never point these probes at a shared service. Both modes
send synthetic input and ignore generated tool suggestions.

```sh
python3 -B tools/api_compat/hardware.py --mode text --port "$PORT" --out "$TEXT_RUN"
python3 -B tools/api_compat/hardware.py --mode image --port "$PORT" --out "$IMAGE_RUN"
```

The text mode needs two resident slots and a working RAM prompt cache.
It compares eight JSON/SSE pairs, checks warm usage, observes two simultaneously
active tasks, closes one stream and checks that the peer finishes and the
disconnect counter advances. The image mode needs a loaded projector. It
checks an inline GIF on Chat JSON and Messages SSE, including the image token
count and encoder invocation. It does not evaluate vision quality. Separate
device runs are required after changes to scheduling, reuse or image handling.
