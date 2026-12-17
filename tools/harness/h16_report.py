"""Audit H16 edit outcomes and read versions in the two frozen H15 comparisons."""

import argparse
import hashlib
import json
from collections import Counter
from pathlib import Path

import cohort
from census_history import database, outcome
from h14_report import saved

EDITS = {"apply_patch", "write_file"}


def reused_read(path, digest):
    if len(digest) != 64 or any(c not in "0123456789abcdef" for c in digest):
        raise ValueError("invalid read digest")
    try:
        data = (path.parent / "read-cache" / digest).read_bytes()
    except FileNotFoundError:
        # Histories predating the separate cache store reads with immutable objects.
        return saved(path, digest)
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("read hash mismatch")
    return json.loads(data)


def audit(path):
    """Check actual tree transitions, independently of model-visible handles."""
    with database(path) as db:
        events = db.execute(
            "select kind,data,state from events where branch='main' order by seq"
        ).fetchall()
    counts = Counter()
    seen, pending = {}, {}
    for index, (kind, raw, head) in enumerate(events):
        data = json.loads(raw)
        if kind == "user":
            seen.clear()
            pending.clear()
        if kind == "tool_start":
            tool = data["name"]
            before = saved(path, head)["tree"]
        if kind == "tool_reuse" and data["name"] == "read_range":
            out = reused_read(path, data["source"])
            if out["version"] != saved(path, head)["tree"][out["path"]]:
                raise ValueError("reused read does not match the snapshot")
            pending[out["path"]] = out["version"]
        if kind == "round":
            # A sibling read in the same response had no chance to inform an edit.
            seen.update(pending)
            pending.clear()
        if kind == "tool_gate" and data["name"] in EDITS:
            # Destination checks can reject the edit before tool_start.
            # Count a refusal only if the immutable tree really stayed put.
            if not index or data["output"].get("executed") is not False:
                raise ValueError("invalid gated edit")
            before = saved(path, events[index - 1][2])["tree"]
            tool = data["name"]
        elif kind != "tool_end":
            continue
        out = data["output"]
        after = saved(path, head)["tree"]
        if tool == "read_range" and "error" not in out:
            if out["version"] != before[out["path"]]:
                raise ValueError("read does not match the snapshot")
            pending[out["path"]] = out["version"]
        if tool not in EDITS or "error" in out:
            if after != before:
                raise ValueError("unexpected mutation")
            if tool in EDITS:
                reason = (
                    "missing_parent"
                    if out["error"] == "parent directory not in snapshot"
                    else outcome(out)
                )
                counts[reason] += 1
            continue
        changes = [
            p for p in before.keys() | after.keys() if before.get(p) != after.get(p)
        ]
        if not changes:
            counts["unchanged"] += 1
            continue
        if len(changes) != 1 or after[changes[0]] != out["version"]:
            raise ValueError("unexpected edit result")
        key = changes[0]
        if seen.get(key) != before.get(key):
            counts["stale"] += 1
        elif key in before:
            counts["current"] += 1
        else:
            counts["created"] += 1
    return counts


def report(root):
    tiers = {}
    for tier in ("quick", "local"):
        out = root / tier
        gate = cohort.report(root, out)
        if not gate["edit_handles"] or list(gate["blocks"]) != [tier + "-1"]:
            raise ValueError("expected H16 pairs")
        block = gate["blocks"][tier + "-1"]
        stats = block["pairs"]["local-after"]
        totals = stats["totals"]
        edits, failed = [
            [sum(row.get(tool, 0) for tool in EDITS) for row in stats[field]]
            for field in ("calls_by_tool", "failures_by_tool")
        ]
        counts = Counter()
        for job in (out / (tier + "-1")).glob("jobs/*/local/after"):
            (path,) = job.glob("state/**/history.sqlite")
            counts.update(audit(path))
        successes = sum(
            counts[key] for key in ("current", "created", "unchanged", "stale")
        )
        if counts.total() != edits[1] or successes != edits[1] - failed[1]:
            raise ValueError("unreconciled edit outcomes")
        if tier == "quick":
            pipe = block["pairs"]["pipe-after"]
            quality = totals["complete"][1] >= pipe["totals"]["complete"][1]
        else:
            # Historical public Rust pipe score. Its budget differed from H15.
            quality = totals["resolved"][1] >= 19
        tiers[tier] = {
            "edits": edits,
            "failed_edits": failed,
            "after_outcomes": dict(counts),
            "edit_bar": edits[1] > 0 and 10 * failed[1] <= edits[1],
            "quality_bar": quality,
            "gate": gate,
        }
    passed = all(
        t["edit_bar"]
        and t["quality_bar"]
        and not t["gate"]["flag"]
        and not t["after_outcomes"].get("stale")
        for t in tiers.values()
    )
    return {"passed": passed, **tiers}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    result = report(parser.parse_args().root)
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
    raise SystemExit(int(not result["passed"]))
