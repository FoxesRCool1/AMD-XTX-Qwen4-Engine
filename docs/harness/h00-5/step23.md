# Step 23 · Harness features and model capabilities

[MA08](../../../todo/2026-12-16-h00.md#ma08--alle-harness-funktionen-auf-fähigkeiten-umstellen) · [Local results](../../../bench/results/H00-20261216/step23/results.md) · [H20 assignments](../../../bench/results/H00-20261216/step23/t24.jsonl)

The local suite reopens the same journal on two scripted endpoints. The second uses a different template, tokenizer and model ID and accepts whole text replies only. A separate pair runs an isolated repair through Replay and streaming HTTP. The 15 Golden histories and 35 renders with the local 35B tokenizer match step 22 byte for byte. The full model load, rollback and performance checks belong to steps 25 and 27–29.

## Feature coverage

Paths under `crates/agent/src` identify the existing production path. The [binding tests](../../../crates/agent/src/backend/ma08.rs) check both accepted and refused capabilities.

| Area | Behavior at the model boundary | Evidence |
|---|---|---|
| H01–04 | `runtime/request.rs` chooses whole replies when streaming is unavailable. CLI and terminal share normalized events and dispatch. | Five requests per repair, four PTY scenarios and the Golden replay |
| H03/H06 | The same versioned patch, diff and Python check run in each isolated tree. | [actions](../../../tools/harness/h00_23_verify.py) compares independent file hashes, diff, test outcome, original tree and refs. All Git targets are temporary. |
| H05 | The active revision stays in the user role. The pinned rule never becomes system text. | M21 checks each of 20 rules separately after each of five reductions, changes adapter after round three, then revokes one and checks its neighbor. |
| H07 | Manual and automatic reduction use the destination template, session settings and archived sources. A change to the live plan invalidates the candidate. | [M22](../../../tools/harness/h20_compaction.py) holds publication across APPEND with and without a new pin. One start in both trials. The CLI suite also covers a competing head and failed publication. |
| H08 | `media.rs` retains source bytes and IDs. PDF and DOCX record the source MIME type separately from extracted text. | M23 delivers the PNG to the first adapter, retains its hash and refuses a follow-up on the text worker before generation. M24 rejects a changed projector and [distinguishes a broken page from an empty text layer](../../../tools/harness/media_cases.py). |
| H09 | Only a private single-seat worker may advertise native checkpoints. The [server key](../../../crates/server/src/engine_worker/snapshot.rs) includes config, model files and executable. | Exact prefix and payload checks in `snapshot/file.rs`. M21 records cold process start to first generation request separately from the two turns and reduction. No native restore timing here. |
| H10 | `swarm/capacity.rs` requires a private two-seat worker with explicit isolation, full windows, parking and sufficient headroom for replacement. All other profiles serialize. | Seat and memory boundary tests plus nine CLI cases for branch isolation, corrections, independent checks and publication. |
| H11 | `experiments/draft.rs` keeps drafts private. Submission checks the current branch head. Warm reuse requires the same fingerprint and token sequence. | M34 changes the epoch with identical IDs and changes the journal head before submission. Zero generations or tool starts in the stale-head case. |
| H12 | Local trials request diagnostics. Each journal request records the adapter, model ID hash, resource profile, seats, window, input and schema delta where applicable. | [Trial reader](../../../tools/harness/h12_trials.py) retains exit status and outstanding calls, rejects mixed or incomplete profiles and leaves historical missing data unknown. Six accounting and scoring tests. |
| TR00–09 | One catalog and permission model. Diagnostic schema cost compares two rendered prompts on the same adapter. | Byte and scalar templates produce different deltas. The MCP tests cover HTTP and stdio, with one of 100 registered tools injected. |
| D0–9 | The deterministic path survives a missing or damaged Blink bundle. A shadow suggestion cannot authorize an action. | Both optional Blink CLI tests and 40 routing tests. Per-model quality and cost comparisons remain in step 24. |
| H20 interaction | `live/delivery.rs` and `live/side.rs` use the advertised fork or queue behind Main. Local STATUS and STOP remain available during the final Side reply. | [Single-slot tests](../../../tools/harness/test_h00_ma08.py), ordered receipts, forged tool calls, partial replies and [inert review fields](../../../tools/harness/test_h20_feedback.py). |
| H20 graph | The existing journal keeps dependency edges, revocations and stop state across adapter changes. Only an eligible independent queue entry can be resumed. | A stopped APPEND stays blocked on reopening and after a new turn. Crash fixtures with pending effects and 22 local Git demo scenarios cover replay and reconciliation. |
| Research and web | [ResearchSource](../../../crates/agent/src/inference.rs) is a future interface only. | An offline fixture checks passage budget, known source IDs and untrusted text. No provider, network access, tool or citation generation was added. |
| Compression and 1M | `session/pack.rs` stores lossless history. The [AMDKV001 reader](../../../crates/server/src/engine_worker/snapshot/file.rs) checks version, layout key and payload. | The million-byte fixture round-trips text. Available inference positions are unchanged. No million-token claim. |

## Counting and admission

[Planning](step20.md) combines the valid model, worker, sequence and user limits, then applies the separate input cap and actual output reserve, internal positions and uncertainty. Prompt counts include the rendered system, messages, pins, attachment parts, schemas and generation markers. The request path compares reported usage with this count. An estimated profile retains the largest observed shortfall. A contradiction for an exact template invalidates the binding.

[Reduction](../../../crates/agent/src/context/reduce.rs) shares identical artifact previews within one call group, shortens long logs and gives optional search previews less room. It keeps call IDs and the active sequence together. Later passes extract decision and pending lines deterministically and archive completed exchanges. Every candidate starts from the original history. User instructions stay intact. The destination tokenizer checks candidates before publication. If the protected core still exceeds the limit, admission reports the missing capacity before generation.

Diagnostic schema deltas cost an extra template preview when tools are present. They add no generation. The [case records](../../../bench/results/H00-20261216/step23/cases.jsonl) include these counts for five HTTP requests. Profile IDs may differ across runs with different loopback ports. Child peak RSS is a running high-water mark. The [linked cases](../../../bench/results/H00-20261216/step23/linked.jsonl) connect the separate Rust, document, draft and live fixtures to M22, M24 and M34.

For private draft prefill, a fresh single-seat worker may spend one discarded sample on explicit opt-in. With measurements, the estimated saved prefill time must exceed the cost of one decode. Missing rates or an incompatible binding disable warm-up. No speculative tool action runs before submission.

## Live interaction and limits

During generation the serial path announces the queue. It rebuilds the captured input with no tool schemas and cache reuse disabled, budgets up to 512 output tokens and drops old Side discussion first if space is tight. The fork path can retain the original schema bytes for prefix identity. Neither path has a dispatcher. A tool response fails the Side request. Replay has no independent Side response stream. A stopped job clears queued questions, and a failed Main cannot trigger a serial follow-up.

All 56 H20 IDs have a runner or negative control in the [register](../../../bench/results/H00-20261216/step23/t24.jsonl). The prior assessment is retained separately. The current run covers 18 host or loopback cases and 17 cases in the Git demo. Eight controls check safe fallback or rejection only. E19 has no live Blink intent head. E28, E30–34 and E35 lack a verified review or reference channel. Automatic feedback stays disabled. Thirteen device cases retain their [hardware procedures](../h00-06/step11-followup.md). Queued Side completion provides no time-to-first-token guarantee.

## Repeat

Run from the repository root in Bash. The full check requires the local step 22 Golden output, tokenizer, R0 client, Blink diagnostic, Linux user namespaces, loopback and local process tracing. CI skips the isolated repair when user namespaces are unavailable. The report requires the complete run. The GPU-facing client and oracle below use scripted fixtures.

```bash
set -e
out=target/step23
mkdir -p "$out"
cargo fmt --all -- --check
cargo clippy --offline --locked --workspace --all-targets -- -D warnings >"$out/clippy.log" 2>&1
cargo clippy --offline --locked --release -p agent -p cli --features agent/native,agent/blink,agent/h20-demo --all-targets -- -D warnings >"$out/features.log" 2>&1
cargo build --offline --locked --release -p cli >"$out/build.log" 2>&1
cp target/release/crimson "$out/verified"
cargo test --release --offline --locked --workspace --exclude reference >"$out/workspace.log" 2>&1
cargo test --release --offline --locked -p agent --features native >"$out/native.log" 2>&1
cargo build --offline --locked --release -p cli --features blink >"$out/blink-build.log" 2>&1
cp target/release/crimson "$out/blink"
cargo build --offline --locked --release -p cli --features h20-demo >"$out/demo-build.log" 2>&1
cp target/release/crimson "$out/demo"
cargo build --offline --locked --release -p cli >"$out/rebuild.log" 2>&1
cmp target/release/crimson "$out/verified"
sha256sum "$out"/{verified,blink,demo} >"$out/binaries.sha256"
HARNESS_CLI="$PWD/$out/blink" HARNESS_DIAGNOSTIC="$PWD/runs/decision/diagnostic" AMD_DECISION_ASSETS="$PWD/runs/decision/assets" python3 -B tools/harness/test_cli.py -v TestAgent.test_shadow_controls_and_explicit_fallback TestAgent.test_real_shadow_one_per_turn_and_damaged_bundle >"$out/shadow.log" 2>&1
HARNESS_CLI="$PWD/$out/demo" python3 -B tools/cli/h20_git.py >"$out/git.log" 2>&1
export HARNESS_CLI="$PWD/$out/verified"
python3 -B tools/harness/h00_23_verify.py "$HARNESS_CLI" >"$out/cases.jsonl"
python3 -B tools/harness/test_h00_ma08.py -v >"$out/ma08.log" 2>&1
python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py' -v >"$out/feedback.log" 2>&1
python3 -B tools/harness/h20_oracle.py --fixture --sizes 4096 >"$out/oracle.jsonl"
( set -x; python3 -B tools/harness/h20_order.py; python3 -B tools/harness/h20_compaction.py; python3 -B tools/cli/h20.py ) >"$out/h20.log" 2>&1
python3 -B tools/cli/extensions.py >"$out/contracts.log" 2>&1
python3 -B tools/harness/h20_client_test.py >"$out/client.log" 2>&1
python3 -B tools/harness/h00_20_verify.py "$HARNESS_CLI" >"$out/budget.jsonl"
python3 -B tools/harness/h00_21_verify.py "$HARNESS_CLI" >"$out/storage.jsonl"
python3 -B tools/harness/h00_22_verify.py --processes "$HARNESS_CLI" >"$out/tools.jsonl"
python3 -B tools/harness/h00_live_safety.py "$HARNESS_CLI" --out "$out/live.jsonl"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/verified.json" >"$out/golden.log" 2>&1
python3 -B tools/harness/h00_21_report.py target/step22/verified.json "$out/verified.json" >"$out/golden.json"
python3 -B tools/harness/test_cli.py -v >"$out/cli.log" 2>&1
R0_CLI="$PWD/../AMD-Engine/runs/tool-routing/bin/r0-cli" PYTHONPATH=tools/tool-routing python3 -B -m unittest discover -s tools/tool-routing/tests -v >"$out/routing.log" 2>&1
python3 -B -m unittest discover -s tools/harness -p 'test_h12.py' -v >"$out/eval.log" 2>&1
( set -ex
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
ruff check tools/harness/{h00_23*,media_cases,test_h20_feedback,test_h00_ma08,h12_trials,h12_report,test_h12,h20_compaction,test_cli}.py
ruff format --check tools/harness/{h00_23*,media_cases,test_h20_feedback,test_h00_ma08,h12_trials,h12_report,test_h12,h20_compaction}.py
python3 -B tools/harness/test_h00_boundaries.py
python3 -B tools/harness/test_h00_architecture.py ) >"$out/check.log" 2>&1
out=target/step23; dest=bench/results/H00-20261216/step23
mkdir -p "$dest"
cp "$out"/{binaries.sha256,golden.json,{cases,budget,storage,tools,live,oracle}.jsonl,{workspace,native,clippy,features,build,check,ma08,h20,feedback,eval,routing,shadow,git,cli,contracts,golden,client}.log} "$dest"/
python3 -B tools/harness/h00_23_report.py "$dest" >"$dest/results.md"
```
