# Step 30 · Release review

17 December 2026 · [Work list](../../../todo/2026-12-16-h00.md) · [Evidence index](../h00-06/evidence.md) · [Generated scorecard](../../../bench/results/H00-20261216/step30/results.md) · [Architecture and profile guide](README.md)

## Decisions

| Scope | Decision | Basis |
|---|---|---|
| H00.06 | **EINGESCHRÄNKT** | Keep the local format 6 fallback for the tested default path. The [refactoring checks](../h00-06/step16.md) passed. The [follow-up](../h00-06/step16-followup.md) missed F31 in three of four measurements and H19 at 4K. Full T24 and independent H12 acceptance are outstanding. |
| H00.5 | **BLOCKIERT** | Local text transfer and the third test adapter work. The original C failed M30 and Q-T10. Both corrections passed locally on the verification build. The permission boundary across a switch (M49), loaded queues and native forks (M50), the resource transition (M33) and parts of H20 still lack positive proof. |
| Combined product and H20 checkpoint | **BLOCKIERT** | Critical paths remain unverified. C exceeded all nine H19 write budgets. H20 lacks 3,260 rows and the separate decode repeat hit the Main length limit 100 times. No complete card run exists for the corrected build. Keep automatic review transfer, H16–18 and the optional F22 change disabled. No rollout or new fallback. |

**Builds.** A is `h00-a`. B in performance comparisons is `1b51f07` and
the recovery client is `h00-b-rc2` at `ec6da88`. C is `h00-c` at
`3c68b81`. D runs C against the CPU model. The step 30 verification
checkout is a local snapshot at `cfab2d72fd42`, parent C. Its [tree IDs,
binary hashes and graphs](../../../bench/results/H00-20261216/step30/builds.json)
identify the tested sources. Its commit belongs to the disposable clone.
The reporting scripts and handoff text were finalized outside it. No
project branch, tag or index was updated. No public workflow was started.

## New local evidence

Both verification checkouts started empty of build outputs. One used no
weights or reference assets. The other linked the installed reference
fixtures. Both remained Git-clean. The [workflow replay](../../../bench/results/H00-20261216/step30/ci.jsonl)
used installed Rust 1.99.1 and glslang 16.6.0 with offline Cargo.
All 52 local commands passed, including Bubblewrap, PTY, HTTP, MCP,
local Git, Rust formatting, Clippy, length and optional feature builds.
Three extra commands covered the server library, full Python harness and
all-feature Clippy. Hosted runner setup, download and cache actions were
skipped. A command success includes no claim about skipped test bodies.

The [reference run](../../../bench/results/H00-20261216/step30/summary.jsonl)
uses `--show-output` to detect early returns. Workspace 463 passed,
3 skipped and 143 ignored. Native/Blink 299 passed, 1 skipped and 2
ignored. Suites overlap. Missing optional drafter and reference server
inputs account for the skips. The default Python harness passed 192/194,
with two shadow tests run separately under Blink. Routing had two optional
skips in its 42 cases. The [golden comparison](../../../bench/results/H00-20261216/step30/builds.json)
matched all 35 real tokenizer and prompt hashes in 15 synthetic sessions
with the existing F03 and F08 allowances. No GPU inference ran here.

**M30 and Q-T10.** Both server tests check the pre-allocation boundary
and detect corruption after opening, including a multi-chunk payload.
The clean harness now expects the refused write and rejects duplicate tool
IDs. The original [140 rows](../../../bench/results/H00-20261216/step27/results.md)
still describe C. Both that report and the [step 29 report](step29.md)
were recomputed unchanged, each returning 1.

**F25, P2, fixed for newly packed XTX bundles.** The compiler remapped
source locations but the runtime used manifest-directory literals for
models, workloads and benchmark output. [Discovery](../../../crates/gguf/src/locate.rs)
now omits the build checkout when [packaging](../../../tools/pack-xtx.sh).
Bench output is relative to the working directory and Git metadata remains
unknown. The packer scans before creating the archive. The independent
[archive check](../../../tools/harness/h00_bundle.py) rejected both C
archives. The [paired scan](../../../bench/results/H00-20261216/step30/cases.jsonl)
found the home or checkout path in 6/6 old binaries and 0/6 new binaries
for each policy. Both [manifests](../../../bench/results/H00-20261216/step30/bundles.jsonl)
passed the member, checksum, revision and test-list checks. These are
literal path checks. Source builds retain checkout discovery. Rebuild old
bundles before distribution.

## Rollback

Use the [closed-session instructions](../README.md#going-back-to-an-older-client).
The [driver](../../../tools/harness/h00_30_verify.py) used a fresh synthetic
format 6 store for each B client. It compared all 35 events and the backup,
then wrote a format 7 pin. Both B clients refused a write on 7. After
restoring the pre-upgrade copy, each matched the original recall, tree and
diff with seven pins, one attachment and one test. Each wrote and reopened
its own new pin. Restoring the separate complete format 7 directory brought
back the format 7 pin and history. No newer change flows back into B.
This exercise covers local history only. An unresolved Apply or external
action requires reconciliation before rollback.

## Priority and next checks

Use a fresh output directory and the build named in the linked protocol.
For a corrected build first freeze new binary hashes. Do not mix those
results with C. All XTX commands require the [local preflight](../h00-06/step11-followup.md#repeat)
and exclusive access. T22 remains deferred by request.

| Priority and gap | Prerequisite and next executable check |
|---|---|
| P0 · M49, F17–18 | Bind the approved commit and destination across a switch in the local bare-repository demo. Repeat `python3 -B tools/harness/h00_27_git.py target/step27/bin/crimson`. Current negative controls reject both pushes. Keep Git actions demo-only. |
| P0 · T24, E19, E26–28, E30–36 | Add a trusted review and reference channel, then positive interruption and delivery assertions. Run `python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py' -v` and the [paired device groups](step27.md#remaining-evidence). Current controls check refusal. |
| P1 · M33, M50, T22 | A private paired worker, native queue load and a dedicated soak window are missing. Run `HARNESS_CLI="$PWD/target/step27/bin/crimson" python3 -B tools/harness/h00_27_slots.py`, then `python3 -B tools/harness/h00_27_cycles.py target/step27/bin/crimson`. [Two-hour command](step27.md#remaining-evidence). |
| P1 · F11, F40, H19 | Retain fresh checks. Reduce startup and snapshot copying, verify shared binding storage with migration and crash tests. Repeat `bash tools/harness/h00_29_local.sh h19`. C spent 20.43–36.94% outside inference at 4K. B met all write limits. |
| P1 · H20 and warm performance | Resolve length exhaustion and missing counters, instrument per-token copies, increase paired samples. Start with `bash tools/harness/h00_29_local.sh hot`. [Pilot, cost and full-matrix prerequisites](step29.md#remaining-evidence). The one cost pair added 1,375 ms at trigger 513. |
| P1 · H12, F22, second-model tools | Independent operator, signed candidate and adjudicated references required for [H12](../h12.md#independent-handoff). First check the host interfaces with `python3 -B tools/harness/test_h12.py`. Keep causal prefill opt-in pending KL evidence and approval. Run `cargo check --offline --locked -p engine --features causal-prefill` for compilation only. D requires a verified tool channel before [paired edits](step29.md#remaining-evidence). |
| P2 · F31 | Implement exact bounded previews with a full-render control. On ext4 run `python3 -B tools/harness/h00_store.py target/release/crimson --only growth`. Confirm T11, T12 and T18 on the same client. |
| CI and information · F12–16, F21 | Hosted confirmation awaits an authorized push or PR. F13 feature coverage has improved. Ordinary CI still omits optional inputs and suites. Use the reference command below to distinguish skips. Review configuration provenance with `target/release/crimson-server --print-config` and the [inventory](../h00-06/findings.md). |

## Repeat

Run from the development worktree. The exact local snapshot and two old
C packages are retained under `target/`. For a new snapshot use a separate
clone and index as below. The source selection assumes the reviewed H00
files only. The original verification commit predates this report. For the exact retained revision, replace the snapshot creation through `checkout-index` with `git clone -q --shared target/step30/src "$out/src"`.
Use a trusted checkout, private local space, installed PyYAML for the
workflow reader, Bubblewrap, loopback and child tracing. The C control
uses [the original packaging procedure](../h00-06/pruning.md#repeat).
Keep raw logs outside Git.

```bash
set -eu
umask 077
out=$(mktemp -d "$PWD/target/check30.XXXXXXXX")
d=bench/results/H00-20261216/step30
mkdir "$out/home" "$out/tmp"
export CARGO_NET_OFFLINE=true TMPDIR="$out/tmp"
git clone -q --shared --no-checkout . "$out/src"
git --git-dir="$out/src/.git" --work-tree="$PWD" read-tree h00-c
git --git-dir="$out/src/.git" --work-tree="$PWD" add -A -- .
tree=$(git -C "$out/src" write-tree)
commit=$(git -C "$out/src" -c user.name=H00 -c user.email=local commit-tree "$tree" -p 'h00-c^{}' -m 'Step 30 verification snapshot')
git -C "$out/src" update-ref --no-deref HEAD "$commit"
git -C "$out/src" checkout-index -a
test ! -e "$out/src/target"
test -z "$(git -C "$out/src" status --porcelain)"
for entry in b:h00-b-rc2 comparison:1b51f07; do
    git clone -q --shared --no-checkout . "$out/${entry%:*}"
    git -C "$out/${entry%:*}" checkout -q --detach "${entry#*:}"
done
(
    export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
    export HOME="$out/home"
    (cd "$out/b" && cargo build --release --offline --locked -p cli)
    cd "$out/src"
    poll=$(tools/pack-xtx.sh)
    blocking=$(tools/pack-xtx.sh --blocking-wait)
    python3 -IB tools/harness/h00_bundle.py "$poll" poll
    python3 -IB tools/harness/h00_bundle.py "$blocking" blocking
) >"$out/bundles.jsonl"
python3 -B "$d/ci.py" "$out"
git clone -q --shared "$out/src" "$out/inputs"
python3 -B "$out/inputs/tools/harness/h00_suite.py" "$out/inputs" "$out/host" --inputs "$HOME/AMD-Engine" --only workspace,native-blink,build,harness-all,build-blink,cli-blink,build-again
python3 -B tools/harness/h00_quality.py "$out/comparison" --summary "$out/b-complexity.md" >"$out/quality-b.json"
python3 -B tools/harness/h00_30_verify.py "$out/src" target/step27/package "$out/b/target/release/amd-engine" target/step17/b >"$out/cases.jsonl"
(
    cd "$out/src"
    export HARNESS_CLI="$out/cli"
    python3 -B tools/harness/h00_26_verify.py "$HARNESS_CLI" "$out/b/target/release/amd-engine" >"$out/adapters.jsonl"
    python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/golden.json" >"$out/golden.log"
)
python3 -B tools/harness/h00_30_collect.py "$out" "$out/reduced"
python3 -B "$d/controls.py"
git diff --check
tools/lint-lines.sh
ruff check tools/harness/h00_30*.py tools/harness/h00_bundle.py "$d/"*.py
ruff format --check tools/harness/h00_30*.py tools/harness/h00_bundle.py "$d/"*.py
```

Run the following separately on the archived evidence. The first two
commands reproduce earlier decisions. Step 29 needs the retained task
bank. Step 30 checks the frozen hashes and combines the local results with
those decisions. Exit 1 means release criteria remain unmet. An incomplete
input to the step 30 checker returns 2. The [negative controls](../../../bench/results/H00-20261216/step30/controls.py)
remove one command, fail a host check, flag a leaked path, truncate the
rollback and duplicate a case in separate private copies. All five were rejected.

```sh
python3 -B tools/harness/h00_27_report.py
python3 -B tools/harness/h00_29_report.py
python3 -B tools/harness/h00_30_report.py
python3 -B tools/harness/h00_30_report.py --check "$out/reduced"  # after a fresh run
```

## Five user-facing outcomes

1. Untrusted Git configuration could run a helper on project open. F24 blocks that path. T04/T07 cover the guarded invocation.
2. Apply could replace concurrent edits. F26–28 and F43–44 preserve conflicts and refuse unsafe replacement. T09/T10 exercise the race.
3. Damaged sessions could appear empty. F29 and the migration checks require a visible error, protected copy and explicit recovery. T11/T12 cover storage.
4. STOP or a failed journal write could leave work running. F34 and F42 cover cancellation and locked dispatch. T14/T15 and live controls cover recovery.
5. The queue could block its own controls. F01 keeps editing and STOP available at capacity. T19 covers the terminal path. Loaded native fork endurance remains open.

These are [earlier fixes and tests](../h00-06/findings.md). The new package fix and recovery checks are described above. **The full H20 checkpoint remains blocked.**
