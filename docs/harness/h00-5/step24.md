# Step 24 · Blink and routing

[MA09](../../../todo/2026-12-16-h00.md#ma09--blink-routing-und-adaptive-entscheidungen) · [Paired results](../../../bench/results/H00-20261216/step24/results.md) · [M25–27](../../../bench/results/H00-20261216/step24/cases.jsonl)

## What changes in a session

Routing remains off by default. With tool routing enabled, `rules` selects explicit identifiers and complete sets of name or synonym tokens. BM25 uses the lexical index. Both use the same permission checks and schema limits as the other methods. The [agent](../../../crates/agent/src/route/setup.rs) uses BM25 for selection and subsequent search when a user requests an unverified Blink, hybrid or adaptive combination. It records the candidate separately. Plain `shadow` preserves the usual fixed tools. None of the current relevance bundles carries evidence for promotion on a main model. A local `candidate` label alone cannot promote a head. The [standalone ranker](../../../crates/routing/src/main.rs) still exposes each algorithm for offline comparison.

* **M25** · A new model binding drops choices, handles, and search state. The [quality key](../../../crates/agent/src/route.rs) covers the binding, encoder space, head digest, mode, catalog, permissions, pins and limits. It stays empty for an unbound catalog query. The index and cached query can survive a main-model change when the encoder and catalog are unchanged. A unit test changes the main binding. A [process test](../../../tools/tool-routing/tests/test_ma09.py) changes the worker epoch while retaining the same real Blink encoder. It sees one query embedding across three requests, a new quality key, empty performance history and exactly the BM25 tool block.
* **M26** · The encoder space includes revision, model and tokenizer digests, pooling, truncation and width. A [worker replacement](../../../crates/routing/src/rank.rs) invalidates document vectors and the query before opening its replacement. Even the same query now falls back to BM25 on load failure. The [same-width test](../../../crates/routing/src/select.rs) changes the revision and checks for zero reused rows. The original implementation [returned a stale Blink result](../../../bench/results/H00-20261216/step24/red.log).
* **M27** · A failed bundle reload clears the old in-memory head. Only a separately validated previous bundle can be used as a fallback head. Missing assets give the observer a BM25 fallback. A broken head with working Blink gives the observer a hybrid fallback. In both tests the active selection stays lexical, two explicit status questions remain local and no tool starts. The separate [effort controller](../../../crates/agent/src/experiments/shadow.rs) retains its model, table and template checks.

The [version 2 controller observations](../../../crates/agent/src/backend/controller.rs) are local. A decision sees the effective capabilities and ceiling before rendering. The corresponding request record adds actual input and remaining positions, schema count, parameter count and serialized size. Diagnostic runs also count the token delta with the active renderer. Positive prefill and decode rates, first visible latency, tool latency, observed parallelism and the fraction of failed completion attempts come from the matching performance series in the worker's bounded history. A failed completion attempt includes a timeout or transport/decoder failure. Tool outcome and downstream quality are separate. Missing values are null. The existing predictor consumes only compatible rate slots in its frozen input layout. Its eligibility bit stays off. Tool selection, review, delegation, compaction and speculation remain uncalibrated per model.

## Evaluation

The [training procedure](../../../tools/tool-routing/train.py) fitted linear and small neural heads with seeds 11, 29 and 47. It used the existing frozen 181 training and 64 calibration requests. Calibration selected the linear head with seed 47 and threshold 0.025. The maximum absolute probability difference between Python and Rust was below 0.00000024. Two builds produced the same bundle digest. The 79 previously scored validation requests are [development data](../../../bench/results/H00-20261216/step24/development.jsonl).

The [new set](../../../configs/tool-routing/ma09.tsv) uses six disjoint synthetic projects. Each has two individual lookups, a joint lookup and a question needing no tool, each in English and German. Both wordings and all scenarios for one project stay together. The catalog retains the original distractors. The twelve new tools have English descriptions and no training intents. These conditions favor English lexical matches. No tuning followed scoring. Treat this set as development data if it informs future tuning. The local Qwen3.8-27B profile stays reserved for transfer. Its current adapter supports text only. We lack a second real tool-capable profile for a transfer assessment.

All five methods saw identical requests with a five-tool limit and an estimated schema allowance of 2,048 tokens. Explicit names retain the shared selector's priority. Coverage requires one complete accepted set. We report empty selections separately when no tool was needed. The [runner](../../../tools/tool-routing/ma09.py) rejects fallback rankings and counts the actual schema cost with the 35B template and tokenizer on the CPU, using each original query with and without the selected tools. The paired 95% intervals resample complete groups 10,000 times with seed 407. There are only six new groups.

Blink, hybrid and adaptive each covered 28/36 new requests requiring tools. BM25 covered 14/36. The difference was 38.9 percentage points with a paired interval of 27.8–47.2 points. The three candidates selected tools for all 12 no-tool questions. BM25 left seven empty. The learned head averaged 392.4 additional prompt tokens across all 48 requests, versus 190.0 for BM25. These results measure retrieval and template size only. They provide no generation, task-success, GPU or real-model transfer result.

The [H20 rules](../../../crates/agent/src/live/router.rs) remain synchronous. They scored 309/310 on the frozen synthetic families and passed 60 context checks. One STEER became CLARIFY. The 97% regression threshold applies to unambiguous routing only. Independent human validation remains open. Ten [interruption and recovery tests](../../../bench/results/H00-20261216/step24/live.jsonl) cover separate safety properties. The [cache fixture](../../../bench/results/H00-20261216/step24/cache.json) used all tools for K0 and BM25 for K1 through mixed. Each completed five scripted lookups at the 4K setting. Keep this series separate from earlier hybrid cache measurements. The task runner excludes a shadow-only variant from active scores.

## Repeat

Run from the repository root in Bash. The full check uses the installed Blink assets, the local training environment with NumPy and scikit-learn, a 35B GGUF for rendering, the R0 client, the step 23 Golden file and the diagnostic bundle. The CLI tests need user namespaces and loopback. Keep the 27B checkpoint out of this run. The report can be regenerated independently from the recorded files with the last command after setting the destination directory.

```bash
set -e
out=target/step24
mkdir -p "$out"
cargo build --offline --locked --release -p routing --features blink >"$out/ranker-build.log" 2>&1
cp target/release/tool-routing "$out/ranker"
OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 PYTHONPATH=tools/tool-routing TOOL_ROUTING_BIN="$PWD/$out/ranker" ../AMD-Engine/target/decision-env/bin/python -B -c 'from pathlib import Path; import train;print(train.train([11,29,47],Path("target/step24/bundle"))["chosen"])'
cargo fmt --all -- --check
cargo clippy --offline --locked --workspace --all-targets -- -D warnings >"$out/clippy.log" 2>&1
cargo clippy --offline --locked --release -p agent -p cli --features agent/native,agent/blink,agent/h20-demo --all-targets -- -D warnings >"$out/features.log" 2>&1
cargo build --offline --locked --release -p cli >"$out/build.log" 2>&1
cp target/release/crimson "$out/verified"
cargo build --offline --locked --release -p cli --features blink >"$out/blink-build.log" 2>&1
cp target/release/crimson "$out/blink"
cargo build --offline --locked --release -p cli >"$out/rebuild.log" 2>&1
cmp target/release/crimson "$out/verified"
cargo test --release --offline --locked -p agent --features blink ma09 >"$out/controller.log" 2>&1
sha256sum -c tools/harness/h20_routes.sha256 >"$out/h20.log"
cargo test --release --offline --locked -p agent frozen_report -- --nocapture >>"$out/h20.log" 2>&1
cargo test --release --offline --locked -p routing --features blink >"$out/rust-routing.log" 2>&1
cargo test --release --offline --locked --workspace --exclude reference >"$out/workspace.log" 2>&1
cargo test --release --offline --locked -p agent --features native >"$out/native.log" 2>&1
cargo build --release --offline --locked -p cli >"$out/restore.log" 2>&1
cmp target/release/crimson "$out/verified"
sha256sum "$out"/{verified,blink,ranker,bundle/bundle.json} >"$out/binaries.sha256"; cat "$out/binaries.sha256"
export HARNESS_CLI="$PWD/$out/verified" TOOL_ROUTING_BIN="$PWD/$out/ranker" R0_CLI="$PWD/../AMD-Engine/runs/tool-routing/bin/r0-cli"
HARNESS_CLI="$PWD/$out/blink" MA09_BUNDLE="$PWD/$out/bundle" python3 -B tools/tool-routing/tests/test_ma09.py -v >"$out/ma09.log" 2>&1
HARNESS_CLI="$PWD/$out/blink" HARNESS_DIAGNOSTIC="$PWD/runs/decision/diagnostic" AMD_DECISION_ASSETS="$PWD/runs/decision/assets" python3 -B tools/harness/test_cli.py -v TestAgent.test_shadow_controls_and_explicit_fallback TestAgent.test_real_shadow_one_per_turn_and_damaged_bundle >"$out/shadow.log" 2>&1
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/verified.json" >"$out/golden.log" 2>&1
python3 -B tools/harness/h00_21_report.py target/step23/verified.json "$out/verified.json" >"$out/golden.json"
python3 -B tools/harness/h00_live_safety.py "$HARNESS_CLI" --out "$out/live.jsonl" >"$out/live.log" 2>&1
python3 -B tools/harness/test_h00_ma08.py -v >"$out/ma08.log" 2>&1
python3 -B tools/harness/h00_20_verify.py "$HARNESS_CLI" >"$out/budget.jsonl"
python3 -B tools/harness/h00_23_verify.py "$HARNESS_CLI" >"$out/contracts.jsonl"
python3 -B tools/cli/extensions.py >"$out/extensions.log" 2>&1
PYTHONPATH=tools/tool-routing python3 -B -m unittest discover -s tools/tool-routing/tests -v >"$out/routing.log" 2>&1
python3 -B tools/harness/test_cli.py -v >"$out/cli.log" 2>&1
PYTHONPATH=tools/tool-routing python3 -B -c 'from pathlib import Path; import cache, json; out=Path("target/step24"); data=cache.cpu(list(cache.STRATEGIES),[4096],out/"cache"); (out/"cache.json").write_text(json.dumps(data,indent=2)+"\n");cache.changes(json.loads((out/"cache/K2-4096.json").read_text())[2])' >"$out/cache.log" 2>&1
python3 -B tools/tool-routing/ma09.py "$out" >"$out/compare.log" 2>&1
( set -ex
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
sha256sum -c configs/tool-routing/ma09.sha256
ruff check tools/tool-routing/ma09*.py tools/tool-routing/tests/test_ma09.py
ruff format --check tools/tool-routing/ma09*.py tools/tool-routing/tests/test_ma09.py
python3 -B tools/harness/test_h00_boundaries.py
python3 -B tools/harness/test_h00_architecture.py
python3 -B -m unittest discover -s tools/harness -p 'test_h12.py' -v
PYTHONPATH=tools/tool-routing python3 -B -m unittest discover -s tools/tool-routing/tests -p 'test_data.py' -v ) >"$out/check.log" 2>&1
dest=bench/results/H00-20261216/step24
mkdir -p "$dest"
cp "$out"/{binaries.sha256,comparison.json,bundle/training.json,golden.json,cache.json,{development,new_projects,live,budget,contracts}.jsonl,{workspace,native,controller,rust-routing,clippy,features,check,ma09,h20,cli,routing,shadow,ma08,golden,extensions,compare,cache,restore}.log} "$dest"/
python3 -B tools/tool-routing/ma09_report.py "$dest" >"$dest/results.md"
```
