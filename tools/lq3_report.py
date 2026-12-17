"""Audit LQ3 captures and compare case-level measurements in matched pairs."""

import argparse
import itertools
import json
import math
import statistics
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq3_inputs

LAYERS = range(3, 40, 4)
PHASES = ("question", "suffix", "open", "answer")


def phase(meta, pos):
    if pos < meta["q1"]:
        return "question"
    if pos < meta["tokens"] - 1:
        return "suffix"
    return "open" if pos == meta["tokens"] - 1 else "answer"


def validate(obs, meta, pos, layer):
    if (obs["case"], obs["pos"], obs["layer"]) != (meta["case"], pos, layer):
        raise ValueError("observation missing or out of order")
    ids = list(itertools.accumulate(obs["sel_delta"]))
    n = (pos + 1) // 4
    if (
        len(ids) != 512
        or ids[0] < 0
        or ids[-1] >= n
        or any(d <= 0 for d in obs["sel_delta"][1:])
    ):
        raise ValueError("invalid selection")
    selected = set(ids)
    ranks = {}
    cut = obs["cutoff"]
    if not (math.isfinite(cut) and cut >= 0 and 1 <= obs["ties"] <= n):
        raise ValueError("invalid cutoff")
    for b, r, score, hit in obs["blocks"]:
        if (
            not 1 <= r <= n
            or (b in selected) != hit
            or hit != (r <= 512)
            or not math.isfinite(score)
            or score < 0
            or (hit and score < cut)
            or (not hit and score > cut)
        ):
            raise ValueError("invalid block rank or score")
        ranks[b] = r
    coverage = []
    all_blocks = set()
    spans = meta["evidence"] + meta["decoys"] + meta["values"]
    for (a, b), m in zip(spans, obs["mass"], strict=True):
        blocks = range(a // 4, (b + 3) // 4)
        all_blocks.update(blocks)
        places = [ranks[i] for i in blocks]
        best = min(places)
        if len(m) != 16 or not all(0 <= x <= 1 for x in m) or (best > 512 and any(m)):
            raise ValueError("invalid host attention mass")
        coverage.append((best, max(places), sum(m) / 16, max(m)))
    if all_blocks != ranks.keys() or len(set(ranks.values())) != len(obs["blocks"]):
        raise ValueError("ambiguous tracked blocks")
    return coverage


def metrics(measures):
    n = len(measures)
    best, worst, mass, peak = zip(*measures, strict=True)
    misses = [r for r in best if r > 512]
    return {
        "n": n,
        "hit": sum(r <= 512 for r in best) / n,
        "full": sum(r <= 512 for r in worst) / n,
        "near": sum(512 < r <= 1024 for r in best),
        "mid": sum(1024 < r <= 2048 for r in best),
        "far": sum(r > 2048 for r in best),
        "median_miss": statistics.median(misses) if misses else None,
        "mass": statistics.mean(mass),
        "peak": max(peak),
    }


def audit(meta, answer, stream):
    steps = answer["steps"]
    if answer["case"] != meta["case"]:
        raise ValueError("wrong answer record")
    for i, (word, s) in enumerate(zip(meta["forced"], steps, strict=True)):
        if (
            s["want"] != word
            or s["pos"] != meta["tokens"] - 1 + i
            or not 1 <= s["rank"] <= 248320
            or not math.isfinite(s["logp"])
            or s["logp"] > 0
        ):
            raise ValueError("invalid prediction")
    accum = {k: [] for k in PHASES}
    seen = {k: set() for k in PHASES}
    values = {k: [] for k in PHASES}
    width = {k: [math.inf] * len(meta["values"]) for k in PHASES}
    layers = {l: [] for l in LAYERS}
    count = len(meta["evidence"])
    for pos in range(meta["q0"], meta["tokens"] + len(steps) - 1):
        stage = phase(meta, pos)
        for layer in LAYERS:
            obs = json.loads(next(stream))
            tracked = validate(obs, meta, pos, layer)
            spans = tracked[:count]
            answers = tracked[-len(meta["values"]) :]
            values[stage].extend(answers)
            # For each value, the lowest rank threshold under which one
            # layer at one position would have contained every touched block.
            for j, s in enumerate(answers):
                width[stage][j] = min(width[stage][j], s[1])
            accum[stage].extend(spans)
            seen[stage].update(j for j, s in enumerate(spans) if s[0] <= 512)
            if stage == "question":
                layers[layer].extend(spans)
    return {
        "id": meta["case"],
        "pair": meta["pair"],
        "kind": meta["kind"],
        "exact": meta["exact"],
        "logp": sum(s["logp"] for s in steps),
        "logp_per_token": statistics.mean(s["logp"] for s in steps),
        "first_p": math.exp(steps[0]["logp"]),
        "all_top": all(s["rank"] == 1 for s in steps),
        "spans": count,
        "values": len(meta["values"]),
        "value_stage": {
            k: {
                **metrics(v),
                "width": width[k],
                "full_seen": sum(x <= 512 for x in width[k]),
            }
            for k, v in values.items()
        },
        "stage": {k: {**metrics(v), "seen": len(seen[k])} for k, v in accum.items()},
        "question_layer_hit": [metrics(v)["hit"] for v in layers.values()],
    }


def report(data):
    for flag in (True, False):
        rows = [r for r in data if r["exact"] == flag]
        print(
            "success" if flag else "failure",
            len(rows),
            "spans",
            sum(r["spans"] for r in rows),
            "all gold tokens top1",
            sum(r["all_top"] for r in rows),
            "median first p",
            f"{statistics.median(r['first_p'] for r in rows):.5f}",
            "mean logp/token",
            f"{statistics.mean(r['logp_per_token'] for r in rows):.5f}",
        )
        for stage in PHASES:
            parts = [r["stage"][stage] for r in rows]
            print(
                stage,
                "seen",
                sum(x["seen"] for x in parts),
                "case means",
                *(
                    f"{k}={statistics.mean(x[k] for x in parts):.6g}"
                    for k in ("hit", "full", "mass")
                ),
                "miss counts",
                *(sum(x[k] for x in parts) for k in ("near", "mid", "far")),
            )
        for stage in PHASES:
            parts = [r["value_stage"][stage] for r in rows]
            print(
                stage,
                "value fully seen",
                sum(x["full_seen"] for x in parts),
                "/",
                sum(r["values"] for r in rows),
                *(
                    f"{k}={statistics.mean(x[k] for x in parts):.6g}"
                    for k in ("hit", "full", "mass")
                ),
            )
        print(
            "open complete values under fixed scores at 512, 1024, 2048",
            *(
                sum(x <= k for r in rows for x in r["value_stage"]["open"]["width"])
                for k in (512, 1024, 2048)
            ),
        )
        print(
            "question layer hit",
            *(
                f"{statistics.mean(r['question_layer_hit'][i] for r in rows):.4f}"
                for i in range(10)
            ),
        )
    pairs = []
    for i in range(1, 25):
        a, b = sorted([r for r in data if r["pair"] == i], key=lambda r: not r["exact"])
        if (
            not a["exact"]
            or b["exact"]
            or a["kind"] != b["kind"]
            or a["id"][:-2] != b["id"][:-2]
        ):
            raise ValueError("wrong pairing")
        pairs.append((a, b))
    for stage in PHASES:
        for metric in ("hit", "full", "mass"):
            diff = [
                a["stage"][stage][metric] - b["stage"][stage][metric] for a, b in pairs
            ]
            print(
                stage,
                metric,
                "higher/equal/lower",
                sum(d > 0 for d in diff),
                diff.count(0),
                sum(d < 0 for d in diff),
                "median delta",
                f"{statistics.median(diff):.6g}",
            )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("manifest", type=Path)
    p.add_argument("gold", type=Path)
    p.add_argument("cases", type=Path)
    args = p.parse_args()
    matches, outcomes = lq3_inputs.matched()
    manifest = json.loads(args.manifest.read_bytes())
    answers = [json.loads(line) for line in args.gold.read_bytes().splitlines()]
    if len(manifest) != len(matches) or set(matches) != {m["case"] for m in manifest}:
        raise ValueError("incomplete sample")
    rows = []
    stream = iter(sys.stdin.buffer)
    for m, a in zip(manifest, answers, strict=True):
        if matches[m["case"]] != m["pair"] or outcomes[m["case"]] != m["exact"]:
            raise ValueError("unexpected label")
        rows.append(audit(m, a, stream))
    if next(stream, None) is not None:
        raise ValueError("extra observations")
    report(rows)
    with args.cases.open("x") as f:
        for r in rows:
            print(json.dumps(r, separators=(",", ":")), file=f)


if __name__ == "__main__":
    main()
