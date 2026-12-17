#!/usr/bin/env bash
# C release executables, private workspaces and local-only process fixtures.
set -eu
out="$PWD/target/step27"
mkdir -p "$out/bin"
cli="$out/bin/crimson"
cmp -s "$cli" target/step26/verified || cp target/step26/verified "$cli"
srv="$out/bin/crimson-server"
if [[ ! -x "$srv" ]]; then
    cp target/release/crimson-server "$srv"
fi
sed 's@target/release/crimson-server@target/step27/bin/crimson-server@' target/step26/binaries.sha256 | sha256sum --quiet -c -
export TMPDIR="$out/home" HARNESS_CLI="$cli" CARGO_NET_OFFLINE=true
mkdir -p "$TMPDIR" "$out/old"
failed=0
trial() {
    local label=$1 start=$SECONDS rc=0
    shift
    "$@" >"$out/$label.log" 2>&1 || rc=$?
    printf '%s %s %s\n' "$label" "$rc" "$((SECONDS-start))"
    if ((rc)); then failed=1; fi
}
case "$1" in
host)
    for n in v2 v3 v4 v4-pins v5; do ln -sf "$PWD/target/old/$n" "$out/old/$n"; done
    ln -sf "$PWD/target/step21/old/v6" "$out/old/v6"
    for name in control work queue live_safety; do
        trial "$name" python3 -B "tools/harness/h00_$name.py" "$cli" --out "$out/$name.jsonl"
    done
    trial status python3 -B tools/harness/h00_status.py "$cli" "$srv" --out "$out/status.jsonl"
    trial run python3 -B tools/harness/h00_run.py "$cli" --only output,stop,outage,long --out "$out/run.jsonl"
    trial store python3 -B tools/harness/h00_store.py "$cli" --old "$out/old" --only cleanup,damage,upgrade --out "$out/store.jsonl"
    ;;
model)
    trial budgets python3 -B tools/harness/h00_20_verify.py "$cli"
    trial storage python3 -B tools/harness/h00_21_verify.py "$cli"
    trial parser python3 -B tools/harness/h00_22_verify.py --processes "$cli"
    trial actions python3 -B tools/harness/h00_23_verify.py "$cli"
    trial ma08 python3 -B tools/harness/test_h00_ma08.py -v
    trial ma09 env HARNESS_CLI="$PWD/target/step26/blink" MA09_BUNDLE="$PWD/target/step24/bundle" TOOL_ROUTING_BIN="$PWD/target/step24/ranker" python3 -B tools/tool-routing/tests/test_ma09.py -v
    trial switch python3 -B tools/harness/h00_25_verify.py "$cli"
    trial diagnostics python3 -B tools/harness/h00_26_verify.py "$cli" target/step17/b
    trial migrate python3 -B tools/harness/h00_21_faults.py "$cli" target/step21/old "$out/faults.jsonl"
    trial crash python3 -B tools/harness/h00_25_faults.py "$cli"
    ;;
effects)
    trial effects python3 -B tools/harness/h00_effects.py "$cli" "$srv" --checkout "$out/src" --blink "$out/blink/release/crimson" "$out/blink/release/crimson-server" --out "$out/effects.jsonl"
    ;;
*) exit 2 ;;
esac
exit "$failed"
