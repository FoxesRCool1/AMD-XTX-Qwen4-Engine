#!/bin/sh
# File length, fmt, clippy, tests for the workspace (spike/ is excluded and throw-away).
set -e
cd "$(dirname "$0")"
tools/lint-lines.sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
if [ "${1-}" = --quick ]; then
    shift
    echo "Quick check: skipping CPU model, vision and llama-tokenizer parity. Run ./check.sh for full coverage."
    exec cargo test --workspace --release "$@" -- \
        --skip batch_equals_incremental_and_chunked --skip reference_matches_llama_cpp_cpu \
        --skip ple_embd_matches_llama_debug \
        --skip tower_vs_llama_rounded --skip tower_vs_llama_f32 \
        --skip logits_after_image --skip layers_after_image --skip ids_equal_llama_tokenize
fi
cargo test --workspace --release "$@"
