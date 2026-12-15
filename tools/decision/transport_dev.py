"""Public development transport check on untouched SWE-Gym repositories.

Exercise a real paired scoring workload, not a coding or independent benchmark.
The score is one minus squared calibration error for historical OpenHands outcomes.
"""

import shutil
import sys
from pathlib import Path

import pyarrow.parquet as pq
from adapters import private
from common import (
    BIN,
    CFG,
    ROOT,
    RUNS,
    assets,
    checksum,
    config,
    digest,
    problems,
    write,
)
from plan import QUOTAS

# This stand-alone operator fixture runs only the two actual CPU classifiers.
RUNNER = r"""#!/usr/bin/env python3
import json,sys,math,struct,time
from pathlib import Path

def read(name): return json.loads(Path(name).read_text())
def predict(w,x,stats,log):
    then=time.perf_counter()
    raw=x["values"]
    values=raw[:512]
    for j in range(32):
        a=raw[512+j]
        if a is None: a=stats["median"][j]
        if j in log: a=math.log1p(a)
        values.append((a-stats["mean"][j])/stats["scale"][j] if j<24 else 0)
    z=sum(a*b for a,b in zip(w,values))+w[-1]
    return 1/(1+math.exp(-z)),time.perf_counter()-then

out=Path("private")
rows=read("pool")
heads=[(struct.unpack("<545f",Path(name).read_bytes()),read(stats)) for name,stats in
       [("binary","prompt"),("controller","template")]]
logs=read("schema")["log1p"]
def score(row):
    rec=dict(key=row["key"],group=row["group"],release=sys.argv[2])
    for key,kind,(w,stats) in zip(("baseline","candidate"),("ngram","blink"),heads):
        f=row[kind]
        prediction,t=predict(w,f,stats,logs)
        quality=sum(1-(prediction-y)**2 for y in row["y"])/len(row["y"])
        rec[key]=dict(score=quality,seconds=t,tokens=sum(f["tokens"]),failed=0)
    return rec
if "--resume" not in sys.argv:
    (out/"checkpoint").write_text(json.dumps([score(rows[0])]))
    sys.exit(3)
first=read("private/checkpoint")
if first[0]["release"]!=sys.argv[2]: sys.exit(4)
with (out/"pairs.json").open("x") as f: json.dump(first+[score(r) for r in rows[1:]],f)
"""


def exercise(root):
    import subprocess

    from collect import encode

    root.mkdir(mode=0o700)
    cfg = config()
    base = assets(cfg, archive=True)
    bank = problems(cfg, full=True)
    seen = {g for sp in QUOTAS.values() for g in sp}
    used = {
        t[k] for t in bank.values() if t["repo"] in seen for k in ("problem_statement", "base_commit")
    }
    ids = {}
    for i in sorted(bank, key=digest):
        t = bank[i]
        if t["repo"] in seen or used.intersection((t["problem_statement"], t["base_commit"])):
            continue
        choices = ids.setdefault(t["repo"], [])
        if len(choices) < 10:
            choices.append(i)
            used.update([t["problem_statement"], t["base_commit"]])
    selected = {i: [] for group in ids.values() for i in group}
    for path in sorted(base.glob("OpenHands-*.parquet")):
        table = pq.read_table(path, columns=["instance_id", "run_id", "resolved", "test_result.report"])
        for row in table.to_pylist():
            i = row["instance_id"]
            if i not in selected or not row["run_id"].startswith(
                "gpt-4o-2024-08-06_maxiter_50_N_v2.1-no-hint-train-"
            ):
                continue
            r = row["report"]
            if r and not r["error_eval"] and not r["test_timeout"] and r["resolved"] == row["resolved"]:
                selected[i].append(int(row["resolved"]))
    kept = [i for i in selected if selected[i]]
    rows = [{"key": digest(i), "group": digest(bank[i]["repo"]), "y": selected[i]} for i in kept]
    for kind in ("blink", "ngram"):
        xs = encode(cfg, [{"text": bank[i]["problem_statement"]} for i in kept], kind)
        for row, x in zip(rows, xs, strict=True):
            row[kind] = x
    # Public mechanical fixture only. Distinct slots hold the two historical heads and transforms.
    for slot, name in (
        ("binary", "ngram.f32"),
        ("prompt", "ngram.json"),
        ("controller", "blink.f32"),
        ("template", "blink.json"),
    ):
        shutil.copyfile(RUNS / "archive" / name, root / slot)
    shutil.copyfile(CFG / "features.json", root / "schema")
    shutil.copyfile(ROOT / "tools/decision/adapters/private.py", root / "adapter")
    write(root / "policy", {"task": "historical outcome prediction", "exporter": checksum(BIN)})
    write(root / "grader", {"metric": "mean one minus squared error"})
    write(root / "pool", rows)
    write(root / "limits", {"selected": len(selected), "excluded": len(selected) - len(rows)})
    write(root / "runner", RUNNER.encode())
    (root / "runner").chmod(0o700)
    write(
        root / "allowlist",
        {
            "suite": "development",
            "count": len(rows),
            "isolated": True,
            "overlap": 0,
            "verifier": "separate",
            "resources_checked": True,
        },
    )
    h = private.freeze(root)
    private.verify(root, h)
    try:
        private.evaluate(root, h)
    except subprocess.CalledProcessError as e:
        if e.returncode != 3:
            raise
    else:
        raise RuntimeError("interruption expected")
    try:
        private.publish(root, h)
    except FileNotFoundError:
        pass
    else:
        raise RuntimeError("accepted missing result")
    private.evaluate(root, h, resume=True)
    private.publish(root, h)
    return private.read(root / "aggregate.json")


if __name__ == "__main__":
    print(exercise(Path(sys.argv[1])))
