# Step 29 · Performance and task quality

[Work list](../../../todo/2026-12-16-h00.md) · [Generated results](../../../bench/results/H00-20261216/step29/results.md) · [Per-cell decisions](../../../bench/results/H00-20261216/step29/summary.json)

**FAIL / OPEN.** C missed the H19 time and write budgets. The hot path intervals and H20 controls also prevent acceptance. [Recompute locally](#reproduction) to see each failing limit. The benchmark changes affect measurement and CI only.

## H19 findings

All 135 timed turns produced exactly one passing check each. All nine triplets agreed on prompts, usage, checks and message histories. At 128000 with 5000 files, every client made one additional check during setup despite the no-tools instruction. This reproduces the [original observation](../h19.md#nine-paired-measurements). The largest discrepancy between the CLI and external clocks was 0.946% or less.

C spent 20.43%, 24.31% and 36.94% of 4K time outside inference. The configured test alone took 16.36–17.57 ms per model round on average. Copying the test snapshot added 0.46 ms at 100 files and 14.75 ms at 20000. C exceeded the write budget by 1571–2498 bytes over five warm turns in each cell. B remained below the limit in all nine. Each set of new C roots repeated 3465 bytes of binding fields. The separate journal added a further 20535–20545 bytes per cell excluding SQLite overhead. Test a shared immutable binding reference against recovery and migration before changing the format. Retain the identity and integrity checks.

## Matched 35B requests

All 432 requests matched the required occupancy and cache depth. Each quartet agreed on the admitted prompt, visible response and 17 output tokens. The [raw observations](../../../bench/results/H00-20261216/step29/hot.jsonl) cover 39–52 °C with the high clock policy. MTP acceptance was 100%, 100% and 84.6% over measured warm requests. At 131072 the C median was 87.62 ms wall time including startup. Its one-token prefill took 3.10 ms and decode took 53.39 ms.

B to C cleared the interval threshold for prefill at all three sizes. The upper bound for decode at 4096 was 1.40%. The within-C comparison against legacy rendering cleared the decode threshold at each size, but its prefill upper bounds were 1.83%, 4.21% and 1.55%. The overall 1% requirement remains open. The hot worker exited cleanly and its diagnostic log was empty. While I was extending the launcher for later groups, its shell read a changed offset after the guard had exited. The outer command exited 127. I checked the complete row grid, worker configuration, guard and memory release before starting the other groups separately.

The [long endpoint run](../../../bench/results/H00-20261216/step29/long128k.jsonl) matched all five archived A text hashes. Each cold request admitted 127998 input tokens and generated 512. The historical medians were 289.13 tok/s for A and 285.64 tok/s for C. The runs were a day apart. C includes four new n-gram metadata hashes. The verifier checks them against the archived shards, template and [step 18 payload hash](../../../bench/results/H00-20261216/step18/identity.json). All prior model fields and the system record must match.

The [36 isolated edits](../../../bench/results/H00-20261216/step29/edits.jsonl) matched across clients, including the three prompt hashes per task and the expected snapshot. The first A request includes model loading. Median task times are descriptive only. The generator provides the replacement expression to isolate execution from choosing a fix.

## Scope

The three default release clients use the same local Qwen4-35B-A3B UD-IQ4_XS worker on the RX 7900 XTX. A is `h00-a`, B is the [step 17 baseline](step17.md#baselines) at `1b51f07` including the follow-ups, C is the [step 26 build](step26.md#build-c) at `h00-c`. C still prints the parent revision. [Pinned SHA-256 values](../../../tools/harness/h00_29_measure.py) distinguish the binaries. The measured clients exclude later working-tree corrections. The earlier recovery tag remains `h00-b-rc2`. This is a comparison of clients on one fixed worker. Only the separate endpoint run compares worker versions.

All three clients use one sequence, Q8 KV, depth 2, the updated MTP block and identical sampling per comparison. The XTX guard checks the route, memory, exclusive lock, performance level and kernel log. H19 uses the historical 131072-position window, 65536 hot positions and 1024-token prefill chunks. Tests requiring exactly 131072 occupied positions use a 262144-position window with the same hot capacity and chunk size. The endpoint reference has its own settings. The local workers reported an unlocked host n-gram table under the existing memory lock limit. The runs kept that limit unchanged.

## Reproduction

Run at repository root with the archived binaries and matching local GGUFs. Keep existing measurements in their original directory. Use a fresh private output directory for a new run. The scripts reject replaced builds. The decision interpreter, local CPU llama.cpp build, installed Bubblewrap, child tracing and numeric loopback must be available. The [external bank](../../../tools/harness/quality.py) must already be present in `target/quality-prio6`. No download step is included. Only run one hardware command at a time after the [local preflight](../h00-06/step11-followup.md#repeat).

```bash
r=target/step29
d=bench/results/H00-20261216/step29
mkdir -p "$d"
run=tools/harness/h00_29_local.sh
bash "$run" prepare
python3 -B tools/harness/h00_29_tasks.py >"$d/tasks.jsonl"
python3 -B tools/harness/h00_29_quality.py controls >"$d/controls.jsonl"
bash "$run" h19
python3 -B tools/harness/h00_29_measure.py h19 >"$d/h19.jsonl"
bash "$run" hot
bash "$run" quality
bash "$run" cpu
bash "$run" switch
bash "$run" pins
bash "$run" base
bash "$run" probe
bash "$run" side
bash "$run" cost
bash "$run" long
TMPDIR="$PWD/$r/home" HARNESS_CLI="$PWD/$r/after-cli" python3 -B tools/harness/h20_client_test.py
python3 -B tools/harness/h00_29_collect.py quality
bash "$run" replay
bash "$run" decode  # Exit 1 for the recorded Main length errors
python3 -B tools/harness/h00_29_collect.py
python3 -B tools/harness/test_h00_29.py
python3 -B tools/harness/test_h00_boundaries.py
python3 -B tools/harness/test_h20.py
ruff check tools/harness/h00_29*.py tools/harness/test_h00_29.py
ruff format --check tools/harness/h00_29*.py tools/harness/test_h00_29.py
bash -n "$run"
tools/lint-lines.sh
git diff --check
cat "$d"/{base,probe,side}.jsonl | python3 -B tools/harness/h20_matrix.py --accept --summary >"$d/matrix.json"
python3 -B tools/harness/h00_29_report.py
```

The baseline pilot also needs the archived CLI and server under `../AMD-Engine/target/h20-live-artifacts-73bf642`. The two acceptance commands intentionally return a nonzero exit on missing cells or failed limits. `h00_29_collect.py` also accepts specific run names. The SQLite histories, scratch projects, private logs and model outputs stay outside the report.

## Measurement rules

- H19 uses the original [chat workload](../../../tools/harness/h19.py) and [independent verifier](../../../tools/harness/h19_report.py). Three sweeps alternate A and C across projects with B in the middle. Each new project has a cold setup and five warm checks with seed 11. Compare prompt, message, usage and check digests. The 10% limit includes checks and transport. The 2× logical write limit counts immutable objects plus event and timing JSON using the original definition. Report the format 7 journal body and digest separately. Binding size measures the compact JSON field in distinct new roots. It is an attribution of bytes, not a proposed removal of the binding.
- The [discarded pilot](../../../bench/results/H00-20261216/step29/parked-pilot.jsonl) reused 4095 of 4096 tokens on three cold controls. The first subsequent warm-up exhausted its 96-token limit. The clean run disables parking with the existing `park0.sh` wrapper, requests a literal copy and allows up to 256 output tokens.
- Each exact depth has one cold-prefix observation per path on a resident server, five warm-ups, then 30 interleaved quartets. The fourth path is C with `--render legacy`, which bypasses input projection and retains the remaining adapter checks. Seeds cycle from 1 to 5. Adjacent quartets reverse order. A valid warm observation reuses all but one token. The request ledger supplies the admitted prompt digest, actual token counts and worker timings. Time outside the worker includes fresh CLI startup, a fresh store and exit. A one-token prefill is sensitive to scheduler noise.
- For each pair report the median of relative time changes, bootstrap limits from 5000 resamples of paired observations with seed 2911 and nearest-rank p95. The speed criterion requires the upper limit to be strictly below 1% at each depth. Treat broad intervals as open. A shared server holds the GPU path constant. This does not independently establish a device copy count.
- For the long reference use the original `long128k` workload, 127998 input tokens, 512 output tokens, five cold seeds, temperature 1, top-p 0.95 and top-k 20. Require the same model hashes, kernel, driver, KV capacity and 2048-token chunk as the [archived A run](../../../bench/results/H00-20261216/card-a/run1-endpoint-deep.jsonl). Check output hashes before interpreting timings. Treat this historical comparison separately from the interleaved measurements.

## H20 measurement boundaries

The [H20d prerequisites](../../../todo/2026-12-16-h20.md#h20d--paired-benchmark-matrix-is-incomplete) require observable pairs before a full run. Use the original local `15c0d39` control and C on separate guarded workers. The preliminary grid uses the first 4096-token warm-up ID in each of 15 operation/load combinations. The control cannot read a request during the stopped test. Copy or progress counters can be absent on pin and legacy paths. Missing fields are never replaced with zero. These diagnostics do not establish matched latency.

For the candidate, the 131072-token explicit question group uses five warm-ups followed by 100 measured questions per load. Count from send to visible non-whitespace content. Require the next Main cache and independently retokenize the previous and current request. The prefill group uses a 512-token shorter control with a rewritten tail. Check the worker phase at the fork. The pin oracle synthesizes discardable background material. Each answer comes directly from a real completion after restoring the same snapshot. The separate cost pair requests 10000 Main tokens with and without 200 Side tokens at trigger 512. The scorer records the actual observed trigger.

### Observations on the XTX

- [Pin fidelity](../../../bench/results/H00-20261216/step29/pins.jsonl) passed all 360 checks. The model reproduced all 20 pins at each of three sizes before reduction and after each of five reductions. Including the probe and formatting, actual request lengths ranged from 4385–4663, 33057–33335 and 131361–131639.
- The [paired preflight](../../../bench/results/H00-20261216/step29/matrix.json) flagged 27 of 30 warm-ups. Four tool controls could not read live input. All eight candidate pin operations lacked measured copies and Main progress. The two candidate prefill questions in this cold pilot lacked phase confirmation. These are blockers for an interpretable full run.
- For C alone, 100/100 measured explicit questions in each of idle, stopped check and verified prefill finished within the one-second limit. Maxima were 99.412, 99.023 and 286.353 ms. At most 37 old tokens were lost and at most 33 replayed. Each subsequent Main request reused 131073 tokens. The [original run](../../../bench/results/H00-20261216/step29/side.jsonl) retained all 100 decode failures and five failed warm-ups. The 250-word Main request reached the 512-token limit. The original observer waited for Main before storing the timestamp, so an absent value cannot establish a slow or invisible answer.
- The original matrix contains 450 unique rows including 50 warm-ups. Of 3710 scheduled rows, 3260 remain missing. There are 132 flagged rows including warm-ups. No observations from other builds or repeats enter this count.
- The [separate decode repeat](../../../bench/results/H00-20261216/step29/decode.jsonl) used the same worker, questions, budgets and schedule. The revised observer records first text immediately and can retokenize after a late failure. All 100 measured questions delivered visible text in 184.046–189.002 ms and completed before Main failed. Main advanced 33–206 positions during Side. Each trial lost 37 old tokens and replayed 33. The worker reported 1.43–7.21 GB of cumulative copies per question. Peak live memory is a different metric. All 100 Main requests again hit the limit, preventing the next Main cache and isolation checks. [Loopback regression](../../../tools/harness/h20_client_test.py) covers this distinction. The scorer still rejects every incomplete trial. A rerun with the revised observer can retain more fields on failure than the original data.
- In the [throughput pair](../../../bench/results/H00-20261216/step29/cost.jsonl), Main output hashes matched. Main duration increased from 29968.31 to 31343.25 ms. The 1374.95 ms difference exceeded 700 ms. The observed trigger was 513 instead of 512, so this is not an exact boundary measurement. Side text appeared after 177.99 ms and peak VRAM increased by 131.16 MiB. This single pair cannot establish the remaining triggers or the one- and two-slot controls. The [15 earlier comparisons](step20.md) concern a different build.

## Task oracles

[Task manifest](../../../bench/results/H00-20261216/step29/tasks.jsonl) · [Source and grader](../../../tools/harness/h00_29_tasks.py)

The common C/D path uses the same C binary, local HTTP, a fresh read-only project, no tools, a single non-streamed completion and seed 11. D runs Qwen3.8-27B UD Q4_K_M on eight CPU threads in a 4096-position window. The generic messages adapter has no verified structured tool channel. No real D tool trial is attributed to the model. The same wall limits and separate token ceilings apply together. Allow 30 seconds and 96 / 64 tokens for internal tasks, 120 seconds and 512 / 384 tokens for external tasks. Wall time runs from CLI launch to exit, including admission and any first-use cost, excluding grading. Hardware, tokenizer and worker differ. No tok/s ranking or equivalence claim follows.

The 60 internal tasks have five groups of twelve. Exact text checks cover a replacement expression selected from three options, a tool name, lookup in a small registry, intent classification and retrieval from three local records with an exact citation. These are bounded text tasks. Actual agent editing is measured separately with the three 35B clients. Each must read and patch the isolated file once. The stored object hash and unchanged live project decide success. No product repository is edited by those tasks.

HumanEval is a separate ten-problem sample of the local checksum-pinned bank. Sort by the same SHA-256 key as the existing quality runner and use ranks 11 through 20, disjoint from its first ten. The model receives the problem and signature. Only the grader sees tests and the canonical solution. Accept raw Python or a single fenced Python block. Run in a new network-isolated Bubblewrap namespace with a read-only runtime, empty temporary directory and time and memory limits. Validate positive and empty controls. This sample is not a full-suite score. Report paired successes, disagreements and elapsed time on jointly solved problems. A zero-width empirical interval with no disagreements provides no population guarantee.

### Observations

- C met 22/60 internal text oracles and D met 60/60. The paired difference D minus C was 63.3 percentage points with a 50–75 point bootstrap interval. C had 36 text mismatches and two length stops. Three mismatch hashes equal the required response surrounded by Markdown bold markers. Do not equate exact-format misses with incorrect task reasoning. The time medians for the 22 joint successes were 100.1 ms and 2910.9 ms. Across the 60 internal cases the server reported some cached input on zero C requests and 59 D requests.
- All 38 misses recurred with the original prompt and seed. Of the 36 completed answers, 29 contained the expected text and seven lacked it. A substring alone does not establish a correct answer. The [first replay](../../../bench/results/H00-20261216/step29/replay-pilot.jsonl) retained the worker's input count. The offline backend estimates prompt size, so the [usage check](../../../crates/agent/src/backend.rs) rejected those 36 completions. A [paired replay](../../../bench/results/H00-20261216/step29/replay.jsonl) confirmed all 36 rejections and both length stops. Omitting only the live prompt count preserved all 36 answer hashes and both stops, with zero tool starts. The original task scores stand. This checks non-streamed response decoding and failure handling. It does not test tool dispatch.
- The [independent grader controls](../../../bench/results/H00-20261216/step29/controls.jsonl) accepted all ten canonical solutions and rejected all ten empty submissions. C passed 10/10 and D passed 9/10. D reached 120 s on HumanEval/129 without an accepted completion. The difference was −10 percentage points with a −30 to 0 interval. On the nine joint successes median time was 384 ms on C and 48454 ms on D. The two samples test different properties. Avoid a combined rank.
- [Round trip](../../../bench/results/H00-20261216/step29/switch.jsonl). Repeated the step 28 verification with monotonic timers. Two compactions took 3.38 and 2.48 ms. From applying the CPU binding through completing the queued append took 9279 ms, including the deliberate synchronization barrier. Applying the return binding took 1600 ms. Both exclude starting the target HTTP process. The full demo took 23454 ms. All 44 journal entries matched, with one check, one file replacement and no outstanding effect. This is one observation with 65536 positions for 35B and 4096 for 27B. It is not a switch throughput estimate.

## Verification

[Local checks](../../../bench/results/H00-20261216/step29/checks.log) passed for eight step 29 cases, three boundary cases, five H20 scoring cases, the real C client against a loopback fixture, formatting, lint and shell syntax. The CI job now includes the eight model-free cases. The matrix and combined acceptance each exited 1. The guard restored automatic clock control and found no matching kernel fault. The measurements used existing builds. No changes were published.

## Remaining evidence

Run the commands below from a fresh measurement directory as described in [Reproduction](#reproduction). Preserve the earlier observations. A changed candidate requires new pinned hashes and a complete new comparison.

| Open item | Prerequisite | Next command |
|---|---|---|
| H19 time and writes | Reduce check startup and snapshot cost at 4K. Verify durable binding reuse against recovery and migration. | `bash tools/harness/h00_29_local.sh h19` |
| One percent intervals | Repeat with more interleaved pairs and update the required sample count in the scorer together. Instrument the worker for per-token copy counts. | `bash tools/harness/h00_29_local.sh hot` |
| H20 capture | Resolve Main length exhaustion without silently changing the workload. Observe old-client input at the barrier and missing pin counters independently. Repeat both pilots before the [paired manifest](../../../todo/2026-12-16-h20.md#h20d--paired-benchmark-matrix-is-incomplete). | `bash tools/harness/h00_29_local.sh base && bash tools/harness/h00_29_local.sh probe` |
| H20 throughput | Match the observed trigger and bring extra time below 700 ms. Verify the single pair before the five triggers on dynamic, one and two slots. | `bash tools/harness/h00_29_local.sh cost` |
| Cross-model tool quality | Establish a verified tool channel for D and an independent file oracle for both profiles. Repeat the text comparison separately with unchanged tasks and budgets. | `bash tools/harness/h00_29_local.sh quality && bash tools/harness/h00_29_local.sh cpu` |
