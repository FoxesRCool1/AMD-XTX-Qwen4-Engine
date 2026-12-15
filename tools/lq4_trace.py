"""LQ4. Join LQ3 captures on position and layer, preserving canonical LQ1 grades."""

import argparse
import itertools
import json
import math
import statistics
import sys
from collections import Counter
from pathlib import Path

from compression import zstd

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq3_report
import lq_report
from lq2_cases import FROZEN, ROOT, suite

TRACE = ROOT / "bench/results/lq3-xtx-20261213"
ARCHIVE = "dev-2-80000-"
ROUNDED = "8e5b34267713e2d6d866e14cb47987229cc3c93c1dfa0318b23dc426b28c6f32"


def rows():
    raw = (FROZEN / "dev.json").read_bytes()
    plan = json.loads(raw)

    def read(path):
        header, data = lq_report.check_run(path, plan, suite.sha(raw))
        cfg = header["meta"]["engine"]
        if (
            cfg["kv"],
            cfg["prefill_format"],
            cfg["prefill_chunk_tokens"],
            cfg["spec_depth"],
        ) != ("q8_0", "f16", 2048, 2):
            raise ValueError("unexpected configuration")
        return data

    a, b = read(TRACE / "original.jsonl"), read(TRACE / "rounded.jsonl")
    for run, repeat in (
        (a, FROZEN / "first.jsonl"),
        (a, FROZEN / "second.jsonl"),
        (b, TRACE / "repeat.jsonl"),
    ):
        if any(
            lq_report.signature(x) != lq_report.signature(y)
            for x, y in zip(run, read(repeat), strict=True)
        ):
            raise ValueError("free generation changed between runs")
    tasks = {
        r["case"]: t
        for group in plan["archives"]
        for r, t in zip(group["cases"], suite.cases(group["seed"]), strict=True)
    }
    return {
        x["case"]: (x, y, tasks[x["case"]])
        for x, y in zip(a, b, strict=True)
        if not x["replay"]
    }


def reason(row, task):
    if row["exact"]:
        return "exact"
    if row["empty"]:
        return "abstain"
    if not row["valid"]:
        return "schema"
    if task.tag == "absent":
        got = json.loads(row["text"])
        return (
            "decoy"
            if any(f'"{v}"' in d for v in got for d in task.distractors)
            else "unsupported"
        )
    return "wrong-set"


def free(pairs):
    losses = Counter()
    print("80K regressions, original and revised outputs and matching decoys")
    for name, (a, b, task) in pairs.items():
        if a["exact"] and not b["exact"]:
            why = reason(b, task)
            losses[why] += 1
            if name.startswith(ARCHIVE):
                print(
                    name,
                    why,
                    a["text"],
                    "->",
                    b["text"],
                    *(task.distractors if why == "decoy" else ()),
                )
    print("All 200, losses by type", dict(losses))
    for k in ("all", ARCHIVE):
        group = [
            (a, b, t)
            for name, (a, b, t) in pairs.items()
            if k == "all" or name.startswith(k)
        ]
        for label, i in (("original", 0), ("rounded", 1)):
            print(k, label, dict(Counter(reason(r[i], r[2]) for r in group)))


def delta(x, y, meta, pos, layer):
    for obs in (x, y):
        lq3_report.validate(obs, meta, pos, layer)

    def ids(row):
        return set(itertools.accumulate(row["sel_delta"]))

    n = len(ids(x) - ids(y))

    def blocks(row):
        return {b: (r, s, hit) for b, r, s, hit in row["blocks"]}

    a, b = blocks(x), blocks(y)
    if a.keys() != b.keys():
        raise ValueError("different evidence")
    largest = max(
        (
            abs(u - v)
            for left, right in zip(x["mass"], y["mass"], strict=True)
            for u, v in zip(left, right, strict=True)
        ),
        default=0.0,
    )
    return Counter(
        rows=1,
        selected_changed=int(n > 0),
        replaced=n,
        changes_without_cutoff_ties=int(n > 0 and x["ties"] == y["ties"] == 1),
        ties_a=int(x["ties"] > 1),
        ties_b=int(y["ties"] > 1),
        cutoff=int(x["cutoff"] != y["cutoff"]),
        scores=int(any(a[k][1] != b[k][1] for k in a)),
        ranks=sum(a[k][0] != b[k][0] for k in a),
        hits=sum(a[k][2] != b[k][2] for k in a),
        tracked=len(a),
        mass=int(largest > 0),
        mass_gt_0_0001=int(largest > 1e-4),
    )


def reduce_trace(raw_a, raw_b, out):
    for m in json.loads((TRACE / "manifest.json").read_bytes()):
        for pos in range(m["q0"], m["tokens"] + len(m["forced"]) - 1):
            for layer in lq3_report.LAYERS:
                a, b = (json.loads(next(stream)) for stream in (raw_a, raw_b))
                record = delta(a, b, m, pos, layer)
                print(
                    json.dumps([m["case"], pos, layer, record], separators=(",", ":")),
                    file=out,
                )
    if any(next(stream, None) is not None for stream in (raw_a, raw_b)):
        raise ValueError("unexpected extra rows")


def join(changes, pairs):
    plan = json.loads((TRACE / "manifest.json").read_bytes())
    totals = {l: Counter() for l in lq3_report.LAYERS}
    opening = Counter()
    gold = Counter()
    groups = {"gain": [], "loss": [], "unchanged": []}

    def read(name):
        return [json.loads(line) for line in (TRACE / name).read_bytes().splitlines()]

    for m, old, new in zip(
        plan, read("gold.jsonl"), read("rounded-gold.jsonl"), strict=True
    ):
        name = m["case"]
        x, y, _ = pairs[name]
        if (old["case"], new["case"], m["ids"]) != (name, name, x["ids"]):
            raise ValueError("case or ID mismatch")
        for i, (want, a, b) in enumerate(
            zip(m["forced"], old["steps"], new["steps"], strict=True)
        ):
            for step in (a, b):
                if (
                    (step["pos"], step["want"]) != (m["tokens"] - 1 + i, want)
                    or not math.isfinite(step["logp"])
                    or step["logp"] > 0
                ):
                    raise ValueError("different forced path")
            stats = Counter(
                n=1,
                top_change=int(a["top"] != b["top"]),
                rank_better=int(a["rank"] > b["rank"]),
                rank_worse=int(a["rank"] < b["rank"]),
                gain=int(a["rank"] != 1 and b["rank"] == 1),
                loss=int(a["rank"] == 1 and b["rank"] != 1),
            )
            gold.update(stats)
            if i == 0:
                opening.update(stats)
                opening[
                    "grade_with_flip" if stats["top_change"] else "grade_without_flip"
                ] += int(x["exact"] != y["exact"])
        last = Counter()
        for pos in range(m["q0"], m["tokens"] + len(m["forced"]) - 1):
            for l, counts in totals.items():
                case, t, layer, record = json.loads(next(changes))
                if (case, t, layer) != (name, pos, l) or record["rows"] != 1:
                    raise ValueError("unmatched trace positions")
                counts.update(record)
                if pos == m["tokens"] - 1:
                    last.update(record)
        label = (
            "unchanged"
            if x["exact"] == y["exact"]
            else ("gain" if y["exact"] else "loss")
        )
        groups[label].append(last["replaced"])
        if name.startswith(ARCHIVE) and x["exact"] != y["exact"]:
            print(name, "opener top, rank, p")
            for step in (old["steps"][0], new["steps"][0]):
                print(step["top"], step["rank"], round(math.exp(step["logp"]), 6))
            for filename in ("cases.jsonl", "rounded-cases.jsonl"):
                case = next(z for z in read(filename) if z["id"] == name)
                v = case["value_stage"]
                print(
                    "full value best ranks question/open",
                    v["question"]["width"],
                    v["open"]["width"],
                )
    if next(changes, None) is not None:
        raise ValueError("unexpected extra rows")
    print("Canonical predictions", dict(gold))
    print("First token", dict(opening))
    print("Final prompt position across all layers, n, min/median/max replaced blocks")
    for label, counts in groups.items():
        print(label, len(counts), min(counts), statistics.median(counts), max(counts))
    print("layer", *totals[3].keys())
    for layer, count in totals.items():
        print(layer, *count.values())
    print("all", *(sum(x[k] for x in totals.values()) for k in totals[3]))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("changes", type=Path)
    cli.add_argument(
        "--reduce",
        type=Path,
        help="create a new delta archive from the paired captures",
    )
    args = cli.parse_args()
    if args.reduce:
        if suite.sha(args.reduce.read_bytes()) != ROUNDED:
            raise ValueError("unexpected rounded observations")
        with (
            zstd.open(TRACE / "observations.jsonl.zst") as a,
            zstd.open(args.reduce) as b,
            zstd.open(args.changes, "xt", encoding="utf-8") as file,
        ):
            reduce_trace(a, b, file)
    pairs = rows()
    free(pairs)
    with zstd.open(args.changes) as records:
        join(records, pairs)
