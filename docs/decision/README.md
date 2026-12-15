# Decision controller

The default server has no controller dependency. The optional worker runs on CPU and has no access to the sampler or GPU. Use a separate loopback server per trust domain. A chat request ends after the HTTP response. Only the external tool driver executes tasks.

## Reproduce the development setup

The baseline for this experiment includes the original dirty tree. Make a separate copy of the server and benchmark client **before** editing a new checkout. Never replace an existing frozen reference. Keep local assets, job records, logs and model weights private.

```sh
bash tools/decision/setup.sh --archive
./tools/decision/run doctor --config configs/decision/dev.toml
./tools/decision/run assets --config configs/decision/dev.toml --verify --archive
./tools/decision/run parity --config configs/decision/dev.toml
./tools/decision/run plan --suite swe-gym --split dev --tasks 30 --arms off,low,high --seeds 11,29 --out runs/decision/pilot
./tools/decision/run images --plan runs/decision/pilot --fetch
./tools/decision/run controls --plan runs/decision/pilot
./tools/decision/run audit --plan runs/decision/pilot
```

Setup downloads the exact files in [assets.json](../../configs/decision/assets.json), the pinned grader archive and Python packages. No Python model scripts are loaded. The public [Blink INT8 card](https://huggingface.co/minishlab/blink-multilingual-64M-int8/tree/6221f95907a4522e78e9e7663ec65bf86edcffa7) declares MIT. The card is pinned alongside the weights because the repository has no separate license file. The [SWE-Gym dataset](https://huggingface.co/datasets/SWE-Gym/SWE-Gym) declares MIT. The pinned Lite and OpenHands cards do not declare a separate license. Keep them local and check upstream repository terms before redistribution. The Lite parquet contains 230 rows. Thirty pinned prebuilt environments total 45.22 GB compressed before shared layers. Check free disk, RAM, GPU identity, memory and the local GPU policy before any hardware run.

## Run development jobs

The following XTX commands apply only to an explicitly authorized local run. Otherwise follow AGENTS.md. They require the original binaries at `target/decision-ref/server` and `target/decision-ref/bench-endpoint`, the checked model files and access to Docker and the local clock service. The wrapper checks for a running model, reserves this test's lock, pins high clocks, starts a loopback server on port 18971 and restores the previous clock setting. Use a fresh output directory for each invocation. Stop after GPU faults, memory errors or ring timeouts.

```sh
bash tools/decision/xtx.sh target/decision-ref/server runs/decision/xtx/smoke ./tools/decision/run smoke --plan runs/decision/pilot --tasks 2 --resume
bash tools/decision/xtx.sh target/decision-ref/server runs/decision/xtx/collect ./tools/decision/run collect --plan runs/decision/pilot --resume
./tools/decision/run retry-controls --plan runs/decision/pilot
./tools/decision/run audit --plan runs/decision/pilot
./tools/decision/run train --plan runs/decision/pilot --models ngram,blink-linear,blink-mlp
./tools/decision/run evaluate --plan runs/decision/pilot --split calibration
./tools/decision/run evaluate --plan runs/decision/pilot --split validation
./tools/decision/run export --plan runs/decision/pilot --model blink-linear --out runs/decision/diagnostic
./tools/decision/run replay --plan runs/decision/pilot --bundle runs/decision/diagnostic --mode shadow --split validation
./tools/decision/run bench-router --threads 1 --lengths 16,64,256
./tools/decision/run bench-router --threads 2 --lengths 16,64,256
./tools/decision/run extensions --plan runs/decision/pilot
./tools/decision/run report --plan runs/decision/pilot
```

The live enforcement gate is `./tools/decision/run compare-live --plan runs/decision/pilot --split validation --baseline high --bundle runs/decision/candidate --mode enforce`. An unapproved, incompatible or missing bundle must fail this command. Under [the predeclared policy](../../configs/decision/protocol.md), this small pilot alone cannot produce a releasable candidate. Report completion counts and missing outcomes alongside every analysis. `train` permits partial diagnostic fits when every action has observations. `evaluate` refuses stale fits and uses only complete paired seed blocks.

Optional independent CPU experiments use these commands.

```sh
./tools/decision/run archive --plan runs/decision/pilot
uv venv --python 3.12.12 target/decision-external
uv pip sync --python target/decision-external/bin/python --extra-index-url https://download.pytorch.org/whl/cpu tools/decision/external.lock
target/decision-external/bin/python tools/decision/external.py --fetch
PYTHONPATH=tools/decision target/decision-env/bin/python -m unittest discover -s tools/decision/tests -v
```

The archive fit predicts historical OpenHands resolution only. It never substitutes those actions for Qwen effort. The optional external classifiers use local Safetensors and CPU. Their labels are mapped in the protocol. None of these commands downloads a blind task.

## Server and rollback

```sh
cargo build --release --locked -p server
cargo build --release --locked -p server --features decision
cargo build --release --locked -p server --features blink
```

`decision` supports the n-gram bundle. `blink` also enables the offline INT8 encoder. On an authorized, dedicated GPU server use `--hash-weights` and set `AMD_DECISION=shadow`, `AMD_DECISION_ASSETS=runs/decision/assets` and `AMD_DECISION_BUNDLE=runs/decision/diagnostic`. Unset the mode or use `disabled` to skip controller file I/O and worker creation. `shadow` and `advise` log the proposal, reason and truncation locally. They never add a prompt or change response fields. `enforce` needs a compatible candidate and an approved action. All experimental overrides operate before rendering. Null effort fields defer to the existing parser. Forced calls, continuations, arrays, tool replies, explicit controls and configured reasoning defaults bypass selection.

The [H11 harness](../harness/h11.md) verifies the primary, host table and
template hashes supplied by `--hash-weights` (including `ngram.template_sha256`). A server with
an active controller reports `decision_mode` in its engine metadata.
OpenAI chat requests can set `"amd_decision":{"mode":"disabled"}` to
skip server scoring. This keeps private native warm-ups and agent turns
with a local shadow worker from causing an extra decision. Template
previews and Anthropic token counts never call the worker. They reflect
the supplied settings before any experimental enforcement.

Stateless HTTP routes decide per eligible request. An experimental OpenAI client can opt in to enforcement for the first English coding request with `amd_decision` containing `kind="coding"`, `language="en"`, `initial=true`, `evidence_required=false` and seven nonnegative telemetry values in schema order 24–30. Unknown or absent state abstains. Client fields can never authorize a status confirmation. The external development loop holds the assigned effort constant including after tool results. The only tools are read, search, patch and terminal inside an offline task container. A separate fresh grader applies the diff and original tests. No model command executes on the host.

To roll back immediately, call `App::disable_controller` on a mutable application or restart the dedicated server with `AMD_DECISION=disabled`. A successful local install swaps a symlink after Rust validation and retains the old target as `.previous`. Point the mode at that previous bundle on restart. The server has no updater, telemetry uploader or public management endpoint.

## Code path and data contract

[Anthropic conversion](../../crates/server/src/api/anthropic.rs) calls the same [chat_inner](../../crates/server/src/api/chat.rs) as OpenAI. [prepare_with](../../crates/server/src/api/prepare.rs) validates messages and images, resolves explicit effort and optional [routing::select](../../crates/server/src/api/routing.rs), renders ChatTemplate, then encodes prompt spans and expands image cells. `chat_params` resolves effective sampling and token limits. The worker's [run_loop and serve](../../crates/server/src/engine_worker.rs) create the decoder session, then [serve_jobs](../../crates/server/src/engine_worker/jobs.rs) and [Run::start](../../crates/server/src/engine_worker/run.rs) handle admission. [resume](../../crates/engine/src/spec/resume.rs) and [Session::park_current](../../crates/engine/src/spec/session.rs) retain their cache decisions. [Gen::prompt_step](../../crates/engine/src/spec/machine.rs) performs prompt steps and solo or paired decode. ChatSink and TextStream deliver deltas, finish reasons and separate usage events. No changes were made to kernels, sampling, cache storage, vision placement or scheduling.

Each job has a SHA-derived opaque ID. `before.json` holds the v1 decision schema, allowed actions, budget, monotonic timestamp and both Rust vectors. `execution.json` stores the actual arm, build, seed, model, image, memory snapshot, tool exits, generation and timing counters. Per-call prompt_n is new work. cache_n is reuse. Report retokenized output parts separately from the authoritative completion count. `after.json` contains the official resolution, environment validity, regressions, completion, timing and grader version. Writes replace atomically. Reuse an existing diff on a missing grader result. Never append hidden feedback to model messages.

The agent is stateless between jobs. POST /unload creates a new GPU session, verified by zero first-call cache use. The task environment has no network or host volumes. The initial local Git history is rebuilt without original refs or objects. The development grader uses [SWE-Gym's fork](https://github.com/SWE-Gym/SWE-Bench-Fork/tree/242429c188fcfd06aad13fce9a54d450470bf0ac) for test command, parsing and resolution on a preinstalled image. Installation is skipped. Positives and negatives control the effect of this adaptation. This is a local development protocol.

[Blink v1](../../configs/decision/features.json) has 544 float inputs. The pinned Rust tokenizer skips unknowns. Selected first and last 128 IDs index the original signed bytes without requantization, then the sum gets one L2 normalization. model2vec-rs exposes only prefix pooling, so both offline and serving paths use the same local pooling routine. No text or embedding cache is shared across untrusted API requests. Per-plan development features are private. Their identity includes the source task fingerprint, frozen encoder and schema, and is rechecked by the audit before training. Delete the local run directory under the applicable retention agreement. Do not copy raw files to the operator.

The native client can use `./tools/decision/run native --source EVENT.json`. Supply `event="snapshot"` and dependencies with project root, named scope, complete paths and environment. Save that object as `state_at_start` for a `record` event after completion, with session, scope_verified and test fields command, selection, result, completed (integer time), run_id and kind. On a `status` event pass question, the same scope, session and explicit scope verification. Recompute only declared dependencies on changes. Without trusted provenance abstain. A build is never evidence for a test. Explicit repeat requests go to execution, never a cached success. Do not use the fact path on benchmark tasks.

No personal chats are scanned. Human reviewers may supply consented JSONL using `import-labels --source FILE --out runs/decision/labels`. Require id, project, session, reviewer, consent, expires, language, message, visible_state and intent. Review in chronological context before viewing predictions. Keep whole projects and sessions together. Remove expired or withdrawn records and all derived artifacts, then retrain before reuse. No intent model or automatic status path is released.

See [the operator runbook](operator.md) and [results](results.md).

## Additional experiments

Use a fresh `runs/decision/xtx` subdirectory on every start. The XTX scripts require the same explicit authorization and local safeguards as above. Regrade a technical failure once with the original diff. Retain the original label and the digest of the submitted bytes. An interrupted attempt with no patch checkpoint is never replayed automatically.

```sh
./tools/decision/run regrade --plan runs/decision/pilot
./tools/decision/run plan --split dev --tasks 30 --arms xhigh --seeds 11,29 --out runs/decision/xhigh
./tools/decision/run images --plan runs/decision/xhigh
./tools/decision/run copy-controls --plan runs/decision/pilot --out runs/decision/xhigh
bash tools/decision/xtx.sh target/decision-ref/server runs/decision/xtx/extra ./tools/decision/run collect --plan runs/decision/xhigh --resume
./tools/decision/run regrade --plan runs/decision/xhigh
./tools/decision/run plan --split dev --tasks 30 --arms off,low,high,xhigh --seeds 11,29 --out runs/decision/four
./tools/decision/run images --plan runs/decision/four
./tools/decision/run combine --plan runs/decision/pilot --source runs/decision/xhigh --out runs/decision/four
for plan in runs/decision/pilot runs/decision/four; do
    ./tools/decision/run audit --plan "$plan"
    ./tools/decision/run train --plan "$plan"
    ./tools/decision/run train-upstream --plan "$plan"
    for split in train calibration validation dev; do
        ./tools/decision/run evaluate --plan "$plan" --split "$split"
    done
    ./tools/decision/run extensions --plan "$plan"
    ./tools/decision/run report --plan "$plan"
done
./tools/decision/run export --plan runs/decision/pilot --model blink-linear --out runs/decision/diagnostic
bash tools/decision/xtx.sh target/decision-ref/server runs/decision/xtx/live ./tools/decision/run compare-live --plan runs/decision/pilot --split validation --baseline high --bundle runs/decision/diagnostic --mode shadow
target/decision-env/bin/python tools/decision/transport_dev.py runs/decision/transport-fresh
```

The four-arm analysis retains original execution order in `sources.json`. Its union grid is for joining, never a request to repeat the first three arms. It predicts all four success and cost targets. The effort policy can only recommend off or low when the predicted chance is at least that of high and the cost is lower. The separate xhigh arm measures potential quality gains. It is never applied automatically. In-sample and pooled results describe this development collection. Only the repository-held-out split estimates generalization. The primary models predict verified, complete submissions. The upstream variants predict binary resolution even for an incomplete final response and are reported separately.

Live shadow starts a persistent Rust scorer and measures startup separately. The client includes local telemetry, single-agent idle status after unload and historical training-call throughput. These hardware fields are masked for learning. The assigned high action stays fixed for every tool turn. Scope, measured times and decision come from the client. Never count that trial as an enforced policy result. Try `./tools/decision/run export --candidate --model blink-linear --out runs/decision/candidate` only after the release gates. An ineligible evaluation must fail.

Run `transport_dev.py` after the archive experiment. This CPU-only dry run uses the first ten hash-ordered problems in each of the three remaining public repositories and only available historical labels. It checks interruption, delivery and aggregation. The unit is mean one minus squared prediction error per task. The measured seconds cover arithmetic after encoding. N-grams have no tokenizer count. This exercise cannot substantiate independent benchmark performance.

For the user-authorized XTX comparison, copy the release servers without the feature and with blink to `target/decision-ref/plain` and `target/decision-ref/with` respectively. The original executable and client must remain unchanged. Preserve reference measurements under `runs/decision/xtx/ref1`. Then use unique unused tags.

```sh
bash tools/decision/compare.sh plain1 disabled1 shadow1 shadow2 disabled2 plain2 ref2
target/decision-env/bin/python tools/decision/compare_perf.py ref1 plain1 disabled1 shadow1 shadow2 disabled2 plain2 ref2
```

The local trusted evidence importer accepts expiry as UTC Unix seconds. Remove all revoked or expired records and derived datasets before reuse. Mark a pending test with `in_progress=true` to prevent a prior positive assertion. The historical fact path only reports a named test and revision. It makes no claim about overall correctness.

The supplemental training-only sensitivity check uses a different config, plan and deduplication keys. Run this only on a fresh output directory with local GPU authorization.

```sh
./tools/decision/run plan --split dev --tasks 2 --config configs/decision/budget.toml --arms off,low,high,xhigh --seeds 11 --out runs/decision/budget
./tools/decision/run images --plan runs/decision/budget
./tools/decision/run controls --plan runs/decision/budget
bash tools/decision/xtx.sh target/decision-ref/server runs/decision/xtx/budget1 ./tools/decision/run collect --plan runs/decision/budget --resume
./tools/decision/run report --plan runs/decision/budget
target/decision-env/bin/python tools/decision/tables.py
```
