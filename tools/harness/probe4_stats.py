"""Nearest-rank quantiles and case-cluster resampling."""

import math
import random
from collections import defaultdict
from statistics import mean


def rank(values, pct):
    return sorted(values)[math.ceil(len(values) * pct / 100) - 1]


def paired(diffs):
    """Resample whole cases. Repetitions within a case remain together."""
    if len(diffs) < 5:
        return None
    samples = list(diffs.values())
    rng = random.Random(11)
    vals = [
        mean(x for cluster in rng.choices(samples, k=len(samples)) for x in cluster)
        for _ in range(2000)
    ]
    return [round(rank(vals, p), 3) for p in (2.5, 97.5)]


def compare_turns(groups):
    comparisons = {}
    for b in (1, 2):
        for left, right in (
            ("after", "during"),
            ("base_check", "during"),
            ("off_check", "during"),
            ("single", "shared"),
        ):
            pairs = defaultdict(list)
            earlier = {r["rep"]: r for r in groups[b, left] if not r["warmup"]}
            for r in groups[b, right]:
                if r["rep"] in earlier:
                    prev = earlier[r["rep"]]
                    pairs[r["case"]].append(
                        (
                            (prev["end_ns"] - prev["turn_start_ns"])
                            - (r["end_ns"] - r["turn_start_ns"])
                        )
                        / 1e6
                    )
            if sum(map(len, pairs.values())) == 100:
                comparisons[f"{b}/{left} minus {right}"] = {
                    "mean_turn_ms": mean(x for v in pairs.values() for x in v),
                    "case_bootstrap_95_ms": paired(pairs),
                }
    return comparisons
