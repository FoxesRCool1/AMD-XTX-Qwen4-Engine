# Step 12 · Deletion log and clean build

[Q03, Q-T01 and Q-T10](../../../todo/2026-12-16-h00.md) · 16 December 2026.
Base `7f753db`, last cleanup `cf14a66`, verification tools `239f2b9`.
The four cleanup commits changed 17 files, with 22 lines added and 23 removed.
The two new checks and their suite registration are separate. No file was moved.
[Results](../../../bench/results/H00-20261216/step12/) cover the local Linux build only.

## Changes and counterchecks

| Commit and path | Removed or narrowed | Evidence |
|---|---|---|
| `942f911` · root, agent and server Cargo.toml | Unconditional direct `agent → tower` dependency | Only `backend.rs` calls `ServiceExt::oneshot`, under `cfg(any(test, feature = "native"))`. Mirror that with an optional dependency and a dev dependency. Share the existing version and util feature with server tests. The depth-one check fails on the base in both default and Blink, then passes in both and still sees Tower with native. Axum retains Tower transitively. Cargo.lock is unchanged. No binary size claim. |
| `d13c17a` · `crates/agent/src/context.rs`, `experiments/draft.rs` | Unread State argument of `system_for` | The private module takes the effective handles bit. Session, draft and compact callers still choose their original bit. No prompt literal or persisted field changed. Golden sessions and compaction check. |
| Same · `route/shared.rs`, `tools.rs` | Ignored Policy argument of `Shared::shown` | Only reads the cached schemas. `Policy::shown` retains its fallback. Request refresh and admission still take policy. All 39 routing tests with the original client. |
| `db33497` · `crates/engine/src/vit/record.rs` and `crates/reference/tests/gdn_chunked.rs` | Two stale `too_many_arguments` allowances on `Vit::ln` and `chunked_prep` | Seven arguments each. Forced Clippy diagnostics on the base matched the other 55 sites. Both strict Clippy builds pass without these two attributes. No change to a dispatch, layout or reference calculation. |
| `cf14a66` · `tools/ggufdump.py` | json import, offset binding, always true membership test against an empty tuple | Still read the offset to advance to the next tensor. Full first-shard header and tensor output byte-identical to base. |
| Same · `tools/q91b/make-corpus.py`, `tools/toolcalls.py` | sys, COUNTER and STYLE imports | No module consumer of these script bindings. Case definitions stay in toolcalls_cases. All seven regenerated corpus files match the existing reference, 23 self-test cases pass. |
| Same · `tools/cli/measure.py`, `tools/harness/h20_bounds.py` | select and call imports | The PTY reader in terminal still imports select. h20_parity.run owns call. Interactive reconnect passed and the bounds CLI loads. No GPU sweep repeated. |
| Same · `tools/harness/h00_effects_model.py` | cli and srv arguments of `refused` | Only wrong_models iterates the generator. It still runs both binaries for its cases. T01 passed 20 checks. |
| Same · `tools/tool-routing/tests/test_native.py`, `test_data.py` | Redundant common imports | base adds the tool directory to the import path and imports common. Keep that initialization via `from base import common` in the data suite. Both suites ran in the routing checks. |

## Kept after checking indirect use

* [Cargo inventory](../../../bench/results/H00-20261216/step12/workspace.jsonl) lists all 17 members, targets, features and dependency kinds. A trailing `?` denotes an optional edge. The Linux library-only diagnostic also flags `benchrun → ureq`. Its packaged bench-endpoint binary makes GET and POST requests. Unit test builds disable the stdio macros. Normal builds import them via macro_use to survive broken output (F36). No complete package was removable.
* Cargo reports multiple versions of miniz_oxide and syn, plus base64, getrandom, thiserror and its derive crate with Blink enabled. The repeated identical proc-macro versions are separate build contexts. Keep compatible locked versions. The full cross-platform metadata request lacks redox_syscall 0.5.18 in the offline cache. The target-filtered request succeeded.
* All 124 compute shaders have generated constants and Rust references. All 50 includes are reachable from shader sources. gpu/build.rs enumerates the directory. The diagnostic example lq3_trace needs qsa-trace. The tuning manifest names chunk_ab and the H18 instructions name search_limit. Independent CPU oracles, standalone vision scripts, park0.sh and historical spike and benchmark sources remain reproducible.
* No confirmed dead CLI flag, re-export, fallback or asset. For example, --feature is forwarded to swarm, --alias reaches server metadata, and routing aliases are looked up dynamically. The native worker, decision model and generation bit are read under cfg. File leases, semaphore permits, the Vulkan entry and prefetch guard have ownership effects. MatVec::new has a public signature. No edits to JSON, old session readers, FFI, embedded help, document processing, schema, intent fixtures or draft vocabulary.
* [Lint decisions by symbol](../../../bench/results/H00-20261216/step12/lints.jsonl) cover the 57 retained Clippy attributes and two workspace rules. No dead_code or unused allowances in the workspace. GGML spelling follows the tensor identifiers. The excluded HIP spike resolves original symbol names via libloading. Its raw FFI declarations and historical lint settings stay outside the workspace.

## Verification

The clean run started from a detached checkout of `239f2b9` without a target directory, generated build outputs, model links or reference links. Rust 1.99.1 and glslang 16.6.0 used the local dependency cache. A first run on `cf14a66` could not open loopback sockets in the sandbox. The repeat and the final run allowed local fixtures. No external service, download, GPU workload or publication.

* **Q-T01** covers default, agent and CLI isolation, native, Blink, demo, decision, transfer profiling, both trace features, sparse, tuning and both prefill variants. Sparse code is excluded by kernel-tuning. Independent prefill takes priority over causal pairing. Each therefore has its own check alongside the CI combination and all-feature Clippy. These are build checks. The flags and runtime defaults are unchanged.
* **Q-T10** covers the release workspace and both locally built XTX bundles. Each archive has exactly 13 regular members, matching input files, 12 verified checksums, six ELF executables, the correct wait marker, two matching revision strings and the expected device and load test listings. A deliberately reversed marker expectation failed. F25 (embedded build path) remains for step 30.
* [Clean host run](../../../bench/results/H00-20261216/step12/host.jsonl) records 31 successful commands, with skips listed separately. The workspace reported 345 successes after excluding 42 detected early returns and 143 ignored tests. The separate Q91b example passed four tests. A clean checkout lacks R0_CLI and model assets.
* [Extra run with local inputs](../../../bench/results/H00-20261216/step12/inputs.jsonl) on `cf14a66` covered 39/39 routing tests and 222 Native/Blink successes. The reference server was absent for continuation_equals_llama_server. H18 search_limit and LQ2 capture were ignored. [All 15 golden sessions](../../../bench/results/H00-20261216/step12/golden.log) matched A with real tokenization and only the documented F03/F08 adjustments. See also [T01](../../../bench/results/H00-20261216/step12/t01.jsonl) and [tool comparisons](../../../bench/results/H00-20261216/step12/tools.jsonl).
* [Checkpoint 2](checkpoint2.md) remains restricted. The release gaps in step 11 and the Q8 decision F22 remain open. No claim about runtime performance or GPU parity follows from this cleanup.

## Repeat

Run from the development checkout with local Linux dependencies, loopback and user namespaces available. Use a new worktree for each clean run. Keep reports outside it.

```bash
set -eu
out=$(mktemp -d "$HOME/h00-12.XXXXXXXX")
git worktree add --detach "$out/src" 239f2b9
cd "$out/src"
test ! -e target
export CARGO_NET_OFFLINE=true
python3 -B tools/harness/h00_suite.py . "$out/host" --only style,features,rust,build,integrity-fast,cli-interactive,h20-compaction,live-safety,build-routing,tool-routing
(
    export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
    mkdir "$out/home"
    export HOME="$out/home"
    poll=$(unshare -rn tools/pack-xtx.sh)
    blocking=$(unshare -rn tools/pack-xtx.sh --blocking-wait)
    unshare -rn python3 -IB tools/harness/h00_bundle.py "$poll" poll
    unshare -rn python3 -IB tools/harness/h00_bundle.py "$blocking" blocking
) > "$out/bundles.jsonl"
git status --porcelain
```

For the dependency review repeat these on `7f753db` and the candidate. A warning on a single target needs review across package targets and macro expansion.

```bash
cargo metadata --offline --locked --format-version 1 --all-features --filter-platform x86_64-unknown-linux-gnu
cargo tree --offline --locked -e features
cargo tree --offline --locked -d --all-features
cargo check --offline --locked --workspace --lib --config 'build.rustflags=["--force-warn","unused-crate-dependencies"]'
cargo clippy --offline --locked --workspace --all-targets --all-features -- \
  --force-warn unused-crate-dependencies --force-warn clippy::too_many_arguments \
  --force-warn clippy::ptr_arg --force-warn clippy::excessive_precision \
  --force-warn clippy::chunks_exact_to_as_chunks --force-warn clippy::needless_range_loop
ruff check --no-cache --select F401,F841,F811,F601,F821 tools
```

Additional comparisons require the existing local model and reference files. Run the corpus generator only in the new checkout **before** linking inputs. It writes refs/q91b.

```bash
python3 -IB tools/toolcalls.py --self-test
python3 -B tools/harness/h20_bounds.py --help
python3 -B tools/q91b/make-corpus.py
for file in refs/q91b/*; do cmp "$file" "$HOME/AMD-Engine/$file"; done
git show 7f753db:tools/ggufdump.py > "$out/old.py"
model="$HOME/Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
python3 -B "$out/old.py" "$model" tensors > "$out/old.txt"
python3 -B tools/ggufdump.py "$model" tensors > "$out/new.txt"
cmp "$out/old.txt" "$out/new.txt"
python3 -B tools/harness/h00_golden.py target/release/crimson --compare bench/results/H00-20261216/golden-a.json
cargo build --offline --locked --release -p cli -p server --features cli/native,cli/blink,server/blink --target-dir target/native-blink
python3 -B tools/harness/h00_effects.py target/release/crimson target/release/crimson-server --only T01 --blink target/native-blink/release/crimson target/native-blink/release/crimson-server --out "$out/t01.jsonl"
python3 -B tools/harness/h00_suite.py . "$out/inputs" --inputs "$HOME/AMD-Engine" --only native-blink,build,build-routing,tool-routing
```
