# Step 25 · Transactional model selection

[CLI and chat syntax](../README.md#change-the-model-for-one-session) · [Results and limits](../../../bench/results/H00-20261216/step25/results.md) · [MA10](../../../todo/2026-12-16-h00.md#ma10--modellwechsel-als-transaktion)

## What changes

The session owner selects an already configured worker on a numeric loopback port. The target can load its weights lazily. No model path, remote URL, download or automatic provider fallback is accepted. A native worker can be the source. Returning to the native checkpoint uses a local HTTP server running those weights. The native startup routine can terminate the process on invalid options, so the switch never invokes it to load an arbitrary new file.

1. The [preview](../../../crates/agent/src/handoff/projection.rs) checks capabilities, policy, protocol, window, separate limits, media and tool history. It estimates cold input from local serialized bytes divided by four. Unknown time, memory and source facts remain null. The default destination of a legacy session comes from its launch options. Only an explicit switch persists a new selection.
2. The [live driver](../../../crates/agent/src/live/handoff.rs) keeps accepting input while the writer switches. A switch request drops the old generation before any partial arguments can run. Pending corrections follow the existing ordered plan. The next agent request rechecks them before execution. The dispatcher waits for started tools. For a single completed operation, it holds its result while the new model is validated against the complete pair. In the journal the switch can precede the receipt. The original execution ID stays pending until publication. A crash in this interval requires reconciliation and blocks automatic retries. Multiple calls settle as a group.
3. The [writer](../../../crates/agent/src/session/selection.rs) reloads the durable head, verifies its journal digest, objects, pins and task graph, and refuses an unknown open effect. This immutable revision is the recovery point. Existing evidence and approval rules remain in force. A switch grants no tool rights.
4. The [transaction](../../../crates/agent/src/handoff.rs) only sleeps a private worker. It waits for release and verifies health. Shared HTTP workers keep ownership of their allocation. A tool-free OK probe triggers lazy load before any user content is rendered. The probe bypasses the agent loop and output feed.
5. The candidate must retain its fingerprint after loading and validation. The target renders a fresh projection including a continuation, pin frames, supported attachments and current tool schemas. The harness verifies ordered text, tool names, matched calls and results, tokenizes that rendering and checks the target budget. Oversized input requires explicit compaction or a lower output reservation. There is no automatic history rewrite during the switch.
6. A single SQLite transaction publishes the event, journal digest, head and report. The global event sequence is the epoch. Branch restore cannot change the active destination. In memory the old registry and its decoders expire, prefix and side caches reset, and routing reranks. Reopening checks the stored fingerprint before presenting session data. A changed instance or renderer requires a new explicit selection. Loopback identity relies on the server's reported metadata and protocol probes. Only authorize trusted ports.
7. Pre-commit failures leave the old selection in place. If the private worker was loaded, rollback wakes it and runs the same load test. A failed reload revokes the worker and leaves the previous journal readable. Reopen with a healthy worker. STOP keeps the job locked and can leave the private worker asleep. A new task or explicit live resume follows the existing H20 rules.

Use this client for sessions with a `model_switch` event. Format 7 stays in place. Earlier clients do not enforce the new destination and their full audit can reject the new typed event. Keep a separate pre-switch copy for a downgrade.

## What was measured

[Loopback trials](../../../tools/harness/h00_25_verify.py) inspect real requests, SQLite events, a suspended check child, user input and refused transfers. The short serial fixture changes the template, token count and window. The text fixture uses the messages adapter. The 100 switches exercise these HTTP profiles. They do not establish the M50 resource or fork endurance target.

[Crash trials](../../../tools/harness/h00_25_faults.py) terminate a fresh process on entry to and return from every observed connection, positional SQLite write, data sync, truncate and unlink during the switch. Each restart checks database integrity, coincident head, report and binding, the original pin and the worker actually contacted. A separate child exits on private rollback. Physical power loss remains untested.

The [hardware trial](../../../tools/harness/h00_25_models.py) starts with 35B, injects a synthetic OOM response, checks reload and compares output. It then switches to the installed Qwen3.8-27B in CPU-only mode and returns to the same 35B weights via HTTP. Qwen4-27B is unavailable locally. An earlier 128K attempt reached the native worker budget limit on startup, with 0.477 GiB requested and 0.379 GiB available. The final functional run uses the 65,536-position Q8 configuration from step 17. Step 29 owns long-context performance. The second model has no verified tool channel.

## Repeat

Use the working tree based on `1b51f07`, the local Cargo cache, loopback and permission to trace the fixture's own child processes. Build the same package set for the byte comparison. The CLI-only build has a different dependency feature set.

```sh
set -e
out=target/step25
mkdir -p "$out"
cargo build --offline --locked --release -p cli -p server >"$out/build.log" 2>&1
cp target/release/crimson "$out/verified"
cargo build --offline --locked --release -p cli --features native >"$out/native-build.log" 2>&1
cp target/release/crimson "$out/native"
cargo build --offline --locked --release -p cli --features blink >"$out/blink-build.log" 2>&1
cp target/release/crimson "$out/blink"
cargo build --offline --locked --release -p cli -p server >"$out/repeat.log" 2>&1
cmp target/release/crimson "$out/verified"
echo 'Identical CLI after rebuild with same package set' >>"$out/repeat.log"
sha256sum "$out"/{native,verified,blink} target/release/crimson-server >"$out/binaries.sha256"
cat "$out/binaries.sha256"
cargo test --release --offline --locked -p agent -p cli >"$out/unit.log" 2>&1
cargo test --release --offline --locked -p agent --features native,blink,h20-demo >"$out/native.log" 2>&1

( set -ex
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
ruff check tools/harness/h00_25*.py
ruff format --check tools/harness/h00_25*.py
python3 -B tools/harness/test_h00_boundaries.py
python3 -B tools/harness/test_h00_architecture.py
) > "$out/check.log" 2>&1
cargo clippy --offline --locked --release -p agent -p cli --all-targets -- -D warnings > "$out/clippy.log" 2>&1
cargo clippy --offline --locked --release -p agent -p cli --features agent/native,agent/blink,agent/h20-demo --all-targets -- -D warnings > "$out/features.log" 2>&1

export HARNESS_CLI="$PWD/$out/verified"
python3 -B tools/harness/h00_25_verify.py "$HARNESS_CLI" >"$out/cases.jsonl"
python3 -B tools/harness/h00_25_faults.py "$HARNESS_CLI" >"$out/faults.jsonl"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/verified.json" >"$out/golden.log" 2>&1
python3 -B tools/harness/h00_21_report.py target/step24/verified.json "$out/verified.json" >"$out/golden.json"
python3 -B tools/harness/h00_live_safety.py "$HARNESS_CLI" --out "$out/live.jsonl" >"$out/live.log" 2>&1
python3 -B tools/harness/test_cli.py -v >"$out/cli.log" 2>&1

HARNESS_CLI="$PWD/$out/blink" HARNESS_DIAGNOSTIC="$PWD/runs/decision/diagnostic" AMD_DECISION_ASSETS="$PWD/runs/decision/assets" python3 -B tools/harness/test_cli.py -v -k shadow >"$out/blink.log" 2>&1
```

Run the following separately on an idle local XTX with the installed checkpoints and the step 17 safety checks. The CPU-only invocation can also run independently.

```sh
timeout 300 python3 -B tools/harness/h00_25_models.py target/step25/native --roundtrip "$HOME/llama.cpp-qwen4/build/bin/llama-server" "$HOME/Downloads/Qwen3.8-27B-UD-Q4_K_M.gguf" target/release/crimson-server >target/step25/final.jsonl
python3 -B tools/harness/h00_25_models.py target/step25/verified --cpu "$HOME/llama.cpp-qwen4/build/bin/llama-server" "$HOME/Downloads/Qwen3.8-27B-UD-Q4_K_M.gguf" >target/step25/text.jsonl
```
