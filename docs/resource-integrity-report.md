# Local resource integrity review

## Scope and baseline

The local `harness` branch was at `5c2dd25d450d08933e7708efe181544731d71928`.
The original index was clean and the worktree contained tracked edits and
untracked files. After a read-only review and a checked, path-limited
copy, `57136b63311b98096f6af74227de48ef62bce096` became the effective
baseline. It includes the local stable tool projection and empty file
handling, portable positioned GGUF reads and termination changes. Parallel
kernel, benchmark, adapter and research edits were left in the original.
The isolated worktree is `../AMD-Engine-resource-integrity` on
`feat/harness-resource-integrity`. No upstream or production server was
used. No merge or push was performed.

The [Strata discussion](https://www.reddit.com/r/LocalLLaMA/comments/1yl4k5l/strata_is_a_nightmare_do_not_use_it/)
suggested scenarios. The findings below come from this repository's code,
isolated fixtures and measurements. Both HTTP adapters feed the same chat
queue. The native harness uses the same server and decoder. Session
history, private objects and optional native snapshots have separate
lifetimes from the inference worker.

| Before and reproduction | Change and evidence |
|---|---|
| An explicit file already limited selection. An incomplete pair could fail later with a generic open error. Ambiguous directories already failed. | `model/discover.rs` checks every named shard before opening. `profile.rs` uses an actual alternative and a missing second shard. Unix parallel readers check file identity. T03 |
| Speculation depth zero stopped drafting but still selected the draft revision and uploaded the embedded block. | Serving plan omits block 40. Decode and prefill guard MTP accesses. The shared GGUF still carries draft metadata. T02 |
| No explicit offline restriction on listeners or harness subprocesses. Existing inference used local files. | Offline policy in startup and agent option validation. Trace actual network and file calls throughout the server process tree. T01–02 |
| Read memos and retained objects shared storage. An unrelated 64-character hex filename was removed in the existing explicit retention test. | Separate memo directory, inode markers, file leases and verified hashes. A separate retention command now skips unmarked objects. T04 |
| A fixed checkpoint scratch name could collide with a foreign file. An interrupted writer left uncertain ownership. | Private same-directory publication, size and free-space checks, checksum validation and separate interrupted-write tags. SIGKILL and ENOSPC fixtures. T08 |
| Round logging accepted even an alias of a GGUF. | Check file type and magic before append. Test with a hard link. Linux reopens the inspected inode. |
| Ordinary unload existed. Sleep was absent. In an early GPU race, immediate reload returned 503 while the driver still reflected the previous allocation. | Shared admission gate, queued release, tracked-heap checks, bounded driver wait, prefetch join and Linux page discard. Separate timeout tests. T05–07 |
| Vulkan initialization errors could bypass manual destruction. | Reverse-order guards for every created handle. Isolated failed-selector and repeated device tests. |
| Direct status trusted cached success after a live edit or removed proof. Session replay could round a floating-point timing differently. | Revalidate snapshot, branch, revision and proof. Round-trip JSON floats. Test with missing model, edited fixture, missing artifact, switched Git and session branches and synthetic old databases. T09–11 |

## Reproducing the checks

Use a fresh private directory inside the worktree. Set Cargo and rustup
homes to the existing toolchain locations before isolating HOME. Keep
the original weights in place. These commands assume Bash and Linux.

```bash
export CARGO_HOME="$HOME/.cargo" RUSTUP_HOME="$HOME/.rustup"
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=10
private=$(mktemp -d "$PWD/ri-test.XXXXXXXX")
export HOME="$private/home" TMPDIR="$private/tmp" XDG_CONFIG_HOME="$private/config"
export XDG_CACHE_HOME="$private/cache" XDG_DATA_HOME="$private/data"
mkdir -p "$HOME" "$TMPDIR" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
unset AMD_ENGINE_MODEL AMD_ENGINE_NGRAM AMD_MMPROJ AMD_AGENT_HOME
./check.sh --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo check --workspace --all-targets --locked --features engine/xtx-sparse,gpu/blocking-wait,engine/causal-prefill,engine/independent-prefill,engine/kernel-tuning
cargo test --release --locked -p engine --example q91b
python3 -B -m unittest discover -s tools/tune
python3 -B -m unittest discover -s tools/multiagent
cargo build --release --locked -p cli -p server
python3 -B tools/integrity/fast.py
python3 -B -m unittest discover -s tools/harness -v
cargo build --release --locked -p cli --features native,blink
export HARNESS_CLI="$PWD/target/release/amd-engine"
export AMD_ENGINE_MODEL="$FIRST_SHARD"
export AMD_ENGINE_LLAMA_REF="$CPU_REFERENCE_BUILD"
cargo test --release --locked -p gguf -p model -p tokenizer -- --test-threads=1 --nocapture
cargo test --release --locked -p server --test ngram
cargo test --release --locked -p server --test profile --test http
cargo test --release --locked -p server --features decision --test profile --test http
(cd tools/harness && python3 -B -m unittest -v \
  test_cli.TestAgent.test_direct_evidence_checks_live_files_and_artifact \
  test_cli.TestAgent.test_sandbox_and_evidence \
  test_cli.TestAgent.test_no_tests_and_v1_migration \
  test_cli.TestAgent.test_shadow_controls_and_explicit_fallback \
  test_cli.TestAgent.test_numeric_diagnostics_and_live_git_branch)
ruff check tools/integrity
ruff format --check tools/integrity
git diff --check 57136b6
```

Baseline command was `cargo test --workspace --release --locked`.
The standard workspace target and `target/xtx-bundle` are inside the new
worktree. Run `bash tools/pack-xtx.sh` on each revision, unpack the printed
archives separately and verify `sha256sum --check SHA256SUMS`. Use the
candidate's test scripts for both. Supply `BASE` and `CANDIDATE` as absolute
bundle directories, `CARD` as the matching DRM device directory and
`AMD_ENGINE_DEVICE` as the specific idle card selector. Inspect VRAM and
[the benchmark rules](../bench/PROTOCOL.md) first. Do not disturb another
GPU session. Stop on a reset. Commands below write only private test data.

```bash
export RAYON_NUM_THREADS=6 PF_MAX_TOK=1024 MESA_SHADER_CACHE_DISABLE=true
tests="$PWD/tools/integrity"
cd "$CANDIDATE"
export SERVER="$BASE/server"
python3 -B "$tests/gpu.py" base > "$private/base.jsonl"
python3 -B "$tests/gpu.py" calibrate --count 8 > "$private/calibrate.jsonl"
python3 -B "$tests/analyze.py" calibrate "$private/calibrate.jsonl" > "$private/limits.json"
export SERVER="$CANDIDATE/server"
python3 -B "$tests/gpu.py" long > "$private/long.jsonl"
python3 -B "$tests/analyze.py" series "$private/long.jsonl" "$private/limits.json"
./device-test --ignored --exact failed_selection_closes_device --test-threads=1
./device-test --ignored --exact repeat_device_without_model --test-threads=1 --nocapture
python3 -B "$tests/live.py" cancel-load > "$private/cancel-load.jsonl"
python3 -B "$tests/live.py" matrix > "$private/matrix.jsonl"
python3 -B "$tests/live.py" races > "$private/races.jsonl"
python3 -B "$tests/gpu.py" starts > "$private/starts.jsonl"
python3 -B "$tests/gpu.py" bench > "$private/bench.jsonl"
python3 -B "$tests/analyze.py" compare "$private/base.jsonl" "$private/bench.jsonl"
```

The template comparison used the existing CPU reference in a separate
private process after reserving free loopback port 8799. Start
`"$AMD_ENGINE_LLAMA_REF/bin/llama-server" -m "$AMD_ENGINE_MODEL" -ngl 0 --host 127.0.0.1 --port 8799 --jinja --no-warmup -t 4 -c 2048`
only if that port is free. After readiness run
`cargo test --release --locked -p template --test vs_server -- --nocapture`.
Require the actual comparison count and terminate only the test process.

The matrix needs a dedicated read-only model directory with the matching
BF16 projector, and strace in PATH. On the rental the command was prefixed
with `setpriv --bounding-set=-dac_override,-dac_read_search` so root could
not bypass file permissions. Each invocation uses a fresh loopback port and
private runtime directories. Never use Python optimization to disable
assertions. A failed gate returns nonzero. Keep the samples for review.
[Usage](setup.md#offline-operation-and-storage) covers the inventory,
[server controls](server.md) cover sleep and unload, and
[agent controls](harness/README.md#local-control) cover direct evidence.

## CPU and model checks

| Local check | Result |
|---|---|
| Baseline workspace | 274 reported pass, 0 failures, 127 ignored |
| Candidate workspace | 280 reported pass, 0 failures, 129 ignored. Includes two new opt-in driver tests. Some original tests return early when optional assets are absent. |
| Format, file length, locked clippy, optional kernel and wait configurations, Ruff on the integrity scripts | Passed |
| Model-free CLI process checks, tuning, multi-agent and q91b gate tests | 4, 33, 18 and 4 passed respectively |
| Harness | 49 passed, 2 skipped in the normal build. Five targeted native/Blink checks passed, including missing-bundle fallback. Real Blink diagnostic assets were unavailable. |
| With local weights, default server and decision build separately | 6 profile and 33 HTTP cases passed per build. One ignored HTTP case per build remains excluded. Both n-gram CLI tests passed. |
| Reference CPU parity | 94 tokenizer cases, 30,839 tokens, zero mismatches. Template comparison 13 cases, zero mismatches. PLE embedding sums −36.987604 and −36.987659 passed the existing tolerance. |
| Recovery | Real SIGKILL inside the publisher, capacity preflight and injected ENOSPC, checkpoint checksum and legacy session tests passed. Mapped-only, open, foreign, hard-linked and active files survived cleanup. |

One run of the earlier retention test failed on a sub-microsecond JSON
rounding difference after reload. Enabling round-trip float parsing made
both repeated runs pass without changing assertions. The native status
cases ran with about 24.5 GB occupied on the XTX, using a deliberately
absent native model to catch backend startup. No live session was migrated.

## RX 7900 XTX

The first local baseline uploaded 911 tensors in 1.55 s and verified all of them.
A separate early 131072-token inference attempt correctly returned 503
when one allocation needed 0.477 GiB and only 0.457 GiB was free.
During parallel work the card remained occupied. The complete comparison
below ran after the other workload exited. Both builds used the same
two read-only input shards, Mesa 26.3.1-arch1.3, the same selected XTX
and high clocks. The clock service was restored after the runs.

These are paired diagnostic runs, with one slot, 131072 context, Q8 KV,
depth two, 1024-token chunks and six Rayon threads. Each first request
starts with an unloaded model. The disk cache was left alone. All six
requests used the repository copy workload (1,307 tokens), 128 output
tokens, temperature 1, top-p 0.95, top-k 20, no prompt cache and default
reasoning. The cold request used seed 1. Warm requests used seeds 1–5.
TTFT is the server timing and excludes model load. Startup measures
process launch through first healthy response. Card bytes include desktop
allocations. No benchmark inputs or generated text are stored in the results.

| Run order | Startup ms | First load ms | First TTFT ms | First decode tok/s | RSS bytes after first request | Card bytes | Temp bytes |
|---|---:|---:|---:|---:|---:|---:|---:|
| Baseline A | 163.11 | 2444.10 | 408.77 | 230.00 | 11795427328 | 24530972672 | 0 |
| Candidate A | 142.62 | 2514.07 | 418.89 | 225.20 | 11795791872 | 24530968576 | 0 |
| Candidate B | 142.81 | 2513.14 | 421.00 | 224.04 | 11795746816 | 24530968576 | 0 |
| Baseline B | 163.52 | 2545.18 | 417.58 | 226.40 | 11795484672 | 24530968576 | 0 |

| Warm metric | Run | 1 | 2 | 3 | 4 | 5 | Median |
|---|---|---:|---:|---:|---:|---:|---:|
| TTFT ms | Baseline A | 301.45 | 300.46 | 299.50 | 300.81 | 300.68 | 300.68 |
| | Candidate A | 302.93 | 301.54 | 301.30 | 301.27 | 300.82 | 301.30 |
| | Candidate B | 302.37 | 300.98 | 301.40 | 301.27 | 300.26 | 301.27 |
| | Baseline B | 302.30 | 302.10 | 301.40 | 300.43 | 300.29 | 301.40 |
| Decode tok/s | Baseline A | 314.50 | 309.87 | 294.22 | 320.49 | 308.39 | 309.87 |
| | Candidate A | 313.44 | 308.08 | 293.86 | 319.84 | 308.74 | 308.74 |
| | Candidate B | 313.91 | 309.88 | 295.47 | 319.65 | 306.55 | 309.88 |
| | Baseline B | 313.50 | 308.69 | 294.49 | 320.33 | 308.87 | 308.87 |

The paired hash, prompt, completion, cache and draft counts matched,
including the first request. Warm median differences changed direction
on reversal. First-request timings are noisier and include kernel setup.
There is no speedup claim. The 512-token, multi-prompt publication
protocol and numerical quality gates remain unchanged.

### Endurance and cancellation on the XTX

The 131072-token endurance test completed 71 cycles. A later allocation
required 0.477 GiB with 0.387 GiB available. The HTTP 503 ended the test.
A new eight-cycle baseline at 65536 determined independent limits before
a separate 100-cycle attempt. The owner reassigned the XTX at cycle 81.
The test server and queued jobs were stopped, high clocks were released,
and the GPU was left for the other workload. Neither partial series is
included as a 100-cycle pass. All 152 completed cycles had zero DRM handles
and zero temporary bytes after release. Both interrupted-preload probes
exited in 0.264 s and rebound their ports after stopping during allocation.

To reproduce the smaller profile on an available card, export `CTX=65536`
before the calibration and long commands. Use fresh output filenames.
For the interrupted-start check run `python3 -B "$tests/live.py" cancel-load`.
For the matrix on a smaller card, `MATRIX_HIGH=98304` selects 65536 and
98304. The XTX was reassigned before another GPU test could start.
The read-only bind mount preflight with `--print-config` was CPU only.

## R9700 rental

The authorized rental used an AMD Radeon AI PRO R9700 (GFX1201), RADV
Mesa 26.0.8-1ubuntu0.3 and Linux 7.0.0-48. The clock setting could not
be confirmed. The three explicitly authorized model files were downloaded
directly to the test host and verified against the local SHA-256 values.
The second shard is the 10.73 GiB bundled IQ4_NL host table. Memory locking
was unavailable on both machines. No download code was added. The host
received stripped builds, compiled shaders, test scripts and benchmark
inputs. Its source checkout, history and private sessions were excluded.

* Baseline cold startup 796.49 ms, load 8637.49 ms, first TTFT 845.87 ms,
  decode 132.21 tok/s. Warm TTFT in ms was 500.15, 497.30, 497.11, 498.27,
  499.23 (median 498.27). Decode in tok/s was 223.69, 249.25, 216.67,
  230.09, 218.50 (median 223.69). No comparable final performance run
  under the same resource limits was available.
* The baseline kept 11.74 GB resident after unload. With Linux page discard
  in `3b2642e`, all 100 real cycles returned 16 tokens, with matching
  hashes, zero DRM descriptors, 59,916,288 card bytes, 18 handles, 10 threads
  and zero temporary bytes after each one-second interval. Tracked heaps
  were empty on every successful unload. The nine post-warmup RSS medians
  increased monotonically. Median 11–30 was 213,026,816 bytes and 81–100
  was 213,364,736 (+330 KiB). Private memory rose 231,424 bytes. Both
  deltas are below the predeclared 8 MiB floor. The trend still triggers
  review. The separate device-only series rose 20 KiB from first to last
  sample. That comparison cannot establish the cause.
* The earlier lazy 100-start series had zero loaded starts. The early
  streaming race reproduced a 503 immediately after unloading. Both API
  streams and the race passed on `5d40cf1` with measured budget waits
  of 98, 114, 208 and 213 ms. A failed Vulkan selector held two DRM
  descriptors on the previous build. The new initialization guards
  passed three failed selections without retaining a device.
* A short traced attempt flagged two failed opens of the absent
  `/dev/udmabuf` device. These ENOENT probes now have a separate count.
  The next attempt verified two restarts and four configuration changes,
  then exceeded the 45-second stop deadline on Vision at 65536. A later
  retry timed out loading the model. During shutdown, threads remained
  blocked on file pages and 20,565,774,336 card bytes were still in use.
  The runner terminated its own failed test group. No partial series is
  counted as a pass.
* The CPU limit changed from unrestricted to 1,000 µs per 100,000 µs
  period. The throttle counter showed 6,508 throttled periods out of
  6,508 observed. This prevented a comparable repeat. The final server
  `7b7c111` checks cancellation between staging chunks and drains pending
  transfers before cleanup. It cannot interrupt a blocked kernel read.
  The rental's interrupted-preload probe failed to become ready in time.
  The interrupted-preload check passed on the XTX. A later repeat of the rental
  file checksums was stopped under throttling. Initial verification of
  all three files had already completed.

**R9700 release remains open.** Repeat the matrix, both 100-run profiles,
cancellation, races and paired benchmark with normal CPU capacity. A
healthy listener alone does not establish inference performance.

## Acceptance by test

A pass applies only to the named platform and revision. The Linux server
and CLI binaries were built from `7b7c111`. Repository changes after that
build cover the test runner and documentation. No Windows host was available.

| ID | Evidence and disposition |
|---|---|
| T01 | PASS on R9700 `0761dec` for both traced answers. Each made eight read-only GGUF opens, no projector opens, zero external attempts and zero regular-file mutations. Later full rerun blocked. |
| T02 | OPEN on R9700. Four of ten switches completed. Draft counts were zero with MTP off. The vision-on process opened the projector and the other configurations did not. The seventh process exceeded shutdown time. No claim for image quality. |
| T03 | PASS on Linux with a real, compatible alternative and missing Unicode-named second shard in a private fixture. |
| T04 | PASS on Linux. Concurrent cleaners, writer lock, open descriptor, retained mapping, hard link, symlink, unmarked object, persistent state and second cleanup were checked. |
| T05 | OPEN on R9700 despite 100 valid answers. Rising RSS requires a comparable repeat. XTX series incomplete. |
| T06 | PASS for 100 lazy starts and stops on R9700 `39259ad`. Zero loaded starts in that series. Six successful loaded stops in the separate matrix and one timeout. Final XTX mid-load shutdown passed. Final loaded-stop qualification OPEN. |
| T07 | PASS on R9700 `5d40cf1` with one slot, 1 GiB host cache budget, interrupted stream, queued swarm request, sleep, rejected chats, resume, idle unload, explicit unload and immediate reload. Final rerun blocked. |
| T08 | PASS on Linux. Abrupt process death exercised the real shared publisher. Restart preserved the earlier file and session bytes. Damaged checkpoints fail validation. |
| T09 | PASS on tested Linux paths. Missing decision bundle or disabled feature, enforced failure, busy-device direct evidence, redacted counters, stale evidence, and no agent state created by ordinary server runs. Real optional Blink assets untested. |
| T10 | BLOCKED on Windows. Use the [Windows profile](../tools/integrity/README.md#separate-profiles) and `py -3 -B tools/integrity/windows.py`. The agent storage path requires Linux. |
| T11 | PASS on targeted Linux checks. Existing options and synthetic session upgrades, CPU reference comparisons, XTX output parity and both streaming adapters on the earlier R9700 build. Final streaming and the optional LQ2 capture remain unverified. |

See the sanitized [check summary](resource-integrity/checks.json),
[XTX measurements](resource-integrity/xtx.json) and
[R9700 measurements](resource-integrity/r9700.json). RAM includes
file-backed pages. The private measure sums Private fields in smaps_rollup.
The [predeclared method](../tools/integrity/README.md#gpu-measurement-rules-fixed-before-the-100-cycle-run)
uses a one-second settle, 10 warmup cycles and medians over 11–30 and
81–100. The last six of eight calibration samples determine tolerances.
On the rental those were 8 MiB each for RSS and private pages, 32 MiB for
card use, and zero permanent growth in handles, threads or temp bytes.

## Handoff

**No blanket release.** Linux host checks passed within the scopes above.
T02, the T05 trend and loaded shutdown under slow I/O remain open.
The matching CLI inventory reported 32,036,540,704 bytes for the two
selected shards and no model error. The private loopback endpoint on
the rental returned healthy with one
slot, offline mode, 131072 context, Q8 and active MTP. It was left lazy.
Its latest inference path remains unverified under the reduced CPU quota.

The separate original `harness` branch advanced during testing through
`a12fda7` to `5362f2257c48d2f183707f20e4700497ff34e9fa`. A read-only
comparison found further tracked edits and untracked harness files.
The original index was clean at that check. These parallel changes remain
outside the review branch. Reconcile overlapping edits before any future
integration. No production service or original workspace content was changed
by this work.
