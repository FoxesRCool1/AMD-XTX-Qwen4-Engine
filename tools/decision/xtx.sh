#!/usr/bin/env bash
# Explicitly authorized local XTX runs only. Never change a user's active route.
set -euo pipefail
cd "$(dirname "$0")/../.."
server=$1
out=$2
shift 2
mkdir -p "$out"
# Linked worktrees must serialize with the original checkout too.
lock_root=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null || true)
if [[ $lock_root == */.git && -d ${lock_root%/.git}/target ]]; then
    exec 9>"${lock_root%/.git}/target/decision-xtx.lock"
else
    exec 9>target/decision-xtx.lock
fi
flock -n 9
gpu=/sys/class/drm/card1/device
if systemctl --user is-active --quiet llama-swap || pgrep -x 'llama-server|amd-engine-serv|crimson-server' >/dev/null; then
    echo "Another server is running" >&2; exit 1
fi
test "$(<"$gpu/mem_info_vram_used")" -lt 3221225472
test "$(<"$gpu/mem_info_vram_total")" -gt 25000000000
test "$(awk '/MemAvailable:/{print $2}' /proc/meminfo)" -gt 20000000
before=$(<"$gpu/power_dpm_force_performance_level")
start=$(date +%s)
cleanup() {
    if [[ -n ${pid:-} ]]; then kill -TERM "$pid" 2>/dev/null || true; wait "$pid" || true; fi
    if [[ $before != high ]]; then systemctl stop amdgpu-perf-high.service; fi
    journalctl -k --since "@$start" --no-pager | grep -Ei 'gpu reset|ring .*tim(e|ed)out|amdgpu.*(fault|error)' >"$out/diagnostic.log" || true
    if [[ -s $out/diagnostic.log ]]; then echo "GPU failure" >&2; exit 1; fi
}
trap cleanup EXIT
if [[ $before != high ]]; then systemctl start amdgpu-perf-high.service; fi
test "$(<"$gpu/power_dpm_force_performance_level")" = high
export AMD_ENGINE_MODEL="$HOME/Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"
if [[ $server == native && -n ${PROBE4_MODEL:-} ]]; then
    export AMD_ENGINE_MODEL="$PROBE4_MODEL"
fi
export AMD_ENGINE_DEVICE="7900 XTX"
url=http://127.0.0.1:18971
if curl --silent -o /dev/null "$url"; then exit 1; fi
cat "${AMD_ENGINE_MODEL/00001-of/00002-of}" >/dev/null
export DECISION_START="$start"
if [[ "$server" == native ]]; then
    sha256sum "${HARNESS_CLI:-target/release/crimson}" >"$out/build"
    "$@"
    exit
fi
sha256sum "$server" target/decision-ref/bench-endpoint >"$out/build"
"$server" --host 127.0.0.1 --port 18971 --ctx "${DECISION_CTX:-131072}" --kv q8 --hash-weights --seqs "${DECISION_SLOTS:-1}" ${DECISION_VISION:+--mmproj "$DECISION_VISION"} >"$out/server.log" 2>&1 &
pid=$!
for i in {1..600}; do
    kill -0 "$pid"
    if curl -sf "$url/health" >"$out/health"; then break; fi
    sleep .2
done
kill -0 "$pid"
curl -fsS "$url/v1/models" >"$out/models"
curl -fsS "$url/metrics" >"$out/metrics"
curl -fsS "$url/slots" >"$out/slots"
export DECISION_SERVER="$server" DECISION_SERVER_PID="$pid"
if (($#)); then
    "$@"
else
    for pass in cold warm; do
        options=()
        if [[ $pass = warm ]]; then options+=(--warm); fi
        target/decision-ref/bench-endpoint --url "$url" --model amd-engine --prompts copy,long,reason --expect-prompt-tokens 1307,19505,407 --seeds 5 --out "$out/$pass.jsonl" "${options[@]}"
    done
    python3 tools/decision/probe.py "$out"
fi
