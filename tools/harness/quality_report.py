"""Check the frozen public cohort against local artifacts and emit aggregate results."""

import argparse
import json
from collections import Counter
from pathlib import Path

import quality as q


def report(root, out, logs):
    plan = q.load(out / "plan.json")
    lock = q.load(out / "controls.json")
    if q.digest(plan) != lock or plan["datasets"] != q.FILES:
        raise ValueError("unverified plan")
    for f in (q.__file__, q.agent.__file__, q.gym.__file__, q.rust_agent.__file__):
        path = Path(f)
        if q.checksum(path) != plan["sources"][path.name]:
            raise ValueError("changed evaluator or agent")
    if (logs / "diagnostic.log").read_bytes() or (logs / "build").read_text().split()[0] != plan["server"]:
        raise ValueError("GPU diagnostic or server mismatch")
    rows = q.load(out / "pairs.json")
    cases = list(q.cases(root))
    if len(cases) != 20 or len({k for _, k, *_ in cases}) != len(cases):
        raise ValueError("unexpected task cohort")
    if plan["tasks"] != [[s, k, order, q.digest([p, t])] for s, k, order, p, t, _ in cases]:
        raise ValueError("tasks or arm order changed")
    if {p.name for p in (out / "jobs").iterdir()} != {k for _, k, *_ in cases}:
        raise ValueError("job directories differ from plan")
    stops = {arm: Counter() for arm in q.ARMS}
    for (suite, key, *_), pair in zip(cases, rows, strict=True):
        if (pair["suite"], pair["key"]) != (suite, key):
            raise ValueError("unexpected pair")
        for arm in q.ARMS:
            path = out / "jobs" / key / arm
            if q.checkpoint(path) != q.load(path / "checkpoint.json"):
                raise ValueError("submission or record changed")
            record = q.load(path / "record.json")
            stops[arm][record["stop"]] += 1
            if record["generated"] is not None and record["generated"] > plan["limits"]["generated"]:
                raise ValueError("token budget exceeded")
            result = pair[arm]
            passed = result["passed"]
            if type(passed) is not bool or result["complete"] is not (
                passed and record["stop"] == "complete"
            ):
                raise ValueError("inconsistent grade")
            if not (path / "solution.py").stat().st_size and passed:
                raise ValueError("empty passing solution")
    totals = q.summary(rows)
    if totals != q.load(out / "summary.json"):
        raise ValueError("summary mismatch")
    return {
        "plan_sha256": lock,
        "pair_file_sha256": q.checksum(out / "pairs.json"),
        "server_sha256": plan["server"],
        "client_sha256": plan["binary"],
        "public_tasks": totals,
        "stops": stops,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("logs", type=Path)
    args = parser.parse_args()
    print(json.dumps(report(args.root, args.out, args.logs), indent=2, sort_keys=True))
