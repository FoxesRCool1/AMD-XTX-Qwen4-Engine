# Step 27 · Regression register for C

The [register](../../../bench/results/H00-20261216/step27/results.md) covers 140 IDs on local tag `h00-c` (`3c68b81`). On C, 122 passed, 16 remain open and two failed. All ten [device groups](../../../bench/results/H00-20261216/step27/gpu.jsonl) eventually exited successfully. The [gate](../../../tools/harness/h00_27_report.py) exits 1 while a required row is incomplete or failing. Each row describes the tested scope. The 22 H20 Git scenarios ran against temporary local repositories. Nothing was published.

## Results and limitations

- The [clean checkout](../../../bench/results/H00-20261216/step27/commands.jsonl) passed 59 of 60 commands. Workspace and native/Blink had 458 and 294 passing Rust cases respectively. [Ignored and skipped tests](../../../bench/results/H00-20261216/step27/rust.jsonl) remain distinct. Both [offline packages](../../../bench/results/H00-20261216/step27/bundles.jsonl) had 13 members. Changing the shared output limit from 262144 to 32768 in a disposable checkout broke the independent admission vector as expected.
- **Q-T10 failed on C.** The H16 audit ignored destination refusals recorded before dispatch as `tool_gate`. It now verifies the unchanged tree and the explicit refusal. The H17 test now checks the specific duplicate-ID error and still requires an empty diff. With the same C binary the suite then passed 184 cases, with two more passing separately on Blink with diagnostic assets. See [check logs](../../../bench/results/H00-20261216/step27/checks.jsonl). Rebuild the corrected checkout to close Q-T10.
- **M30 failed on C.** A damaged checksum reached the decoder's staging allocation. The worker refused the bytes before upload. The local change in [file.rs](../../../crates/server/src/engine_worker/snapshot/file.rs) verifies a bounded stream in 64 KiB chunks before allocation and checks staged data again to catch concurrent edits. This adds a second read for valid restores. All 78 server library tests passed, including a corruption in the last byte after two full chunks. No timing claim. M28 and M29 exercise the real file reader with synthetic weight keys and a small combined recurrent/KV payload. Native replay after a miss still needs a device run for the corrected build.
- The [state machine](../../../crates/agent/src/backend/ma12.rs) compares admission, cancellation, stale completions and recovery with a separate binding and pending-reply model. Each [seed](../../../bench/results/H00-20261216/step27/state.jsonl) drives 250 episodes of 40 operations. Failure reduction removes steps until no individual removal reproduces the error. R1 uses the long replay binding with a cloned handle, R2 the scalar protocol and 4096 positions, R3 text only. F uses real loopback requests and malformed replies. Serial-role enforcement and profile changes run in separate [process tests](../../../bench/results/H00-20261216/step27/models.jsonl). The wire test uses seed 22 and at least 10,000 fragmented parser transitions.
- [Process checks](../../../bench/results/H00-20261216/step27/process.jsonl) retain the first T03/T07 attempts. An occupied device blocked the plan query and the fixture treated a renamed binary as an extra process. Across all groups 404 active process checks passed. T03 and T07 were rerun with available VRAM and a byte-identical CLI named `crimson`. The original host wrapper was edited while active and returned a shell error after writing the last result. All seven [individual host exits](../../../bench/results/H00-20261216/step27/groups.jsonl) were zero, including the 51 store checks. The final script passes shell syntax validation.
- [XTX](../../../bench/results/H00-20261216/step27/gpu.jsonl) used the existing local 35B weights. The 24 [fork comparisons](../../../bench/results/H00-20261216/step27/native.jsonl) matched phase 3 except for the deliberately variable free-memory allowance. Model rollback after an injected load failure at 65536 positions returned the same answer. The full window rejected an extra token and retained Main. The fence worker is an instrumented build of C. The first editor probe waited for contiguous digits across interleaved streams. The revised probe waits for the UI's first Side text marker and drains redraws while checking the second request. Waiting for the marker alone still timed out on the second request. With the PTY drained, [both cases passed](../../../bench/results/H00-20261216/step27/tty.jsonl), including cursor position, exact pasted text, two active requests and cancellation.
- An early GPU pressure request was denied by automatic review because the card could be occupied between runs. After explicit user direction, `llm down` and per-run render-client, memory, process and lock checks, the guarded tests ran sequentially. The model service and high clock service were inactive at entry. Temporary high clocks were managed by the repository guard. An early question run produced 100 answers but the wrapper failed after a mid-run edit. The register uses the repeat with a successful exit.

## Write replay

[Five recordings](../../../bench/results/H00-20261216/step27/power.jsonl) yielded 1,307 candidate cuts and 456 distinct images. [The observer](../../../tools/harness/h00_27_power.py) snapshots a single stopped writer at syscall returns, reconstructs visible prefixes and flushed images, and alternates dirty 512-byte database and WAL sectors with prior bytes. It omits SQLite shared memory so recovery rebuilds it. This models selected write losses and reorderings at file level. It cannot cover arbitrary controller or filesystem metadata failures.

Each replay checks SQLite integrity, event and retirement rows, sequence coverage in format 7, and real CLI reads. GC also previews collection. The historical format-6 client performs 5 → 6, C performs 6 → 7. Backup databases must match the pre-upgrade state. Of 88 distinct Apply images, 42 were old, 16 new, and 30 had an explicit unresolved start with complete old (2) or new (28) file bytes. A repeated Apply had to refuse without changing the file or history in all 30 cases. This is safe recovery with a visible pending action. The model-switch crash matrix covered 92 terminations. The independent migration tests also include 298 process terminations, 149 injected ENOSPC and 149 EIO cases.

## Repeat

Use the repository root, offline Cargo cache, the retained build outputs from steps 17–26, the local model files and the reference fixtures in `~/AMD-Engine`. Use a fresh output directory for a new run. The GPU runner refuses to overwrite a passing group. Preserve the C server under `target/step27/bin/crimson-server` before rebuilding the working tree. Verify the SHA-256 values against `target/step26/binaries.sha256`. Commands in [the host list](../../../bench/results/H00-20261216/step27/commands.jsonl) ran in the detached C checkout. The extra Rust tests were first added without changing production code. To reproduce M30 on C, copy only the test module and its registration into that checkout.

```bash
out="$PWD/target/step27"
mkdir -p "$out/bin" "$out/home"
git worktree add --detach "$out/src" h00-c
cp target/step26/verified "$out/bin/crimson"
cp target/release/crimson-server "$out/bin/"
cargo build --offline --locked --release --target-dir "$out/blink" -p cli -p server --features cli/native,cli/blink,server/blink
out="$PWD/target/step27"
mkdir -p "$out/home"
export TMPDIR="$out/home" CARGO_NET_OFFLINE=true
python3 -B tools/harness/h00_suite.py "$out/src" "$out/host" --inputs "$HOME/AMD-Engine" --only style,features,rust,build,integrity-fast,architecture,storage-upgrade,storage-missing,cli-controls,cli-terminal,h20-routes-hash,h20-scorer,cli-retention,cli-dashboards,cli-interactive,cli-h20,h20-client,h20-order,h20-compaction,live-safety,h20-oracle,cli-regressions,cli-extensions,tune,multiagent,soak,harness-all,long-quality,needle,rdna3,build-decision,decision,build-routing,tool-routing,build-demo,h20-git-demo,build-blink,cli-blink,build-again >"$out/host.log" 2>&1
bash tools/harness/h00_27_local.sh host >"$out/host-cases.txt"
bash tools/harness/h00_27_local.sh model >"$out/model-cases.txt"
bash tools/harness/h00_27_local.sh effects >"$out/effects-cases.txt"
python3 -B tools/harness/h00_run.py target/step27/bin/crimson --only idle --seconds 600 --out target/step27/idle.jsonl >target/step27/idle.log 2>&1
python3 -B tools/harness/h00_27_power.py target/step26/verified target/step21/old/v6 >target/step27/power.jsonl
cargo test --locked --offline --release -p agent --lib ma12_profile_transitions -- --nocapture >target/step27/ma12.log 2>&1
cargo test --release --offline --locked -p routing --features blink >"$out/routing.log" 2>&1
cargo test --release --offline --locked -p server --lib >"$out/snapshot-fixed.log" 2>&1
cargo fmt --all --check
cargo clippy --locked --offline --all-targets -p agent -p server -- -D warnings >"$out/clippy.log" 2>&1
timeout 125 python3 -B tools/harness/h00_27_cycles.py target/step27/bin/crimson >target/step27/cycles.log 2>&1
python3 -B tools/harness/h00_27_git.py target/step27/bin/crimson >target/step27/approval.log 2>&1
HARNESS_CLI="$PWD/target/step27/bin/crimson" python3 -B tools/harness/h00_27_slots.py >target/step27/slots.log 2>&1
out="$PWD/target/step27"; export HARNESS_CLI="$out/bin/crimson"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/golden.json" >"$out/golden.log" 2>&1
export HARNESS_CLI="$PWD/target/step27/bin/crimson" TMPDIR="$PWD/target/step27/home"
python3 -B -m unittest discover -v -s tools/harness -p 'test*.py' >target/step27/harness-fixed.log 2>&1
HARNESS_CLI="$PWD/target/step26/blink" HARNESS_DIAGNOSTIC="$PWD/runs/decision/diagnostic" AMD_DECISION_ASSETS="$PWD/runs/decision/assets" python3 -B tools/harness/test_cli.py -v -k shadow >target/step27/shadow.log 2>&1
```

For the negative control use a second detached worktree, edit only `MAX_OUTPUT` in `crates/agent/src/budget.rs` and run `cargo test --release --offline --locked -p agent --lib admission_vectors`. Keep that expected failure in `mutation.log`. Use [the offline packaging procedure](../h00-06/pruning.md) on C for both policies.

```bash
cargo build --offline --locked --release -p engine --example h20_logits
cp target/release/examples/h20_logits "$out/logits"
git worktree add --detach "$out/fence" h00-c
(cd "$out/fence" && patch -p1 <tools/harness/h20_fence.patch)
cargo build --offline --locked --release --manifest-path "$out/fence/Cargo.toml" --target-dir "$out/instrument" -p server
for name in rollback native effects fence tty bounds full pending questions run; do
    bash tools/harness/h00_27_card.sh "$name" || break
done
python3 -B tools/harness/h00_27_collect.py
python3 -B tools/harness/h00_27_report.py
```

## Remaining evidence

| IDs | Prerequisite and next command |
|---|---|
| Q-T10, M30 | [Step 30](step30.md#new-local-evidence) passed the clean build and server checks with both fixes. Native replay after a miss remains unverified on that build. Run `cargo test --release --offline --locked -p server --lib` and the clean checkout command above. |
| T22 | The user deferred the two-hour run. The [idle and Esc samples](../../../bench/results/H00-20261216/step27/resources.jsonl) cover only short checks. When a dedicated window is available run `python3 -B tools/harness/h00_run.py target/step27/bin/crimson --card target/step27/bin/crimson-server --only soak --minutes 120 --out target/step27/soak.jsonl` after the XTX preflight. |
| M33 | HTTP already ran serially at two advertised seats. Add a private paired worker and repeat `HARNESS_CLI="$PWD/target/step27/bin/crimson" python3 -B tools/harness/h00_27_slots.py` with that worker. |
| M49 | The negative control rejects both pushes and counts one local test. A positive handoff requires the Git demo and the switch in the same workflow. Extend and run `python3 -B tools/harness/h00_27_git.py target/step27/bin/crimson` using only the local bare remote. |
| M50 | Add native forks and cancellation under queue load to `python3 -B tools/harness/h00_27_cycles.py target/step27/bin/crimson`. The current 100 switches, 100 session branches and 100 refused transfers held 13 descriptors and one thread after warmup. |
| T24, E19, E26–28, E30–36 | A live intent classifier, validated feedback and a reference channel are missing. Run `python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py' -v` for rejection controls. Once supported, rerun the device groups above with the paired feedback arm and add positive assertions before changing the gate. |
