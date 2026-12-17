# Step 11 · Earlier regressions and T24

The [step 11 follow-up](step11-followup.md) updates APPEND, pin accuracy and T24 hardware results.

[Checkpoint 2](checkpoint2.md) updates the safety findings, Apply restrictions
and five live cases. The results below describe the earlier build.

16 December 2026 on `feat/h00-harness`. [Case register](t24.md) ·
[Results](../../../bench/results/H00-20261216/step11/) · [Work list](../../../todo/2026-12-16-h00.md)

**Keep the current defaults.** The safety fixtures passed. H19 misses the
timing and logical write limits. The live worker passed the tested isolation
checks, but exact pin answers and a follow-up during generation failed.
No release decision follows from this run. H16 editing, H17 closing and H18
repository tools still require explicit switches. The live router, GPU side
path and Git demo also require separate opt-ins. There is no validated
feedback channel. No model output authorizes a plan change.

## Recorded coding trials

The [checksum checks](../../../bench/results/H00-20261216/step11/checksums.jsonl)
cover all five evidence manifests. The [reader](../../../tools/harness/h00_regressions.py)
rechecks task identities and order, limits, seed 11, checksums, journal events
and the external grade attached to each submission. Python hash seeds 13 and 47
gave identical [counts](../../../bench/results/H00-20261216/step11/archive.jsonl).
These are archived generation runs. Only the host replays, search tests, H19
and T24 below ran on the current code. Grading was not rerun.

* **H12, blocked.** Both historical reports matched byte for byte using
  the reader from the verified archive. The current reader rejects the changed
  runner hashes. There are 56 original attempts and 32 after the empty-file fix,
  all on four public tasks in two families. The [independent handoff](../h12.md#independent-handoff)
  still needs a separate operator, approved candidate, signed release and independent
  verification. DE and EN follow-ups need consent and adjudicated references.
  No independent score or controller approval.
* **H16, failed.** All five of 47 refused edits were version conflicts.
  The original audit identifies one unread empty file and four intervening
  changes. Each refusal left the isolated tree intact. Thirty-three edits
  matched current reads and nine created files. With handles enabled on
  `15c0d39`, all four refusals in 44 were conflicts, 31 edits matched reads and
  nine created files. Both runs resolved 16/20 against 19. The reader's
  `stale` label in the disabled arms means no matching read in the current
  turn. It does not establish an invalid explicit version or an external overwrite.
  [Step 06](user-work.md) covers the separate apply path.
* **H17, failed.** Same-build Gym pairs went from 95/490 to 102/507 failed
  tool calls. The change came from Dask (+9), mypy (−3) and one timed-out
  moto command (exit 124). The first schedule and the later same-build recheck
  had no such timeout and still reached 101/504. Each arm of all three
  schedules had three exact retries of previously failed tool arguments in
  the same task, all unsuccessful. The 180 s task budget and 32-round limit
  are separate from the command timeout. All 19 enabled turns answered
  and ten resolved. The current five interruption replays resumed in both
  modes. Only the enabled arm gave five unverified closing reports, each
  with one tool-free request. Neither arm made a false green claim.
* **H18, failed.** Both archived local comparisons resolved 14/20 per arm.
  Requests went from 164 to 178, or 11.71 to 12.71 per solution. Median
  measured prompt size rose from 2,016 to 2,307 tokens, missing usage from
  three to five. Only three tasks searched before and one after. Requests
  following the first search in those tasks fell from 26 to one. The data
  cannot attribute the extra rounds to faster searches. On the current
  20,000-file, 64 MiB snapshot the enabled search medians were 23.78 and
  23.30 ms for a miss, 23.88 and 23.56 ms for a last-file hit. The disabled
  medians ranged from 158.50 to 161.30 ms. Two warm-ups, eleven samples
  per cell and reversed order on repeat. The schema cost fell from 696 to
  660 tokens. [Search samples](../../../bench/results/H00-20261216/step11/search.jsonl).

## H19 on the RX 7900 XTX

The [unaltered matrix](../../../bench/results/H00-20261216/step11/h19.json)
compares the native/Blink capable clients from A (`e57b2b8`, timed) and
`ef2cf45` (after) over HTTP to the same server from `ef2cf45`. One sequence,
131,072 context, 65,536 hot Q8 positions, 1,024 prefill chunk, depth two,
updated UD-IQ4_XS, seed 11, high clocks. Host table locking was unavailable.
Both sweeps used a new worker, a warm-up per cell and alternating client order.
Part of the first measurement overlapped host checks. No speed claim.

All nine pairs matched prompt, reply, usage and check digests. All 90 warm
turns gave one passed check and two requests each. At 128K with 5,000 files,
both clients ran an additional check during setup. Setup is outside the warm
denominator. The 4K/20,000 clock discrepancy exceeded 2% on both clients
(2.96% and 2.17%). The ratio of logical bytes written to new bytes exceeded
two in every cell, already in A. This is separate from allocated disk blocks
in F32. Keep F11 and F40 open for step 15 and the later performance gate.

Each entry below uses five warm turns. The p95 is the largest of the five
samples. The share outside the model uses total wall time less prefill
and decode. The timing target applies at 4K.

| Input | Files | A outside % | After outside % | After median / p95 ms | After write ratio |
|---:|---:|---:|---:|---:|---:|
| 4,000 | 100 | 21.57 | 24.35 | 235.1 / 249.8 | 2.0721 |
| 4,000 | 5,000 | 39.99 | 36.49 | 338.0 / 376.7 | 2.0688 |
| 4,000 | 20,000 | 54.20 | 65.25 | 486.1 / 580.2 | 2.0695 |
| 32,000 | 100 | 28.18 | 26.66 | 246.7 / 253.2 | 2.0721 |
| 32,000 | 5,000 | 51.47 | 41.44 | 301.5 / 321.1 | 2.0719 |
| 32,000 | 20,000 | 64.59 | 65.56 | 491.3 / 579.6 | 2.0735 |
| 128,000 | 100 | 31.66 | 31.20 | 284.2 / 300.1 | 2.0802 |
| 128,000 | 5,000 | 45.26 | 43.50 | 344.0 / 367.7 | 2.0874 |
| 128,000 | 20,000 | 63.36 | 69.53 | 522.9 / 1148.1 | 2.0750 |

The [4K reverse sweep](../../../bench/results/H00-20261216/step11/reverse.json)
started separate workers again. All 30 checks passed and paired digests
matched. At 100, 5,000 and 20,000 files the candidate spent 25.27%, 40.25%
and 67.29% outside the model. The largest project again missed clock
reconciliation, now by up to 10.13% in A and 12.04% after. Both reports
exit 1. Treat the component times for that project as incomplete.

### Diagnostic breakdown at 4K

The [probe](../../../bench/results/H00-20261216/step11/spans.patch)
ran in a separate source copy. These are mean milliseconds per warm turn,
five turns of two rounds each. The timing spans overlap existing categories.
Do not add them to the total. Staging is the check copy. Hashing includes
SHA-256 and hex encoding in the agent's hash helper. SQLite covers event,
head and report writes plus commit, including argument preparation.
Rendering includes the HTTP template round trip. Transport is the completion
round trip less server queue, prefill and decode.

| Files | Staging | Hashing | SQLite | Rendering | Transport |
|---:|---:|---:|---:|---:|---:|
| 100 | 1.20 | 1.04 | 3.84 | 0.98 | 1.12 |
| 5,000 | 10.82 | 16.80 | 4.23 | 1.03 | 1.17 |
| 20,000 | 42.15 | 64.76 | 3.81 | 1.11 | 1.24 |

The [diagnostic run](../../../bench/results/H00-20261216/step11/repeat.jsonl)
reused a worker. Initial cache counts differed, causing a usage mismatch.
Warm input accounting and output digests matched. The instrumented 20,000-file
timeline missed the external clock by up to 9.81%. Use these samples to
locate work, outside the paired comparison. Preserve checks for changed
files and Git refs in any optimization.

## T24 on the local H20 implementation

The [56 rows](t24.md) record 33 scoped passes, 17 open cases and six
unsupported cases. Seventeen passes use the demo, alone or with other
checks. All 22 Git scenarios used disposable local repositories. The
15 HTTP client combinations, four PTY cases and the pin fixture passed.
The 360 fixture answers covered twenty pins before and after each of five
reductions at three sizes. The synthetic server extracts the expected value
from the prompt, so this measures retention only.

[The new barrier test](../../../tools/harness/h20_compaction.py) holds
candidate validation after a real read. A side answer starts on the earlier
snapshot. APPEND must appear in SQLite before validation resumes. Main
publishes a reduction from 10,961 to 1,803 fixture positions. Only then
does the side answer deliver an invented override. The saved plan remains
unchanged, exactly one follow-up starts and the only tool is the requested
read. All three repeats and the separate host run passed. Before Main
has any admitted request a side question can instead receive
`side_failed_snapshot`. GPU page retirement remains open.

The local card had one 262,144-position Q8 worker, 65,536 hot positions,
MTP depth two, seed 11. The server and CLI were built at `8f90543`.
The standalone greedy comparison disabled MTP. Automatic clocks were
restored after each guard. There was no rental.

* **PASS** for matching live and control stream hashes at 4K, 32K and
  128K, Main continuation, cross-session refusal, all twelve fixed-length
  growth probes and the capped third allocation failure. The three boundary
  positions had zero logit difference for both write orders. The isolated
  edit wrote Vulkan once to the intended file. No change under generated.
* **PASS** for 100/100 128K disconnects after visible output, followed by
  500 generated tokens and an equal Main replay. The first run stopped
  after 25 measured cancellations when the observer read a partial log
  line. F41 now waits for newline and rejects invalid flags. The partial
  sample is kept separately. No partial trial was counted in the repeat.
* **OPEN** for paired latency. The 128K waiting-tool probe took 167.58 ms
  to first visible text, with one old token replayed. That single candidate
  row passes its limits. The strict matrix correctly rejects the missing
  3,709 rows. Keep this separate from prior R9700 results.
* **FAIL** for exact pin behavior. All seven revision tables and prompts
  had the expected active rules. Only four raw replies matched. The initial,
  conflicting and final revoked probes missed. No repair or retry changed
  this score. The full XTX model oracle remains open.
* **FAIL** for the 4K decode APPEND run and its repeat. Each acknowledged
  all 30 receipts with zero new calls, forks or old input work. After receipt
  the CLI reported a length stop at the 512-token call limit. The driver
  could not verify execution of the last retained step. The separate
  stopped-tool run acknowledged 30 and started only message 118 once.
  Acknowledgement alone cannot prove execution. Retain the same limit and
  inspect the final journal and stream on the next decode run.

## Host regressions and checkpoint

The first run exposed two stale fixtures from step 10. The H16 read-only
case sent two mode flags and never reached the tool check. The Git fixture
expected current proof on an unborn branch. Now it checks invalid proof
before and after the first commit, valid proof after a new test, and invalid
proof after a branch change at the same commit.

With `2c8edff`, 161 of 163 Python tests passed on the default CLI.
The two shadow cases passed separately with Blink and the diagnostic bundle.
The earlier Rust feature run passed 221 tests with one absent reference
server and two ignored tests. The ignored H18 search benchmark ran separately.
LQ2 capture remains ignored. CI now includes the compaction barrier and
fragmented-log tests. No public CI run.

The known P0 fixes F24, F26 and F29 retain their regression tests.
No new permission or data loss failure was observed here. Checkpoint 2
does not authorize a release. The untested P0 combinations in T24,
including crash and effect races, remain blockers. Keep the Git demo
out of product builds and automatic feedback disabled.

## Repeat

From the checkout root, provide the existing frozen inputs and Python
environment of the main worktree. The archive reader needs the same
`target/quality-prio6`, `runs/decision/assets` and `runs/decision/pilot`
as the original runner. Use existing directories or read-only links.
The archive is private. No download or new grading container is needed.

```sh
py=../AMD-Engine/target/decision-env/bin/python
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 HF_HUB_OFFLINE=1 HF_DATASETS_OFFLINE=1
for n in 12 16 17 18 19; do
    (cd "../AMD-Engine/runs/decision/harness-h$n-evidence" && sha256sum --quiet -c SHA256SUMS) || exit 1
done
PYTHONHASHSEED=13 "$py" -B tools/harness/h00_regressions.py ../AMD-Engine/target
python3 -B tools/harness/h00_suite.py . target/host11-new --inputs ../AMD-Engine \
    --only native-blink,build,h20-routes-hash,h20-scorer,cli-h20,h20-client,h20-order,h20-compaction,h20-oracle,harness-all,build-demo,h20-git-demo,build-again
python3 -B tools/harness/h20_oracle.py --fixture
```

For H12 extract the checked archive into an empty directory as in
[H12 reproduction](../h12.md#reproduction), link `docs` and `runs` from the main
worktree there, then use its archived scripts with the checkout's
`tools/decision` on PYTHONPATH. For H17 use `h17.py CLI` with and without
`--close-turns`. For H18 follow the [host commands](../h18.md) with
`H18_REPO_TOOLS=1` only in the enabled arm.

Only on the free local XTX, after the [protocol checks](../../../bench/PROTOCOL.md).
Use the pinned bench-endpoint under `target/decision-ref` and the same model
as the original guard. For a fresh H19 comparison set up a new directory
with the A client as timed-cli, the candidate as after-cli and its worker
as server. The first run used the existing offline release binaries with
cli/native and cli/blink, and the default worker. The strict report returns
1 on any missed target. The following commands are independent.

```sh
r=target/step11
PYTHONPATH=tools/harness "$py" -B tools/harness/h19.py "$r" "$r/live-new" timed after
python3 -B tools/harness/h19_report.py "$r" "$r/live-new"
KV_HOT=65536 PF_MAX_TOK=1024 bash tools/decision/xtx.sh native "$r/logits-new" \
    target/release/examples/h20_logits --pressure 4095 4096 4097
```

[Reverse sweep and span probe](../../../bench/results/H00-20261216/step11/)
are private diagnostic scripts. Copy them beside the three binaries, set
`PYTHONPATH=tools/harness` and use the offline interpreter above. The probe
requires an isolated source copy in `$r/probe`, patched with `spans.patch`
and built with `cargo build --offline --locked --release -p cli --features cli/native,cli/blink`.
Run `reverse.py` directly and `repeat.py` inside the guard with KV_HOT=65536
and PF_MAX_TOK=1024, worker `$r/server` and fresh output `$r/repeat`.

For the two observed H20 failures, start a dedicated worker with the same
guard. Use a fresh directory for each run. Run the two commands separately
so a failed pin probe cannot mask the APPEND result.

```sh
export AMD_H20_SIDE=1 DECISION_CTX=262144 KV_HOT=65536 PF_MAX_TOK=1024
bash tools/decision/xtx.sh target/release/crimson-server target/pins11-new \
    python3 -B tools/harness/h20_revisions.py --port 18971
bash tools/decision/xtx.sh target/release/crimson-server target/append11-new \
    python3 -B tools/harness/h20_append.py --port 18971 --sizes 4096 --loads decode --revision "$(git rev-parse HEAD)"
```

The recorded card scripts preserve the exact run paths and revision for
this checkout. Use the [H20 entry points](../h20-r9700.md) to repeat individual
cells on a new build. Do not mix builds or devices in one acceptance file.
