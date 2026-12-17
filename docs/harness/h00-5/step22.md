# Step 22 · Streaming and tools

[MA07 and checkpoint 4](../../../todo/2026-12-16-h00.md#ma07--streaming-und-tool-protokoll) · [Results](../../../bench/results/H00-20261216/step22/results.md) · [Raw cases](../../../bench/results/H00-20261216/step22/cases.jsonl)

## One response, one decision

The [decoder](../../../crates/agent/src/wire.rs) accepts complete chat messages and the engine's single-data-line SSE dialect. It holds bytes until LF, accepts CRLF, comments and empty deltas, and requires one finish reason, usage and exactly one `[DONE]` on a stream. The [reducer](../../../crates/agent/src/wire/output.rs) consumes typed events in place. Reasoning contributes a byte count. Visible text can be shown as it arrives. Only a complete, validated response can reach the dispatcher. Dropping an open decoder cancels its local generation. Worker shutdown still requires separate confirmation.

The server continues to own [Qwen token delimiters, thinking, stops and call parsing](../../../crates/server/src/text.rs). The agent treats Markdown, web excerpts and quoted markers as data. It accepts only the structured assistant tool channel. The messages adapter and sessions without a usable tool/result contract stay text-only. During closing the agent counts usage for an unwanted tool response, discards the payload and uses the recorded facts.

The [strict reader](../../../crates/agent/src/wire/strict.rs) checks duplicate decoded keys before constructing a map, including nested and escaped names. Limits are 16 MiB per response, 32 calls, 1 MiB of arguments per call, 512 bytes each for name and ID, 64 levels and 262,144 values per JSON document. The same reader checks replay files, MCP envelopes, tool arguments and task-pipe receipts. A malformed envelope ends the generation. With `--close-turns`, an invalid argument group may get up to two corrective requests before any of its tools run. Each request consumes the normal inference budget.

## Identity and authorization

* Calls are assembled by index. The engine starts each call with its ID and function name. Multiple argument streams may interleave. A changed or duplicate ID, missing index or conflicting finish aborts the group. The journal stores `call_id` as generation plus index and retains `id` for the provider. The [portable journal](../../../crates/agent/src/session/portable.rs) and audit read historical IDs when `call_id` is absent. Format 7 is unchanged.
* The routing duplicate cache resets for each request. The previous T04 test expected an ID to be reserved across a user turn. Its [replacement](../../../tools/tool-routing/tests/test_agent.py) covers both reuse in a fresh request and rejection of duplicate IDs within one response. Reusing an external ID never authorizes an operation. Read memoization and one-shot MCP grants retain their own scopes.
* The [canonical function contract](../../../crates/agent/src/tools/schema.rs) covers the existing native, filesystem, Git diff, task-pipe and MCP tools. The engine accepts the function schema directly. The fixture adapters encode that schema as separate role rows. An unrepresentable required field, name collision or unsupported schema keyword fails closed. Local validation uses the original contract even if the worker ignores a constraint. Direct MCP follows JSON Schema's open-object default. Routing keeps its stricter allow-list, checks the selected contract hash, rights and handle target again, and MCP checks current configuration, approval and schema. No research tools were added.
* The [dispatcher](../../../crates/agent/src/runtime/group.rs) validates the group before running it. Path, workspace version, read handles, rights and active plan checks still apply. The optional pair of snapshot reads records its intent before launching workers. With parallel calls disabled, independent reads run in index order. An action that may depend on an earlier result gets `executed: false` and requires a fresh request after result delivery.
* The journal records intent before dispatch and closes it on a known result or confirmed cancellation before dispatch. A lost MCP acknowledgement, external deadline or missing task-pipe result leaves the call pending. Inspect the target and session before restoring. [Recovery](../README.md#tool-responses-and-interruptions) cannot undo an external effect.

## Evidence and limits

The [wire tests](../../../crates/agent/src/wire/ma07.rs) cover every split of a small UTF-8 SSE response, bytewise interleaving and a reference recognizer with seed 22 and at least 10,000 transitions. The [two fixture adapters](../../../crates/agent/src/backend/fixtures.rs) encode one task differently and consume the same list result. Only the main path reads and stores the artifact. No durable shadow session is created. The [loopback cases](../../../tools/harness/h00_22_verify.py) check the on-disk journal, file manifest, Git refs, local bare remote, network attempts and request bodies independently. Each case audits the resulting history. Child peak RSS in the JSONL is the running high-water mark for child processes.

The first adapter test omitted the temporary object directory needed by `list_files`. The [failure](../../../bench/results/H00-20261216/step22/initial-contracts.log) led to a fixture that verifies the single stored artifact. An [intermediate Golden comparison](../../../bench/results/H00-20261216/step22/initial-golden.log) caught a missing 20-token usage event in `blocked-turn`. The [final run](../../../bench/results/H00-20261216/step22/golden.json) matches step 21 byte for byte. The 35B check used the installed tokenizer and scripted responses. All new measurements were on CPU. Model quality and XTX performance remain separate checks.

## Repeat

Run from the repository root. The full comparison uses step 21's saved output, the local R0 client, the installed tokenizer and the local Blink diagnostic. Linux process tests need loopback sockets, tracing of test children and isolated user namespaces. CI runs the wire and adapter cases and the six CLI cases without a model.

```sh
set -e
out=target/step22
mkdir -p "$out"
cargo build --offline --locked --release -p cli
cp target/release/crimson "$out/verified"
cargo test --release --offline --locked -p agent ma07 >"$out/contracts.log" 2>&1
cargo build --offline --locked --release -p cli --features blink
cp target/release/crimson "$out/blink"
cargo build --offline --locked --release -p cli
cmp target/release/crimson "$out/verified"
export HARNESS_CLI="$PWD/$out/verified"
python3 -B tools/harness/h00_22_verify.py "$out" >"$out/cases.jsonl"
python3 -B tools/harness/h00_21_verify.py "$HARNESS_CLI" >"$out/storage.jsonl"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/verified.json" >"$out/golden.log" 2>&1
cmp target/step21/verified.json "$out/verified.json"
python3 -B tools/harness/h00_21_report.py target/step21/verified.json "$out/verified.json" >"$out/golden.json"
python3 -B tools/harness/h00_live_safety.py "$HARNESS_CLI" --out "$out/live.jsonl"
python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py'
HARNESS_CLI="$PWD/$out/blink" HARNESS_DIAGNOSTIC="$PWD/runs/decision/diagnostic" AMD_DECISION_ASSETS="$PWD/runs/decision/assets" python3 -B tools/harness/test_cli.py -v TestAgent.test_shadow_controls_and_explicit_fallback TestAgent.test_real_shadow_one_per_turn_and_damaged_bundle
python3 -B tools/cli/extensions.py
R0_CLI="$PWD/../AMD-Engine/runs/tool-routing/bin/r0-cli" PYTHONPATH=tools/tool-routing python3 -B -m unittest discover -s tools/tool-routing/tests -v
python3 -B tools/harness/test_cli.py -v
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
ruff check tools/harness/h00_22*.py
ruff format --check tools/harness/h00_22*.py
python3 -B tools/harness/test_h00_boundaries.py
python3 -B tools/harness/test_h00_architecture.py
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo clippy --offline --locked --release -p agent -p cli --features agent/native,agent/blink,agent/h20-demo --all-targets -- -D warnings
cargo test --release --offline --locked --workspace --exclude reference >"$out/workspace.log" 2>&1
cargo test --release --offline --locked -p agent --features native >"$out/native.log" 2>&1
python3 -B tools/harness/h00_22_report.py "$out" >"$out/results.md"
```
