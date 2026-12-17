#!/usr/bin/env bash
# Run the local round trip with the standard clock, lock and kernel guards.
# Require a free model route and inspect the render clients before each run.
set -euo pipefail
out="$PWD/target/step28"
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
cmp target/step26/verified target/step27/bin/crimson
export HARNESS_CLI="$PWD/target/step26/native"
export TMPDIR="$out/home"
mkdir -p "$TMPDIR"
idle
bash tools/decision/xtx.sh native "$out" timeout 420 python3 -B tools/harness/h00_28_demo.py >"$out/real.jsonl"
