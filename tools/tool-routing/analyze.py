"""Turn one card directory into the files the report and the status table read."""

import json
from collections import defaultdict
from pathlib import Path

import common
import evaluate
from cache import CONTROL


def lines(path):
    return [json.loads(x) for x in path.read_text().splitlines()] if path.is_file() else []


def cache(rows):
    """Measured prefill over the six turns, per pass, then the mean of both passes."""
    groups = defaultdict(list)
    for r in rows:
        groups[r["context"], r["strategy"], r["pass"]].append(r)
    table = []
    for context, strategy in sorted({k[:2] for k in groups}):
        runs = [v for k, v in sorted(groups.items()) if k[:2] == (context, strategy)]
        # A start that found a parked conversation says nothing about a new session.
        cold = [v[0]["prompt_ms"] for v in runs if v[0]["cache_n"] == 0]
        later = [sum(r["prompt_ms"] for r in v[1:]) for v in runs]
        table.append({"context": context, "strategy": strategy, "passes": len(runs), "requests": len(runs[0]),
                      "cold_starts": len(cold), "start_tokens": runs[0][0]["prompt_tokens"],
                      "first_prefill_s": sum(cold) / len(cold) / 1e3, "later_prefill_s": sum(later) / len(later) / 1e3,
                      "later_fresh_tokens": [sum(r["prompt_n"] for r in v[1:]) for v in runs],
                      "total_prefill_s": (sum(cold) / len(cold) + sum(later) / len(later)) / 1e3,
                      "later_spread_s": (max(later) - min(later)) / 1e3})
    contexts = {r["context"] for r in table}
    best = {c: min((r for r in table if r["context"] == c), key=lambda r: r["total_prefill_s"])["strategy"] for c in sorted(contexts)}
    return {"status": "passed" if len(contexts) == 3 and all(r["passes"] == 2 for r in table) else "failed",
            "rows": table, "least_prefill": best}


def parity(*sets):
    """Reused state may not change an action the fresh run would repeat."""
    rows = [r for s in sets for r in s]
    bad = [r for r in rows if not r["calls_equal"] and r["fresh_repeats"]]
    return {"status": "passed" if rows and not bad else "failed", "compared": len(rows),
            "reused_some": sum(r["cached"] > 0 for r in rows), "equal_text_and_calls": sum(r["equal"] for r in rows),
            "equal_calls": sum(r["calls_equal"] for r in rows), "fresh_repeats_itself": sum(r["fresh_repeats"] for r in rows),
            "unexplained": bad}


def control(rows):
    """Identical options on both sides, with an independent cold reference."""
    differ = [r for r in rows if not r["equal"]]
    bad = [r for r in differ if not r["calls_equal"] and r["fresh_repeats"]]
    brief = lambda r: {k: r[k] for k in ("strategy", "context", "step", "cached", "calls_equal", "fresh_repeats")} | {
        "reused_equals_uncached_path": r["uncached_path"] == r["reused"], "fresh_equals_uncached_path": r["uncached_path"] == r["fresh"]}
    return {"status": "passed" if rows and not bad else "failed", "compared": len(rows), "reused_some": sum(r["cached"] > 0 for r in rows),
            "equal_text_and_calls": len(rows) - len(differ), "equal_calls": sum(r["calls_equal"] for r in rows),
            "differences": [brief(r) for r in differ], "unexplained": len(bad)}


def tr10(rows):
    """Require the complete second control and actual reuse on all 74 original hits."""
    expected = {(s, c, i): i not in cold for (s, c), (n, cold) in CONTROL.items() for i in range(n)}
    hits = {(r["strategy"], r["context"], r["step"]) for r in rows if r["cached"] > 0}
    seen = {(r["strategy"], r["context"], r["step"]) for r in rows}
    result = control(rows)
    result["complete"] = len(rows) == len(expected) and seen == expected.keys()
    result["original_hits_reused"] = sum(key in hits for key, hit in expected.items() if hit)
    result["cached_tokens"] = sum(r["cached"] for r in rows)
    if not result["complete"] or result["original_hits_reused"] != sum(expected.values()):
        result["status"] = "failed"
    return result


def bfcl(rows):
    by = defaultdict(dict)
    for r in rows:
        by[r["arm"]][r["id"]] = r
    report = {"label": "open sample with the official AST checker", "arms": {}, "paired": {}}
    for arm, got in by.items():
        ok = list(got.values())
        kinds = defaultdict(list)
        for r in ok:
            kinds[r["category"]].append(r["valid"])
        mid = lambda key: sorted(r.get(key, 0) for r in ok)[len(ok) // 2]
        report["arms"][arm] = {"requests": len(ok), "valid": sum(r["valid"] for r in ok), "errors": sum("error" in r for r in ok),
                               "cut": sum(r.get("finish") == "length" for r in ok),
                               "by_category": {k: f"{sum(v)}/{len(v)}" for k, v in sorted(kinds.items())},
                               "median_prompt_tokens": mid("prompt_tokens"), "median_prefill_ms": mid("prefill_ms"),
                               "median_decode_ms": mid("decode_ms"), "median_generated": mid("generated")}
    for a, b in (("pool-C", "pool-D"), ("pool-C", "pool-E"), ("pool-B", "pool-E"), ("pool-B", "pool-C")):
        if a in by and b in by:
            ids = sorted(set(by[a]) & set(by[b]))
            side = lambda x: [{"id": i, "group": i, "needs": True, "covered": by[x][i]["valid"]} for i in ids]
            r = evaluate.bootstrap(side(a), side(b))
            report["paired"][f"{b}-{a}"] = {**r, "verdict": evaluate.verdict(r, 0.02)}
    return report


def main(card):
    import trials

    out = common.RUNS
    guards = {p.parent.name: p.read_text() for p in sorted(card.glob("guard-*/diagnostic.log"))}
    results = {"cache-live.json": cache(lines(card / "cache-live.jsonl")),
               "parity.json": parity(lines(card / "parity.jsonl"), lines(card / "parity-spec0.jsonl")),
               "agent.json": trials.summarize(lines(card / "trials.jsonl")), "bfcl-live.json": bfcl(lines(card / "bfcl.jsonl"))}
    for name, data in results.items():
        data["guards_clean"] = not any(guards.values())
        (out / name).write_text(json.dumps(data, indent=1, ensure_ascii=False))
    return results


if __name__ == "__main__":
    import sys

    card = Path(sys.argv[1])
    if (card / "control.jsonl").is_file() or (card / "guard-tr10").is_dir():
        stage = "tr10" if (card / "guard-tr10").is_dir() else "control"
        result = (tr10 if stage == "tr10" else control)(lines(card / "control.jsonl"))
        diagnostic = card / f"guard-{stage}/diagnostic.log"
        result["guards_clean"] = diagnostic.is_file() and not diagnostic.read_text()
        if not result["guards_clean"]:
            result["status"] = "failed"
        (common.RUNS / f"{stage}.json").write_text(json.dumps(result, indent=1))
        print(json.dumps(result, indent=1))
        raise SystemExit(int(result["status"] != "passed"))
    for name, data in main(card).items():
        print(name, json.dumps({k: v for k, v in data.items() if k not in ("rows", "arms", "paired")}, ensure_ascii=False)[:900])
        for r in data.get("rows", []):
            print("  ", {k: (round(v, 2) if isinstance(v, float) else v) for k, v in r.items()})
        for k, r in sorted(data.get("arms", {}).items()):
            print("  ", k, {a: (round(b, 2) if isinstance(b, float) else b) for a, b in r.items()})
        for k, r in data.get("paired", {}).items():
            print("  ", k, {a: (round(b, 3) if isinstance(b, float) else b) for a, b in r.items()})
