"""Generate and score the fixed H20 latency/prefix matrix. JSONL on stdin/stdout."""
import argparse
from collections import defaultdict
import json
import math
import sys


def schedule():
    for size in (4096, 32768, 131072):
        for load in ("idle", "tool", "decode", "prefill"):
            for op in ("add", "remove", "btw", "automatic"):
                if load == "idle" and op == "automatic":
                    continue
                count = 100 if (size, op) == (131072, "btw") else 30
                for index in range(-5, count):
                    for arm in (("base", "candidate") if index % 2 == 0 else ("candidate", "base")):
                        yield dict(run=f"{size}-{load}-{op}-{index}-{arm}", arm=arm, size=size,
                                   load=load, op=op, index=index, warmup=index < 0, seed=11)


def percentiles(values):
    if not values:
        return {}
    values = sorted(values)
    return {f"p{q}" if q < 100 else "max": values[math.ceil(q * len(values) / 100) - 1]
            for q in (50, 95, 99, 100)}


def reasons(x):
    if x.get("error"):
        return [str(x["error"])]
    result = []
    for field in ("revision", "backend", "scheduler", "model", "cli_sha256"):
        if not isinstance(x.get(field), str) or not x[field]:
            result.append(f"missing {field}")
    for field in ("N", "U", "old_replayed", "new_tokens", "copied_bytes", "main_progress", "vram_peak"):
        if type(x.get(field)) is not int or x[field] < 0:
            result.append(f"invalid {field}")
    if result:
        return result
    if x["N"] != x["size"] or x["U"] > x["N"]:
        result.append("invalid snapshot")
    if x["N"] - x["U"] > 2048:
        result.append("prefix loss")
    if x["old_replayed"] > 2048:
        result.append("old prefill")
    if x.get("isolated") is not True:
        result.append("unverified isolation")
    if x["op"] in ("btw", "automatic"):
        if x["arm"] == "candidate" and x["load"] == "prefill" and x.get("prefill_verified") is not True:
            result.append("unverified prefill phase")
        if x["arm"] == "candidate" and x["load"] == "decode" and x["main_progress"] == 0:
            result.append("no main progress")
        t = x.get("ttft_ms")
        if type(t) not in (int, float) or not math.isfinite(t) or t <= 0:
            result.append("missing visible answer")
        elif x["size"] == 131072 and x["op"] == "btw" and t >= 1000:
            result.append("TTFT >= 1000 ms")
    return result


def score(rows, manifest=None):
    expected = {x["run"]: x for x in (manifest if manifest is not None else schedule())}
    seen, signatures, pairs = set(), {}, {}
    samples, counts, errors = defaultdict(list), defaultdict(int), defaultdict(int)
    issues, baseline = [], []
    for row in rows:
        key = row.get("run") if isinstance(row, dict) else None
        if not isinstance(key, str) or key not in expected or key in seen:
            issues.append([key, "duplicate or unexpected trial"])
            continue
        seen.add(key)
        want = expected[key]
        if any(type(row.get(k)) is not type(v) or row[k] != v for k, v in want.items()):
            issues.append([key, "wrong cell"])
            continue
        cell = "/".join(str(row[k]) for k in ("arm", "size", "load", "op"))
        arm = row["arm"]
        if not row.get("error"):
            signature = [row.get(k) for k in ("revision", "backend", "model", "scheduler", "cli_sha256")]
            if signatures.setdefault(arm, signature) != signature:
                issues.append([key, "mixed builds or settings"])
            pair = (row["size"], row["load"], row["op"], row["index"])
            common = [row.get(k) for k in ("model", "backend", "seed")]
            if pairs.setdefault(pair, common) != common:
                issues.append([key, "unpaired hardware or model"])
        problems = reasons(row)
        if problems:
            # Measured shortcomings of the old worker are a control.
            # Missing measurements are never a passing control.
            target = baseline if arm == "base" and set(problems) <= {
                "prefix loss", "old prefill", "TTFT >= 1000 ms"} else issues
            target.append([key, *problems])
        if not row["warmup"]:
            counts[cell] += 1
            errors[cell] += int(bool(row.get("error")))
            t = row.get("ttft_ms")
            if type(t) in (float, int) and math.isfinite(t) and t > 0:
                samples[cell].append(t)
    missing = sorted(expected.keys() - seen)
    return dict(passed=bool(expected) and not missing and not issues, expected=len(expected),
                received=len(seen), missing=missing, issues=issues, control_misses=baseline,
                cells={c: dict(attempts=n, errors=errors[c], visible=len(samples[c]),
                               ttft_ms=percentiles(samples[c]))
                       for c, n in counts.items()})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", action="store_true")
    parser.add_argument("--summary", action="store_true", help="count missing IDs instead of listing them")
    parser.add_argument("--accept", action="store_true",
                        help="fail on missing evidence or threshold violations")
    args = parser.parse_args()
    if args.manifest:
        for x in schedule():
            print(json.dumps(x))
    else:
        report = score(json.loads(line) for line in sys.stdin if line.strip())
        if args.summary:
            report["missing"] = len(report["missing"])
        print(json.dumps(report, indent=2, allow_nan=False))
        sys.exit(int(args.accept and not report["passed"]))
