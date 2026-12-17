"""Reconcile H16–18 development subsets with the frozen tasks and external grades."""

import argparse
import json
from collections import Counter
from pathlib import Path

import cohort
import h16_report
import h18_report
from census_history import database

ARMS = ("before", "after")


def block(root, tier, option, *, same_build=True):
    spec = cohort.q.load(root / "plan.json")
    name = tier + "-1"
    plan = spec["blocks"][name]
    dest = root / name
    # Older plans predate the other flags. Do not regenerate their binary manifests.
    for flag in ("edit_handles", "close_turns", "repo_tools"):
        if spec.setdefault(flag, False) != (flag == option):
            raise ValueError(f"unexpected {flag}")
    tasks, limits = cohort.tasks.inputs(tier)
    metadata = [t.metadata() for t in tasks]
    if (
        spec["seed"] != 11
        or not spec["stable"]
        or spec["effort"] != "high"
        or cohort.q.digest(metadata) != cohort.FROZEN[tier]
        or plan["tasks"] != metadata
        or plan["limits"] != limits
        or plan["order"] != list(cohort.tasks.schedule(tier, tasks, 0, False))
        or cohort.q.checksum(dest / "grades.json")
        != cohort.q.load(dest / "finish.json")["grades"]
    ):
        raise ValueError("unexpected task, budget, order or grade")
    rows = cohort.evidence.graded(dest, cohort.record_block(dest, spec, plan))
    if same_build and (spec["sha256"]["before-cli"] != spec["sha256"]["after-cli"]):
        raise ValueError("expected same-build comparison")
    if not all(x["valid"] for x in rows.values()):
        raise ValueError("invalid grade")
    (mode,) = cohort.tasks.TIERS[tier]
    pairs = [(rows[t.key, mode, "before"], rows[t.key, mode, "after"]) for t in tasks]
    result = {
        "seed": spec["seed"],
        "limits": limits,
        "tasks": len(tasks),
        "plan_sha256": cohort.q.checksum(root / "plan.json"),
        "grades_sha256": cohort.q.checksum(dest / "grades.json"),
    }
    for i, arm in enumerate(ARMS):
        stats = Counter()
        edits = Counter()
        stops = Counter()
        for pair in pairs:
            row = pair[i]
            job = dest / "jobs" / row["key"] / mode / arm
            stats.update(
                {
                    k: int(row[k])
                    for k in ("resolved", "complete", "tools", "failed", "rounds")
                }
            )
            stops[row["stop"]] += 1
            if option == "edit_handles":
                (path,) = job.glob("state/**/history.sqlite")
                edits.update(h16_report.audit(path))
            elif option == "close_turns":
                failed = set()
                for call, code, _ in cohort.q.load(job / "pipe.json"):
                    key = cohort.q.digest([call["tool"], call["args"]])
                    stats["retry_after_failure"] += key in failed
                    stats["repeated_failure"] += bool(code) and key in failed
                    stats["exit_124"] += code == 124
                    if code:
                        failed.add(key)
            else:
                (path,) = job.glob("state/**/history.sqlite")
                with database(path) as db:
                    search = False
                    for kind, raw in db.execute(
                        "SELECT kind,data FROM events WHERE branch='main' ORDER BY seq"
                    ):
                        if kind == "tool_start" and json.loads(raw)["name"] == "search":
                            stats["searches"] += 1
                            search = True
                        if kind == "request" and search:
                            stats["rounds_after_first_search"] += 1
                    stats["tasks_with_search"] += search
        if option == "edit_handles":
            if (
                not edits
                or (arm == "after" and edits["stale"])
                or edits.total()
                != sum(
                    p[i]["calls_by_tool"].get(k, 0)
                    for p in pairs
                    for k in h16_report.EDITS
                )
            ):
                raise ValueError("unreconciled or stale edit")
            stats["edits"] = edits
        result[arm] = dict(stats, stops=stops)
    if option == "repo_tools":
        metrics = h18_report.metrics(dest, mode, cohort.gate.agents(pairs))
        result.update(
            metrics=metrics,
            criteria=h18_report.criteria(metrics["before"], metrics["after"]),
        )
    if tier == "gym":
        result["changed_failure_counts"] = {
            a["key"]: [[r["failed"], r["tools"]] for r in (a, b)]
            for a, b in pairs
            if a["failed"] != b["failed"]
        }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", type=Path)
    base = parser.parse_args().target
    recheck = base / "recheck-h16-h19-15c0d39"
    for name, folder, tier, option, same_build in [
        ("H16", base / "h16/guided/local", "local", "edit_handles", False),
        ("H17-first", base / "h17/paired", "gym", "close_turns", False),
        ("H17", base / "h17/switch/paired", "gym", "close_turns", True),
        ("H18", base / "h18/paired", "local", "repo_tools", False),
        ("H16-15c0d39", recheck / "local", "local", "edit_handles", True),
        ("H17-15c0d39", recheck / "h17-gym", "gym", "close_turns", True),
        ("H18-15c0d39", recheck / "h18-local", "local", "repo_tools", True),
    ]:
        result = block(folder, tier, option, same_build=same_build)
        print(json.dumps({"case": name, **result}, sort_keys=True))
