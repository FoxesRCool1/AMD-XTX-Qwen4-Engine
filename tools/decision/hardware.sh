#!/usr/bin/env bash
# Authorized local hardware checks, separate from the performance suite.
set -euo pipefail
cd "$(dirname "$0")/../.."
base=target/decision-ref
out=runs/decision/xtx
unset AMD_DECISION AMD_DECISION_ASSETS AMD_DECISION_BUNDLE DECISION_VISION DECISION_SLOTS
for tag in "$@"; do
    binary=with
    args=()
    case "$tag" in
        ref*) binary=server ;;
        shadow*) export AMD_DECISION=shadow ;;
        advise*) export AMD_DECISION=advise ;;
        missing*) export AMD_DECISION=shadow ;;
        *) exit 2 ;;
    esac
    export AMD_DECISION_ASSETS=runs/decision/assets AMD_DECISION_BUNDLE=runs/decision/diagnostic
    if [[ $tag == missing* ]]; then AMD_DECISION_BUNDLE=runs/decision/absent; fi
    case "$tag" in
        *vision*)
            export DECISION_VISION="$HOME/Downloads/Qwen4-35B-A3B-mmproj-BF16.gguf"
            echo "db3ccef727493272bd338ca87a3e186caaf5fe442118de1c561f7e07ac15a70e  $DECISION_VISION" | sha256sum -c -
            args=(python3 tools/check-image-cache.py --port 18971) ;;
        *paired*) export DECISION_SLOTS=2
            args=(python3 tools/decision/paired_gpu.py "$out/$tag/pairs.json") ;;
        *slots*) export DECISION_SLOTS=2
            args=(python3 tools/decision/edge.py "$out/$tag") ;;
        *single*) args=(python3 tools/decision/edge.py "$out/$tag") ;;
        *compact*) args=(python3 tools/decision/compaction.py "$out/$tag/mechanical.json") ;;
        *) exit 2 ;;
    esac
    test ! -e "$out/$tag"
    bash tools/decision/xtx.sh "$base/$binary" "$out/$tag" "${args[@]}" >"$base/$tag.log" 2>&1
    if [[ $tag == shadow* || $tag == advise* ]]; then
        grep -q "decision ready mode=$AMD_DECISION" "$out/$tag/server.log"
        if grep -Eq 'decision failed|decision fallback|apply=true' "$out/$tag/server.log"; then exit 2; fi
    elif [[ $tag == missing* ]]; then
        grep -q 'decision failed, using server defaults' "$out/$tag/server.log"
    fi
    unset AMD_DECISION AMD_DECISION_ASSETS AMD_DECISION_BUNDLE DECISION_VISION DECISION_SLOTS
done
