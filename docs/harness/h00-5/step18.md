# Step 18 · Adapter selection and rendering

[Work list](../../../todo/2026-12-16-h00.md) · [Evidence](../h00-06/evidence.md) · [Results](../../../bench/results/H00-20261216/step18/results.md) · [Case records](../../../bench/results/H00-20261216/step18/cases.jsonl)

**MA03 and M01–M05 passed.** The 15 frozen sessions and 35 prompt and token hashes matched step 17. Qwen4-35B-A3B returned the same answer on the local XTX. A second real checkpoint, Qwen3.8-27B, answered the same text request through a local CPU server. The requested Qwen4-27B weights were absent. This uses the alternative in MA12 §12.1. No Qwen4-27B compatibility, quality, transfer between running models or speed claim follows from these checks.

## Selecting a profile

The [registry](../../../crates/agent/src/backend/registry.rs) accepts one local model per endpoint. Choose an HTTP adapter explicitly, use an exact registered primary digest, or supply matching metadata, in that order. A conflict stops selection. The engine serves the verified layout under its own name or an alias. Synthetic engine servers declare the versioned chat protocol. An arbitrary name, a familiar substring or a context size alone no longer qualifies. The [first failing test](../../../bench/results/H00-20261216/step18/red.log) shows the former behavior.

| Profile | Selection | Rendering and limits |
|---|---|---|
| `amd-engine-chat-v1` | Native worker, engine replay, or compatible loopback worker with `--adapter engine` or automatic selection | Borrow structured messages and tool definitions. The worker applies its template. Replay keeps its estimated byte count. |
| `messages-v1` | `--adapter messages` or `meta.chat_protocol` equal to `messages-v1` with successful probes | Structured text chat only. Includes system roles and multipart text. Refuses editing, delegated runs, image data, tool history and returned tool calls. |
| `fixture-bytes-v1` | CPU tests only | JSON rows, single-letter roles, UTF-8 bytes, BOS 256, stop 257, 4,096 positions |
| `fixture-scalars-v1` | CPU tests only | Newline-separated rows, distinct role names, Unicode scalars, BOS 1,114,112, stop 1,114,113, 4,096 positions |

The private [fixture adapters](../../../crates/agent/src/backend/fixtures.rs) send only token IDs and stop IDs. They share the replay response decoder. The [chat adapters](../../../crates/agent/src/backend/adapter.rs) reject preframed input. For admission, the client asks the server to render a preview and tokenizes that preview with special parsing and no extra BOS. Generation receives the original message structure. No preview string becomes part of a message. The main turn, closing report, Side, live snapshot and speculative draft use the bound chat target. Native warm-up also goes through preparation.

The messages adapter requires one model ID, `meta.n_ctx` or `meta.engine.seq_ctx`, and the three POST routes `/apply-template`, `/tokenize` and `/v1/chat/completions`. Before sending any session material, it checks that two public markers occur once in order, changing the system role changes the rendered text, and tokenization yields IDs. This costs two previews and one tokenization once per binding. A server that rejects consecutive user messages fails this conservative test. The engine path has no additional requests. Both paths use the existing bounded response decoder and check reported prompt usage against the admitted length. No remote discovery or fallback was added.

For an already running compatible server bound to 127.0.0.1, the following commands show the profile and run one text request. Use a fresh session without tool history. Engine-only options such as reasoning effort are unsupported here.

```sh
target/step18/candidate agent doctor --backend http --port 8090 --adapter messages
target/step18/candidate agent run --port 8090 --adapter messages --session ma03 --per-call 96 --non-stream 'Reply with just the word MAPLE.'
```

## Identity and reuse

The [worker report](../../../crates/server/src/profile.rs) records the verified layout, quantization, tokenizer vocabulary, merges and token types, special IDs and framing, position parameters, renderer revision, GGUF template digest, backend build, active adapter weights and projector state. Full weight, table and projector hashing remains opt-in with `--hash-weights`. The [identity sample](../../../bench/results/H00-20261216/step18/identity.json) was collected separately with a projector and hashing enabled. The native text run used neither option.

The binding includes stable configuration and backend fields. A generic server's listing timestamp can change on each GET. Its public prompt and ID probe contributes to the fingerprint instead. Unknown weights remain unknown. Cloned handles share the binding. A conflicting refresh blocks subsequent preparation until reconnect. An undetectable replacement behind unchanged metadata remains a limitation. The public probe is cached for the binding and cannot certify server behavior on arbitrary input. HTTP has no persistent native checkpoint access. The [in-memory prefix](../../../crates/agent/src/backend/prefix.rs) is cleared on a fingerprint change and only enabled for the audited primary digest and engine adapter.

## What the tests cover

The [test names](../../../crates/agent/src/backend/registration_tests.rs) match the first five [JSONL records](../../../bench/results/H00-20261216/step18/cases.jsonl). M01 changes the primary digest under a constant alias. M02 requires a full encode after tokenizer, special-token and template changes. M03 compares two pinned ID hashes and injects a second BOS. M04 observes the requests at the router and checks tool IDs, roles and the preview boundary. M05 accepts only a metadata GET and refuses both preview and generation. Additional cases exercise conflicting selection, role collapse, unsolicited calls, image ordering and configuration changes.

The [shared turn](../../../crates/agent/tests/ma03/turn.json) contains German, English, emoji, composed and decomposed accents, an empty assistant turn, a code fence, controls, a literal role marker, multipart text and two tool results. The engine rendered 294 tokens and 300 with two more image placeholders. These are renderer checks. They do not measure vision understanding. The two synthetic alphabets produced 726 and 758 IDs. The generic profile uses the text subset and tests explicit refusal of unsupported parts.

The [real second model](../../../bench/results/H00-20261216/step18/27b.jsonl) is Qwen3.8-27B Q4_K_M with GGUF architecture and pre-tokenizer `qwen35`, 65 blocks and pad ID 248055. The engine expects `qwen4exp`, the verified 35B shard layout, the `qwen4` pre-tokenizer and pad ID 248044. There is no matching native loader, tokenizer selection, dense execution path or parity result for this 27B checkpoint. Its server used 4,096 positions, one CPU slot and reasoning disabled. The text fixture produced 73 IDs. The template hash from the GGUF matched the active server template. The harness and the [native 35B run](../../../bench/results/H00-20261216/step18/native.jsonl) each returned MAPLE with seed 11. This is a one-request correctness check per model.

## Regression coverage

The [workspace run](../../../bench/results/H00-20261216/step18/workspace.log) reported 416 passed, zero failed and 143 ignored. Three additional agent tests were included in the targeted reruns. The suites overlap. [Workspace Clippy](../../../bench/results/H00-20261216/step18/clippy.log), [native and Blink Clippy](../../../bench/results/H00-20261216/step18/clippy-native.log), formatting, line limits, [architecture](../../../bench/results/H00-20261216/step18/architecture.log) and [dependency checks](../../../bench/results/H00-20261216/step18/boundaries.log) passed locally.

The final [agent run](../../../bench/results/H00-20261216/step18/agent.log) passed 100 tests with the H18 search benchmark ignored. The [22 backend tests with native enabled](../../../bench/results/H00-20261216/step18/contracts.log) include the loopback transport and overlap with the agent tests. The default [CLI suite](../../../bench/results/H00-20261216/step18/cli.log) passed 45 tests. The two skipped tests [passed with Blink](../../../bench/results/H00-20261216/step18/blink.log) and the existing diagnostic bundle. All [10 live safety checks](../../../bench/results/H00-20261216/step18/live.jsonl), [26 portable status checks](../../../bench/results/H00-20261216/step18/status.log) and [four PTY cases](../../../bench/results/H00-20261216/step18/pty.log) passed. The [H20 client log](../../../bench/results/H00-20261216/step18/h20.log) uses a simulated worker.

The tool routing fixture used the display ID `test`. The [first R0 comparison](../../../bench/results/H00-20261216/step18/r0-before.log) found that the new client addressed that ID while the old client always sent `amd-engine`. The fixture now advertises `chat_model` as `amd-engine` separately. All [39 routing tests](../../../bench/results/H00-20261216/step18/r0.log) passed. The five serialized requests match after the existing test removes request metadata. M04 independently checks that a different alias is actually used. [Extension tests](../../../bench/results/H00-20261216/step18/extensions.log) passed over both local HTTP and stdio.

## Repeat

Run from the worktree root on top of step 17 at parent `1b51f07`. Keep the [step 17](step17.md#repeat) executable and normalized recording at `target/step17/candidate` and `target/step17/candidate.json`. The offline builds need the installed toolchain. The additional routing checks use the installed tool-routing binary, reference client and local diagnostic assets. HTTP and PTY tests require local sockets. No model is downloaded.

```sh
out=target/step18
mkdir -p "$out"
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
ruff check tools/harness/h00_18_model.py tools/harness/h00_18_verify.py
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo clippy --offline --locked -p agent --all-targets --features native,blink -- -D warnings
cargo test --release --offline --locked --workspace
cargo test --release --offline --locked -p agent
cargo test --release --offline --locked -p agent --features native backend:: >"$out/contracts.log" 2>&1
cargo build --offline --locked --release -p cli -p server
cp target/release/crimson "$out/candidate"
cargo build --offline --locked --release -p cli --features native
cp target/release/crimson "$out/native"
export HARNESS_CLI="$PWD/$out/candidate"
python3 -B tools/harness/test_h00_boundaries.py -v
python3 -B tools/harness/test_h00_architecture.py
python3 -B tools/harness/test_cli.py
cargo build --release --offline --locked -p cli --features blink
cp target/release/crimson "$out/blink"
HARNESS_CLI="$out/blink" HARNESS_DIAGNOSTIC=runs/decision/diagnostic python3 -B tools/harness/test_cli.py -v -k shadow
python3 -B tools/cli/extensions.py
PYTHONPATH=tools/tool-routing python3 -B -m unittest discover -s tools/tool-routing/tests
R0_CLI="$PWD/../AMD-Engine/runs/tool-routing/bin/r0-cli" PYTHONPATH=tools/tool-routing python3 -B -m unittest discover -s tools/tool-routing/tests -v
python3 -B tools/cli/h20.py
python3 -B tools/harness/h20_client_test.py
python3 -B tools/harness/h00_status.py "$HARNESS_CLI" target/release/crimson-server --portable
python3 -B tools/harness/h00_live_safety.py "$HARNESS_CLI" --out "$out/live.jsonl"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/candidate.json"
cmp target/step17/candidate.json "$out/candidate.json"
```

Use the installed files below or equivalent local paths. The 27B runner starts and closes a private loopback server. The native runner requires a free local XTX and checks memory and kernel messages. The verifier reruns M01–M05 from the recorded test executable, compares the recordings, renders the shared turn with both CLIs and checks the real answers against step 17. Test timings include process startup. The child memory value is a cumulative high-water mark. Missing inputs or cases fail verification.

```sh
model="$HOME/Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
projector="$HOME/Downloads/Qwen4-35B-A3B-mmproj-BF16.gguf"
other="$HOME/Downloads/Qwen3.8-27B-UD-Q4_K_M.gguf"
server="$HOME/llama.cpp-qwen4/build/bin/llama-server"
target/release/crimson-server --offline --model "$model" --mmproj "$projector" --hash-weights --print-config >"$out/engine.json"
python3 -B tools/harness/h00_18_model.py "$other" --cli "$out/candidate" --server "$server" >"$out/27b.jsonl"
python3 -B tools/harness/h00_17_native.py "$out/native" >"$out/native.jsonl"
python3 -B tools/harness/h00_18_verify.py "$out" "$model" >"$out/cases.jsonl"
python3 -B tools/harness/h00_18_verify.py --table "$out/cases.jsonl" >"$out/results.md"
```

The optional Qwen4-27B check requires an installed GGUF and compatible local server. After setting `QWEN4_27B` to that file, run `python3 -B tools/harness/h00_18_model.py "$QWEN4_27B" --cli "$out/candidate" --server "$server"`. Keep that output separate. The [checkpoint 3 limitations](../h00-06/step16-followup.md) remain open.
