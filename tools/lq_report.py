"""Audit LQ1 result files and compare paired answers, without a model or GPU."""

import argparse
import json
import re
import sys
from pathlib import Path
from statistics import median

sys.path.insert(0, str(Path(__file__).resolve().parent))
import long_quality as bench
import lq_cases as suite


def check_run(path, plan, digest):
    """Reject a partial run, reordered cases, altered hashes, or stale grades."""
    with path.open(encoding="utf-8") as file:
        header = json.loads(next(file))
        rows = [json.loads(line) for line in file]
    if header["manifest"] != digest:
        raise ValueError(f"{path}: different manifest")
    schedule = []
    for group in plan["archives"]:
        for i, entry in enumerate(group["cases"]):
            schedule.append((entry, False))
            if i == 0:
                schedule.append((entry, True))
    for (entry, replay), r in zip(schedule, rows, strict=True):
        expected = suite.grade(r["text"], r["stop"], entry["answers"], r["calls"])
        if (
            any(r[k] != entry[k] for k in ("case", "kind", "ids"))
            or r["replay"] is not replay
            or (replay and r["cache_n"] <= 0)
            or r["cache_n"] + r["prompt_n"] != entry["tokens"]
            or any(r[k] != v for k, v in expected.items())
        ):
            raise ValueError(f"{path}: invalid row at {entry['case']}")
    return header, rows


def signature(x):
    return x["text"], x["stop"], x["calls"], x["reasoning"]


def metrics(rows):
    exact = sum(x["exact"] for x in rows)
    valid = sum(x["valid"] for x in rows)
    empty = sum(x["empty"] for x in rows)
    hit = sum(x["hits"] for x in rows)
    extra = sum(x["extra"] for x in rows)
    total = sum(x["total"] for x in rows)
    precision = f"{hit / (hit + extra):.1%}" if hit + extra else "n/a"
    recall = f"{hit / total:.1%}" if total else "n/a"
    return (
        f"{exact}/{len(rows)} exact | {valid} valid | {empty} [] | "
        f"{hit}/{total} hits | {extra} extra | {precision} precision | {recall} recall"
    )


def summarize(header, rows, plan):
    ordinary = [x for x in rows if not x["replay"]]
    repeats = [x for x in rows if x["replay"]]
    by_case = {x["case"]: x for x in ordinary}
    if len(by_case) != len(ordinary):
        raise ValueError("duplicate case")
    print("build", header["label"], "split", plan["split"])
    print("overall", metrics(ordinary))
    positive = [x for x in ordinary if x["total"]]
    print("positive", metrics(positive))
    for kind in sorted({x["kind"] for x in ordinary}):
        print(kind, metrics([x for x in ordinary if x["kind"] == kind]))
    for group in plan["archives"]:
        part = [by_case[x["case"]] for x in group["cases"]]
        counts = [x["tokens"] for x in group["cases"]]
        print(group["archive"], min(counts), max(counts), metrics(part))
        print("  single", metrics([x for x in part if x["kind"] == "single"]))
        print(
            "  first TTFT ms",
            round(part[0]["ttft_ms"], 2),
            "first cached",
            part[0]["cache_n"],
            "subsequent median TTFT ms",
            round(median(x["ttft_ms"] for x in part[1:]), 2),
            "subsequent cache range",
            min(x["cache_n"] for x in part[1:]),
            max(x["cache_n"] for x in part[1:]),
        )
    same = sum(signature(r) == signature(by_case[r["case"]]) for r in repeats)
    print(
        "identical cache repeats",
        same,
        "of",
        len(repeats),
        "cached",
        [r["cache_n"] for r in repeats],
    )
    print(
        "caps",
        sum(x["stop"] == "length" for x in ordinary),
        "other invalid",
        sum(not x["valid"] and x["stop"] != "length" for x in ordinary),
    )
    print(
        "ordinary ms",
        round(sum(x["ms"] for x in ordinary), 2),
        "generated",
        sum(x["predicted_n"] for x in ordinary),
    )
    # Diagnostic only. Neither quoted values nor a number in prose passes the output contract.
    target = {e["case"]: e["answers"] for g in plan["archives"] for e in g["cases"]}
    invalid = [r for r in ordinary if not r["valid"]]
    embedded = [
        r
        for r in invalid
        if len(target[r["case"]]) == 1
        and re.findall(r"(?<![0-9])[0-9]{5}(?![0-9])", r["text"]) == target[r["case"]]
    ]
    print(
        "malformed with only the expected five-digit result",
        len(embedded),
        "of",
        len(invalid),
    )
    print("of which two-hop", sum(r["kind"] == "hop" for r in embedded))
    promoted = [r["slot_promotions"] for r in rows if "slot_promotions" in r]
    if promoted:
        print("promotions", {k: sum(r[k] for r in promoted) for k in ("trunk", "mtp")})
    lost = [x["case"] for x in ordinary if not x["exact"]]
    for i in range(0, len(lost), 8):
        print("failed cases", *lost[i : i + 8])


def compare(a, b):
    if [(x["case"], x["ids"], x["replay"]) for x in a] != [
        (x["case"], x["ids"], x["replay"]) for x in b
    ]:
        raise ValueError("unpaired runs")
    ordinary = [(x, y) for x, y in zip(a, b, strict=True) if not x["replay"]]
    diff = [x["case"] for x, y in ordinary if signature(x) != signature(y)]
    print("paired", len(ordinary), "content changes", len(diff), *diff)
    print(
        "exact gains",
        sum(y["exact"] and not x["exact"] for x, y in ordinary),
        "losses",
        sum(x["exact"] and not y["exact"] for x, y in ordinary),
    )
    for k in ("cache_n", "predicted_n", "stop", "exact", "draft_n", "draft_n_accepted"):
        print(
            k,
            "changed",
            sum(x[k] != y[k] for x, y in zip(a, b, strict=True)),
            "of",
            len(a),
        )
    print(
        "all request signatures equal",
        all(signature(x) == signature(y) for x, y in zip(a, b, strict=True)),
    )


def contrast(plan, rows, compact_path, result):
    """Compare prompts with and without filler without calling them identical inputs."""
    compact, digest = bench.read_plan(compact_path)
    if plan["split"] != "dev" or compact["split"] != "compact":
        raise ValueError("the filler control requires the dev and compact manifests")
    for a, b in zip(plan["archives"], compact["archives"], strict=True):
        if a["seed"] != b["seed"]:
            raise ValueError("different project records")
        for p, q in zip(a["cases"], b["cases"], strict=True):
            if (
                any(p[k] != q[k] for k in ("case", "kind", "question", "answers"))
                or p["ids"] == q["ids"]
            ):
                raise ValueError("unmatched control")
    _, short = check_run(result, compact, digest)
    pairs = [(x, y) for x, y in zip(rows, short, strict=True) if not x["replay"]]
    print("Different prompts, same tasks. Long vs compact", result.name)
    print("kind | both | long only | compact only | neither")
    for tag in ["all", *sorted({x["kind"] for x, _ in pairs})]:
        counts = [0] * 4
        for x, y in pairs:
            if tag == "all" or x["kind"] == tag:
                counts[2 * int(not x["exact"]) + int(not y["exact"])] += 1
        print(tag, *counts, sep=" | ")


def cache_detail(rows):
    for group in ("first prompt", "shared prefix", "repeat"):
        if group == "repeat":
            part = [r for r in rows if r["replay"]]
        elif group == "first prompt":
            part = [r for r in rows if not r["replay"] and r["case"].endswith("-00")]
        else:
            part = [
                r for r in rows if not r["replay"] and not r["case"].endswith("-00")
            ]
        elapsed = sorted(r["ms"] for r in part)
        print(
            group,
            len(part),
            "requests, median and p95 elapsed ms",
            round(median(elapsed), 2),
            round(elapsed[-((len(part) + 19) // 20)], 2),
            "cache hits",
            sum(r["cache_n"] > 0 for r in part),
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("results", nargs="+", type=Path)
    parser.add_argument("--compact", type=Path, nargs=2, metavar=("MANIFEST", "RESULT"))
    args = parser.parse_args()
    plan, digest = bench.read_plan(args.manifest)
    print("manifest", digest)
    first = None
    for path in args.results:
        hdr, rows = check_run(path, plan, digest)
        print(path.name)
        summarize(hdr, rows, plan)
        cache_detail(rows)
        if first is None:
            first = rows
        else:
            compare(first, rows)
    if args.compact:
        contrast(plan, first, *args.compact)


if __name__ == "__main__":
    main()
