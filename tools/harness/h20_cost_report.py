"""Summarize paired long generations without inferring an exact trigger or a speedup."""
from collections import defaultdict
import json
import sys

from h20_matrix import percentiles


def report(rows):
    pairs = defaultdict(list)
    for row in rows:
        pairs[row["arm"], row["revision"], row["seed"], row["pair"]].append(row)
    results, issues = [], []
    main_hashes, side_hashes = set(), set()
    metrics = defaultdict(lambda: defaultdict(list))
    for (arm, revision, seed, pair), group in sorted(pairs.items()):
        key = f"{arm}/{revision}/{seed}/{pair}"
        if len(group) != 2 or sum(r["target"] == 0 for r in group) != 1:
            issues.append([key, "incomplete or duplicate pair"])
            continue
        solo, load = sorted(group, key=lambda x: x["target"])
        side = load["side"]
        if (any(r["errors"] or not r["valid_output"] or r["count"] != 10000
                or r["prompt"] != 131072 or not r["content_sha256"] for r in group)
                or side.get("count") != 200 or not side.get("content_sha256")
                or solo["content_sha256"] != load["content_sha256"]):
            issues.append([key, "length, output or generation failure"])
            continue
        main_hashes.add(load["content_sha256"])
        side_hashes.add(side["content_sha256"])
        if side["observed"] != load["target"]:
            issues.append([key, "observed trigger differs from requested count"])
        sample = dict(solo_ms=solo["elapsed_ms"], with_side_ms=load["elapsed_ms"],
                      added_ms=load["elapsed_ms"]-solo["elapsed_ms"],
                      max_main_pause_ms=load["max_pause_ms"], side_visible_ms=side["visible_ms"],
                      side_ms=side["elapsed_ms"], solo_tps=10000000/solo["elapsed_ms"],
                      with_side_tps=10000000/load["elapsed_ms"], side_tps=200000/side["elapsed_ms"],
                      peak_delta_mib=(load["vram_peak"]-solo["vram_peak"])/2**20)
        if arm == "dynamic":
            if sample["added_ms"] >= 700:
                issues.append([key, "extra Main time >= 700 ms"])
            if sample["peak_delta_mib"] >= 300:
                issues.append([key, "peak delta >= 300 MiB"])
        for field, value in sample.items():
            metrics[f"{arm}/{revision}"][field].append(value)
        results.append(dict(key=key, target=load["target"], observed=side["observed"], **sample))
    if len(main_hashes) != 1 or len(side_hashes) != 1:
        issues.append(["comparison", "missing or different output hashes"])
    return dict(pairs=results, issues=issues, main_hashes=sorted(main_hashes),
                side_hashes=sorted(side_hashes),
                distributions={k: {name: percentiles(vals) for name, vals in group.items()}
                               for k, group in metrics.items()})


if __name__ == "__main__":
    print(json.dumps(report(map(json.loads, sys.stdin)), indent=2))
