"""Reduce alternating RF replay samples without extrapolating endpoint savings."""

import argparse
import sys
from collections import defaultdict
from pathlib import Path
from statistics import median

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kv_analysis import table
from kv_trace import require

WINDOWS = (0, 245760, 491520)


def reduce(log):
    pairs = defaultdict(dict)
    checks = set()
    sizes = {}
    for line in log.splitlines():
        if line.startswith("rejected "):
            raise ValueError(f"parity failure {line}")
        if not line.startswith(("layer_fixture ", "verified ", "layer_time ")):
            continue
        tag, *fields = line.split()
        row = dict(x.split("=", 1) for x in fields)
        pos = int(row["pos"])
        if tag == "verified":
            require(
                int(row["ids"]) == (523776 if not pos else 1048576)
                and int(row["score_bytes"]) == 33554432,
                "selection shape",
            )
            check = pos, int(row["kt"])
            require(check not in checks, "duplicate score check")
            checks.add(check)
        elif tag == "layer_fixture":
            fixture = pos, int(row["layer"])
            require(fixture not in sizes, "duplicate layer fixture")
            sizes[fixture] = int(row["bytes"])
        else:
            key = pos, int(row["layer"]), row["kind"], int(row["wg"])
            rep = int(row["rep"])
            a, b = float(row["a"]), float(row["b"])
            require(
                rep not in pairs[key] and 0 < a < 1e6 and 0 < b < 1e6,
                "bad replay sample",
            )
            pairs[key][rep] = a, b
    require(
        checks == {(pos, k) for pos in WINDOWS for k in (2, 4)}, "missing score checks"
    )
    require(
        set(sizes) == {(p, l) for p in WINDOWS for l in (6, 36)}
        and set(sizes.values()) == {406978560},
        "missing layers",
    )
    keys = {
        (p, l, kind, wg)
        for p in WINDOWS
        for l in (6, 36)
        for kind, ws in (("gate", (64, 128)), ("delta", (64, 256)))
        for wg in ws
    }
    keys.update((p, 39, "score", kt) for p in WINDOWS for kt in (2, 4))
    require(set(pairs) == keys, "missing variant")
    rows = []
    for key in sorted(keys):
        pos, layer, kind, wg = key
        records = pairs[key]
        require(sorted(records) == list(range(2, 9)), "expected seven measured pairs")
        delta = [b - a for a, b in records.values()]
        a, b = zip(*records.values(), strict=True)
        mid = median(delta)
        mad = median(abs(x - mid) for x in delta)
        wins = sum(x < 0 for x in delta)
        rows.append(
            {
                "start": pos,
                "end": pos + (2048 if kind == "score" else 8192),
                "layer": layer,
                "kind": kind,
                "setting": wg,
                "pairs": len(delta),
                "wins": wins,
                "control_us": median(a),
                "variant_us": median(b),
                "delta_us": mid,
                "delta_mad_us": mad,
                "beats_noise": mid < -mad and wins >= 6,
            }
        )
    return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    arg = parser.parse_args()
    p = arg.path
    log = (p / "server.log").read_text()
    require(
        "test result: ok. 1 passed" in log
        and "sweep handoff positions=499999 " in log
        and (p / "run.log").read_text().rstrip().endswith("status=0")
        and not (p / "kernel.log").read_text().strip()
        and not (p / "watchdog-stop.log").exists(),
        "invalid replay",
    )
    table(arg.out, reduce(log))
