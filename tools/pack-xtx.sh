#!/usr/bin/env bash
# Build a small test bundle locally. No GPU access, SSH, credentials, weights or logs.
# Run on a compatible Linux x86-64 build machine with the normal shader compiler.
set -euo pipefail
cd "$(dirname "$0")/.."
features=()
policy=poll
if [[ $# == 1 && $1 == --blocking-wait ]]; then
    features=(--features gpu/blocking-wait)
    policy=blocking
elif [[ $# != 0 ]]; then
    echo "usage: $0 [--blocking-wait]" >&2
    exit 2
fi
build="$PWD/target/xtx-bundle"
mkdir -p "$build"
stage=$(mktemp -d "$build/xtx.XXXXXXXX")
export CARGO_TARGET_DIR="$build"
export AMD_ENGINE_PORTABLE=1
export RUSTFLAGS="--remap-path-prefix=$HOME=/home/user --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/src/amd-engine"

cargo build --locked --release -p server -p cli -p benchrun --bins "${features[@]}" \
    --message-format=json-render-diagnostics |
    python3 -IB tools/harness/h00_release_features.py --wait "$policy" >&2
strip -o "$stage/crimson-server" "$build/release/crimson-server"
for name in crimson bench-env bench-endpoint; do
    strip -o "$stage/$name" "$build/release/$name"
done

# Read Cargo's executable paths. Glob selection can silently ship an older binary.
cargo test --locked --release --no-run -p gpu --test device -p engine --test load \
    "${features[@]}" --message-format=json-render-diagnostics |
    python3 -c '
import json, subprocess, sys
wanted = {"load", "device"}
for msg in map(json.loads, sys.stdin):
    if msg["reason"] != "compiler-artifact" or not msg.get("executable"):
        continue
    target = msg["target"]
    name = target["name"]
    if target["kind"] == ["test"] and name in wanted:
        subprocess.run(["strip", "-o", f"{sys.argv[1]}/{name}-test", msg["executable"]], check=True)
        wanted.remove(name)
if wanted:
    sys.exit(f"missing test executables {wanted}")
' "$stage"

cp bench/workloads/{copy,long,reason,novel}.txt tools/check-image-cache.py "$stage/"
(
    cd "$stage"
    printf '%s\n' "$policy" >wait-policy.txt
    files=(crimson-server crimson bench-env bench-endpoint device-test load-test wait-policy.txt
           copy.txt long.txt reason.txt novel.txt check-image-cache.py)
    # rustc remaps source spans, but literals such as env!("CARGO_MANIFEST_DIR")
    # can still leak a build path. Refuse to create an archive on a match.
    python3 -IB - "$OLDPWD" "${files[@]}" <<'PYTHON'
import os, pathlib, sys
roots = [sys.argv[1], os.environ["HOME"], os.environ.get("CARGO_HOME")]
for name in sys.argv[2:]:
    data = pathlib.Path(name).read_bytes()
    if any(os.fsencode(root) in data for root in roots if root):
        sys.exit(f"private build path in {name}")
PYTHON
    sha256sum "${files[@]}" >SHA256SUMS
    tar -czf "$stage.tar.gz" -- SHA256SUMS "${files[@]}"
    unlink SHA256SUMS
    for file in "${files[@]}"; do unlink "$file"; done
)
rmdir "$stage"
printf '%s.tar.gz\n' "$stage"
