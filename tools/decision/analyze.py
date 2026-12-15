"""Generate a private, row-complete development report without prompts or diffs."""

import statistics
from collections import Counter

from common import load, write
from plan import read


def summary(out):
    data = read(out)
    tasks = {t["id"]: t for t in data["tasks"]}
    lines = [
        "# Job ledger",
        "",
        f"Frozen plan `{load(out / 'lock.json')}`",
        "",
        "| Run | Split | Action | Seed | Result | End | Official | Complete | Regressions | Tokens | Wall s | Grade s |",
        "| --- | --- | --- | ---: | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    overall = Counter()
    calls = []
    wall = grade = 0.0
    outcomes = {}
    for job in data["jobs"]:
        rid = job["run"]
        d = out / "jobs" / rid
        key = job["id"]
        result = d / "after.json"
        status = "not_run"
        controls = out / "controls" / (key + ".json")
        if controls.exists():
            a, b = load(controls)
            if not (a["valid"] and b["valid"] and not a["resolved"] and b["resolved"]):
                status = "blocked"
        if (
            controls.with_suffix(".error").exists()
            or (d / "grader.error").exists()
            or (d / "submission.error").exists()
        ):
            status = "blocked"
        fields = [rid, tasks[key]["split"], job["arm"], job["seed"]]
        if result.exists():
            row = load(result)
            run = load(d / "execution.json")
            status = ("passed" if row["success"] else "failed") if row["valid"] else "blocked"
            if row["valid"]:
                outcomes[key, job["arm"], job["seed"]] = row["success"]
            calls.extend(run["calls"])
            wall += row["seconds"]
            grade += row.get("grading_s") or 0
            extra = [
                run["stop"],
                int(row["resolved"]),
                int(row["success"]),
                row["regressions"],
                run["generated"],
                round(row["seconds"], 3),
                round(row.get("grading_s") or 0, 3),
            ]
        else:
            extra = [""] * 7
        lines.append("| " + " | ".join(map(str, fields + [status] + extra)) + " |")
        overall[status] += 1
    write(out / "ledger.md", ("\n".join(lines) + "\n").encode())
    timings = {}
    for k in ("ttft_ms", "visible_s", "tool_complete_s", "load_ms", "prompt_ms", "predicted_ms"):
        v = [s[k] for s in calls if s.get(k, 0) > 0]
        if v:
            timings[k] = {"n": len(v), "median": statistics.median(v), "sum": sum(v)}
    tokens = {
        k: sum(s[k] for s in calls)
        for k in (
            "cache_n",
            "prompt_n",
            "predicted_n",
            "evicted_n",
            "reasoning_retokenized",
            "visible_retokenized",
        )
    }
    same = discord = 0
    for i in tasks:
        for a in data["arms"]:
            seeds = [j["seed"] for j in data["jobs"] if j["id"] == i and j["arm"] == a]
            vals = [outcomes.get((i, a, s)) for s in seeds]
            if len(vals) < 2:
                continue
            if None not in vals:
                if len(set(vals)) == 1:
                    same += 1
                else:
                    discord += 1
    stats = {
        "outcomes": dict(overall),
        "seed_agreement": same,
        "seed_disagreement": discord,
        "wall_s": wall,
        "grading_s": grade,
        "timings": timings,
        "tokens": tokens,
    }
    write(out / "accounting.json", stats)
    return stats
