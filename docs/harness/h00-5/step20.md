# Step 20 · Adaptive resource planning

[Work list](../../../todo/2026-12-16-h00.md) · [Evidence index](../h00-06/evidence.md) · [Measurements](../../../bench/results/H00-20261216/step20/results.md) · [Cases](../../../bench/results/H00-20261216/step20/cases.jsonl)

**MA05 and M17–M20 passed locally.** On the RX 7900 XTX, all 15 warm trials with a side request preserved the main answer and released the private allocation. At 128K, the first visible side token took 172–179 ms. The full H20 performance gates remain open for step 29.

## Using the profile

Run `crimson agent doctor --port 8090` to see the selected worker's plan without generating an answer. Add `--calibrate` on a dedicated local worker for six synthetic streams, two at each of three prompt lengths. This may load the model and replace its warm prefix. It creates no session, job or tool call. It uses seed 11, temperature zero, a ceiling of 64 tokens per request and the configured token limits. The worker must support streaming. For an in-process build use `agent doctor --backend native --calibrate`.

* `engine.performance` reports the input budget, reserve, resident memory and whether the resident seats have known GPU headroom. Unknown quantities remain null. Additional CPU, host and cache checks apply before parallel work.
* `engine.capabilities.measurements` contains at most 64 recent observations per binding. Group by profile, actual input length, cached tokens and parallelism. A tool observation measures the round through the tool result. Server timing and time to first visible output differ, especially for buffered clients. Calibration re-tokenizes visible output. Ordinary mixed tool and reasoning responses leave visible rate unknown.
* The [profile key](../../../crates/agent/src/backend/performance.rs) includes the binding, model, declared build, hardware, driver, weight and cache formats, ring, batch, prefill, MTP, seats and window. A lazy load can supply a more specific key. Free memory is a reading, so changes to it keep the key stable. History and learned error bounds live in the current process. Keep the doctor JSON to compare runs. No calibration is automatically imported into another worker.

## Admission

[Budget planning](../../../crates/agent/src/budget.rs) starts with the smallest available sequence, training, worker and selected session limit. Schema 1 declarations in `meta.engine.capabilities` or `meta.capabilities` may further specify `max_input_tokens`, `max_output_tokens`, `internal_positions`, `estimated_count` and `uncertainty_tokens`. Deduct internal positions, planned output and uncertainty from the window. Also deduct uncertainty from the independent input ceiling. If the requested output would exhaust the available window, assign at most half of the remaining positions to output. Older engines without a declared margin and estimated counters default to at most 1,536 positions or a quarter window. An explicit zero is meaningful.

The [fixture](../../../tools/harness/h00_20_verify.py) observes requests outside the agent. The [earlier CLI](../../../bench/results/H00-20261216/step20/red.log) rejected the exact-fit case.

| Case | Observed outcome |
|---|---|
| M17 | 4,025 input + 7 internal + 64 output fills 4,096. One more token returns the precise deficit without a second generation. |
| M18 | A separate 4,000 input limit blocks the protected 4,025 tokens. Pin and goal survive. |
| M19 | The estimate is short by 13. After a typed HTTP 400 with explicit zero generated tokens the same prompt is counted again and the ceiling falls from 64 to 53. One answer is committed. A second rejection ends the attempt. Missing proof, started output and an exact counter each permit zero retries. |
| M20 | A 128K history presented to a 4K worker takes the controlled abort path. All previous messages, the pin and pending goal remain. This exercises admission on reopen. The transactional switch is step 25. |

The largest observed positive underestimate raises the safety margin for all clones of a binding. Reload clears that observation. An exact-count mismatch invalidates the binding. The [retry path](../../../crates/agent/src/runtime/request.rs) records the abandoned request and uses a fresh ID. It requires identical rendered tokens and keeps the original deadline.

## Memory and the 35B comparison

The [worker](../../../crates/server/src/engine_worker/resources.rs) publishes loaded allocator totals and pools, including device ring, host history, recurrent state and scratch. Device and BAR allocations count once per physical instance. Scratch is a subset of those totals. Mapped host data counts separately. Free VRAM can decrease from the load-time driver budget. Missing readings keep the swarm serial. These estimates guide scheduling. The allocator checks fresh budgets at allocation time and scoped leases release partial and completed branches.

With dynamic branches enabled, the [chunk selector](../../../crates/engine/src/decode/prefill/chunk.rs) accounts for two checkpoints and up to 17 private pages before promoting prefill to 2,048 tokens. Explicit placement and `PF_MAX_TOK` still take precedence. The ordinary path leaves the side reserve at zero.

* The [first full-ring attempt](../../../bench/results/H00-20261216/step20/default-ring.jsonl) failed on the first branch. It recorded 372,195,328 free bytes, below the 268,435,456 keep plus 132,427,776 checkpoint bytes. The sampler captured only the exception class. With a [smaller diagnostic ring](../../../bench/results/H00-20261216/step20/side80.jsonl) all five 128K first-visible times were 1,165–1,196 ms. The private side stream now forwards short content immediately. Other clients retain their original initial merge. See the [failing test](../../../bench/results/H00-20261216/step20/side-red.log) and [three passing regressions](../../../bench/results/H00-20261216/step20/side-green.log).
* The final run kept the 106,496-token ring, 262,144 window, Q8 cache, one seat and MTP depth two. The candidate selected 1,024 prefill tokens. The saved pre-step server used the same chunk by override. Each length had one warm-up and five seeds. The candidate alternated solo and paired order. The earlier binary ran separately. Each main stream generated 512 tokens. The requested trigger was 64 and the sampler observed 66.
* Each branch replayed 37 old tokens, used four pages and released 151.0 MiB of private allocations. The largest sampled increase over dynamic solo was 169.1 MiB. At 128K, the longest observed main gap was 385.3 ms. The paired median extra time for 200 side tokens was 1.21–1.35 s across lengths. This exceeds the numerical 0.7 s development target on this short probe. The [H20 protocol](../h20.md#hardware-entry-points) uses 10,000 main tokens and different trigger positions. Its full latency, memory, overlap and pin matrices and the MA12 §12.4 comparison remain outstanding. This direct HTTP measurement excludes interactive routing. No speed or quality claim follows.
* [35B native](../../../bench/results/H00-20261216/step20/native.jsonl) and [Qwen3.8-27B CPU HTTP](../../../bench/results/H00-20261216/step20/27b.jsonl) have separate calibration rows. The latter is the MA12 §12.1 alternative because Qwen4-27B was unavailable. The CPU worker exposes no engine heap accounting. Its profile stays serial. Larger checkpoints and other devices have no measured curve here.

## Repeat

From the repository root, keep a copy of the pre-step server as `target/step20/old-server` before rebuilding. The measured prior binary starts with SHA-256 `9db077b662`. The [reference rows](../../../bench/results/H00-20261216/step20/reference.jsonl) retain its full hash. This was the local working tree following step 19. HEAD alone lacks those changes.

```sh
set -e
out=target/step20
mkdir -p "$out"
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
ruff check tools/harness/h00_20*.py tools/harness/h00_18_model.py
ruff format --check tools/harness/h00_20*.py
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo clippy --offline --locked --release -p agent -p server -p cli --features agent/native,agent/blink --all-targets -- -D warnings
cargo test --release --offline --locked --workspace --exclude reference
cargo test --release --offline --locked -p agent --features native
cargo test --release --offline --locked -p agent --features native backend::
cargo test --release --offline --locked -p server --test http private_side
cargo build --offline --locked --release -p server
cp target/release/crimson-server "$out/worker"
cargo build --offline --locked --release -p cli --features native
cp target/release/crimson "$out/native"
cargo build --offline --locked --release -p cli --features blink
cp target/release/crimson "$out/blink"
cargo build --offline --locked --release -p cli -p server
cp target/release/crimson "$out/candidate"
export HARNESS_CLI="$PWD/$out/candidate"
python3 -B tools/harness/h00_20_verify.py "$HARNESS_CLI" >"$out/cases.jsonl"
python3 -B tools/harness/test_h00_architecture.py
python3 -B tools/harness/test_h00_boundaries.py
python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py'
python3 -B tools/harness/test_cli.py
HARNESS_CLI="$PWD/$out/blink" HARNESS_DIAGNOSTIC=runs/decision/diagnostic python3 -B tools/harness/test_cli.py -v -k shadow
python3 -B tools/harness/h00_status.py "$HARNESS_CLI" target/release/crimson-server --portable
python3 -B tools/harness/h00_live_safety.py "$HARNESS_CLI" --out "$out/live.jsonl"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/candidate.json"
cmp target/step19/candidate.json "$out/candidate.json"
```

The workspace run passed 421 tests with 139 ignored. The separate reference crate was excluded. The native agent passed 115 with one ignored, including the 35 backend tests. The default CLI passed 45 and skipped two Blink cases, both passed with the diagnostic bundle. The [Golden hashes](../../../bench/results/H00-20261216/step20/golden.sha256) match step 19 byte for byte.

Use the installed models only, with the local card free, swap service inactive and one private worker at a time. Follow CLAUDE.md and bench/PROTOCOL.md. The XTX runners restore the prior clock policy. The interim diagnostic used `--dynamic --ring 81920` before the streaming fix.

```sh
python3 -B tools/harness/h00_20_card.py "$out/worker" --dynamic >"$out/adaptive.jsonl"
python3 -B tools/harness/h00_20_card.py "$out/old-server" --chunk 1024 >"$out/reference.jsonl"
python3 -B tools/harness/h00_20_calibration.py "$out/native" >"$out/native.jsonl"
python3 -B tools/harness/h00_18_model.py "$HOME/Downloads/Qwen3.8-27B-UD-Q4_K_M.gguf" --cli "$out/candidate" --server "$HOME/llama.cpp-qwen4/build/bin/llama-server" --calibrate >"$out/27b.jsonl"
python3 -B tools/harness/h00_20_report.py "$out" >"$out/results.md"
```

Recheck the recorded measurements without hardware with `python3 -B tools/harness/h00_20_report.py bench/results/H00-20261216/step20`. Missing triples, hash drift, missing calibration samples, excess replay, a 128K visible latency miss or incomplete device release fail this local check.
