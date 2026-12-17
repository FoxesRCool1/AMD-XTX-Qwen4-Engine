#!/usr/bin/env bash
# Line coverage of the Rust host tests of one checkout, for tools/harness/h00_quality.py --coverage.
#
#   tools/harness/h00_coverage.sh CHECKOUT >coverage.json
#
# Uses the installed llvm-profdata and llvm-cov, whose major version must match rustc's LLVM.
# Counts only what `./check.sh --quick` runs on the host: the GPU tests are ignored there, and the
# Python process tests start uninstrumented binaries. Low coverage of engine and gpu is expected.
set -euo pipefail
[[ $# == 1 ]] || { echo "usage: $0 CHECKOUT" >&2; exit 2; }
cd "$1"
export CARGO_TARGET_DIR=$PWD/target/h00-coverage
profiles=$CARGO_TARGET_DIR/profiles
# Tests must not see the sessions or settings of this user.
model=${AMD_ENGINE_MODEL:-$HOME/Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf}
[[ ! -f $model ]] || export AMD_ENGINE_MODEL=$model
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
HOME=$(mktemp -d)
export HOME
trap 'rm -rf "$HOME"' EXIT
rm -rf "$profiles"
mkdir -p "$profiles"
export RUSTFLAGS="-C instrument-coverage" LLVM_PROFILE_FILE="$profiles/%p-%m.profraw"
features=cli/native,cli/blink,cli/h20-demo,server/blink,routing/blink
# The CPU parity tests that ./check.sh --quick also skips: counters make them many times slower.
skip=()
for name in batch_equals_incremental_and_chunked reference_matches_llama_cpp_cpu ple_embd_matches_llama_debug \
    tower_pairs tower_vs_llama_rounded tower_vs_llama_f32 logits_after_video layers_after_video \
    logits_after_image layers_after_image ids_equal_llama_tokenize; do
    skip+=(--skip "$name")
done
cargo test --workspace --release --locked --offline --features "$features" -- "${skip[@]}" >&2
mapfile -t objects < <(cargo test --workspace --release --locked --offline --features "$features" --no-run \
    --message-format=json 2>/dev/null | python3 -c '
import json, sys
for line in sys.stdin:
    m = json.loads(line)
    if m["reason"] == "compiler-artifact" and m.get("executable"):
        print(m["executable"])')
llvm-profdata merge -sparse "$profiles"/*.profraw -o "$CARGO_TARGET_DIR/merged.profdata"
args=()
for object in "${objects[@]}"; do args+=(-object "$object"); done
llvm-cov export -summary-only -instr-profile "$CARGO_TARGET_DIR/merged.profdata" \
    -ignore-filename-regex '(/\.cargo/|/rustc/|/tests/|/examples/|/target/)' "${args[@]}"
