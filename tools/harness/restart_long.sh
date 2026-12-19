#!/usr/bin/env bash
# Run from the repository root. One guarded, private CLI process per case.
set -euo pipefail
umask 077
export HARNESS_CLI=$(realpath "${HARNESS_CLI:-target/release/crimson}")
root=$(realpath -m "${1:?private output directory}")
shift
mkdir -p "$root" target
for pair in "$@"; do
    case_name=${pair%:*}
    source_name=${pair#*:}
    if [[ $source_name == "$pair" ]]; then source_name=seed; fi
    [[ $case_name =~ ^[a-z0-9-]+$ && $source_name =~ ^[a-z0-9-]+$ ]]
    [[ $(< /sys/class/drm/card1/device/device) == 0x744c ]]
    (( $(awk '/^MemAvailable:/{print $2}' /proc/meminfo) > 36000*1024 ))
    bash tools/decision/xtx.sh native "$root/guard-$case_name" \
        python3 -B tools/harness/restart_long.py "$root" "$case_name" "$source_name"
done
