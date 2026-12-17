#!/usr/bin/env bash
# Proves that a clean checkout builds without network and gives the same binaries twice.
# Used for the build states A, B and C of todo/2026-12-16-h00.md. No GPU, no model.
#
#   tools/harness/h00_build.sh CHECKOUT >report.jsonl
#
# One JSON line per run, configuration and binary. Exit 1 on a hash that differs between the runs.
# Paths are part of the debug information: compare hashes only within one checkout directory.
set -euo pipefail
[[ $# == 1 ]] || { echo "usage: $0 CHECKOUT" >&2; exit 2; }
cd "$1"
root=$(git rev-parse --show-toplevel)
cd "$root"
[[ -z $(git status --porcelain) ]] || { echo "$root has uncommitted changes" >&2; exit 2; }
commit=$(git rev-parse HEAD)
export CARGO_TARGET_DIR="$root/target/h00-build"
[[ ! -e $CARGO_TARGET_DIR ]] || { echo "$CARGO_TARGET_DIR exists: remove it first" >&2; exit 2; }
unset RUSTFLAGS
declare -A first
bad=0
for run in 1 2; do
    for entry in "default:" "native:cli/native" "native-blink:cli/native,cli/blink,server/blink"; do
        name=${entry%%:*}
        features=(--features "${entry#*:}")
        [[ $name != default ]] || features=()
        # An own network namespace without interfaces: a download fails instead of passing unnoticed.
        unshare -rn cargo build --release --locked --offline -p cli -p server "${features[@]}" >&2
        for binary in crimson crimson-server; do
            file=$CARGO_TARGET_DIR/release/$binary
            hash=$(sha256sum "$file" | cut -d' ' -f1)
            version=$("$file" --version)
            [[ $version == *"(${commit:0:12})"* ]] || { echo "$binary reports $version" >&2; bad=1; }
            key=$name/$binary
            [[ $run == 1 ]] && first[$key]=$hash
            [[ ${first[$key]} == "$hash" ]] || { echo "$key differs between the runs" >&2; bad=1; }
            printf '{"commit":"%s","run":%d,"config":"%s","binary":"%s","bytes":%d,"sha256":"%s","version":"%s"}\n' \
                "$commit" "$run" "$name" "$binary" "$(stat -c %s "$file")" "$hash" "$version"
        done
    done
    rm -rf "$CARGO_TARGET_DIR"
done
[[ -z $(git status --porcelain) ]] || { echo "the build changed the checkout" >&2; bad=1; }
exit "$bad"
