"""Card stages. Only card.sh starts this, inside the guard that owns the server and the lock."""

import json
import os
import sys
from pathlib import Path

import bfcl
import cache
import common
import trials

URL, PORT = "http://127.0.0.1:18971", 18971
ORDER = ["K0", "K1", "K2", "K3", "K2+K3"]


def smoke(out):
    """One short request per executable path before anything long."""
    for arm in ("R0", "B", "C", "E", "E-K3", "shadow"):
        tasks = {t["id"]: t for t in json.loads((common.CONFIG / "tasks.json").read_text())["tasks"]}
        row = trials.trial(tasks["live-version"], arm, 11, PORT)
        with (out / "smoke.jsonl").open("a") as f:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
        print("smoke", arm, row["exit"], row["solved"], f"{row['seconds']:.1f}s", row.get("error", ""), flush=True)
        if row["exit"] or not row["requests"] or row["fallbacks"]:
            raise SystemExit(f"smoke failed for {arm}: {row['fallbacks']}")


def main():
    stage, out = sys.argv[1], Path(sys.argv[2])
    if not os.environ.get("DECISION_SERVER"):
        raise SystemExit("run this through card.sh")
    source = common.RUNS / "cache"
    if stage == "smoke":
        smoke(out)
    elif stage == "cache":
        cache.live(URL, source, ORDER, [4096, 32768, 128000], out / "cache-live.jsonl")
    elif stage == "parity":
        cache.parity(URL, source, ["K1", "K2", "K3"], [4096], out / "parity.jsonl")
        cache.parity(URL, source, ["K2", "K3"], [32768], out / "parity.jsonl")
    elif stage == "parity-spec0":
        cache.parity(URL, source, ["K2", "K3"], [4096], out / "parity-spec0.jsonl")
    elif stage in ("control", "tr10"):
        cache.control(URL, source, cache.CONTROL, out / "control.jsonl")
        # One K3 trial ended in refusals whose text the first run did not keep.
        if stage == "control":
            trials.run(PORT, out / "refusals.jsonl", arms=["E-K3"], only=["manual-limit", "advisory"])
    elif stage == "trials":
        trials.run(PORT, out / "trials.jsonl")
    elif stage == "bfcl":
        bfcl.live(URL, out / "bfcl.jsonl", cache.post)
    else:
        raise SystemExit("unknown stage")


if __name__ == "__main__":
    main()
