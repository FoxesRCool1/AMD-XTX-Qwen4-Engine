#!/usr/bin/env bash
# Explicit network setup for the CPU trainer and development grader.
set -euo pipefail
cd "$(dirname "$0")/../.."
umask 077
uv venv --allow-existing --python 3.12.12 target/decision-env
uv pip sync --python target/decision-env/bin/python tools/decision/requirements.txt
uv venv --allow-existing --python 3.12.12 target/harbor-env
uv pip sync --python target/harbor-env/bin/python tools/decision/adapters/harbor.lock
cargo build --locked --release -p decision --features blink
./tools/decision/run assets --verify --fetch "$@"
dir=target/decision-gym
mkdir -p "$dir"
curl -fsSL --retry 2 https://codeload.github.com/SWE-Gym/SWE-Bench-Fork/tar.gz/242429c188fcfd06aad13fce9a54d450470bf0ac -o "$dir/upstream.tar.gz"
echo "c00041d9db471ac5179e8d4f3976c2022e700478c3ddd4d386fc65a1a8ad09e9  $dir/upstream.tar.gz" | sha256sum -c -
tar xzf "$dir/upstream.tar.gz" -C "$dir" --strip-components=1 --wildcards '*/swebench/harness/*' '*/LICENSE*'
