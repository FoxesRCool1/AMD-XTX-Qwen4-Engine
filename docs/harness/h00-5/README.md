# Local model adapters

[Post-review checks](followup.md) · [Step 30 decisions](step30.md) · [Migration and recovery](step21.md) · [Switching](step25.md) · [Measured support](../../../bench/results/H00-20261216/step30/results.md)

## Which configuration can I use?

A profile selects a protocol. The port selects one trusted local worker.
The engine still loads one verified weight layout. A second layout requires a
separate worker. Explicit selection cannot override a conflicting fingerprint.
A server can misreport its identity. Do not bind a private session to an
untrusted port.

| Model or fixture | Backend and quantization | Tokenizer and tested size | Supported scope and evidence |
|---|---|---|---|
| Qwen4-35B-A3B | Native RX 7900 XTX, UD-IQ4_XS, Q8 KV | [qwen4, no extra BOS](../../../bench/results/H00-20261216/step18/identity.json), 65,536 positions in the switch demo | Read and patch, then compact the tool history before transfer. [One real demo](step28.md). No native 27B loader. |
| Same 35B shards | Engine HTTP on XTX, same quantization | Same tokenizer, 4,096 / 32,768 / 131,072 occupied positions on a 262,144 window in the paired test | Structured chat and tools. The [35B measurements](step29.md) cover 36 isolated edits across A/B/C, 360 exact pin answers on C, 22/60 internal text cases and 10/10 HumanEval on C. H19 and H20 remain open. |
| Qwen3.8-27B | Local llama.cpp HTTP on CPU, UD Q4_K_M | [GPT-2 BPE, qwen35 pre-tokenizer](../../../bench/results/H00-20261216/step18/27b.jsonl), 4,096 positions | Text and pins. 60/60 internal, 9/10 HumanEval. No verified tool channel, images, native checkpoint or private fork. Qwen4-27B was unavailable. |
| Unknown model | Loopback HTTP, weights unverified | Public rendering and token probes, reported limits | [Text-only or refusal](step26.md). A familiar name is insufficient. No quality evidence. |
| R1 / R2 / R3 / F | Replay, synthetic token protocols, restricted text and faulty HTTP | Byte, scalar and test-only UTF-16 frames, including a 4,096-position fixture | [State transitions and parser tests](step27.md), no inference score. Simulated pressure and a controlled OOM exercise recovery. |

Counts describe the recorded build and task. The [paired intervals, timing
and failure replay](step29.md#task-oracles) distinguish exact text,
execution and model speed. Neither a ranking nor tool equivalence follows
from the two text samples.

## Adapter walkthrough

The smallest complete example is the [UTF-16 test adapter](../../../crates/agent/src/backend/fixtures.rs).
Run these commands at repository root with the offline dependency cache.
The first test reconstructs a multilingual turn with tool results and
rejects a corrupt length. The second rejects an unknown chat format before
sending session data.

```sh
cargo test --release --offline --locked -p agent --lib ma11_checkpoint5_third_adapter
cargo test --release --offline --locked -p agent --lib m05_unknown_name
cargo build --release --offline --locked -p cli -p server
target/release/crimson agent models list --offline
python3 -B tools/harness/h00_22_verify.py --processes target/release/crimson
```

For the test server, use the two retained [step 30 binaries](step30.md#repeat).
This starts and stops its own loopback workers in synthetic projects. It
requires child tracing and Bubblewrap. It covers rejected remote URLs,
a changed digest, a server that collapses roles, an unexpected tool reply
and the three render modes. See the [seven observations](../../../bench/results/H00-20261216/step30/adapters.jsonl).

```sh
python3 -B tools/harness/h00_26_verify.py target/step30/cli target/step30/b/target/release/amd-engine
```

To add another protocol, compare the [three-file example](../../../bench/results/H00-20261216/step26/fixture.diff).
Paths below start in `crates/agent/src/`.

1. Register a format and an unambiguous selector in `backend/registry.rs`. Keep synthetic formats test-only. Probe before the first private request and revoke a changed binding. Explicit selection still requires a compatible peer.
2. Implement preparation and decoding through `backend/adapter.rs`. Choose exactly one renderer. Structured HTTP gives the worker messages and tool schemas. The preview counts input and must never be embedded as a second prompt. A token protocol must own framing, lengths and stop IDs. Preserve the observed request ID, usage, errors and cancellation.
3. Exercise the format in `backend/fixtures.rs` with [the shared turn](../../../crates/agent/tests/ma03/turn.json). Add negative cases for stale identities, mismatched groups and markup posing as a call. A new capability needs evidence at the format, worker and policy layers. The fixture establishes extensibility at this boundary. A real protocol still needs an independent worker and per-feature tests.

With an already running dedicated 35B server on loopback, use a fresh
session in a disposable workspace. This last example performs real
inference and may load weights. Observe the [XTX protocol](../../../bench/PROTOCOL.md)
first. For a trusted messages worker substitute its port, another session
name and `--profile messages`.

```sh
cli=target/release/crimson
"$cli" agent models inspect --profile engine --port 8090 --json
"$cli" agent run --session local-example --profile engine --port 8090 --non-stream 'Reply with just the word MAPLE.'
```

## Architecture and migration inventory

The [earlier graph](../h00-06/architecture.md) covers A to B. In B, Main,
closing, Side and draft constructed requests for a particular model.
The current binding lets the same runtime ask the worker for a preview,
then submit structured input. The writer owns durable selection. No model
response grants workspace or execution rights.

```mermaid
flowchart LR
  Inputs[Main, closing, Side, draft] --> Runtime
  Runtime --> Admission[Budget and session policy]
  Runtime --> Registry[Bound adapter and capabilities]
  Registry --> Transport[Replay, loopback HTTP, native]
  Transport --> Decode[Checked events and tool groups]
  Decode --> Authority[Tool permissions and evidence]
  Authority --> Writer[SQLite writer and portable journal]
  Switch[Switch coordinator] --> Registry
  Switch --> Writer
```

| Work | Current owner and decision | Evidence and remaining limit |
|---|---|---|
| MA01 | `tools/harness/h00_inventory.py` classifies the 20 B assumptions in five groups | [Original inventory](step17.md). Static matches include tests. |
| MA02 | `inference.rs`, `backend/adapter.rs`, `backend/transport.rs` separate session input, protocol and transport | [Contracts](step17.md). The engine still owns kernels and cache layout. |
| MA03 | `backend/registry.rs` selects once and binds the renderer | [M01–05](step18.md). Metadata cannot authenticate a peer. |
| MA04 | `backend/capabilities.rs` combines format, worker and policy evidence | [M06–08](step19.md). Missing evidence restricts actions. |
| MA05 | `budget.rs`, `backend/performance.rs` reserve output, internal positions and uncertainty | [M17–20](step20.md). Calibration is opt-in and process-local. |
| MA06 | `session/schema.rs`, `session/portable/` verify format 7 and plan links | [Migration](step21.md). A pre-upgrade copy is required for B. |
| MA07 | `wire.rs`, `backend/verification.rs` assemble typed events and verify tool groups | [M09–16](step22.md). Unknown effects require reconciliation. |
| MA08 | `runtime/request.rs`, `live/side.rs`, `context/` consume capabilities | [Function matrix](step23.md). Serial fallback does not prove a two-seat transition. |
| MA09 | `route/`, `backend/controller.rs` scope routing and cached decisions to the profile | [Comparison](step24.md). Keep unverified predictions in shadow. |
| MA10 | `handoff.rs`, `live/handoff.rs`, `session/selection.rs` publish a verified destination | [Transaction](step25.md). A model switch does not transfer approval. |
| MA11 | `backend/rollout.rs`, `control/` expose inspection, shadow and legacy rendering | [Fallback](step26.md). Legacy rendering is engine-only. |
| MA12 | `tools/harness/h00_27*`, `h00_28*`, `h00_29*`, `h00_30*` separate regression, demo, measurements and release review | [Gaps](step30.md#priority-and-next-checks). Keep the original C evidence separate. |

[Measured B → verification build](../../../bench/results/H00-20261216/step30/builds.json)
uses the same Clippy feature set on both sides. Production Rust grew from
344 to 377 files and from 55,190 to 60,416 estimated code lines.
Workspace edges stayed at 41 normal, 7 development and 0 build. Estimated
agent modules / edges / largest component rose from 30 / 146 / 22 to
32 / 178 / 23. Server and engine graphs stayed at 10 / 20 / 2 and
14 / 34 / 8. These are source estimates. They do not measure throughput.

The largest runtime function changed from `group` (196 Clippy lines) to
`request` (272, previously 150). Admission, retry and usage reconciliation
still share one round. The capability constructor has 257 lines. Peak
cognitive complexity rose from 31 to 33. Before splitting these paths,
repeat M17–20 and the [boundary checks](../../../tools/harness/test_h00_boundaries.py),
then compare the frozen renders and rejection counts. The successful
third adapter leaves this coupling visible.
