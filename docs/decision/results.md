# Decision controller evaluation

14 December 2026 · AMD-Engine · private development checkout

**Keep the existing server default.** The trained Blink router did not improve verified completion over high. N-grams slightly outscored Blink on held-out probability calibration and used far less RAM. The evidence cannot support automated downgrades. There is no independent benchmark result or production release.

See the [model card](model-card.md), [complete comparison tables](measurements.md), [build and rollback guide](README.md), [frozen protocol](../../configs/decision/protocol.md) and [independent operator instructions](operator.md).

## Outcome at a glance

| Stage | Status | Evidence |
| --- | --- | --- |
| D0 reference | passed | Original dirty snapshot and executable retained before changes. Local XTX by explicit user instruction. |
| D1 controller | passed for integration | Default build has no decision dependency. The optional worker is off by default. |
| D2 evidence | passed for mechanical checks | Revision, scope and command guards tested. Independent human session evaluation blocked. |
| D3 Blink | passed | Offline local INT8, 10 encoder fixtures, model roundtrip, order invariance and failure tests. |
| D4 development | blocked in part | 165 valid grades in the 180-job pilot. Separate xhigh had 56/60. All 240 slots accounted for. |
| D5 audit | passed on recorded observations | Fixed split, pre-state equality, one build, budget counters and first-call cache checks. Missing data stay missing. |
| D6 training | passed | Both targets, K=3 and K=4, linear and MLP, three random seeds, ablations and external proxies. |
| D7 release | inconclusive | No verified advantage. Incomplete evidence blocks release and enforce. |
| D8 handoff | passed for development | Independent SWE-bench Live and Terminal-Bench evaluations not run. |
| D9 extensions | inconclusive | Retention and alarm diagnostics only. No live eviction policy, auto-compaction or abort activated. |

## Development results

The [SWE-Gym](https://github.com/SWE-Gym/SWE-Gym) Lite parquet at the pinned revision contains 230 rows. A preselected 20/5/5 split grouped by repository covers 30 tasks, 8 repositories and seeds 11 and 29. The local OpenAI-compatible client ran fixed-effort assignments sequentially. Every job started from a clean task container, a freshly unloaded server session and an empty tool history. A second offline container applied the submitted diff and the official development test patch. The pinned upstream [grader](https://github.com/SWE-Gym/SWE-Bench-Fork/tree/242429c188fcfd06aad13fce9a54d450470bf0ac) supplies commands, parsers and resolution. Running against prebuilt images skips environment setup. Unchanged and official patch controls check that adaptation.

| Fixed mode | Valid / planned | Upstream resolved | Verified complete | Incomplete answer | Regression checks failed | Generated | Active seconds | Grading seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Off | 54/60 | 12 | 6 | 44 | 12 | 132,770 | 1,056.56 | 171.74 |
| Low | 55/60 | 21 | 18 | 32 | 28 | 252,287 | 1,914.69 | 169.25 |
| High | 56/60 | 26 | 21 | 29 | 2 | 337,787 | 2,492.17 | 171.69 |
| Xhigh, collected afterward | 56/60 | 18 | 11 | 44 | 0 | 414,711 | 2,308.58 | 169.30 |

Counts have different missing observations. Use paired numbers to compare. The table counts individual upstream pass-to-pass failures including repeated tests. Absence of regressions with no patch is not evidence of a good answer. Among 221 valid grades there were 72 completed responses, 62 round limits, 83 truncated or empty endings, two timeouts and two invalid calls. The authoritative token sums cover completed model streams. Partial output from two interrupted calls was not recovered. The active time denominator includes startup per fresh session and tool waits. It excludes setup and grading. It is not a hardware utilization counter.

**On 53 complete development task-seeds**, high solved 21. Off solved 6, low 17 and xhigh 10. No other arm rescued a strict failure of high. The hindsight upper bound was 21. The differences include training examples. Reportable generalization is limited to 6 complete paired seeds from 4 tasks in 2 validation repositories. There high, low, n-grams and Blink linear solved 2 each. Off and xhigh solved none. Mean capped time was 133.04 seconds for high and both linear routers, 128.68 for low and 180 for off and xhigh. The apparent low reduction is only 3.3%, below the 10% target. The two-group sample does not establish noninferiority. The [tables](measurements.md) retain wins, losses, joint outcomes, 10,000-resample grouped intervals, leave-one-group-out sensitivity, exact token costs, full-horizon costs, active-hour rates and calibration bins.

**Live shadow** used the three-arm Blink head in a persistent Rust process. All eight proposals were high. High and shadow each solved 2/8, including both seeds on one task. Two validation slots were blocked by controls. The denominator here needs only a valid high trial and shadow trial. Capped time worsened by 4.53 seconds. Only four workspace diffs matched exactly. The client intentionally did not record tool payloads or prompts, so the specific cause of divergence cannot be reconstructed. This result measures agent-loop behavior. The deterministic server comparison below isolates the server path.

## Budget and missing data

The original 16-round smoke stalled at the round limit in all four cases. One patch resolved, none completed. It is excluded. The 32-round smoke shortened the instruction and directed the agent to aim for ten rounds. Four patches resolved, two answers completed, one hit the round limit and one truncated. These four frozen records count once in the main pilot. I used 180 s, 8,192 generated tokens including reasoning, 4,096 per call and 32 tool rounds for the pilot. Those tighter limits materially affect high and xhigh. The original task selection was preserved. Early registry downloads required another pass through the saved order for then-unavailable images.

The supplemental, post-pilot [budget check](../../configs/decision/budget.toml) used 900 s, 32,768 generated tokens and 8,192 per call on the same two training smoke tasks, once per mode with seed 11. Resolved patches rose from 6/8 to 7/8. Verified completions stayed 4/8. All modes finished one problem and hit the 32-round limit on the other. On the second problem xhigh went from a 39.3 s unresolved truncation to a 296.5 s resolved patch with no completed answer. This exploratory comparison did not affect training or validation.

* The positive controls for getmoto/moto 5562 and pandas 50319 each failed with one regression on both the unchanged and gold run, including the permitted retry. Their 12 pilot and 4 xhigh slots remain blocked. No replacement tasks were drawn.
* DVC 4961 off/11 and DVC 1681 low/11 returned Git status 128 while collecting the patch. The first loss stopped the wrapper before execution telemetry was saved. The second retained telemetry after the checkpoint order was corrected. Neither was rerun. No label was assigned.
* One Dask grader exited 2 with only one parsed test. The single permitted unchanged-diff retry also failed. Its apparent 48 missing checks were excluded from valid regression counts. A broken submission may be responsible. The first grade, retry, diff digest and failure reason remain available.
* The four-arm union contains 221 valid grades, 1 invalid grade and 18 absent outcomes. It did not trigger any duplicate execution. In the 109 comparable task-arm pairs with two valid seeds, 12 differed on strict success.

The four-arm accounting file additionally includes the one invalid grader's execution. It records 4,875 completed calls, median stream TTFT 105.06 ms, median time to first visible text 447.77 ms on 428 calls with text and median complete tool-call time 430.34 ms on 4,733 calls. These are different events. It reports 2,459,743 freshly processed prompt tokens, 44,460,828 cached tokens, 1,140,557 completed output tokens and no reported evicted tokens. Retokenized reasoning and text are estimates and are not added to completion totals. Per-assignment memory values are snapshots. Reported CPU time is for the driver process, excluding Docker child processes.

## Reference, architecture and versions

The original master revision was `a2c86ac2e42060ac59694a9cf8af319d99b92c78` with pre-existing local changes. Preserve `target/decision-ref/status`, `source.sha256`, `metadata.json`, `rust`, `config`, `variants.sha256`, `tokenizer.json` and the reference executable and client. A clean checkout of that revision alone will not recreate this tree. The rental SSH identity check closed. No rental comparison was made. The user explicitly authorized the local XTX. No push was made.

[Server path and symbols](README.md#code-path-and-data-contract) trace Anthropic conversion and OpenAI chat through the template and scheduler. The previous replay tools drove conversations but lacked the isolated editing and grading loop. The new [external agent](../../tools/decision/agent.py) keeps one decision for all model calls. The [optional server integration](../../crates/server/src/api/routing.rs) runs per eligible request before rendering. It cannot issue commands. No scheduler, Vulkan kernel, KV format or sampling RNG was modified by this work.

| Component | Frozen setting |
| --- | --- |
| Host | Ryzen 9 7950X, 61.9 GiB RAM, RX 7900 XTX 24 GiB, RADV NAVI31, Mesa 26.3.1, glslang 16.6.0 |
| Binary | Rust 1.99.1, release locked, stock server, featureless rebuild and optional blink build. Original binary SHA-256 `2f90060634c32fcb58103d053a2169e80971ef00550cad67994336cd620111c6` |
| Qwen4 | 35B-A3B UD-IQ4_XS, December 7 MTP, depth 2, bundled IQ4_NL PLE, no host experts, Q8 KV, 131,072 context, 2,048 prefill, 1 slot, 3 parked, 4 GiB park budget |
| Sampling | Thinking 1.0/0.95/20, plain 0.7/0.8/20 with presence penalty 1.5, forced plain call 0. Baseline server has no explicit reasoning budget. |
| Model identity | Primary, PLE and chat template SHA-256 in [Rust constants](../../crates/decision/src/lib.rs). GGUF tokenizer metadata excluding template in serialized order hashes to `83597f28c5c54fe415cdac37a12c0a1354cc193140b74a29bcb18aa234ee8a08`. |
| Encoder | Blink multilingual 64M INT8 revision `6221f95907a4522e78e9e7663ec65bf86edcffa7`, model2vec-rs 0.6.1 at `c4bb5b14efc46f7788847577c4f813b8cc9c6b63`, Python model2vec 0.13.0 |
| Training | Python 3.12.12, NumPy 2.5.5, SciPy 1.18.1, scikit-learn 1.10.0, PyArrow 26.0.1. External classifiers use CPU torch 2.15.0 and Transformers 5.27.1 |
| Development | [Dataset and asset hashes](../../configs/decision/assets.json), [30 container digests](../../configs/decision/images.json), [external weights](../../configs/decision/external.json), SWE-Gym evaluator commit `242429c188fcfd06aad13fce9a54d450470bf0ac` |
| Handoff | SWE-bench Live evaluator `f04ca5c17493fea076b3ae0eee7d21916c074bda`, Harbor 0.28.0. Terminal-Bench registry version 5 awaits independent verification. |

The initial numeric probe used seed 11 and a 128-token cap. Default and high shared token-ID digest prefix `e444538422f1`, both ended by length. Off, low and xhigh were distinct at `4b65ae1df795`, `9d8ea784013e`, `ab2f59e23c49`. A zero thinking budget preserved the default prompt and produced no reasoning text. It still ended at length. The 10 offline Blink fixtures reached maximum absolute error 3.282e-8 and minimum nonzero cosine 0.99999999971. All linear and neural Rust imports agreed on proposed actions across fixed fixtures and development inputs. Maximum probability error across both training targets and both arm counts was 1.471e-7. Normalized cost error stayed below 1.45e-7. Absolute time differences reached 0.000026 s.

## Hardware parity and regressions

See [all medians, memory samples and timing deltas](performance.md). The run covered 17 fresh-server benchmark passes with 3 workloads × 5 seeds × cold and warm, or 510 rows including references. All matched the original per-seed text hashes, end reasons, completion lengths, fresh and cached counts, drafts and accepted drafts. The six template probes also matched byte for byte on every build. The shadow controller logged 34 decisions on each of the four shadow passes, with no applications, timeouts or failed initializations. The default executable was rebuilt without decision features after testing. All 35 wrapper diagnostics were empty and automatic clocks were restored.

* In the first sweep, the last original-server run automatically selected 1,024 prefill tokens and 243,552,256 scratch bytes. Earlier candidates used 2,048 and 439,817,216. The comparator correctly returned exit 2 against that final reference. These cross-setting timing comparisons are invalid. The plain second run versus the matched first reference lost 2.34% reason prefill and increased reason TTFT 2.39%. The earlier pass moved in the opposite direction.
* A second, fixed 1,024-token sweep used nine runs, three references and reversed candidate order. Plain cold decode on reason was 0.07% and 0.06% lower in the two directions. Disabled cold decode changed by +0.87/+0.04% on copy, +0.93/−0.10% on long and +0.07/−0.70% on reason. Shadow long decode shifted by −3.54% then +0.63%. The middle reference itself lost 2.57% long decode versus the first reference. These are measurements with noise. There is no verified throughput gain, nor a guarantee of zero overhead.
* **Shadow warm TTFT increased on all three workloads in both fixed-order comparisons.** Changes ranged from +0.021 ms to +0.358 ms. Long increased by 0.149 and 0.146 ms. Disabled warm TTFT also moved upward by 0.02% to 2.18%. Reverse cold comparisons flagged at least one lower median for every build. Timing remains inconclusive and the release gate stays closed. Match the exact featureless binary against the frozen server on a controlled host before considering deployment.
* A distinct two-slot test enabled cached decoding. Both builds reported 259 shared rounds, separate sequence IDs and five evictions. Both greedy clients matched their own control outputs after pressure. Reference versus shadow concurrent wall times were 2.4663/2.4813 s versus 2.4670/2.4816 s. These are two clients in one trial. Cache pressure was exercised within the normal host and device limits. No deliberate physical out-of-memory condition was induced. CPU-only routing allocated no additional Vulkan resources. The observed system VRAM high-water values include desktop use.

## Other experiments

* The R5 ThinkingBudgetRouter proxy selected low for all 30 statements, using 7.10 s of CPU inference wall time. Tamarillo Small always selected high, using 11.07 s. These label mappings are proxies. Neither has a calibrated probability for this Qwen4 experiment.
* The auxiliary historical OpenHands classifier used 789 training, 136 calibration and 955 validation tasks, 3,288 attempts and 26 technical exclusions. It excluded pilot identities and base commits. Blink validation Brier was 0.058040 against 0.058079 for n-grams. Log losses were 0.236290 and 0.236382. The difference is tiny and does not establish an effort gain.
* Public transport used ten disjoint problems each from MONAI, Modin and Bokeh. Historical prediction quality was 0.962247 for n-grams and 0.961936 for Blink on mean one minus squared error. The operator CLI rejected a missing set and handled an interrupted development run. A second run after adding the result seal reproduced both scores. The supplied paired driver was exercised with technical fixtures only. There was no private VM or reviewed site bridge.
* On 43 recorded development requests, virtual two-entry LRU had 5 role hits, parent protection 14 and a smoothed transition policy 10. Estimated saved times were 6.91, 20.09 and 15.51 s. All 13 actual restore events had retained=false. These estimates are not measured live savings. Parent protection won this simulation. The historical compaction record reused 8,192 tokens, computed 22,734 fresh tokens and spent 54.04 ms restoring. The error alarm would have lost eight successful pilot solutions. No intervention was enabled.

## Verification and reproducibility

The main entry points are [the CLI](../../tools/decision/cli.py), [the Rust crate](../../crates/decision/src/lib.rs), [the API hook](../../crates/server/src/api/routing.rs), [the pinned configuration](../../configs/decision/dev.toml) and the [operator package](../../tools/decision/operator.sh). Integration edits also cover `Cargo.lock`, the server manifest, startup, App state, request preparation, Anthropic conversion and the ignored local artifact directory.

These commands were run from the private checkout. The [run guide](README.md) lists the full plan, asset, collection, training, scoring, export, replay and report commands, including the supplemental budget experiment. Original unique hardware run directories were ref1, smoke, smoke32, pilot1, pilot2, xhigh1, live1 and budget1. Use new names on repetition.

```sh
git status --short --branch
git rev-parse HEAD
cargo metadata --no-deps --format-version 1
rustc -Vv
./check.sh
cargo fmt --all --check
tools/lint-lines.sh
cargo clippy --locked --offline --all-targets -p server -p decision --features server/blink -- -D warnings
cargo test --release --locked --offline -p decision -p server --features server/blink
cargo test --release --locked --offline -p server --features decision
cargo build --offline --release --locked -p decision --features blink
./tools/decision/run parity
PYTHONPATH=tools/decision target/decision-env/bin/python -m unittest discover -s tools/decision/tests -v
target/decision-env/bin/ruff check tools/decision
bash tools/decision/compare.sh plain1 disabled1 shadow1 shadow2 disabled2 plain2 ref2
bash tools/decision/hardware.sh refsingle1 shadowsingle1 refslots1 shadowslots1 refvision1 shadowvision1 advisesingle1 missingsingle1 shadowcompact1
PF_MAX_TOK=1024 DECISION_REFERENCE=ref3 bash tools/decision/compare.sh ref3 plain3 disabled3 shadow3 ref4 shadow4 disabled4 plain4 ref5
PF_MAX_TOK=1024 bash tools/decision/hardware.sh refpaired1 shadowpaired1
target/decision-env/bin/python tools/decision/hardware_report.py
```

* Original CPU suite 234 passed, 126 ignored. Updated default 236 passed, 126 ignored. Feature-enabled decision and server suite 99 passed, one ignored. N-gram-only server 97 passed, one ignored. These suites overlap. A passing CPU suite does not imply the ignored GPU cases executed.
* The Python mechanical suite reached 14 passed. It covers conflicting, stale and incomplete events, explicit rerun, multiple tool responses, malformed arguments, single-class training, unknown target fields, invalid and oversized bundles, checksum, NaN and rollback, private separation, mutated results, interrupted development and duplicate execution. The operator dry runs are mechanical. Human-reviewed DE/EN sessions were unavailable. No personal chat was imported. No rates of false confirmations or skipped instructions are claimed.
* The featureless dependency check found no decision crate or Blink backend. The Rust worker has a two-entry bounded queue and a 10 ms deadline. Timeout and saturation tests keep the baseline available. Automatic controller actions stay off. Disabled, missing, shadow and advise do not change output schemas.
* Six hardware configurations each completed 13 API probes and one intentional cancellation. Response hashes, finish reasons and counts matched their reference. Unsupported effort returned 400. Normal and streaming OpenAI and Anthropic requests, null and conflicting fields, tiny limits, zero thinking, forced tool use, retry and overlapping submissions were exercised. The missing-bundle configuration logged controller initialization failure and continued serving. That is a successful fallback test and a failed model load. It cannot count as model inference.
* The pinned 902,822,144-byte BF16 projector passed SHA-256 verification. Reference and shadow agreed on all six red/blue image cases, including no reuse when bypassed and 1,058 cached tokens on repeat and return. Vision requests remain exclusive. A separate mechanical compaction replay preserved every event and returned the expected correction and evidence in all four turns for each policy. Immediate removal processed 284 new tokens in 1.93 s, batching processed 12,574 in 4.15 s. First changes were at indices 0, 24, 39 and 46. Actual reuse was zero for both. Restore times were 0 and 17.74 ms. This is a controlled short-prefix fixture with inert filler. It does not establish semantic quality on long real chats.

### Failure history

The remote SSH check closed before card verification. Initial setup needed sandbox permission for Docker, networking and the Python package cache. A guessed image spelling failed before switching to the published repository separator and digest pins. One early control exited 125 until its image was ready. A missing requests dependency, initial Cargo setup and SHA formatting errors, relative operator installation path and lint failures were fixed and checked again. The first 16-round smoke saved an incomplete timing record for the initial four fixtures. The 32-round smoke wrapper exited with a shell syntax error after data capture during an in-place script update. Checkpoints, controls, empty fault log and automatic clock restoration were verified before resuming. No smoke retry was counted twice.

The first exploratory fit used only seven observations and briefly mixed resolved patches with incomplete outcomes. It is superseded. Subsequent interim fits used 20 and 45 observed attempts. The published results were recomputed after collection with separate strict and raw targets. Numerical convergence warnings were resolved as described in the model card. The global Python lint pass initially flagged collection literals, imports, loop closures and other style issues. Those were corrected and the mechanical tests repeated. No result from another model was used as an effort label.

### Local evidence and blocked operations

| Location in the private checkout | Contents |
| --- | --- |
| `target/decision-ref/` | Frozen binaries and hashes, hardware and CPU logs, shell errors, control retries and negative release checks |
| `runs/decision/pilot/` | Saved order and lock, three-stage records, feature identity, 180-row ledger, official and strict fits, evaluation by split, live shadow |
| `runs/decision/xhigh/` and `runs/decision/four/` | Separate 60-job run, original order records, four-arm diagnostic fit and union ledger |
| `runs/decision/budget/` and `runs/decision/smoke16/` | Larger-budget check and superseded smoke |
| `runs/decision/diagnostic/` and `runs/decision/diagnostic-four/` | Rust-validated, diagnostic-only Blink linear bundles |
| `runs/decision/bench/`, `archive/` and `transport2/` | CPU latency, auxiliary public training and sealed public transport |
| `runs/decision/xtx/` | Raw cold and warm JSONL, probes, health, metrics, slots, GPU diagnostics and aggregate timing summary |

All local records, downloaded weights, packages and images remain outside version control. Rebuilding the operator package never copies development data. The following actions have prerequisites.

1. For a corrected upstream development environment, create a separately reviewed image pin and a new plan. Check new controls with `./tools/decision/run controls --plan runs/decision/pilot-v2` after planning and image verification. Do not retry selected unsuccessful jobs in the original sample.
2. With independently approved, unexpired human records, import only the supplied file with `./tools/decision/run import-labels --source "$APPROVED_JSONL" --out runs/decision/labels`. No intent head can be validated here without those labels.
3. For an adequately powered, independently grouped future run, the release check is `./tools/decision/run export --candidate --plan "$NEW_PLAN" --model blink-linear --out runs/decision/candidate`. The current pilot cannot pass. Its negative tests returned “incomplete evidence” and “no approved candidate”. Use the live enforcement command in the [guide](README.md) only after qualification.
4. To stage the operator software in a fresh directory, run `bash tools/decision/operator.sh target/decision-operator-next`. Only the independent operator can execute `python adapters/private.py freeze release` after reviewing the deployment, grader, allowlist, overlap and single eligible candidate. See the [operator runbook](operator.md). No private tasks, test patches or credentials are required on the development machine.
5. The exploratory extension command is `./tools/decision/run extensions --plan runs/decision/pilot`. Automatic early exit, restarts, live eviction and production compaction remain blocked by missing quality evidence and the observed false alarms.
