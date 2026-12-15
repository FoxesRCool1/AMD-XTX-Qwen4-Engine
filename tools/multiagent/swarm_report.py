"""Summarize SWARM traces without copying prompts or replies. Rows are one trial each."""

import argparse
import itertools
import json
from pathlib import Path
from statistics import median

from swarm_http import p95


def fingerprint(path):
    """Compare rendered requests and replies in plan order, ignoring arrival order."""
    with path.open() as f:
        rows = [json.loads(line) for line in f]
    if not rows or rows[-1].get("kind") != "summary" or not rows[-1].get("passed"):
        raise ValueError(f"{path.name} is incomplete or failed")
    (plan,) = [row for row in rows if row.get("kind") == "plan"]
    expected = [(i, role) for i, wave in enumerate(plan["waves"]) for role in wave]
    requests = [row for row in rows if row.get("kind") == "request"]
    if not expected or expected != [(r["wave"], r["agent"]) for r in requests]:
        raise ValueError(f"{path.name} deviates from its plan")
    return [
        (
            r["wave"],
            r["agent"],
            r["input_sha256"],
            r["response_sha256"],
            r["timings"]["predicted_n"],
        )
        for r in requests
    ]


def summarize(path):
    with path.open() as f:
        rows = [json.loads(line) for line in f]
    complete = bool(rows and rows[-1].get("kind") == "summary")
    summary = rows[-1] if complete else {}
    requests = [r for r in rows if "timings" in r]
    t = [r["timings"] for r in requests]
    events = [e for x in t for e in x["cache_events"]]
    result = {
        "trace": path.name,
        "complete": complete,
        "passed": complete and summary.get("passed", summary.get("verified")),
        "requests": len(t),
        "prompt_n": sum(x["prompt_n"] for x in t),
        "predicted_n": sum(x["predicted_n"] for x in t),
        "queue_max_ms": max((x["queue_ms"] for x in t), default=None),
        "p95_ttft_ms": p95([x["ttft_ms"] for x in t]),
        "p95_first_payload_ms": p95(
            [
                x["first_payload_ms"]
                for x in requests
                if x.get("first_payload_ms") is not None
            ]
        ),
        "p95_first_visible_ms": p95(
            [
                x["first_visible_ms"]
                for x in requests
                if x.get("first_visible_ms") is not None
            ]
        ),
        "max_p95_delta_gap_ms": max(
            (
                x["p95_delta_gap_ms"]
                for x in requests
                if x.get("p95_delta_gap_ms") is not None
            ),
            default=None,
        ),
        "pair_rounds": sum(x["pair_rounds"] for x in t) // 2
        if t and all("pair_rounds" in x for x in t)
        else None,
        "copy_bytes": sum(x.get("swarm", {}).get("copy_bytes", 0) for x in t)
        if t and all("swarm" in x for x in t)
        else None,
        "evictions": [e["reason"] for e in events if e["kind"] == "evict"],
        "restores": [e["reused"] for e in events if e["kind"] == "restore"],
        "cache_peak": max((x["cache_memory"]["peak_bytes"] for x in t), default=None),
    }
    for k in (
        "arm",
        "first_change_s",
        "green_s",
        "reviewed_s",
        "parent_extra_read",
        "p95_return_ms",
        "cold_inclusive_s",
        "parent_complete_misses",
        "consumed_branches",
    ):
        if k in summary:
            result[k] = summary[k]
    return result


def paired(a, b):
    """Median paired shift, exact percentile bootstrap for a small 5-pair screen."""
    if len(a) != len(b) or len(a) != 5:
        raise ValueError("the screen requires five complete pairs")
    diffs = [round(1000 * (y - x), 3) for x, y in zip(a, b, strict=True)]
    boot = sorted(median(v) for v in itertools.product(diffs, repeat=5))
    return {
        "delta_ms": diffs,
        "median_ms": median(diffs),
        "bootstrap_95_ms": [boot[int(0.025 * len(boot))], boot[int(0.975 * len(boot))]],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", type=Path, nargs="+")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument(
        "--compare",
        action="store_true",
        help="require matching replay inputs and responses",
    )
    modes.add_argument(
        "--screen", action="store_true", help="five ordered, verified traces per arm"
    )
    args = parser.parse_args()
    traces = [summarize(path) for path in args.paths]
    for trace in traces:
        print(json.dumps(trace))
    if args.compare:
        if len(args.paths) < 2:
            parser.error("--compare needs a control and at least one candidate")
        control = fingerprint(args.paths[0])
        for path in args.paths[1:]:
            if fingerprint(path) != control:
                raise SystemExit(f"{path.name} differs from {args.paths[0].name}")
        print(json.dumps({"matched_requests": len(control), "traces": len(traces)}))
    if args.screen:
        if not all(t.get("passed") for t in traces):
            raise SystemExit("incomplete or failed screen")
        for field in ("green_s", "reviewed_s"):
            groups = {
                k: [t[field] for t in traces if t["arm"] == k]
                for k in ("solo", "serial", "pair", "hints")
            }
            if any(len(groups[k]) != 5 for k in ("serial", "pair", "hints")) or len(
                groups["solo"]
            ) not in (0, 5):
                raise SystemExit("need five matched trials of B–D and optionally A")
            for a, b in (
                ("serial", "pair"),
                ("pair", "hints"),
                ("serial", "hints"),
                ("solo", "hints"),
            ):
                if not groups[a]:
                    continue
                print(
                    json.dumps(
                        dict(
                            metric=field,
                            control=a,
                            trial=b,
                            control_median=median(groups[a]),
                            trial_median=median(groups[b]),
                            **paired(groups[a], groups[b]),
                        )
                    )
                )
