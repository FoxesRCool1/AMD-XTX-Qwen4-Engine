# Step 17 · Model assumptions and inference contracts

[Work list](../../../todo/2026-12-16-h00.md) · [Evidence](../h00-06/evidence.md) · [Local results](../../../bench/results/H00-20261216/step17/)

**MA01 and MA02 passed for the existing chat path.** The 15 synthetic sessions matched the pre-change client byte for byte after fixture normalization. All 35 rendered prompt and token hashes also matched A. One real streaming request on each build returned the same answer on the XTX. This is a correctness check. The [restrictions from checkpoint 3](../h00-06/step16-followup.md) still apply.

## Baselines

The checkout was clean on `feat/h00-5-model-agnostic-harness` at `1b51f07`, also the tip of `feat/h00-harness`. B in the comparison means this checkout including the storage, work and Side follow-ups. The fallback stays at `h00-b-rc2`. No changes were imported from the separate `harness` checkout. The workspace still has 17 crates, the same features and lock file, and no new dependency. Both CLI builds report the parent revision. Use the SHA-256 values in [golden.jsonl](../../../bench/results/H00-20261216/step17/golden.jsonl) to distinguish them.

The [scanner](../../../tools/harness/h00_inventory.py) verifies the location and rule of all 275 individual entries from [A](../../../bench/results/H00-20261216/model-a.json) and 263 from [phase 3](../../../bench/results/H00-20261216/phase3/model-b.json). It also scans the implementation areas previously counted only in aggregate, inline tests, configuration, training and evaluation scripts, and benchmark workloads.

| Source | Revision | All matches | Agent matches | Core assumptions to migrate |
|---|---|---:|---:|---:|
| A | `e57b2b8` | 4,780 | 213 | 20 |
| Phase 3 inventory | `8a77ee4` | 5,016 | 219 | 20 |
| B fallback | `ec6da88` | 5,014 | 217 | 20 |
| B with follow-ups | `1b51f07` | 5,016 | 218 | 20 |
| Step 17 | local build | 5,044 | 222 | 20 |

The [TSV](../../../bench/results/H00-20261216/step17/inventory.tsv.gz) has one entry per matching rule and line. The [counts](../../../bench/results/H00-20261216/step17/inventory.json) include overlapping rules. Symbols use the nearest declaration and callers name the consuming path. These are static classifications. A parser hit can be host validation, a window-sized number can limit a file, and a fixture can repeat a production constant. Excluded inputs include private runs, generated Unicode data and archived logs. The draft vocabulary has a single table entry. The test column identifies the regression to use, including future tests.

## Decisions for the migration

Paths below start in `crates/agent/src` unless qualified. Context and output checks that were scattered across the CLI and controls in A now share `budget.rs`. B still couples five request constructors to the local model alias. The 20 marked lines group into five decisions.

| File and symbol | Consumer | Assumption and replacement | Verification and step |
|---|---|---|---|
| `runtime.rs::drive`, `runtime/closing.rs::close`, `history.rs::side`, `live/side.rs::from_state`, `experiments/draft.rs::draft` | Main, closing, Side and draft turns | Bind the worker's exact identity instead of emitting the fixed model alias in five places | Golden sessions, M01–05, 18 and 23 |
| `context.rs::breakdown`, `runtime/request.rs::request`, `route.rs::refresh`, `media.rs::attach_bytes`, `skills.rs::command`, `ui/dashboard.rs::context_rows` | Context report, skills, routing and UI | Seven lines assume four bytes per token. Replace estimates and the label together. Admission already counts the rendered input | M17–20, 20 |
| `control.rs::command` | CLI and TUI model view | Derive the supported model description from the validated profile | M06–08, 19 and 23 |
| `media.rs::expand` | Attachment admission | Replace the projector flag and its diagnostic with verified image capability | Attachment golden, M06–08, 19 and 23 |
| `route.rs::refresh`, `experiments/shadow.rs::propose` | Router and optional predictor | Five digest and n-gram references need a profile-scoped identity. Keep the existing mismatch refusal | MA09, 24 |

Other matches have owners already. The adapter owns the verified prefix marker and ID 248045, image pads, structured role mapping, the reasoning channel, stop framing and the 32-call decoder bound. The server still renders with `crates/template` and `crates/tokenizer` and processes model tags in `crates/server/src/text`. The client sends structured messages. The next steps cover adapter registration and tool protocol tests. The backend retains layer counts, memory layouts, GDN, Q8, MTP and GPU selection. Product policy retains CLI defaults, the MCP file-size guard, shadow input byte limits, tool budgets and fixture choices. Training inputs and benchmarks require profile labels before comparisons across models.

## Ownership and cancellation

* The harness binds a [session](../../../crates/agent/src/backend.rs) to an adapter and a transport at startup. It keeps deadlines, corrections, admission notifications, the public event feed, permissions and tool dispatch. No second agent loop or store was introduced.
* [ModelAdapter](../../../crates/agent/src/backend/adapter.rs) receives borrowed messages, tool descriptions and the execution plan. The compatibility adapter borrows the original request including H20 extensions. A different adapter can own its prepared body. One decoder is created per request. The server owns the chat template, including on the in-process path. The current message values remain JSON until the portable event and tool migrations.
* [InferenceBackend](../../../crates/agent/src/backend/transport.rs) provides metadata and starts a generation. The handle owns its decoder and response source and borrows the request ID where present. It pulls one frame per poll of `next`, borrows the visible delta and returns usage and the finish reason through `finish`. The decoder bounds the response at 16 MiB. A full 64-row harness feed stops the consumer reading ahead. Replay keeps its virtual clock and consumes one exchange per start.
* Cancellation consumes the handle. Replay reports stopped. HTTP and the in-process router release the body and report cancellation requested. The same release happens on timeout or task drop. A disconnect alone cannot establish that the worker has stopped or an external tool had no effect. No automatic retry or alternative provider is selected.
* [Optional contracts](../../../crates/agent/src/inference.rs) isolate counting, lifecycle, memory planning, snapshots, fork, batch and prefill suspension. Only token counting and private native sleep/wake have implementations here. The other traits grant no access to cache pages. The existing native router still uses the server wire protocol. No additional HTTP probe, JSON conversion or Vulkan dispatch was added to generation.
* Typed failures distinguish capability, template, context, timeout, overload, memory, output, cancellation, uncertain effects and transport. A generic 503 stays unclassified beyond transport unless it matches a specific worker diagnostic. The [original overload regression](../../../bench/results/H00-20261216/step17/red.log) failed before the new types. [Contract tests](../../../bench/results/H00-20261216/step17/native-contracts.log) now check classification and unchanged diagnostics.

The [CI guard](../../../tools/harness/test_h00_boundaries.py) checks runtime dependency names including optional, target-specific and inherited aliases, and direct Rust references to known implementations. Local weight discovery and worker startup are confined to `backend/local.rs`. The optional digest-checked predictor stays in `experiments/shadow.rs`. This is a source and manifest check, with no macro expansion or transitive dependency analysis.

## Verification

The [workspace run](../../../bench/results/H00-20261216/step17/workspace.log) reported 408 passed, zero failed and 143 ignored. The final change distinguished native heap refusal, upload cancellation and disk errors and classified malformed metadata. The affected packages were retested separately. The [agent run](../../../bench/results/H00-20261216/step17/agent.log) passed 90 with one ignored H18 search benchmark. All [14 CLI tests](../../../bench/results/H00-20261216/step17/cli.log), [12 backend checks](../../../bench/results/H00-20261216/step17/native-contracts.log), [10 live safety checks](../../../bench/results/H00-20261216/step17/live.jsonl) and [two Side isolation tests](../../../bench/results/H00-20261216/step17/feedback.log) passed on the final code. These suites overlap. Ignored tests and fixture-dependent early returns do not count as hardware coverage.

## Repeat

Run from the root with the installed offline toolchain. The comparison used separate copies under `target/step17`. For a fresh rerun, build in a clean checkout of `1b51f07` first and keep both outputs outside that checkout. Then run the same builds on the candidate. The original A recording remains unchanged.

```sh
cargo metadata --format-version 1 --offline --locked --no-deps > /dev/null
cargo build --offline --locked --release -p cli
# Save target/release/crimson as b or candidate before building native.
cargo build --offline --locked --release -p cli --features native
# Save target/release/crimson as native-b or native.
cargo fmt --all -- --check
tools/lint-lines.sh
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo clippy --offline --locked -p agent --all-targets --features native,blink -- -D warnings
cargo test --locked --offline --release --workspace
cargo test --locked --offline --release -p agent
cargo test --locked --offline --release -p cli
cargo test --locked --offline --release -p agent --features native backend::
python3 -B tools/harness/test_h00_boundaries.py -v
python3 -B tools/harness/test_h00_architecture.py
python3 -B tools/harness/h00_live_safety.py target/step17/candidate --out target/step17/live.jsonl
HARNESS_CLI=target/step17/candidate python3 -B tools/harness/test_h20_feedback.py -v
out=bench/results/H00-20261216/step17
python3 -B tools/harness/h00_inventory.py target/step17/inventory
python3 -B tools/harness/h00_golden.py target/step17/b --compare "$out/../golden-a.json" --write target/step17/golden-b.json
python3 -B tools/harness/h00_golden.py target/step17/candidate --compare "$out/../golden-a.json" --write target/step17/candidate.json
cmp target/step17/golden-b.json target/step17/candidate.json
```

The golden commands need loopback sockets and the installed local 35B tokenizer for the full check. The separate XTX probe uses seed 11, 65,536 context and Q8, with a temporary home and project. It checks VRAM, existing servers, recovery of free memory and kernel messages. Run one client at a time on the free local card. The [B](../../../bench/results/H00-20261216/step17/native-b.jsonl) and [candidate](../../../bench/results/H00-20261216/step17/native.jsonl) wall times include startup and teardown. No throughput comparison was attempted.

```sh
python3 -B tools/harness/h00_17_native.py target/step17/native-b >target/step17/native-b.jsonl
python3 -B tools/harness/h00_17_native.py target/step17/native >target/step17/native.jsonl
python3 -B bench/results/H00-20261216/step17/verify.py target/step17
```

Omit the directory argument to verify the archived native results against the original executable hashes. The verifier also requires matching normalized sessions and the real token hashes from A. Registry selection, a second model, automatic feedback and performance acceptance remain outside this check.
