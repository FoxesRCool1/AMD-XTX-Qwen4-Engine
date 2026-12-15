#!/usr/bin/env bash
# Copy code only, never development assets or local raw data.
set -euo pipefail
dest=$(realpath -m "$1")
cd "$(dirname "$0")"
mkdir "$dest" "$dest/adapters"
cp agent.py "$dest/"
cp adapters/{private,paired,rust_agent,live,overlap,harbor_agent,harbor_run}.py adapters/{handoff.schema.json,harbor.lock} "$dest/adapters/"
(cd "$dest" && sha256sum agent.py adapters/* > adapter.sha256)
