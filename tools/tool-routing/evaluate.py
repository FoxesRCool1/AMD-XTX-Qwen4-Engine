"""Retrieval on labelled requests. Says nothing about solved tasks."""

import random
from collections import defaultdict

import common

DEPTHS = (0, 3, 5, 8, 12)
ARMS = {"C": "bm25", "D": "blink", "E": "hybrid", "F": "adaptive"}


def covered(row, shown):
    """A request is covered when one accepted set is complete. Without a need it always is."""
    return not row["needs"] or any(set(s) <= shown for s in row["needs"])


def first_rank(row, ranked):
    good = {t for s in row["needs"] for t in s}
    return next((i + 1 for i, r in enumerate(ranked) if r["id"] in good), None)


def score(rows, results):
    """Per request. Recall counts the best accepted set, coverage needs all of it."""
    out = []
    for row, res in zip(rows, results, strict=True):
        shown = set(res["selection"]["ids"])
        best = max((len(set(s) & shown) / len(s) for s in row["needs"]), default=None)
        out.append({"id": row["id"], "group": row["group"], "kind": row["kind"],
                    "needs": bool(row["needs"]), "several": any(len(s) > 1 for s in row["needs"]),
                    "covered": covered(row, shown), "recall": best,
                    "rank": first_rank(row, res["ranked"]), "shown": len(shown),
                    "tokens": res["selection"]["tokens"], "us": res["us"], "used": res["used"]})
    return out


def mean(values):
    values = list(values)
    return sum(values) / len(values) if values else None


def summary(scores):
    need = [s for s in scores if s["needs"]]
    none = [s for s in scores if not s["needs"]]
    us = sorted(s["us"] for s in scores[1:]) or [0]
    return {"requests": len(need), "recall": mean(s["recall"] for s in need),
            "covered": mean(s["covered"] for s in need),
            "mrr": mean(1 / s["rank"] if s["rank"] else 0 for s in need),
            "tokens": mean(s["tokens"] for s in need), "shown": mean(s["shown"] for s in need),
            "no_tool_requests": len(none), "no_tool_shown": mean(s["shown"] for s in none),
            "by_kind": {k: mean(s["covered"] for s in need if s["kind"] == k)
                        for k in ("de", "en", "hard")},
            "several_tools": mean(s["covered"] for s in need if s["several"]),
            "p50_us": us[len(us) // 2], "p95_us": us[len(us) * 95 // 100]}


def bootstrap(a, b, key="covered", draws=10_000, seed=407):
    """Paired difference b - a, whole groups resampled. None below five groups."""
    groups = defaultdict(list)
    for x, y in zip(a, b, strict=True):
        if x["id"] != y["id"]:
            raise ValueError("unpaired rows")
        if x["needs"]:
            groups[x["group"]].append(float(y[key]) - float(x[key]))
    diffs = [d for g in groups.values() for d in g]
    result = {"difference": mean(diffs), "groups": len(groups), "wins": sum(d > 0 for d in diffs),
              "ties": sum(d == 0 for d in diffs), "losses": sum(d < 0 for d in diffs), "ci95": None}
    if len(groups) < 5:
        return result
    rng, names, means = random.Random(seed), sorted(groups), []
    for _ in range(draws):
        pick = [d for n in rng.choices(names, k=len(names)) for d in groups[n]]
        means.append(sum(pick) / len(pick))
    means.sort()
    result["ci95"] = [means[int(draws * 0.025)], means[int(draws * 0.975)]]
    return result


def verdict(interval, margin=0.0):
    """Never more than the interval carries."""
    if not interval["ci95"]:
        return "unclear: too few independent groups"
    low, high = interval["ci95"]
    if low > 0:
        return "better"
    if high < 0:
        return "worse"
    return "not inferior" if margin and low > -margin else "unclear"


def compare(name, arms, bundle=None):
    rows = [r for r in common.verify() if r["split"] in name.split("+")]
    report = {"split": name, "manifest": common.sha(common.CONFIG / "splits.json"), "arms": {}}
    detail = {}
    for arm in arms:
        if arm == "B":
            full = common.rank(rows[:1], "bm25", k=1)[0]
            catalog = common.json.loads(common.CATALOG.read_text())
            total = sum(len(s["tools"]) for s in catalog["servers"])
            shown = common.subprocess.run([common.BIN, "show", common.CATALOG], capture_output=True,
                                          text=True, check=True).stdout.splitlines()
            tokens = sum(common.json.loads(line)["tokens"] for line in shown)
            report["arms"]["B"] = {"all": {"recall": 1.0, "covered": 1.0, "shown": total,
                                           "tokens": tokens, "used": full["used"]}}
            continue
        mode = ARMS[arm]
        if arm == "F" and not bundle:
            report["arms"]["F"] = {"status": "no trained bundle"}
            continue
        report["arms"][arm] = {}
        for k in DEPTHS:
            results = common.rank(rows, mode, k=k, bundle=bundle if arm == "F" else None)
            detail[arm, k] = score(rows, results)
            report["arms"][arm][str(k)] = summary(detail[arm, k])
    report["paired"] = {}
    for a, b in (("C", "D"), ("C", "E"), ("E", "F"), ("C", "F")):
        for k in DEPTHS[1:]:
            if (a, k) in detail and (b, k) in detail:
                row = bootstrap(detail[a, k], detail[b, k])
                report["paired"][f"{b}-{a}@{k}"] = {**row, "verdict": verdict(row)}
    return report
