"""Recompute H18 thresholds from verified H15 pairs, tool timings and rendered schemas."""

import argparse
import json
import math
from pathlib import Path
from statistics import median

import cohort
import h18_schema
import quality as q
import test_h16 as fixture
from census_history import database


def default_trace(cli):
    """Compare local prompts, tool outputs and usage with the switch omitted."""
    case = fixture.Edits()
    try:
        case.setUp()
        case.cli = str(cli.resolve())
        case.file.write_text("match\n" * 250)
        outputs = case.replay(
            ("list_files", {}),
            ("search", {"query": "match"}),
            ("read_range", {"path": "a.py", "end": 250}),
            ("list_files", {"start": 1}),
            flags=(),
        )
        (path,) = case.root.rglob("history.sqlite")
        with database(path) as db:
            events = [
                (k, json.loads(d))
                for k, d in db.execute("select kind,data from events order by seq")
            ]
        prompts = [d["prompt"] for k, d in events if k == "request"]
        usage = [d["usage"] for k, d in events if k == "reply"]
        if len(prompts) != 5 or len(usage) != 5 or not outputs[-1]["reused"]:
            raise ValueError("incomplete default trace")
        return {
            "prompts": q.digest(prompts),
            "usage": q.digest(usage),
            "outputs": q.digest(outputs),
        }
    finally:
        case.doCleanups()


def host(root):
    reports, snapshots, schemas = {}, set(), {}
    for run in ("base", "after", "repeat-before", "repeat-after"):
        path = root / run
        enabled = run.endswith("after")
        binary = root / ("after-cli" if enabled else "before-cli")
        schema = q.load(path / "schemas.json")
        tokens = h18_schema.measure(binary, schema)
        if tokens != q.load(path / "tokens.json"):
            raise ValueError("schema token count changed")
        digest = q.checksum(path / "schemas.json")
        if schemas.setdefault(enabled, digest) != digest:
            raise ValueError("schema differed between repeats")
        modes = {t["function"]["name"]: t["function"] for t in schema}
        if ("glob" in modes["search"]["parameters"]["properties"]) != enabled:
            raise ValueError("unexpected tool mode")
        search = q.load(path / "search.json")
        if search["files"] != 20000 or search["bytes"] != 64 << 20:
            raise ValueError("wrong fixture size")
        snapshots.add(search["snapshot"])
        separator = "\n" if enabled else ":"
        expected = f"src/d199/item19999.rs{separator}2: fn h18_target() {{}}"
        stats = {}
        for case, preview in (("h18_absent", ""), ("h18_target", expected)):
            record = search[case]
            ms = record["ms"]
            if (
                len(ms) != 11
                or any(not math.isfinite(t) or t <= 0 for t in ms)
                or median(ms) != record["median_ms"]
                or record["preview"].rstrip("\n") != preview
            ):
                raise ValueError("invalid timing series or inconsistent matches")
            stats[case] = {
                "min": min(ms),
                "median": median(ms),
                "max": max(ms),
                "samples": len(ms),
            }
        reports[run] = {
            "ms": stats,
            "tokens": tokens,
            "schemas_sha256": digest,
            "search_sha256": q.checksum(path / "search.json"),
        }
    if len(snapshots) != 1:
        raise ValueError("unmatched limit trees")
    passed = all(
        s["median"] < 100
        for key in ("after", "repeat-after")
        for s in reports[key]["ms"].values()
    )
    default = default_trace(root / "before-cli")
    if default_trace(root / "after-cli") != default:
        raise ValueError("default prompt, output or usage changed")
    return {
        "runs": reports,
        "snapshot": snapshots.pop(),
        "search_passed": passed,
        "default_replay": default,
    }


def score(rounds, resolved, prompts):
    # Every request costs a round even if it is interrupted. Never assign
    # zero tokens to an unanswered request with no measured usage.
    if not prompts or len(prompts) > rounds or not 0 <= resolved <= rounds:
        raise ValueError("invalid coverage")
    return {
        "requests": rounds,
        "resolved": resolved,
        "rounds_per_resolved": round(rounds / resolved, 6) if resolved else None,
        "median_prompt_tokens": median(prompts),
        "missing_usage": rounds - len(prompts),
    }


def criteria(a, b):
    # Test the 15% bound before rounding the displayed rates.
    return {
        "resolution": b["resolved"] >= a["resolved"],
        "rounds": bool(a["resolved"] and b["resolved"])
        and 100 * b["requests"] * a["resolved"] <= 85 * a["requests"] * b["resolved"],
        "prompt": b["median_prompt_tokens"] <= a["median_prompt_tokens"],
    }


def metrics(dest, mode, pairs):
    result = {}
    for i, arm in enumerate(("before", "after")):
        prompts = []
        for key in pairs["resolved_by_task"]:
            (path,) = (dest / "jobs" / key / mode / arm).glob("state/**/history.sqlite")
            with database(path) as db:
                prompts.extend(
                    json.loads(raw)["usage"]["prompt_tokens"]
                    for (raw,) in db.execute(
                        "select data from events where kind='reply' and branch='main' order by seq"
                    )
                )
        totals = pairs["totals"]
        result[arm] = score(totals["rounds"][i], totals["resolved"][i], prompts)
    return result


def report(root):
    out = root / "paired"
    gate = cohort.report(root, out)
    if (
        not gate["repo_tools"]
        or gate["close_turns"]
        or gate["edit_handles"]
        or set(gate["blocks"]) != {f"{t}-1" for t in cohort.FROZEN}
        or q.load(root / "plan-check.json") != q.load(out / "plan.json")
    ):
        raise ValueError("expected the planned H18 comparison")
    baseline = host(root)
    scores = {}
    for tier, modes in cohort.tasks.TIERS.items():
        name = f"{tier}-1"
        for mode in modes:
            pairs = gate["blocks"][name]["pairs"][f"{mode}-after"]
            scores[f"{tier}-{mode}"] = metrics(out / name, mode, pairs)
    local = scores["local-local"]
    required = criteria(local["before"], local["after"])
    required["h15"] = not gate["flag"]
    required["search"] = baseline["search_passed"]
    return {
        "passed": all(required.values()),
        "criteria": required,
        "scores": scores,
        "host": baseline,
        "gate": gate,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    result = report(args.root)
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
    raise SystemExit(int(not result["passed"]))
