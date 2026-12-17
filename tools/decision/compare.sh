#!/usr/bin/env bash
# Requires explicit local XTX authorization. Single-GPU lock in xtx.sh.
set -euo pipefail
cd "$(dirname "$0")/../.."
base=target/decision-ref
out=runs/decision/xtx
reference=${DECISION_REFERENCE:-ref1}
[[ "$reference" =~ ^ref[0-9]+$ ]]
unset AMD_DECISION AMD_DECISION_ASSETS AMD_DECISION_BUNDLE
for tag in "$@"; do
    binary=with
    case "$tag" in
      ref*) binary=server ;;
      plain*) binary=plain ;;
      disabled*) export AMD_DECISION=disabled ;;
      shadow*) export AMD_DECISION=shadow AMD_DECISION_ASSETS=runs/decision/assets AMD_DECISION_BUNDLE=runs/decision/diagnostic ;;
      *) exit 2 ;;
    esac
    test ! -e "$out/$tag"
    bash tools/decision/xtx.sh "$base/$binary" "$out/$tag" >"$base/$tag.log" 2>&1
    if [[ $tag == shadow* ]]; then
        grep -q 'decision ready mode=shadow' "$out/$tag/server.log"
        grep -q 'decision mode=shadow scope=request' "$out/$tag/server.log"
        if grep -Eq 'decision failed|decision fallback|apply=true' "$out/$tag/server.log"; then exit 2; fi
    fi
    unset AMD_DECISION AMD_DECISION_ASSETS AMD_DECISION_BUNDLE
    if [[ $tag != ref* ]]; then
        cmp "$out/$reference/probe.json" "$out/$tag/probe.json"
        status=0
        python3 tools/compare-xtx.py "$out/$reference/cold.jsonl" "$out/$tag/cold.jsonl" >"$out/$tag/comparison.txt" || status=$?
        if ((status>1)); then cat "$out/$tag/comparison.txt"; exit "$status"; fi
    fi
done
