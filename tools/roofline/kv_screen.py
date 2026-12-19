"""Summarize the two screening blocks separately from operational checks."""

from collections import defaultdict
from statistics import median

from kv_metrics import target
from kv_pairs import ARMS, WORK, stats


def groups(rows):
    runs = defaultdict(dict)
    for r in rows:
        key = r["work"], int(r["effective"])
        pair = int(r["pair"])
        if pair in runs[key]:
            raise ValueError("duplicate key")
        runs[key][pair] = r
    return runs


def summary(rows):
    runs = groups(rows)
    result = {}
    for work in WORK:
        a, b = (runs[work, arm] for arm in ARMS)
        if not a and not b:
            continue
        if a.keys() != b.keys() or sorted(a) != list(range(1, len(a) + 1)):
            raise ValueError(f"{work} incomplete pairs")
        view = {}
        for arm, values in zip(ARMS, (a, b), strict=True):
            timings = [int(r["ns"]) for r in values.values()]
            rates = [
                target(int(r["ns"]), int(r["prefill_ns"]))["rate_gt"]
                for r in values.values()
            ]
            view[str(arm)] = {
                "n": len(timings),
                "median_ns": median(timings),
                "min_ns": min(timings),
                "max_ns": max(timings),
                "strictly_under_60": sum(t < 60 * 10**9 for t in timings),
                "median_required_rate_gt": median(rates) if None not in rates else None,
                "min_free_mib": min(float(r["min_free_mib"]) for r in values.values()),
                "min_ram_mib": min(float(r["min_ram_mib"]) for r in values.values()),
                "max_cancel_ms": max(float(r["cancel_ms"]) for r in values.values()),
            }
        for start in range(1, len(a) + 1, 5):
            block = range(start, min(start + 5, len(a) + 1))
            view[f"block_{1 + start // 5}"] = {
                field: stats(*[[int(v[i][field]) for i in block] for v in (a, b)])
                for field in ("ns", "prefill_ns")
            }
        for field in (
            "cancel_ms",
            "later_ms_per_token",
            "handoff_ns",
            "min_free_mib",
            "load_s",
        ):
            view[field] = stats(
                *[[float(v[i][field]) for i in sorted(v)] for v in (a, b)]
            )
        result[work] = view
    return result


def selection(manifest, rows, screen, *, operational=None):
    """Record the selected arm only after checking a complete campaign."""
    if operational not in (None, "PASS", "REJECTED"):
        raise ValueError("invalid operational verdict")
    if (
        len(manifest["run_ids"]) != len(rows)
        or not screen["partial"]
        and len(rows) not in (20, 40)
    ):
        raise ValueError("run count mismatch")
    passed = not screen["partial"] and all(
        screen["workloads"][w]["favors_440"] for w in WORK
    )
    if screen["partial"]:
        reason = "Incomplete screening block"
    elif not passed and len(rows) == 20:
        reason = "First block inconclusive. Repeat with reversed starting order."
    elif operational is None:
        reason = "Pending operational review"
    elif not passed:
        reason = "The combined paired results did not meet both screening thresholds."
    elif operational == "REJECTED":
        reason = "440 failed operational review."
    else:
        reason = "440 met both paired thresholds and passed operational review."
    chosen = None
    if operational and not screen["partial"] and (passed or len(rows) == 40):
        chosen = 440 if passed and operational == "PASS" else 280
    return {
        **manifest,
        "decision": "BLOCKED" if chosen is None else "PASS",
        "effective_pages": chosen,
        "rejected": [p for p in ARMS if p != chosen] if chosen else [],
        "rule": "Median B-A < -max(MAD(A), MAD(B)), >=80% wins per workload, plus operational review. One reverse block if inconclusive.",
        "reason": reason,
        "selected_runs": [
            r for r in manifest["run_ids"] if r.endswith(f"-pinned{chosen}")
        ],
    }
