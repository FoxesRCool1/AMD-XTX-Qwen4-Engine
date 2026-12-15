"""Diagnose paired XTX endpoint runs. The cold release gate remains compare-xtx.py."""

import argparse
import json
import math
import runpy
from pathlib import Path
from statistics import median

gate = runpy.run_path(str(Path(__file__).resolve().parents[1] / "compare-xtx.py"))
require = gate["require"]


def pair(before, after):
    """Compare equal amounts of speculative work, in microseconds per round."""
    label = f"{before['prompt']} seed {before['seed']}"
    for key in ("cache_n", "draft_n", "draft_n_accepted", "draft_n_short_miss"):
        require(before[key] == after[key], f"{label} differs in {key}")
    a, b = before["timings"], after["timings"]
    require(a["rounds"] == b["rounds"] > 0, f"{label} differs in rounds")
    delta = {}
    for key in ("round", "draft_wait", "trunk_wait"):
        delta[key] = b["host_us"][key] - a["host_us"][key]
        require(math.isfinite(delta[key]), f"{label} invalid {key}")
    delta["remaining"] = delta["round"] - delta["draft_wait"] - delta["trunk_wait"]
    return dict(
        seed=before["seed"],
        rounds=a["rounds"],
        reference=before["tok_s"],
        candidate=after["tok_s"],
        change_pct=100 * (after["tok_s"] / before["tok_s"] - 1),
        delta_us=delta,
    )


def compare(reference, candidate, warm):
    filename = "warm.jsonl" if warm else "cold.jsonl"
    left, right = [gate["read"](d / filename, warm=warm) for d in (reference, candidate)]
    gate["matched"](*left, *right)
    groups = {}
    for a, b in zip(left[1], right[1], strict=True):
        row = pair(a, b)
        # Each warm pass starts with a cold cache fill for every workload.
        if not warm or a["cache_n"]:
            groups.setdefault(a["prompt"], []).append(row)
    report = {}
    for name, rows in groups.items():
        def medians(metric):
            return [
                median(r[metric] for r in run if r["prompt"] == name and bool(r["cache_n"]) == warm)
                for _, run in (left, right)
            ]

        ref, cand = medians("tok_s")
        report[name] = dict(
            median_tok_s=[ref, cand],
            median_ttft_ms=medians("ttft_ms"),
            median_change_pct=100 * (cand / ref - 1),
            paired_median_pct=median(r["change_pct"] for r in rows),
            seeds=rows,
        )
        if not warm:
            report[name]["median_prefill_tok_s"] = medians("prompt_tps")
    return report


def diagnose(reference, candidate):
    clients = []
    for path in (reference, candidate):
        _, client = (path / "build").read_text().splitlines()
        clients.append(client.split()[0])
        require(not (path / "diagnostic.log").read_bytes(), f"GPU errors in {path}")
    require(clients[0] == clients[1], "benchmark clients differ")
    require(
        (reference / "probe.json").read_bytes() == (candidate / "probe.json").read_bytes(),
        "endpoint probes differ",
    )
    return dict(cold=compare(reference, candidate, False), cached=compare(reference, candidate, True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(diagnose(args.reference, args.candidate), indent=2, allow_nan=False))
    except (OSError, ValueError, KeyError, TypeError) as err:
        parser.error(str(err))
