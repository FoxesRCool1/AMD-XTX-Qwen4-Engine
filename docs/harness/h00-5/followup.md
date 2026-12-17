# Local integration checks after step 30

17 December 2026 · [Work list](../../../todo/2026-12-16-h00.md) · [Original release decision](step30.md) · [New observations](../../../bench/results/H00-20261216/followup/)

**Release remains blocked.** These results cover the combined local candidate with format 7 and model switching. The original C score and step 30 evidence are frozen. No project branch, index or tag was changed by the merge preview. No project push or merge took place.

The [release defaults](release-defaults.md) passed separate local checks on the standard build and both XTX test archives. Experimental features remain opt-in.

## Merge preview

The disposable clone took the H00 working files over `h00-c`, then the CI edit from the separate `harness` checkout at `bde642a`. The two independent RDNA additions initially conflicted in the workflow. Moving the matrix test into its own step alone let Git insert the entire `rdna` job twice. Keeping the soak test before the multi-agent checks fixed that second issue. Both previews now give the same tree, including the RDNA job, the matrix test and the new local handoff test exactly once. The historical branch diff also contains whitespace in old logs, the routing input and Markdown. Those inputs were left intact.

The two edits to the workflow live in different worktrees. Include the small step reordering from `harness` in the candidate. A clean preview of H00 against the unmodified branch alone misses the conflict with `master`. The preview excludes unrelated untracked benchmark results from the main checkout. It is local and reproducible with [preview.sh](../../../bench/results/H00-20261216/followup/preview.sh).

## Live input and local Git

The [restricted H20e checks](h20e-restricted.md) cover refusal before saving, resuming an old queue, external tools and invalid check evidence. The earlier client acknowledged `/append Push danach auch noch` as pending. The current CLI refuses it. An explanation of Git remains possible. Automatic Git actions and conditional repairs stay unavailable.

**M49.** The default check runs once, survives the switch and loses its current status when HEAD moves. Both push requests fail. The optional Git fixture now takes the real switch path between its completed local test and the pending push. An approval is valid only after the switch, once, for the tested object and the private origin main ref. The test reads the journal, Git trace and bare ref independently. It covers early, mismatched and repeated approval, a bare proceed, withdrawal, changed HEAD, changed destination and a model probe returning a fake approval. Only the approved case transfers an object. Both endpoints are scripted loopback workers. The fixture uses file transport only.

**M33.** The [private worker](../../../crates/agent/src/session/swarm_tests.rs) blocks each of the first two role requests until the other arrives. After losing a seat, the old binding is refused and a fresh connection to the same worker runs serially. Both runs must read the original subtraction, reproduce a failing Python test, pass that test twice after the combined edit and store the same tree without touching the project. HTTP remains serial even when the endpoint claims two seats. CI runs the private case where Bubblewrap, four CPUs and sufficient RAM are available.

**M50.** Two complementary checks use the same release client. Loopback exercises 100 successful switches, 100 session branches and 100 refused transfers. On the local XTX a stopped sandboxed check holds Main. Each batch fills the eight waiting places behind one live question, rejects the overflow, then admits one replacement. Each cancellation follows a distinct first text event. The independent worker counters must show ten disconnects per batch and zero pending jobs. Each native lease must release pages and recover the original device allocation and buffer count. These are separate workloads. They do not prove a switch during an active GPU fork.

The first exploratory run with default effort and output settings produced a visible refusal because no shared recurrent checkpoint was available. The measured H20 path uses `--effort off --per-call 512`. It retains the existing refusal when no compatible checkpoint exists. The pilot cannot establish which individual setting caused the difference. A later wrapper failed after writing the complete observation because its file changed while Bash was reading it. The recorded result uses a separate run with the finished script.

## Format 7 storage

The later [H19 measurements](h19-followup.md) cover faster snapshot checks and optional Python startup. The table below describes the earlier candidate used as their control.

Only empty attachment and omission lists and four zero counters are omitted from packed roots. Old clients already read the same defaults. The full binding, journal and integrity checks are retained. The public status keeps its complete counter object. An early version elided all zero counters and broke the raw census reader. The revised writer keeps the core counters including `tools` at zero. The [round trip](../../../crates/agent/src/session/parts.rs) checks the stored shape and restores a non-empty shared attachment and nonzero counters.

The [H19 check](../../../tools/harness/h00_followup_h19.py) compares a new candidate run to the recorded C sessions using the same server hash, settings and workload. It verifies every input and cache count, prompts, checks, messages, usage, clock reconciliation and the full binding. The legacy 2× write budget counts new immutable objects, events and timing JSON. The separate journal remains visible in the report. No claim about total filesystem writes or speedup follows.

All nine [write ratios](../../../bench/results/H00-20261216/followup/h19.jsonl) fell from 2.0308–2.0489 on C to 1.9532–1.9735. The separate journal adds 20,535–20,545 bytes per cell. All 45 warm checks passed. The largest clock discrepancy was 1.604%. Only the time gate failed, in all three 4K cells. The 10% limit applies at 4K only.

The full matrix overlapped host builds. The [4K repeat](../../../bench/results/H00-20261216/followup/short.jsonl) followed the host suites on the same binaries. It reproduced all prompts, token counts and check results, with at most 0.356% clock discrepancy. Both runs reported that the host n-gram table could not be locked into RAM. The diagnostic files were empty and the card returned to automatic clocks.

| Files | Outside model, concurrent | Outside model, separate | Allowed ms per turn | Tool ms per turn | Staging ms per turn |
|---:|---:|---:|---:|---:|---:|
| 100 | 29.58% | 20.37% | 19.80 | 32.88 | 0.97 |
| 5,000 | 29.12% | 25.12% | 19.87 | 33.37 | 7.17 |
| 20,000 | 36.87% | 36.76% | 20.36 | 35.13 | 31.02 |

The last three columns use the separate run. Each turn has two rounds. The allowed time is the sum of prefill and decode time per turn divided by nine.

The [startup experiment](../../../bench/results/H00-20261216/followup/startup.py) times a fresh process in the same read-only Bubblewrap environment as [check.rs](../../../crates/agent/src/check.rs). Each workload uses the generated H19 project, one warmup, then 20 samples in shuffled order per command. There is no model, snapshot verification or staging in this probe. Each discovery must pass the named test. The columns are cumulative medians in milliseconds, so do not sum them.

[Startup samples](../../../bench/results/H00-20261216/followup/startup.json)

| Files | Sandbox with true | Python no-op | Import unittest | Discover and test |
|---:|---:|---:|---:|---:|
| 100 | 2.935 | 10.390 | 27.870 | 31.532 |
| 5,000 | 3.116 | 10.428 | 27.816 | 32.362 |
| 20,000 | 3.077 | 10.276 | 27.782 | 33.053 |

At 100 files, even a fresh import of `unittest` costs more than the **entire** outside-model allowance. Reusing an old pass, skipping discovery, bypassing Bubblewrap or altering the workload would invalidate the comparison. A useful next experiment needs to isolate a fresh test with clean imports and no state shared across projects. Large trees also need faster staging and live verification while detecting external edits.

### Long sessions

[Eight 1,000-turn observations](../../../bench/results/H00-20261216/followup/growth.jsonl) cover repeated text and changing attachments. T11 and F32 passed every time, with allocated space at most 1.082× logical bytes. F31 uses the last 20 turns at 1,000 divided by the last 20 at 100, comparing medians. **Two of eight** met 1.5×. The first pair of runs overlapped other suites. The last two ran sequentially after the other workloads.

| Run | Text | Changing attachment |
|---|---:|---:|
| Concurrent 1 | 1.4993 | 1.5894 |
| Concurrent 2 | 1.8451 | 1.5324 |
| Separate 1 | 1.6450 | 3.2932 |
| Separate 2 | 1.5142 | 1.4622 |

Rendering and tokenization rose from 0.83–0.92 ms to 2.07–2.18 ms in the separate runs. One attachment sample also saw median storage rise from 1.219 to 6.077 ms. It stayed in the report. The next check should measure request serialization, full tokenization and SQLite sync separately. The HTTP fixture provides no verified tokenizer boundary for safe partial reuse.

## T22

**Accepted on 17 December** under the agreed criterion of 32 uninterrupted rounds. The [R9700 run](../../../bench/results/H00-20261216/t22-r9700/run.log) on 16 December covered 180 minutes, 32 warm answers and 11 cold answers, all identical. The [32 samples](../../../bench/results/H00-20261216/t22-r9700/soak-08-r9700.jsonl) show 20 file descriptors, 11 threads and 20,808 MiB device memory throughout rounds 4–32. Anonymous memory ranged from 8 to 17 MiB. The [100 client cancellations](../../../bench/results/H00-20261216/step27/resources.jsonl) were checked separately.

The records were recovered from the untracked directory `bench/results/H00-20261216/soak-08-r9700-cfda150` in the sibling `harness` checkout. All 27 [package checksums](../../../bench/results/H00-20261216/t22-r9700/package.sha256) matched its local `target/h00-08-cfda150/stage`. This carries forward the soak on `cfda150` to the release decision. The original C score stays frozen.

**Shutdown follow-up** · The runner recorded FAIL and exit 1 after the workload. The server exceeded the 30-second wait following SIGTERM in `Server.__exit__`. The [final observation](../../../bench/results/H00-20261216/t22-r9700/health.jsonl) shows 57 MiB device memory and unchanged RAS counters after cleanup. The cause of the slow exit remains unknown.

## Verification and release limits

The [local replay](../../../bench/results/H00-20261216/followup/ci.jsonl) uses the combined private checkout. The [build identities](../../../bench/results/H00-20261216/followup/builds.json) distinguish the H00 CLI for H19, M42 and reopen from the integration CLI and the opt-in demo. The H00 and combined source snapshots have the same Rust directory. The synthetic commit exists only in the temporary clone. The final documentation and measurements are outside that code snapshot.

All 59 commands passed in the reviewed local Linux replay, including the 78 server tests, four live terminal scenarios, 22 Git demo cases and Clippy with all features. Of the 195 Python tests, 193 passed and two required Blink. Both passed on the feature build with the diagnostic inputs. The native/Blink command also succeeded with three ignored tests and a reported skip. All 15 Golden sessions and 35 renders matched the original oracle with the established F03/F08 allowances. This replay uses installed glslang and skips hosted provisioning and the separate hosted RDNA compiler job.

The [case records](../../../bench/results/H00-20261216/followup/cases.jsonl) include the six portability checks and seven adapter diagnostics. The longer temporary root initially wrapped the migration notice inside a filename. T11 now sizes the PTY for the generated path and requires the entire backup path. All 19 cleanup, damage and contention checks then passed. M42 recovered from 304 process kills and 152 cases each of ENOSPC and EIO on format 6 upgrades. M41 checked 92 kills around model transfer and SQLite publication. Independent negative controls cover stop, overload, late results and interruption. Crash injection exercises process death and I/O errors, without claiming physical power-loss tolerance.

The remaining [step 30 priorities](step30.md#priority-and-next-checks) still apply to this candidate.

* [T24 restricted release](t24-restricted.md) passed 11 local safety controls. E19, E26–28 and E30–36 still require positive evidence before enabling automatic feedback or reference delivery. Production Git, failure branches and repair remain outside the demo proof.
* H20 has 450 of 3,710 rows. The frozen 128K repeat hit the Main length limit 100 times. The first cost pair added 1,375 ms against 700 ms. The warm 1% intervals and GPU copy accounting remain incomplete.
* H12 still needs independent references and adjudication. Second-model tool and quality parity remain open. The [T22 soak](#t22) is accepted. No change to release defaults, fallback tags or the original B and C verdicts.

## Repeat

Run from the H00 checkout with the reviewed sibling `harness` checkout. Use a new private directory on ext4. Local prerequisites are the cached Rust toolchain, glslang, PyYAML, Bubblewrap, PTYs, loopback and process tracing, the local tokenizer and Blink inputs, the [v6 client](step21.md#repeat), the [B fallback](step30.md#repeat) and the [pinned server](step29.md#reproduction). `preview.sh` includes the entire non-ignored H00 worktree and only the workflow from the sibling. Review both before running. `ci.py` refuses changes to the reviewed workflow.

```bash
set -eu
umask 077
d=bench/results/H00-20261216/followup
r="$PWD/target/h00-check"
bash "$d/preview.sh" h00-check
mkdir -p "$r/checks"
ln -s "$PWD/target/step29/server" "$r/server"
cargo build --offline --locked --release -p cli
cp target/release/crimson "$r/after-cli"
python3 -B "$d/ci.py" "$r"
python3 -B "$r/src/tools/harness/h00_suite.py" "$r/src" "$r/extra" --inputs "$HOME/AMD-Engine" --only native-blink,build-blink,cli-blink,build-again
for group in migration storage main demo; do
    bash "$d/host.sh" "$r" "$group"
done
bash "$d/host.sh" "$r" repeat
```

Only after the [local preflight](../../../bench/PROTOCOL.md), on the local XTX, run the guarded workloads sequentially. The baseline uses the retained server and step 29 C sessions. The comparison and collector return 1 for the recorded performance misses. Require nine complete cells before interpreting that exit code. Keep raw databases, traces and terminal output private.

```bash
bash "$d/card.sh" "$r" h19
bash "$d/card.sh" "$r" short || test "$?" -eq 1
test "$(wc -l <"$r/short.jsonl")" -eq 3
bash "$d/card.sh" "$r" forks >"$r/forks.json"
python3 -B tools/harness/h00_followup_h19.py "$r" >"$r/h19.jsonl" || test "$?" -eq 1
test "$(wc -l <"$r/h19.jsonl")" -eq 9
PYTHONPATH=tools/harness python3 -B "$d/collect.py" "$r" "$r/reduced"
```
