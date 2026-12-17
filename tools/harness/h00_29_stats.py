"""Paired statistics. Keep failures in the denominator and validate every observation."""

import math
import random
from collections import Counter
from itertools import combinations, product
from statistics import median

import h19
from h00_29_measure import ARMS, BUILDS, PATHS, SIZES, order
from h00_29_tasks import external, internal


def quantile(values, p):
    return sorted(values)[math.ceil(p * len(values)) - 1]


def dist(values):
    return [round(x, 4) for x in (median(values), quantile(values, 0.95), max(values))]


def bootstrap(pairs, stat=median):
    rng = random.Random(2911)
    samples = [stat(rng.choices(pairs, k=len(pairs))) for _ in range(5000)]
    return [
        round(x, 4)
        for x in (stat(pairs), quantile(samples, 0.025), quantile(samples, 0.975))
    ]


def index(rows, keys, expect):
    table = {tuple(r[k] for k in keys): r for r in rows}
    if set(table) != set(expect) or len(table) != len(rows):
        raise ValueError("duplicate, unexpected or missing records")
    return table


def h19_cells(rows):
    data = index(rows, ("size", "files", "arm"), product(h19.DEPTHS, h19.SIZES, ARMS))
    for size, files in product(h19.DEPTHS, h19.SIZES):
        a, b, c = group = [data[size, files, k] for k in ARMS]
        failures = {}
        for arm, r in zip(ARMS, group, strict=True):
            if (
                r["seed"] != 11
                or r["build"] != BUILDS[arm]
                or r["settings"] != a["settings"]
                or len(r["turn_ms"]) != 5
            ):
                raise ValueError("H19 build, settings or count changed")
            if r["reason"]:
                failures[arm] = r["reason"]
        diff = [
            k
            for k in (
                "prompts",
                "messages",
                "usage",
                "checks",
                "rounds",
                "setup_rounds",
                "actual",
            )
            if a[k] != b[k] or b[k] != c[k]
        ]
        yield {
            "size": size,
            "files": files,
            "turn_ms": [dist(r["turn_ms"]) for r in group],
            "non_model_pct": [r["non_model_pct"] for r in group],
            "ratio": [r["ratio"] for r in group],
            "max_gap": max(r["max_error_pct"] for r in group),
            "parity_errors": diff,
            "failures": failures,
            "journal": c["journal_bytes"],
            "binding": c["binding_bytes"],
            "excess": c["written_bytes"] - 2 * c["new_bytes"],
        }


def warm(rows):
    data = index(rows, ("size", "index", "arm"), product(SIZES, range(-6, 30), PATHS))
    for size in SIZES:
        invalid = []
        for i in range(-6, 30):
            group = [data[size, i, arm] for arm in order(i)]
            for j, r in enumerate(group):
                if (
                    r["position"] != j
                    or r["seed"] != 1 + i % 5
                    or r["clock"] != "high"
                    or r["build"] != BUILDS.get(r["arm"], BUILDS["C"])
                    or r["tokens"] != size
                    or r["case"] != ("cold" if i == -6 else "warm")
                    or r["status"] != "PASS"
                    or r["cache_n"] != (0 if i == -6 else size - 1)
                    or r["prompt_n"] + r["cache_n"] != size
                    or any(
                        not math.isfinite(r[k]) or r[k] <= 0
                        for k in ("prompt_ms", "predicted_ms", "wall_ms", "predicted_n")
                    )
                ):
                    invalid.append([i, r["arm"]])
            for key in ("result", "prompt", "predicted_n", "finish"):
                if len({r[key] for r in group}) != 1:
                    invalid.append([i, key])
        for a, b in [*combinations(ARMS, 2), ("legacy", "C")]:
            for key in ("prompt_ms", "predicted_ms", "wall_ms"):
                x, y = ([data[size, i, k][key] for i in range(30)] for k in (a, b))
                delta = [v - u for u, v in zip(x, y, strict=True)]
                pct = [100 * (v / u - 1) for u, v in zip(x, y, strict=True)]
                ci = bootstrap(pct)
                status = (
                    "FAIL" if invalid or ci[1] >= 1 else "PASS" if ci[2] < 1 else "OPEN"
                )
                yield {
                    "size": size,
                    "pair": a + "/" + b,
                    "metric": key,
                    "baseline": dist(x),
                    "candidate": dist(y),
                    "delta_ms": dist(delta),
                    "change_pct": ci,
                    "invalid": invalid,
                    "status": status,
                    "n": len(x),
                }


def quality(c, d):
    tasks = [*internal(), *external()]
    keys = [(t.key,) for t in tasks]
    maps = [index(rows, ("case",), keys) for rows in (c, d)]
    for task in tasks:
        for arm, m in zip("CD", maps, strict=True):
            r = m[task.key,]
            if (
                r["arm"] != arm
                or r["build"] != BUILDS["C"]
                or r["seed"] != 11
                or r["status"] not in ("PASS", "FAIL")
                or r["seconds"] != (120 if task.tests else 30)
                or r["token_cap"]
                != (
                    (512 if arm == "C" else 384)
                    if task.tests
                    else (96 if arm == "C" else 64)
                )
                or r["tool_calls"]
                or r["tool_errors"]
                or not 0 < r["wall_ms"] < math.inf
                or any(r[k] != v for k, v in task.record().items())
            ):
                raise ValueError("incomparable quality row")
            if r["status"] == "PASS" and (
                r["requests"] != 1 or r["reason"] or r["wall_ms"] > 1000 * r["seconds"]
            ):
                raise ValueError("unverified pass")
    for group in [*sorted({t.group for t in tasks}), "internal"]:
        select = [
            t
            for t in tasks
            if (t.group == group or group == "internal" and not t.tests)
        ]
        one, two = ([m[t.key,] for t in select] for m in maps)
        scores = [[int(r["status"] == "PASS") for r in rows] for rows in (one, two)]
        difference = [b - a for a, b in zip(*scores, strict=True)]

        def rate(v):
            return 100 * sum(v) / len(v)

        both = [i for i, (a, b) in enumerate(zip(*scores, strict=True)) if a and b]
        yield {
            "group": group,
            "n": len(select),
            "solved": [sum(v) for v in scores],
            "only_c": difference.count(-1),
            "only_d": difference.count(1),
            "difference_pp": bootstrap(difference, rate),
            "all_ms": [dist([r["wall_ms"] for r in rows]) for rows in (one, two)],
            "solved_ms": [
                dist(w)
                if (w := [r["wall_ms"] for r in rows if r["status"] == "PASS"])
                else None
                for rows in (one, two)
            ],
            "both_ms": [
                dist([rows[i]["wall_ms"] for i in both]) if both else None
                for rows in (one, two)
            ],
            "reasons": [
                Counter(r["reason"] for r in rows if r["reason"]) for rows in (one, two)
            ],
        }


def reference(rows, ref, table_hash):
    def cases(records):
        return index(
            [r for r in records if r["type"] == "row" and r["prompt"] == "long128k"],
            ("seed",),
            [(i,) for i in range(1, 6)],
        )

    a, c = cases(ref), cases(rows)
    # C adds four digests to the existing n-gram metadata. Require them to
    # match the two archived shards, the template and the step 18 payload.
    old = ref[0]["model"]
    expected = old | {
        "ngram": old["ngram"]
        | {
            "primary_sha256": old["shards"][0]["sha256"],
            "file_sha256": old["shards"][1]["sha256"],
            "template_sha256": old["chat_template_sha256"],
            "payload_sha256": table_hash,
        }
    }
    if rows[0]["model"] != expected:
        raise ValueError("model or table differs")
    for records in [ref, rows]:
        env = records[0]
        if env["system"] != ref[0]["system"]:
            raise ValueError("environment differs")
        run = env["run"]
        engine = run["server"]["entry"]["meta"]["engine"]
        if (
            [
                engine[k]
                for k in (
                    "mtp_block",
                    "kv",
                    "seq_ctx",
                    "kv_hot",
                    "seqs",
                    "spec_depth",
                    "prefill_chunk_tokens",
                )
            ]
            != ["update of 2026-12-07", "q8_0", 131072, 131072, 1, 2, 2048]
            or run["n"] != 512
            or run["sampling"] != ref[0]["run"]["sampling"]
            or run["workloads"][-1] != ref[0]["run"]["workloads"][-1]
        ):
            raise ValueError("unmatched endpoint")
    return {
        "mismatch": [
            k[0]
            for k in a
            if a[k]["text_hash"] != c[k]["text_hash"]
            or any(
                r[k]["cache_n"]
                or r[k]["prompt_n"] != 127998
                or r[k]["predicted_n"] != 512
                or r[k]["finish_reason"] != "length"
                or r[k]["gpu"]["power_level"] != "high"
                for r in (a, c)
            )
        ],
        "tps": [dist([r["tok_s"] for r in rec.values()]) for rec in (a, c)],
    }
