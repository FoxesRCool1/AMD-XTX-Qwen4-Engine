"""Pair H15 task results by identity and cold endpoint results by prompt and seed."""

import argparse
import itertools
import json
import math
from collections import defaultdict
from pathlib import Path
from statistics import median

METRICS = (
    "resolved",
    "complete",
    "rounds",
    "tools",
    "failed",
    "generated",
    "fresh",
    "wall_s",
)


def sign(wins, losses):
    """Two-sided exact binomial sign test, conditional on discordance."""
    n = wins + losses
    return min(
        1.0, 2 * sum(math.comb(n, k) for k in range(min(wins, losses) + 1)) / 2**n
    )


def ratios(left, right):
    if (
        len(left) != 5
        or len(right) != 5
        or not all(math.isfinite(x) and x > 0 for x in [*left, *right])
    ):
        raise ValueError("need five positive timings per arm")
    return [math.log(b / a) for a, b in zip(left, right, strict=True)]


def noise(calibration):
    if len(calibration) != 4:
        raise ValueError("need four independent calibration runs")
    values = sorted(
        abs(x) for a, b in itertools.combinations(calibration, 2) for x in ratios(a, b)
    )
    return values[math.ceil(0.95 * len(values)) - 1]


def timing(left, right, band, latency=False):
    delta = ratios(left, right)
    adverse = [i + 1 for i, d in enumerate(delta) if (d if latency else -d) > band]
    return {
        "paired_pct": [round(100 * math.expm1(d), 4) for d in delta],
        "median_pct": round(100 * math.expm1(median(delta)), 4),
        "adverse_seeds": adverse,
        "flag": len(adverse) >= 3,
    }


def interval(groups):
    """Percentile interval on mean paired change, resampling whole groups."""
    k = len(groups)
    if k < 2:
        return None
    if k > 4:
        raise ValueError("unexpected number of development repositories")
    totals = [(sum(vals), len(vals)) for vals in groups.values()]
    samples = sorted(
        sum(s for s, _ in draw) / sum(n for _, n in draw)
        for draw in itertools.product(totals, repeat=k)
    )
    return [round(samples[math.ceil(p * len(samples)) - 1], 6) for p in (0.025, 0.975)]


def agents(pairs):
    """Exactly one pair per distinct task in a single tier, mode and repetition."""
    seen, changes, outcomes = set(), [], {}
    totals = {m: [0, 0] for m in METRICS}
    clusters = {m: defaultdict(list) for m in METRICS}
    wins = losses = 0
    for a, b in pairs:
        key = a["key"]
        if key in seen or any(a[k] != b[k] for k in ("key", "group", "mode", "seed")):
            raise ValueError("duplicate or unmatched task")
        seen.add(key)
        for i, row in enumerate((a, b)):
            if any(type(row[k]) is not bool for k in ("resolved", "complete", "valid")):
                raise ValueError("expected boolean verdicts")
            if row["failed"] > row["tools"] or (row["resolved"] and not row["valid"]):
                raise ValueError("inconsistent evidence")
            for m in METRICS:
                v = row[m]
                if not math.isfinite(v) or v < 0:
                    raise ValueError("invalid metric")
                totals[m][i] += v
        wins += b["resolved"] and not a["resolved"]
        losses += a["resolved"] and not b["resolved"]
        outcomes[key] = [a["resolved"], b["resolved"]]
        for m in METRICS:
            clusters[m][a["group"]].append(b[m] - a[m])
        mismatch = sorted(
            k for k in a.keys() | b.keys() if k != "wall_s" and a[k] != b[k]
        )
        if mismatch:
            changes.append({"key": key, "fields": mismatch})
    if not seen:
        raise ValueError("empty comparison")
    p = sign(wins, losses)
    fails, tools = totals["failed"], totals["tools"]
    # A resolved file can still hide a costly, unreliable tool loop.
    worse = fails[1] > fails[0] and fails[1] * max(1, tools[0]) > fails[0] * max(
        1, tools[1]
    )
    return {
        "tasks": len(seen),
        "groups": len(clusters["resolved"]),
        "totals": {k: [round(x, 6) for x in v] for k, v in totals.items()},
        "mean_change_95": {k: interval(g) for k, g in clusters.items()},
        "wins": wins,
        "losses": losses,
        "sign_p": p,
        "resolved_by_task": outcomes,
        "changed": changes,
        "flag": worse or (losses > wins and p <= 0.05),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="action", required=True)
    for name in ("speed", "agent"):
        sub = modes.add_parser(name)
        sub.add_argument("root", type=Path)
        sub.add_argument("out", type=Path)
    sub = modes.add_parser("timing")
    sub.add_argument("before", type=Path)
    sub.add_argument("after", type=Path)
    sub.add_argument("--calibration", type=Path, nargs=4, required=True)
    args = parser.parse_args()
    if args.action == "agent":
        import cohort

        result = cohort.report(args.root, args.out)
    else:
        import gate_speed

        if args.action == "timing":
            result = gate_speed.compare(args.before, args.after, args.calibration)
        else:
            result = gate_speed.report(args.root, args.out)
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
    return int(result["flag"])


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, KeyError, TypeError, ValueError, IndexError) as error:
        argparse.ArgumentParser(prog="gate.py").error(
            f"incomparable observations ({error})"
        )
