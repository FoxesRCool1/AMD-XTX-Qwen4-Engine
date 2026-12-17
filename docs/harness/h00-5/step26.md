# Step 26 · Local model selection, diagnostics and fallback

[CLI examples](../README.md#choose-a-local-model-profile) · [Measured results](../../../bench/results/H00-20261216/step26/results.md) · [Build hashes](../../../bench/results/H00-20261216/step26/binaries.sha256)

## Build C

The local tag `h00-c` records the working files for steps 17–26 on top of
`1b51f07` with a separate Git index. The development branch and its index
remain in place. The measured binaries report the parent revision. Use the
hashes to identify them. The 35B check uses the installed Qwen4-35B-A3B
UD-IQ4_XS pair, one native Q8 worker, 65,536 positions and seed 11. The
functional check on the RX 7900 XTX returned MAPLE. The hardware run used
the default rendering path after the other benchmark had released the GPU.
The three rendering modes were compared on loopback. Performance and
long-context acceptance belong to step 29.

The same harness also answered from a pin with the installed Qwen3.8-27B
Q4_K_M on CPU through a local messages worker. The second model has no
verified tool channel. This run covers text transfer. The full coding
scenario with a restart belongs to step 28.

## Interpreting a report

- The [registry](../../../crates/agent/src/backend/registry.rs) lists only built-in HTTP profiles. A profile identifies the contract. The port selects one worker. Native uses the engine contract and replay uses its recording. The local nickname and arbitrary server fields stay out of doctor output. Use the fingerprint to distinguish two bindings.
- `engine.capabilities.features` separates format, backend and session evidence. Disabled entries include reasons. `engine.performance.plan` gives the effective window, usable input, output ceiling, internal positions and uncertainty. `engine.cost` estimates resident bytes when heap data exists and projects decode time at the ceiling from the last positive measured rate. This excludes prefill, queuing and tool time. A missing measurement remains null. Synthetic wall times are from this invocation only. The diagnostics omit free-form worker metadata and error bodies. Calibration bypasses the agent loop and starts no session.
- A registered engine protocol supports structured tools. A reported unregistered primary digest restricts a compatible engine to text. The generic profile stays text-only even if the worker advertises tools. Its [probe](../../../crates/agent/src/backend/probe.rs) requires the same two public markers in order in both renderings, different renderings for system and user roles and nonempty tokenization. A peer can misrepresent its metadata. Only use trusted ports.
- `agent models list --offline` needs no model, server or session. Existing offline status rules remain in force. Inference, inspection, calibration and switches are refused before contacting a worker. M48 used an empty home and unavailable checkpoint. M44 bound a session to loopback, rejected an external URL and observed the original pin and pending question after template failure. A syscall observer checked for DNS and external connections.
- The [rollout](../../../crates/agent/src/backend/rollout.rs) keeps the original B contract at the template boundary. The server owns template application. Shadow compares both serialized inputs locally and sends only the original. Legacy skips projection after the same validation. Both modes refuse a messages destination. The choice lasts for the invocation. [Restoring a format 6 backup](../README.md#going-back-to-an-older-client) is a separate operation. The B executable from step 17 refused format 7 and read the restored copy with the original history.

## Checkpoint 5

The test-only UTF-16 adapter uses length-prefixed role frames, a distinct
answer marker and a separate stop ID. Its test reconstructs the multilingual
turn, checks tool definitions and results, rejects a corrupt length and
decodes the reply. A [comparison of all 143 agent files](../../../bench/results/H00-20261216/step26/fixture.diff)
immediately before and after the addition shows only adapter, registration
and fixture changes. The [isolated patch](../../../bench/results/H00-20261216/step26/checkpoint5.patch.gz)
was checked against the final source. Later diagnostic changes to the
registry are separate. No runtime, tool policy, scheduler, H20 or memory
edits were needed to add the adapter.

## Repeat

Use the offline Cargo cache, a local test socket, permission to observe
the fixture's own children and the step 17 and 25 recordings. Run in the
development worktree. For the recorded hashes the build used `1b51f07`
with C's working files. A separate checkout at the tag may embed a different
revision or path. The default CLI run skips two Blink tests which run
separately. The opt-in H18 object generator is ignored in both Rust suites.

```sh
set -e
out=target/step26
data=bench/results/H00-20261216/step26
mkdir -p "$out"
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
ruff check tools/harness/h00_26*.py
ruff format --check tools/harness/h00_26*.py
python3 -B tools/harness/test_h00_boundaries.py
gzip -dc "$data/checkpoint5.patch.gz" | git apply -R --check
cp "$data/fixture.diff" "$out/"
cargo clippy --offline --locked --release -p agent -p cli --all-targets -- -D warnings
cargo clippy --offline --locked --release -p agent -p cli --features agent/native,agent/blink,agent/h20-demo --all-targets -- -D warnings
cargo build --offline --locked --release -p cli --features native
cp target/release/crimson "$out/native"
cargo build --offline --locked --release -p cli -p server
cp target/release/crimson "$out/verified"
cargo build --offline --locked --release -p cli --features blink
cp target/release/crimson "$out/blink"
cargo build --offline --locked --release -p cli -p server
cmp target/release/crimson "$out/verified"
sha256sum "$out"/{native,verified,blink} target/release/crimson-server target/step17/b >"$out/binaries.sha256"
cargo test --release --offline --locked -p agent -p cli >"$out/unit.log" 2>&1
cargo test --release --offline --locked -p agent --features native,blink,h20-demo >"$out/native.log" 2>&1
export HARNESS_CLI="$PWD/$out/verified"
python3 -B tools/harness/h00_26_verify.py "$HARNESS_CLI" target/step17/b >"$out/cases.jsonl"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/verified.json"
python3 -B tools/harness/h00_21_report.py target/step25/verified.json "$out/verified.json" >"$out/golden.json"
python3 -B tools/harness/test_cli.py -v >"$out/cli.log" 2>&1
HARNESS_CLI="$PWD/$out/blink" HARNESS_DIAGNOSTIC="$PWD/runs/decision/diagnostic" AMD_DECISION_ASSETS="$PWD/runs/decision/assets" python3 -B tools/harness/test_cli.py -v -k shadow >"$out/blink.log" 2>&1
python3 -B tools/harness/h00_25_verify.py "$HARNESS_CLI" >"$out/switch.jsonl"
python3 -B tools/harness/test_h00_architecture.py -v >"$out/architecture.log" 2>&1
cargo build --offline --locked --release -p cli -p server
cmp target/release/crimson "$out/verified"
```

The hardware checks need the installed local weights. Follow the local
safety protocol and wait for an idle XTX before the native invocation.

```sh
python3 -B tools/harness/h00_25_models.py "$out/verified" --cpu "$HOME/llama.cpp-qwen4/build/bin/llama-server" "$HOME/Downloads/Qwen3.8-27B-UD-Q4_K_M.gguf" >"$out/text.jsonl"
python3 -B tools/harness/h00_17_native.py "$out/native" >"$out/xtx.jsonl"
python3 -B tools/harness/h00_26_report.py "$out" target/step25/verified.json target/step17/golden-b.json >"$out/results.md"
```
