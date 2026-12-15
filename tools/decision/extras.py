"""Exploratory offline analyses only. Never cancel, compact or evict in the serving engine."""

import json
from collections import Counter, defaultdict

from common import ROOT, load, write


def replay():
    root = ROOT / "bench/results/SWARM-xtx-20261213"
    cases = ["return", "exchange", "dual", "fork", "pair", "small"]
    traces = []
    for case in cases:
        rows = [json.loads(line) for line in (root / f"base-{case}.jsonl").read_text().splitlines()]
        traces.append([r for r in rows if r.get("kind") == "request"])

    def policy(name):
        hits = 0
        score = 0.0
        totals = 0
        for trace in traces:
            counts = defaultdict(Counter)
            recent = {}
            costs = {}
            old = None
            for n, row in enumerate(trace):
                role = row["agent"]
                tm = row["timings"]
                totals += 1
                if role in recent:
                    hits += 1
                    score += costs[role][0] - costs[role][1]
                if old is not None:
                    counts[old][role] += 1
                old = role
                recent[role] = n
                # A virtual two-entry shelf. Never project these hits to live wall time.
                size = max(1, row["rendered_n"] * 1440 / 131072)
                costs.setdefault(role, (tm["prompt_ms"], tm["swap_ms"], size))

                def value(r, recent=recent, role=role, counts=counts, costs=costs):
                    if name == "lru":
                        return recent[r]
                    if name == "parent":
                        return recent[r] + (100 if r == "P" else 0)
                    rebuild, transfer, mib = costs[r]
                    prob = (counts[role][r] + 1) / (sum(counts[role].values()) + 4)
                    return (prob * rebuild - transfer) / mib

                if len(recent) > 2:
                    del recent[min([k for k in recent if k != role], key=value)]
        return {"role_hits": hits, "requests": totals, "estimated_saved_ms": score}

    summary = {p: policy(p) for p in ("lru", "parent", "transition")}
    summary["actual_restore_events"] = dict(
        Counter(
            str(e.get("retained"))
            for trace in traces
            for row in trace
            for e in row["timings"]["cache_events"]
            if e["kind"] == "restore"
        )
    )
    comp = ROOT / "bench/results/DC2-20261210/replay-D.jsonl"
    summary["compaction"] = [
        {
            "kind": r["kind"],
            "reused": r["timings"]["cache_n"],
            "fresh": r["timings"]["prompt_n"],
            "prefix": r["timings"].get("prefix_n"),
            "restore_ms": r["timings"].get("swap_ms"),
        }
        for r in map(json.loads, comp.read_text().splitlines())
        if r["kind"] != "grow"
    ]
    return summary


def shadow(out):
    rows = []
    for f in (out / "jobs").glob("*/after.json"):
        label = load(f)
        if not label["valid"]:
            continue
        execution = load(f.parent / "execution.json")
        exits = [t["exit"] for t in execution["tools"]]
        alarm = any(all(exits[j : j + 3]) for j in range(len(exits) - 2))
        rows.append((alarm, label["success"], label["resolved"]))
    result = {
        "n": len(rows),
        "alerts": sum(a for a, _, _ in rows),
        "completed_at_risk": sum(a and b for a, b, _ in rows),
        "patches_at_risk": sum(a and c for a, _, c in rows),
        "cache": replay(),
    }
    write(out / "extensions.json", result)
    return result
