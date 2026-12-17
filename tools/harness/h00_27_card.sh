#!/usr/bin/env bash
# Run one test group with the standard clock, lock and kernel guards.
# Require a free model route and inspect the render clients before each run.
set -euo pipefail
out="$PWD/target/step27"
gpu=/sys/class/drm/card1/device
idle() {
    [[ $(<"$gpu/mem_info_vram_total") -gt 25000000000 ]]
    [[ $(<"$gpu/mem_info_vram_used") -lt 2684354560 ]]
    [[ $(<"$gpu/gpu_busy_percent") -lt 30 ]]
    [[ $(awk '/MemAvailable:/{print $2}' /proc/meminfo) -gt 24000000 ]]
    [[ $(systemctl --user is-active llama-swap.service || true) == inactive ]]
    if pgrep -x 'block|poll|llama-server|amd-engine-serv|crimson-server' >/dev/null; then exit 77; fi
    if fuser /dev/kfd >/dev/null 2>&1; then exit 77; fi
    clients=$(fuser /dev/dri/renderD128 2>/dev/null)
    [[ -n "$clients" ]]
    for pid in $clients; do
        case $(<"/proc/$pid/comm") in
            Hyprland|qs|Xwayland|xdg-desktop-por|kitty|firefox|'RDD Process') ;;
            *) echo 'Non-desktop client, skipping' >&2; exit 77 ;;
        esac
    done
}
sed "s@target/release/crimson-server@target/step27/bin/crimson-server@" target/step26/binaries.sha256 | sha256sum --quiet -c -
export KV_HOT=65536 PF_MAX_TOK=1024 AMD_H20_SIDE=1
base="$out/gpu/$1"
mkdir -p "$base"
test ! -e "$base/passed" || { echo "Use a fresh output directory" >&2; exit 2; }
cli="$out/bin/crimson"
srv="$out/bin/crimson-server"
export HARNESS_CLI="$cli"
guard() {
    for sample in {1..5}; do idle; sleep 1; done
    idle
    bash tools/decision/xtx.sh "$1" "$base" "${@:2}"
}
server_case() {
    export TMPDIR="$base" DECISION_CTX=$1
    shift
    guard "$srv" bash -c '
        export HOME="$TMPDIR/home" AMD_H20_LIVE=rules
        mkdir -p "$HOME"
        export AMD_AGENT_HOME="$HOME/agent" XDG_CONFIG_HOME="$HOME/config"
        export XDG_CACHE_HOME="$HOME/cache" XDG_DATA_HOME="$HOME/data"
        exec "$@"
    ' -- "$@" >"$base/results.jsonl"
}
case "$1" in
    rollback) HARNESS_CLI=target/step26/native guard native python3 -B tools/harness/h00_25_models.py target/step26/native >"$out/rollback.jsonl" ;;
    effects) guard native python3 -B tools/harness/h00_effects.py "$cli" "$srv" --only card --card --blink "$out/blink/release/crimson" "$out/blink/release/crimson-server" --out "$out/card.jsonl" ;;
    native) HARNESS_CLI="$out/logits" guard native "$out/logits" --pressure --reject 4095 4096 4097 >"$base/results.jsonl" ;;
    tty)
        srv="$out/instrument/release/crimson-server"
        server_case 131072 python3 -B tools/harness/h20_fence.py --port 18971 hangup editor ;;
    fence)
        srv="$out/instrument/release/crimson-server"
        server_case 131072 python3 -B tools/harness/h20_fence.py --port 18971 occupied disconnect compact ;;
    bounds) server_case 131072 python3 -B tools/harness/h20_bounds.py --port 18971 --sweep --sweep-output 1 ;;
    full) server_case 131072 python3 -B tools/harness/h20_bounds.py --port 18971 --full 131072 ;;
    pending) server_case 262144 python3 -B tools/harness/h20_pending.py --port 18971 --log "$base/server.log" ;;
    questions)
        server_case 262144 bash -c 'python3 -B tools/harness/h20_stress.py --questions --size 131072 --spec 2 --port 18971 --revision "$1" --pid "$DECISION_SERVER_PID" --log "$TMPDIR/server.log" --vram /sys/class/drm/card1/device/mem_info_vram_used' -- "$(git rev-parse h00-c^{commit})" ;;
    run) guard native python3 -B tools/harness/h00_run.py "$cli" --card "$srv" --native target/step26/native --only card --out "$out/run-card.jsonl" ;;
    *) exit 2 ;;
esac

touch "$base/passed"
