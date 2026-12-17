#!/usr/bin/env bash
# Card measurements for tool routing. Start only with the user's word for this run.
#   tools/tool-routing/card.sh OUT [STAGE...]
# Uses the main checkout's guard, so it shares the lock, the VRAM check and the clock
# setting with every other session. Any GPU error in the kernel log stops the script.
set -euo pipefail
tree=$(cd "$(dirname "$0")/../.." && pwd)
main=$(dirname "$(git -C "$tree" rev-parse --path-format=absolute --git-common-dir)")
python=$main/target/decision-env/bin/python
out=$(realpath -m "$1")
shift
stages=("$@")
if ((${#stages[@]} == 0)); then stages=(smoke cache parity trials bfcl parity-spec0); fi
server=$tree/runs/tool-routing/bin/server
required=("$server" "$main/tools/decision/xtx.sh")
if [[ ${stages[*]} == tr10 ]]; then
    # This stage replays saved HTTP bodies. No agent, encoder or BFCL package.
    python=$(command -v python3)
else
    required+=("$tree/runs/tool-routing/bin/r0-cli" "$tree/runs/tool-routing/bin/cli" \
        "$tree/runs/tool-routing/bin/ranker")
fi
for f in "${required[@]}" "$python"; do
    test -x "$f" || { echo "missing $f" >&2; exit 1; }
done
test ! -e "$out" || { echo "use a fresh output directory" >&2; exit 1; }
umask 077
mkdir -p "$out"
(cd "$tree" && git rev-parse HEAD && sha256sum runs/tool-routing/bin/* runs/tool-routing/cache/* \
    configs/tool-routing/* tools/tool-routing/*.py) >"$out/manifest"
settle() {
    # A new load right after an unload can be refused. Wait for two quiet seconds below 3 GiB.
    local quiet=0
    for _ in {1..120}; do
        if (($(<"/sys/class/drm/card1/device/mem_info_vram_used") < 3221225472)); then
            quiet=$((quiet + 1))
            if ((quiet >= 4)); then return 0; fi
        else
            quiet=0
        fi
        sleep .5
    done
    echo "card memory is still in use" >&2
    return 1
}
export PF_MAX_TOK=1024 KV_HOT=65536 H15_SERVER=$server HARNESS_CLI=$tree/runs/tool-routing/bin/cli
export TOOL_ROUTING_BIN=$tree/runs/tool-routing/bin/ranker AMD_DECISION_ASSETS=$main/runs/decision/assets
for stage in "${stages[@]}"; do
    settle
    run=$server
    if [[ $stage == parity-spec0 ]]; then run=$tree/tools/harness/spec0.sh; fi
    if [[ $stage == control || $stage == tr10 ]]; then run=$tree/tools/tool-routing/park0.sh; fi
    echo "$(date +%T) $stage"
    bash "$main/tools/decision/xtx.sh" "$run" "$out/guard-$stage" \
        "$python" -B "$tree/tools/tool-routing/live.py" "$stage" "$out" 2>&1 | tee "$out/$stage.log"
    test ! -s "$out/guard-$stage/diagnostic.log"
done
echo "$(date +%T) done"
