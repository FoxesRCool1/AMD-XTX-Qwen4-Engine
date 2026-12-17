# Independent operator runbook

No blind evaluation has been authorized on the development machine. Use an isolated machine or CI account whose storage, container daemon, credentials and logs cannot be reached by development. Do not mount a development workspace. Disable core dumps, external tracing, automatic uploads, network access inside tasks and arbitrary access to backend routes. Do not give the implementer operator credentials or any individual instance data.

## Install

Create an operator-only package from reviewed source. The command copies the adapters and common tool loop. It excludes all training code, weights, tasks and results.

```sh
bash tools/decision/operator.sh target/decision-operator
cd target/decision-operator
sha256sum -c adapter.sha256
uv venv --python 3.12.12 .venv
uv pip sync --python .venv/bin/python adapters/harbor.lock
export PATH="$PWD/.venv/bin:$PATH" PYTHONPATH="$PWD"
harbor run --help
python -c 'from adapters.harbor_agent import DecisionAgent; print(DecisionAgent.import_path())'
```

The administrative Python CLI needs only the standard library. The [SWE-bench Live interface](https://github.com/microsoft/SWE-bench-Live/blob/f04ca5c17493fea076b3ae0eee7d21916c074bda/evaluation/README.md) is pinned at f04ca5c17493fea076b3ae0eee7d21916c074bda. Install its evaluator in a separate grader VM, check the exact clean commit and follow its pinned dependency instructions. Supply a local, selected JSONL dataset to `adapters.live.grade`. It submits a dictionary of instance keys and model_patch entries once with one worker and overwrite disabled. Never invoke the evaluator on the host running agent actions.

## Selection and freeze

Keep selection secret. Before any trial, freeze each suite and language group, selection date, exclusions, pool digest and allocation. Use disjoint Rust, C/C++ and optional Python cohorts. Check licensed images, CPU limits, cloud dependencies, volumes, network, base revision, complete verifier coverage and the original timeouts. Use canonical aliases and commit families in `adapters.overlap.collisions` inside the operator perimeter. Check normalized statement and patch fingerprints and review near-duplicates before drawing tasks. Reject overlaps including forks and shared fixes. Report only total overlap and exclusion counts. Public pretraining contamination remains possible.

For Harbor 0.28.0 pin terminal-bench/terminal-bench@5 **only after independent registry and digest verification**. This checkout has no resolved private task list. Use `adapters.harbor_run.run` with preinstalled local directories, the approved task tree hashes and one trial per arm. The [external agent](https://docs.harborframework.com/agents/custom-agents) uses BaseEnvironment.exec. The operator must independently verify [separation](https://docs.harborframework.com/tasks/separate-verifier) for every step and dependency. Omission is unsafe. Reject shared verifiers, internet, host credentials, GPU or service requirements outside the protocol. Preserve original fractional rewards and resource budgets. Only the original external verifier may report a score.

The site must provide a reviewed executable named `runner` which owns the isolation boundary and the official result reader. This repository cannot certify that boundary. In a new operator directory named `release`, place regular files named `binary`, `controller`, `schema`, `policy`, `template`, `prompt`, `adapter`, `grader`, `pool`, `limits`, `runner` and `allowlist`. Multi-file artifacts use canonical archives or signed manifests covering every dependency. Include the two engine shards, tokenizer, runtime, task digests and resource configuration. The runner must verify these effective files before use. The single allowlist JSON object contains suite (live-rust, live-cpp, live-python, harbor-5, followup-de or followup-en), count, isolated=true, overlap=0, verifier="separate", resources_checked=true. A minimum cell has ten pairs. Merge undersized cells in the approved design before freezing. Never use development mode for real holdouts.

The following requirements apply to **all private runners**, including custom ones.
Use a JSON array for `pool`. Each coding record has a unique opaque string
`key`, an opaque family or repository `group`, a nonnegative integer `seed`
and a Boolean `candidate_first`. Validate the whole allocation before any GPU work.
The paired results must have exactly the frozen keys and group assignments.
Use these fields in the JSON file `policy`.

| Field | Required value |
|---|---|
| `baseline` | `"high"` |
| `approved` | `true` after independent approval |
| `candidate_sha256` | SHA-256 of `controller`, the single candidate bundle or its signed manifest |
| `deployment_sha256` | SHA-256 of `binary` |
| `selection_sha256` | SHA-256 of `pool` |

Use lowercase hexadecimal digests of the exact file bytes. A matching policy
binds the approval record to these artifacts. The operator must independently
check eligibility, signatures, provenance and the effective deployment.
A diagnostic head with no approved actions cannot qualify.

```sh
python adapters/private.py freeze release
python adapters/private.py verify-release release --sha256 "$APPROVED_RELEASE"
python adapters/private.py evaluate-private release --sha256 "$APPROVED_RELEASE"
python adapters/private.py publish-aggregate release --sha256 "$APPROVED_RELEASE"
```

The operator independently records and approves the printed release digest as APPROVED_RELEASE. Lock inputs read-only and use a single-use job identity enforced by the operator. Restrict command output and all files to the operator. No individual trajectory, exception, result or task may be returned.

## Execution

The Python agent is the default. To evaluate the Rust harness, the trusted
operator sets `AMD_AGENT_BINARY` to an absolute, independently hashed
`amd-engine` executable inside the driver environment. Include this binary
and its dependencies in the signed manifest. Keep that setting out of the
task image. Use the same reviewed choice for both arms when measuring a
controller. A live controller comparison still requires a separately approved
policy. The Rust client also needs GET /v1/models and POST /apply-template.
It starts with empty temporary state. Only the operator's task capability
may handle read, search, patch and terminal requests over the child pipes.
The operator must bound the entire process tree, output and elapsed time,
including tool calls and cleanup. See the [development record](../harness/progress.md)
for the scope of the local tests.

The reviewed runner gets `--release DIGEST` in the release directory. It verifies the actual binary, bundle, model, template, adapter and settings. Start one dedicated loopback server and one isolated fresh agent session per trial. Use identical binary, resources and limits, alternate the paired order privately, and use one rollout per system and instance. Use the same fixed high arm as the reference. Load exactly one preapproved candidate. The backend command for a reviewed compatible host is:

```sh
./binary --host 127.0.0.1 --port 18971 --ctx 131072 --kv q8 --seqs 1 --hash-weights
```

Apply the host's GPU safety protocol first. Only the trusted driver may contact the server. Allow POST /v1/chat/completions and /tokenize for the loop, plus health, models and unload for orchestration. Use a new server per private trial. Pass only the current problem statement and a bounded task tool capability to `adapters.live.rollout`. Strip future history, credentials, graders, old artifacts and the task catalog from the task sandbox. Verify denial with outside canaries. Collect one complete workspace diff, destroy the task container, then grade on a separate clean snapshot. Never allow the next model call to see a hidden grader verdict. Kill only owned processes and destroy disposable workspaces after the operator's retention period. No submissions or external messages.

The trusted runner writes `private/pairs.json` according to [this schema](../../tools/decision/adapters/handoff.schema.json). A failed evaluator or missing pair prevents publication. Execute-once policy prohibits private resume and reruns. Agree any infrastructure invalidation rule before selection. Development-only interrupted dry runs may pass `--resume`. Verify raw results against the original evaluator outside the model's reach. `publish-aggregate` creates one local aggregate.json with paired statistics. Keep it immutable. It is the only shareable result. No subgroup queries, second submissions, private selection tuning or repeated publication. Reserve a fresh holdout after any change.

### Optional paired driver

The included [paired runner](../../tools/decision/adapters/paired.py) handles private arm order and one trial per arm. Install it inside the operator environment before freezing.

```sh
install -m 700 adapters/paired.py release/runner
```

The file `grader` is the site-reviewed executable that dispatches the isolated VM and trusted external verifier. Keep the approved selection and full task inputs outside the agent VM. The driver receives `--release DIGEST --index N --system baseline|candidate --output DIR`. It must verify the image, start fresh resources, enforce identical limits, run the matching adapter, verify the external score, and tear down the VM even on error. Use a protected output directory inaccessible to the agent. Write `verified.json` there once with release, index, system, seed, isolated, verified and metrics. The last field follows the arm schema. Both isolation and verification flags must be true. Never derive them solely from a file in the task environment. An interrupted or unverified trial invalidates the run. The trusted CLI seals the paired output digest after successful completion. Changes before publication invalidate the seal.

No site-specific VM bridge, allocated private host, task catalog, signed approval or secrets are included. The local mechanical driver tests and the public development transport check exercise different parts of this path. Neither verifies the operator's isolation boundary.

### External result checks

* In the grader VM, pass the exact selected JSONL and a dictionary of
  instance IDs to patch strings to `adapters.live.grade`. Include empty
  patches. It returns an operator-only dictionary of binary grades.
  The [pinned evaluator](https://github.com/microsoft/SWE-bench-Live/blob/f04ca5c17493fea076b3ae0eee7d21916c074bda/evaluation/evaluation.py)
  can exit normally with individual errors. The adapter checks the whole
  selection, counts and disjoint result sets, then compares per-instance
  reports for every nonempty submission. Empty patches score zero.
  Missing, duplicate, inconsistent or errored grades invalidate the run.
* With the locked Harbor 0.28.0 environment, pass a separate reviewed
  catalog to `adapters.harbor_run.run(root, catalog, index, trial, dest)`.
  The catalog has `registry`, Boolean `isolated` and `steps_reviewed`
  attestations, and a `tasks` array of relative `path` and `sha256`
  records computed with `harbor_run.tree`. The trial supplies `arm`,
  `seed` and `limits`. Pass a fresh output directory and zero-based
  index. The runner resolves each effective verifier environment, checks
  network policies and dependencies, and checks the task digest again
  afterward. It reads one trusted trial result, preserves the fractional
  `reward` in [0, 1] and rejects missing or invalid rewards. Harbor's
  multi-step result omits runtime separation details. The site must
  verify actual per-step isolation and enforce the total task budget
  across calls in addition to the original step limits. The reader
  rejects missing or extra steps that contradict the configured reward
  thresholds. Exclude incompatible tasks
  before selection. The trusted VM must keep Harbor's result tree outside
  the agent's writable mounts.

### Separately reviewed follow-ups

Use a distinct release for each of `followup-de` and `followup-en`. Use
whole projects as groups and keep sessions together. The operator must
have current explicit consent and an independent human reference dated
before the model's answer. Retain the expected action, admissible evidence
at the time of the question, and reference answer only with that reviewer.
Send only the authorized question and contemporaneous context to the agent.
Exclude withdrawals before selection and invalidate a release on later
withdrawal. Delete affected records and derived artifacts as agreed.

Each follow-up allocation also carries `consent` equal to true, `expires`
as Unix seconds, `language` equal to `de` or `en`, opaque `reviewer`
and `session` identifiers and `reference_sha256` over the independent
reference. Recheck the underlying consent and reference before use.
The CLI checks expiry on every verification including publication.
Use the follow-up arm in the [schema](../../tools/decision/adapters/handoff.schema.json).
The reviewer assigns a binary score including a zero on a false confirmation,
skipped instruction or failed attempt. Record `false_yes`, `skipped`,
`correct_abstention`, the number of `unnecessary_tools` and the latency
to the first visible answer or terminal failure in `visible_ms`.
The aggregate reports counts, nearest-rank p50 and p95, and `block_direct`.
A single false confirmation or skipped instruction blocks automatic routing
for the affected class. Keep it disabled pending review. If the class cannot
be isolated, withhold the entire direct route. A clean sample alone grants
no approval.

### Aggregate format

Protocol 2 keeps the mean scores, seconds, tokens and failure fractions.
It adds paired wins, losses and ties for candidate minus reference and
joint successes and failures for binary results. The 95% interval uses
10,000 resamples of whole groups with seed 407 and task weighting.
It remains null for fewer than five groups or no observed differences.
Keep unsuccessful attempts in the denominator. Never pool unlike suites.
A withheld interval leaves the comparison inconclusive. Keep the aggregate
inside the operator perimeter until its release is authorized.
