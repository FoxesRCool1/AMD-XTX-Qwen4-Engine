"""Verify one frozen public H12 run and emit aggregate measurements only."""

import argparse
import json
import math
import sqlite3
import statistics
from collections import Counter
from contextlib import closing
from pathlib import Path

import h12_matrix as matrix
import h12_recheck
import quality as q
from adapters.private import paired_stats


def percentiles(values):
    data = sorted(values)
    return {
        "n": len(data),
        **{
            f"p{p}": round(data[math.ceil(p * len(data) / 100) - 1], 3)
            if data
            else None
            for p in (50, 95)
        },
    }


def patch_counts(events):
    """Keep only fixed labels, never tool arguments or arbitrary error text."""
    pending = set()
    counts = Counter()
    for kind, data in events:
        tool = json.loads(data)
        key = tool["id"]
        if kind == "tool_start" and tool["name"] == "apply_patch":
            if key in pending:
                raise ValueError("ambiguous patch attempt")
            pending.add(key)
        elif kind == "tool_end" and key in pending:
            pending.remove(key)
            error = tool["output"].get("error")
            label = {
                None: "ok",
                "version conflict, read again": "version",
                "old must match exactly once": "match",
            }.get(error, "other_error")
            counts[label] += 1
    if pending:
        counts["unfinished"] = len(pending)
    return counts


def local_evidence(path):
    """Audit the returned main snapshot, independently of generated prose."""
    history = next((path / "state").rglob("history.sqlite"))
    with closing(sqlite3.connect(f"file:{history}?mode=ro", uri=True)) as db:
        head, event = db.execute(
            "select state,data from events where branch='main' order by seq desc limit 1"
        ).fetchone()
        patches = patch_counts(
            db.execute(
                "select kind,data from events where kind in ('tool_start','tool_end') order by seq"
            )
        )
    obj = history.parent / "objects" / head
    if q.checksum(obj) != head:
        raise ValueError("state hash mismatch")
    state = q.load(obj)
    if state["tree"]["solution.py"] != q.checksum(path / "solution.py"):
        raise ValueError("submission differs from main snapshot")
    current = [
        t
        for t in state["tests"]
        if t["branch"] == "main"
        and t["snapshot"] == json.loads(event)["snapshot_id"]
        and t["scope"] == "python"
        and t["valid"]
    ]
    return {
        "patches": patches,
        "test_file": state["tree"].get("test_solution.py") not in (None, q.sha(b"")),
        "checked": bool(current),
        "green": bool(current and current[-1]["passed"]),
    }


def summarize(rows, seconds):
    def total(field):
        vals = [r[field] for r in rows]
        return None if None in vals else sum(vals)

    solved = [r["seconds"] for r in rows if r["solved"]]
    return {
        "attempts": len(rows),
        "passed": total("passed"),
        "solved": len(solved),
        "stops": Counter(r["stop"] for r in rows),
        "answer_seconds": percentiles(
            r["seconds"] for r in rows if r["stop"] == "complete"
        ),
        "solved_seconds": percentiles(solved),
        "process_seconds": percentiles(
            r["process_seconds"] for r in rows if "process_seconds" in r
        ),
        "capped_mean_seconds": round(
            statistics.mean(r["seconds"] if r["solved"] else seconds for r in rows), 3
        ),
        "visible_ms": percentiles(v for r in rows for v in r["visible_ms"])
        if all(r["visible_ms"] is not None for r in rows)
        else None,
        "calls": total("calls"),
        "tools": total("tools"),
        "repeated_reads": total("rereads"),
        "generated": total("generated"),
        "fresh": total("fresh"),
        "unaccounted_requests": sum(r.get("outstanding_requests", 0) for r in rows),
        "peak_rss_kib": max(r["rss_kib"] for r in rows),
        "peak_vram_bytes": max(r["vram_bytes"] for r in rows),
        "shadow": Counter(r["proposal"] for r in rows if r.get("proposal")),
        "local_evidence": {
            "patches": sum((r["patches"] for r in rows), Counter()),
            "test_file": total("test_file"),
            "checked": total("checked"),
            "green": total("green"),
            "green_but_failed_external": sum(
                r["green"] and not r["passed"] for r in rows
            ),
        }
        if "checked" in rows[0]
        else None,
    }


def compare(rows, cases, seconds):
    groups = {key: suite for suite, key, *_ in cases}
    table = {arm: {} for arms in matrix.ARMS.values() for arm in arms}
    for r in rows:
        arm, key = r["arm"], r["key"]
        if key in table[arm] or key not in groups or type(r["passed"]) is not bool:
            raise ValueError("unexpected submission")
        if not math.isfinite(r["seconds"]) or r["seconds"] < 0:
            raise ValueError("invalid elapsed time")
        table[arm][key] = {
            **r,
            "solved": r["passed"]
            and r["stop"] == "complete"
            and r["seconds"] <= seconds,
        }
    if any(set(items) != set(groups) for items in table.values()):
        raise ValueError("incomplete matrix")
    pairs = {}
    for a, b in [
        ("A", "B"),
        ("B", "C-pipe"),
        ("C-pipe", "C"),
        ("C", "D"),
        ("D", "E"),
        ("D", "F"),
    ]:
        if a in table and b in table:
            pair = paired_stats(
                [
                    (group, table[a][k]["solved"], table[b][k]["solved"])
                    for k, group in groups.items()
                ]
            )
            pair["matching_nonempty_files"] = sum(
                table[a][k].get("solution") == table[b][k].get("solution")
                and table[a][k].get("solution") not in (None, q.sha(b""))
                for k in groups
            )
            pairs[b + " vs " + a] = pair
    return {
        "families": len(set(groups.values())),
        "arms": {
            arm: summarize(list(items.values()), seconds)
            for arm, items in table.items()
        },
        "paired": pairs,
    }


def verify_guards(root, spec):
    guards = []
    for mode, name in (("http", "server"), ("native", matrix.trials.CLI.name)):
        logs = list(root.glob(mode + "-guard*"))
        if not logs:
            raise ValueError("missing XTX guard")
        for log in logs:
            if (log / "diagnostic.log").read_bytes() or (
                (log / "build").read_text().split()[0] != spec["sha256"][name]
            ):
                raise ValueError("GPU diagnostic or build mismatch")
            guards.append(log)
            if mode == "http":
                config = q.load(log / "models")["data"][0]["meta"]["engine"]
                if any(
                    config[key] != value
                    for key, value in spec["model"].items()
                    if key != "ngram"
                ):
                    raise ValueError("unexpected server settings")
                if any(
                    config["ngram"][k] != v for k, v in spec["model"]["ngram"].items()
                ):
                    raise ValueError("unexpected weights")
                if (
                    config["ngram"]["template_sha256"]
                    != q.load(matrix.trials.BUNDLE / "manifest.json")["template"]
                ):
                    raise ValueError("unexpected template")
    return len(guards)


def report(root):
    cases = list(matrix.cohort())
    spec = matrix.plan(root, cases)
    out = root / "matrix"
    matrix.check(out, spec)
    guards = verify_guards(root, spec)
    rows = []
    for (path, row), grade in zip(
        matrix.records(out, cases), q.load(out / "grades.json"), strict=True
    ):
        if grade != dict(q.checkpoint(path), passed=grade["passed"]):
            raise ValueError("grade is for another submission")
        if grade["passed"] and not (path / "solution.py").stat().st_size:
            raise ValueError("empty passing file")
        if row["rss_kib"] <= 0 or row["vram_bytes"] <= 0:
            raise ValueError("missing memory measurements")
        if row["arm"] == "F" and row["proposal"] not in ("high", "low", "off"):
            raise ValueError("shadow observation missing")
        if row["arm"] in {"C", "D", "E", "F"}:
            row.update(local_evidence(path))
        rows.append(dict(row, passed=grade["passed"], solution=grade["solution.py"]))
    return {
        "scope": spec["scope"],
        "blind": "not_run",
        "enforcement": "not_run",
        "attempts": len(rows),
        "clean_gpu_logs": guards,
        "plan_sha256": q.digest(spec),
        "grades_sha256": q.checksum(out / "grades.json"),
        "manifest": {
            k: spec[k]
            for k in ("datasets", "sha256", "limits", "seed", "image", "model")
        },
        "cohort": Counter(case[0] for case in cases),
        "results": {
            budget: compare(
                [r for r in rows if r["budget"] == budget], cases, limits["seconds"]
            )
            for budget, limits in matrix.LIMITS.items()
        },
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--recheck", action="store_true")
    args = parser.parse_args()
    if args.recheck:
        h12_recheck.local_arms()
    print(json.dumps(report(args.root), indent=2, sort_keys=True, allow_nan=False))
