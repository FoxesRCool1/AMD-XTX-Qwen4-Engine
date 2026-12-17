#!/usr/bin/env bash
# Run from the H00 worktree. Keep original results and ephemeral SQLite stores separate.
set -euo pipefail
umask 077
r=target/step29
mkdir -p "$r/home"
export TMPDIR="$PWD/$r/home"
server=$r/server
cli=$r/after-cli
gpu=/sys/class/drm/card1/device
rev=$(git rev-parse 'h00-c^{commit}')
mode=${1:?choose prepare, h19, hot, quality, cpu, long, pins, base, probe, side, cost, replay, decode or switch}
if [[ $mode == prepare ]]; then
    ln -s ../../../AMD-Engine-h00-a/target/release/amd-engine "$r/before-cli"
    ln -s ../step17/b "$r/timed-cli"
    ln -s ../step26/verified "$cli"
    ln -s ../step27/bin/crimson-server "$server"
fi
python3 -B tools/harness/h00_29_measure.py verify
[[ $mode != prepare ]] || exit 0
base=../AMD-Engine/target/h20-live-artifacts-73bf642
if [[ $mode == pilot ]]; then
    arm=candidate
    if [[ ${DECISION_SERVER:?} == "$base/base-server" ]]; then
        arm=base
        cli=$base/base-cli
        rev=$(git rev-parse '15c0d39^{commit}')
    fi
    for load in idle tool decode prefill; do
        for op in add remove btw automatic; do
            if [[ $load == idle && $op == automatic ]]; then continue; fi
            python3 -B tools/harness/h20_gpu.py --port 18971 --backend XTX --revision "$rev" --cli "$cli" \
                --vram "$gpu/mem_info_vram_used" --arm "$arm" --timeout 30 --run "4096-$load-$op--5-$arm" || [[ $? == 1 ]]
        done
    done
    exit
fi
if [[ $mode == tasks ]]; then
    [[ ${DECISION_SERVER:?} == "$server" ]]
    python3 -B tools/harness/h00_29_edits.py >"$r/quality/edits.jsonl"
    python3 -B tools/harness/h00_29_quality.py C
    exit
fi
if [[ $mode == cells ]]; then
    [[ ${DECISION_SERVER:?} == "$server" ]]
    expected=0
    for load in tool idle prefill decode; do
        options=()
        if [[ $load == prefill ]]; then options+=(--warm-prefill --rewrite-tail); fi
        python3 -B tools/harness/h20_gpu.py --port 18971 --backend XTX --revision "$rev" --cli "$cli" \
            --vram "$gpu/mem_info_vram_used" --cell "131072-$load-btw" "${options[@]}" || [[ $? == 1 ]]
        expected=$((expected + 105))
        [[ $(wc -l <"$r/side/side.jsonl") -eq $expected ]]
    done
    exit
fi
idle() {
    [[ $(<"$gpu/mem_info_vram_total") -gt 25000000000 ]]
    [[ $(<"$gpu/mem_info_vram_used") -lt 2684354560 ]]
    [[ $(awk '/MemAvailable:/{print $2}' /proc/meminfo) -gt 24000000 ]]
    [[ $(systemctl --user is-active llama-swap || true) == inactive ]]
    if pgrep -x 'block|poll|llama-server|amd-engine-serv|crimson-server|server' >/dev/null; then exit 77; fi
    if fuser /dev/kfd >/dev/null 2>&1; then exit 77; fi
}
idle
if [[ $mode == h19 ]]; then
    ../AMD-Engine/target/decision-env/bin/python -B tools/harness/h19.py "$r" "$r/live" before timed after
    exit
fi
out="$r/$mode"
mkdir "$out"
if [[ $mode == cpu ]]; then
    python3 -B tools/harness/h00_29_quality.py D >"$out/D.jsonl"
    exit
fi
if [[ $mode == switch ]]; then
    export HARNESS_CLI="$PWD/target/step26/native"
    bash tools/decision/xtx.sh native "$out" python3 -B tools/harness/h00_29_switch.py >"$out/switch.jsonl"
    exit
fi
export KV_HOT=65536 PF_MAX_TOK=1024 DECISION_CTX=262144
unset AMD_H20_SIDE DECISION_VISION DECISION_SLOTS
case "$mode" in
    replay) command=(python3 -B tools/harness/h00_29_replay.py) ;;
    decode)
        export AMD_H20_SIDE=1
        command=(python3 -B tools/harness/h20_gpu.py --port 18971 --backend XTX --revision "$rev" --cli "$cli" --vram "$gpu/mem_info_vram_used" --cell 131072-decode-btw)
        ;;
    hot)
        export H15_SERVER="$PWD/$server"
        server=tools/tool-routing/park0.sh
        command=(python3 -B tools/harness/h00_29_measure.py hot)
        ;;
    quality) command=(bash "$0" tasks) ;;
    long)
        export KV_HOT=131072 PF_MAX_TOK=2048 DECISION_CTX=131072
        command=(target/decision-ref/bench-endpoint --url http://127.0.0.1:18971 --model amd-engine --prompts long128k --expect-prompt-tokens 127998 --seeds 5 --out "$out/long128k.jsonl")
        ;;
    pins)
        export AMD_H20_SIDE=1
        command=(python3 -B tools/harness/h20_oracle.py --port 18971 --cli "$cli")
        ;;
    base)
        server=$base/base-server
        [[ $(sha256sum "$server" | cut -d' ' -f1) == 3f4a02b03b10e6eadafade9c5c083e37404e9d79b583ecb6e584764f6b46eecd ]]
        [[ $(sha256sum "$base/base-cli" | cut -d' ' -f1) == 17aa5fad50d20f7a6481ad370ce32f2c7ae19decae20c5a86e1804a58167c7f3 ]]
        command=(bash "$0" pilot)
        ;;
    probe)
        export AMD_H20_SIDE=1
        command=(bash "$0" pilot)
        ;;
    side)
        export AMD_H20_SIDE=1
        command=(bash "$0" cells)
        ;;
    cost)
        export AMD_H20_SIDE=1
        command=(python3 -B tools/harness/h20_cost.py --port 18971 --revision "$rev" --device "$gpu" --arm dynamic --triggers 512)
        ;;
    *) exit 2 ;;
esac
bash tools/decision/xtx.sh "$server" "$out" "${command[@]}" >"$out/$mode.jsonl"
[[ ! -s "$out/diagnostic.log" ]]
