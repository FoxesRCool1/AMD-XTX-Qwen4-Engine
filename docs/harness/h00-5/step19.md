# Step 19 · Capability discovery

[Work list](../../../todo/2026-12-16-h00.md) · [Evidence index](../h00-06/evidence.md) · [Cases](../../../bench/results/H00-20261216/step19/results.md) · [JSONL](../../../bench/results/H00-20261216/step19/cases.jsonl)

**MA04 and M06–M08 passed.** The [initial failures](../../../bench/results/H00-20261216/step19/red.log) showed that a JSON request could pass on a declaration alone and an old binding survived changed capabilities. The new tests use private loopback endpoints, a scripted router and two incompatible token alphabets. A separate local RX 7900 XTX check exercised an actual unload and reload.

## Inspecting a binding

For an already running local server, use the following commands. The first reads the listing and health. The messages adapter also checks the template and tokenizer with public text. The second explicitly requests synthetic inference and may load a lazy worker. The third restricts the session to text responses without tools.

```sh
target/step19/candidate agent doctor --port 8090
target/step19/candidate agent doctor --port 8090 --probe-json
target/step19/candidate agent doctor --port 8090 --no-tools --non-stream --per-call 96
```

Read `engine.capabilities.features` in the JSON output. Inside chat, `/engine capabilities` also includes the current `binding` when available. Opening that view performs no discovery or inference. Schema 1 records the format, backend and session separately. Each row gives the effective decision, its reason and any numeric limit. `valid_for` names the binding fingerprint. The [report](../../../crates/agent/src/backend/capabilities/report.rs) is built on demand. No capability table goes into model input or the journal.

| State | Meaning |
|---|---|
| `unknown` | No evidence for this binding |
| `unsupported` | The adapter lacks the representation, the worker disabled the operation or the session disallows it |
| `declared` | The registered protocol or the worker advertises the operation |
| `verified` | A local invariant or a semantic test supports this specific claim |
| `blocked` | A response contradicted the contract. Reconnect and verify again |

The [matrix](../../../crates/agent/src/backend/capabilities.rs) retains the registered chat contracts from step 18. Existing chat operations can use their versioned protocol declaration. Optional JSON object mode requires a successful probe. An unknown, unsupported or blocked prerequisite denies the operation. Numeric limits use the minimum applicable bound. The session's output cap and window cannot raise a worker limit. The `quality` section leaves tool validity, task success and pin compliance unknown until measured for the profile.

A worker can publish `meta.capabilities` or `meta.engine.capabilities` in its one-model listing. If both are present they must agree. The recognized v1 options include boolean `system`, `tools`, `tool_results`, `parallel_calls`, `images`, `streaming` and `json_object`, plus a positive integer `max_output_tokens`. For example, a worker can declare the following subset.

```json
{"schema":1,"tools":false,"streaming":true,"max_output_tokens":256,"json_object":true}
```

A missing tool result channel disables the tool loop. The messages adapter stays text-only even if the worker advertises tools. `--no-tools` suppresses tool schemas, rejects incompatible history and refuses unsolicited structured calls. The existing per-tool policy still validates each call. Editing requires isolated edit mode and running a project check requires an approved check. Server metadata cannot grant either permission.

## Verification and expiry

The [JSON probe](../../../crates/agent/src/backend/verification.rs) compares a plain echo with the same request carrying only the additional JSON option. It expects MA04 followed by a strict single-field object with that echo. Both replies must finish normally within the token limit. A repeated plain response, a forged tool call or invalid structure fails verification. The probe allows at most two non-streaming requests, 32 output tokens each, 16 KiB per response and ten seconds overall. A smaller time budget applies immediately. Fewer than 32 tokens per call or 64 total refuses the probe before generation. It sends no tool definitions, user material or session metadata. The host checks a normal structured response again before delivery. A later contradiction blocks JSON across clones. Transport errors and timeouts cannot prove support.

The [registry](../../../crates/agent/src/backend/registry.rs) includes endpoint, instance, reported driver, slots, reload identity and capability declarations in its binding. A conflicting refresh revokes clones and generation handles and requires a fresh connection. A prompt usage mismatch also revokes the binding. The [engine](../../../crates/server/src/engine_worker.rs) increments its worker epoch when it releases a loaded decoder. The first lazy load preserves the epoch. With unchanged mappings, the next inspection after an unload replaces the profile, discards probe evidence and invalidates previous handles. The prefix cache follows the fingerprint.

Evidence is in memory for the current binding. A separate doctor process confers no rights on a later run. A compatible endpoint that hides a replacement behind identical metadata and behavior cannot be distinguished. Detection occurs on inspection or a contradictory response. No extra GET runs per token or generation. A conservative echo test can reject a model that fails the control instruction. It establishes only the tested non-streaming object behavior. Schema enforcement, a full tool protocol, adaptive scheduling and the remaining UI and harness migration belong to later steps.

## Checks

* **M06** uses a real loopback server returning HTTP 200 and prose. The JSON feature changes from declared to blocked. A second probe and a structured request cannot reach the server. An independent process observer checked four doctor reports including a forged echo call, two insufficient budgets and one offline refusal. Only the CLI executed. There were no writes, new sessions or external connections.
* **M07** changes tool availability under the same URL. A clone loses access. A fresh binding accepts text and rejects tools. Separate [tests](../../../crates/agent/src/backend/capability_tests.rs) cover changed driver, slots, endpoint, worker epoch, stale in-flight replies, usage disagreement and conflicting declarations.
* **M08** interleaves two replay sessions at barriers over two pin revisions each. The oracle independently counts the expected UTF-8 bytes and Unicode scalars, checks the rendered pin and rejects a foreign pin or answer.
* **Local models** · The 35B HTTP worker changed epoch from 0 to 1 after unload. The next generation had the same answer hash. The [native 35B](../../../bench/results/H00-20261216/step19/native.jsonl) and [CPU HTTP Qwen3.8-27B](../../../bench/results/H00-20261216/step19/27b.jsonl) each returned MAPLE with seed 11. The latter remains a text-only comparison. JSON verification and changed tool support were tested with fixtures. These runs give no performance or model-quality estimate.
* **Regression** · All [15 normalized sessions](../../../bench/results/H00-20261216/step19/golden.log) including 35 rendered requests matched step 18 byte for byte. The report hash was `5a584393b86b0f954e89ae8f4a1634a930f87f32b1f3aef7c56319ee6ee76d8d`. The [32 native-feature backend tests](../../../bench/results/H00-20261216/step19/contracts.log) include the scripted native router. The existing CI backend command includes these CPU tests.
* **CLI and controls** · [45 default CLI tests](../../../bench/results/H00-20261216/step19/cli.log), the [two remaining tests with Blink](../../../bench/results/H00-20261216/step19/blink.log), [26 portable status cases](../../../bench/results/H00-20261216/step19/status.log) and [10 live safety cases](../../../bench/results/H00-20261216/step19/live.jsonl) passed. The previous checkpoint restrictions remain open.

## Repeat

Run from the checkout at parent `1b51f07` with the step 17–19 working changes, local Cargo cache and the saved step 18 recording. Loopback sockets are required. The CLI observer also needs permission to trace its own children. The first [workspace run](../../../bench/results/H00-20261216/step19/workspace.log) reached the execution time limit in the CPU vision tests. The completed reference suites through `video` are in that log. The remaining suites were run separately, along with a repeat of all other crates. Final package runs include the chat panel and budget checks. Test counts overlap.

```sh
set -e
out=target/step19
mkdir -p "$out"
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
ruff check tools/harness/h00_19_verify.py
ruff format --check tools/harness/h00_19_verify.py
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo clippy --offline --locked -p agent --all-targets --features native,blink -- -D warnings
cargo test --release --offline --locked --workspace
# Split recovery after the reference video suite
cargo test --release --offline --locked --workspace --exclude reference
cargo test --release --offline --locked -p reference --test vit --test vit_llm
cargo test --release --offline --locked -p reference --doc
cargo test --release --offline --locked -p agent
cargo test --release --offline --locked -p server -p cli
cargo test --release --offline --locked -p agent --features native backend:: >"$out/contracts.log" 2>&1
cargo build --offline --locked --release -p cli -p server
cp target/release/crimson "$out/candidate"
cargo build --offline --locked --release -p cli --features native
cp target/release/crimson "$out/native"
export HARNESS_CLI="$PWD/$out/candidate"
python3 -B tools/harness/h00_19_verify.py "$out" >"$out/host.jsonl"
python3 -B tools/harness/test_h00_boundaries.py -v
python3 -B tools/harness/test_h00_architecture.py -v
python3 -B tools/harness/test_cli.py
python3 -B tools/harness/h00_status.py "$HARNESS_CLI" target/release/crimson-server --portable
python3 -B tools/harness/h00_live_safety.py "$HARNESS_CLI" --out "$out/live.jsonl"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/candidate.json"
cmp target/step18/candidate.json "$out/candidate.json"
cargo build --offline --locked --release -p cli --features blink
cp target/release/crimson "$out/blink"
HARNESS_CLI="$PWD/$out/blink" HARNESS_DIAGNOSTIC=runs/decision/diagnostic python3 -B tools/harness/test_cli.py -v -k shadow
cargo build --offline --locked --release -p cli -p server
cmp target/release/crimson "$out/candidate"
```

The following checks require the installed checkpoints and a free local XTX. The reload runner owns its private server on port 18094 and checks memory and driver messages. The 27B runner starts a separate local CPU server. The case table requires all three named Rust cases, the observed CLI and the real reload. Child peak memory is the cumulative high-water mark. Wall times include process startup.

```sh
python3 -B tools/harness/h00_19_verify.py "$out" --reload target/release/crimson-server >"$out/reload.jsonl"
cat "$out/host.jsonl" "$out/reload.jsonl" >"$out/cases.jsonl"
python3 -B tools/harness/h00_19_verify.py "$out" --table >"$out/results.md"
python3 -B tools/harness/h00_17_native.py "$out/native" >"$out/native.jsonl"
python3 -B tools/harness/h00_18_model.py "$HOME/Downloads/Qwen3.8-27B-UD-Q4_K_M.gguf" --cli "$out/candidate" --server "$HOME/llama.cpp-qwen4/build/bin/llama-server" >"$out/27b.jsonl"
```
