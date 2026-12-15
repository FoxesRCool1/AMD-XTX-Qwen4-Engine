# Decision model card

**Diagnostic only.** Use the original server defaults. The attempted release export was rejected for incomplete evidence. No automatic downgrade, direct status answer or release to independent evaluation was authorized.

## Target and scope

Predict success and elapsed assignment time for each fixed Qwen4 effort using only a repository issue and the initial state. Hold the effort through tool calls. The main target is a submitted, nonempty diff with full external resolution and a completed final answer. The separate upstream experiment predicts raw full resolution. Failed or truncated agent responses count against the main target even when their patches passed. Both targets use the real cost capped at 180 seconds. Policy comparisons charge the full horizon for unsolved cases. The time values are estimates for this hardware and harness.

Use only as a diagnostic on English Python coding tasks with the pinned template, PLE and Qwen4 UD-IQ4_XS artifacts. No validation on German intent, mixed language, Rust, C++, terminal administration, visual claims, other GPUs or private data. No intent model was fit. No single message, urgency estimate or score authorizes replacing a test or editing request with a status answer.

## Data

The development [plan](../../configs/decision/protocol.md) selects 30 unique SWE-Gym Lite tasks from 8 repository groups. Every available fixed arm used seeds 11 and 29. Never count them as separate projects. Training used 113 valid observations from 19 tasks in moto, hydra, mypy and dask. Calibration used pydantic and conan. Internal validation used dvc and pandas. Two environments failed the official positive control, two patches could not be collected and one grader failed twice. A missing arm is masked. Complete three-arm comparisons cover 37 training, 10 calibration and 6 validation task-seeds. The six validation pairs represent four tasks in two repository groups.

No benchmark identity, future patch, outcome, grader, seed or time of day enters the feature vector. Development inputs are limited to the public problem statement and the prescribed initial state. Local embeddings, histories, patches and weights must remain private. All data originate from publicly distributed development sources and may overlap with pretraining. The [archive](https://huggingface.co/datasets/SWE-Gym/OpenHands-Sampled-Trajectories) classifier predicts another agent's historical outcomes. It is separate from all effort heads.

## Training and inference

[The pinned multilingual Blink encoder](https://huggingface.co/minishlab/blink-multilingual-64M-int8/tree/6221f95907a4522e78e9e7663ec65bf86edcffa7) remains frozen. [Feature schema](../../configs/decision/features.json) v1 uses two 256-wide text fields and 32 ordered scalars. The current issue is the only text at the initial decision. No previous instruction is present. The n-gram baseline uses 3–5 character windows, unsigned FNV-1a, 256 buckets per field and the same scalar state. Fold medians fill missing numeric values, nonnegative long-tailed quantities use log1p, and fold means and population deviations standardize the scalars. Hardware values are masked. The serving worker does no outcome lookup. In the native client, evidence validity is checked separately.

The linear classifiers use fractional seed counts per task-arm with equal task weight. Ridge estimates bounded cost. The C grid was 0.01, 0.1 and 1, using leave-one-training-repository-out validation. Both full three-arm classifiers selected 0.01. No final constant heads were necessary. Single-class folds use one pseudocount per class. An initial L-BFGS fit emitted two nonconvergence warnings. Refitting on double precision inputs with a Newton-CG retry available cleared the warnings and left every proposed action unchanged. The original snapshots remain under `runs/decision/pilot/initial-fit`.

The challenger uses 544 → 64 ReLU → 2K with separate sigmoid outputs and scaled costs. K=3 has 35,270 parameters. Masked BCE plus 0.2 times normalized Huber loss is optimized with AdamW, step 0.001, decay 0.01, batch up to 32, maximum 60 epochs and patience eight. The internal held-out training repository is mypy. Seeds 11, 29 and 47 selected epochs 28, 45 and 50. All selected epochs and losses are recorded, including the independent raw-resolution heads. Weights are finite little-endian FP32 with strict dimensions. The Rust importer rejects incompatible hashes and classes.

## Evidence

| Validation policy | Complete / 6 | Raw / 6 | Mean capped seconds | Generated tokens | Brier |
| --- | ---: | ---: | ---: | ---: | ---: |
| High, server default and conservative rules | 2 | 2 | 133.04 | 44,286 | — |
| Off | 0 | 0 | 180.00 | 13,577 | — |
| Low | 2 | 2 | 128.68 | 35,568 | — |
| N-grams | 2 | 2 | 133.04 | 44,286 | 0.16857 |
| Blink linear | 2 | 2 | 133.04 | 44,286 | 0.16874 |
| Blink MLP, seed 11 | 2 | 2 | 133.04 | 44,286 | 0.23004 |
| Blink MLP, seed 29 | 2 | 2 | 133.04 | 41,831 | 0.19575 |
| Blink MLP, seed 47 | 2 | 2 | 133.04 | 41,831 | 0.20187 |

Brier is evaluated over all 18 observed action outcomes. Even the retrospective successful-arm oracle achieved only two complete solutions here. Both linear policies chose high on all six complete pairs. Low lost four successes to high and gained none on the 53 complete development task-seeds. Off lost fifteen. Calibration had zero verified completions in 30 attempts. The linear Blink calibration Brier was 0.15097, versus 0.15077 for n-grams. Identity calibration was retained. A flexible calibration fit on these labels would be misleading.

The learning curve below measures held-out task-rate MSE in training only, at C=0.1. Different fold counts at the end prevent a monotonic interpretation.

| Training tasks | Held-out folds | N-gram | Blink |
| ---: | ---: | ---: | ---: |
| 2 | 4 | 0.23298 | 0.23307 |
| 5 | 4 | 0.27583 | 0.27564 |
| 10 | 4 | 0.23725 | 0.23763 |
| 14 | 3 | 0.20362 | 0.20434 |
| 15 | 1 | 0.29527 | 0.29435 |

See the [complete comparison, reliability diagram, CPU memory and latency](measurements.md). At 64 tokens and one pinned logical CPU, Blink linear used 132.8 MiB beyond initial RSS, loaded in 170.23 ms and measured 0.01163 ms p95 including worker dispatch. The n-gram model measured 0.01067 ms and 1.0 MiB extra. There is no GPU encoder. The microbenchmark uses repeated words, so it cannot establish a tail bound for arbitrary Unicode or adversarial input.

No statistically supported quality or efficiency gain was found. Seed disagreement occurred in 9 of 81 comparable task-arm pairs. No observed difference for the selected linear policy provides no reliable noninferiority bound. A rough independent-sample calculation using the observed low/high disagreement of 4/53 gives 725 independent pairs for an approximate 2-point half-width. Repeated seeds and repository clustering require more coverage. Plan a larger disjoint sample before drawing any private tasks. A post-tool alarm at three consecutive errors would have fired on 24 of 165 attempts, including 8 ultimately complete successes and 12 resolved patches. Keep it observational. No estimate of false status confirmation or skipped requests is possible without independently labeled sessions.

## Fourth arm and live shadow

The four-arm models used 151 valid training observations from the same 19 tasks. Both linear variants again chose C=0.01 and high on every validation pair. With K=4 the MLP contains 35,400 parameters. The three seeds selected epochs 46, 51 and 56 and achieved validation Brier scores 0.20817, 0.20314 and 0.18504. The first two proposed low on four validation pairs and high on two. The last chose high on all six. On pooled development, the first MLP lost two complete solutions to high. The other seeds matched high. Do not select among them on validation. The fourth action head is diagnostic. The operating policy allows only high or a separately qualified downgrade.

The actual three-arm linear model, called once per assignment from the client, proposed high for all eight available high-versus-shadow validation comparisons. Two other planned trials failed their environment controls. High and shadow each completed 2/8, with 0 wins, 0 losses and 6 shared failures. Mean capped time increased from 144.78 to 149.31 seconds. The paired wall sums were 403.33 and 352.56 seconds, generated counts 60,670 and 60,790, and grader sums 21.47 and 26.00 seconds. The persistent scorer started in 191.66 ms. Eight scoring calls took 0.074–0.107 ms each and total routing including telemetry took 4.56 ms. Only 4/8 patches matched byte for byte. First request token counts matched for every pair. Seven trajectories diverged in token counts at or after the second request. Tool outputs are environment-dependent. Causation cannot be inferred. No enforced live run was eligible.

## Artifacts

The linear diagnostic symlink is `runs/decision/diagnostic`. Training metadata, preprocessing, solver outcomes, predictions and exact errors live under `runs/decision/pilot/models/<source digest>`. The raw-resolution target has its own `upstream.json` and digest. Per-job results and missing records are indexed by `runs/decision/pilot/ledger.md`. These paths are ignored by Git. No release binary, model or private task data are included. [Build and rollback instructions](README.md) describe how to reproduce a local diagnostic installation.
