"""Paired statistics, never extrapolate a counterfactual agent outcome."""

import math
from collections import Counter

import numpy as np
from common import digest, load, write
from train import observations, trained


def paired(rows, seed=407, reps=10000):
    if not rows:
        raise ValueError("empty evaluation")
    vals = np.asarray([[a, b] for _, a, b in rows], float)
    diff = vals[:, 1] - vals[:, 0]
    groups = np.array([g for g, _, _ in rows])
    names = np.unique(groups)
    n = len(diff)
    result = {
        "n": n,
        "groups": len(names),
        "baseline": float(vals[:, 0].mean()),
        "candidate": float(vals[:, 1].mean()),
        "difference": float(diff.mean()),
        "interval": None,
        "status": "inconclusive",
    }
    if len(names) >= 2 and np.any(diff):
        sums = np.array([diff[groups == g].sum() for g in names])
        sizes = np.array([(groups == g).sum() for g in names])
        idx = np.random.default_rng(seed).integers(len(names), size=(reps, len(names)))
        d = sums[idx].sum(1) / sizes[idx].sum(1)
        result["interval"] = np.quantile(d, [0.025, 0.975]).tolist()
        result["leave_one_group_out"] = [
            float(x) for x in np.sort((diff.sum() - sums) / (n - sizes))[[0, -1]]
        ]
    if np.isin(vals, [0, 1]).all():
        discordant = int(np.sum(diff != 0))
        result.update(
            wins=int((diff > 0).sum()),
            losses=int((diff < 0).sum()),
            both=int((vals.sum(1) == 2).sum()),
            neither=int((vals.sum(1) == 0).sum()),
            independent_pairs_estimate=math.ceil(1.96**2 * max(discordant / n, 1 / n) / 0.02**2),
        )
    return result


def reliability(p, y):
    p = np.clip(np.asarray(p), 1.0e-7, 1 - 1.0e-7)
    y = np.asarray(y, dtype=float)
    if not len(p):
        return None
    bins = []
    for j in range(5):
        m = (p >= j * 0.2) & (p < (j + 1) * 0.2)
        bins.append(
            {
                "n": int(m.sum()),
                "predicted": float(p[m].mean()) if m.any() else None,
                "observed": float(y[m].mean()) if m.any() else None,
            }
        )
    return {
        "brier": float(np.mean((p - y) ** 2)),
        "logloss": float(-np.mean(y * np.log(p) + (1 - y) * np.log1p(-p))),
        "bins": bins,
    }


def evaluate(out, split):
    data, counts, labels = observations(out)
    record = load(out / "trained.json")
    if record["source"] != digest(["complete-v1", sorted((str(k), v) for k, v in labels.items())]):
        raise ValueError("observations changed: retrain")
    arms = data["arms"]
    horizon = data["cfg"]["limits"]["seconds"]
    tasks = data["tasks"]
    idx = [i for i, t in enumerate(tasks) if t["split"] == split or split == "dev"]
    if not idx:
        raise ValueError("empty split")
    models = {
        name: load(trained(out, name) / "predictions.json")
        for name, fit in record["fits"].items()
        if fit["status"] == "passed"
    }
    if (out / "upstream.json").exists():
        extra = load(out / "upstream.json")
        if extra["source"] != digest(["upstream-v1", sorted((str(k), v) for k, v in labels.items())]):
            raise ValueError("upstream observations changed: retrain both")
        for name, fit in extra["fits"].items():
            if fit["status"] == "passed":
                models["upstream-" + name] = load(
                    out / "models" / extra["source"] / name / "predictions.json"
                )
    rng = np.random.default_rng(407)
    # Require identical paired task-seeds in every comparison.
    pairs = [
        (i, s) for i in idx for s in data["seeds"] if all((tasks[i]["id"], a, s) in labels for a in arms)
    ]
    results = {
        "split": split,
        "counts": counts,
        "complete_pairs": len(pairs),
        "arms": {},
        "calibration": {},
        "status": "inconclusive",
    }
    for name, pred in models.items():
        seen = [
            (pred[i]["success"][j], labels[tasks[i]["id"], a, s]["success"])
            for i, s in pairs
            for j, a in enumerate(arms)
        ]
        results["calibration"][name] = reliability(*zip(*seen)) if seen else None
        if name.startswith("upstream-"):
            official = [
                (pred[i]["success"][j], labels[tasks[i]["id"], a, s]["resolved"])
                for i, s in pairs
                for j, a in enumerate(arms)
            ]
            results.setdefault("upstream_calibration", {})[name] = (
                reliability(*zip(*official)) if official else None
            )
    if not pairs:
        write(out / ("evaluation-" + split + ".json"), results)
        return results
    if (out / "external.json").exists():
        extra = load(out / "external.json")
        if extra["plan"] != load(out / "lock.json"):
            raise ValueError("R5 plan mismatch")
        models.update(extra["predictions"])
    for name in arms + ["server-default", "rules", "random", "oracle", *models]:
        rows = []
        selections = Counter()
        for i, s in pairs:
            task = tasks[i]
            observations_by_arm = {a: labels[task["id"], a, s] for a in arms}
            if name in arms:
                a = name
            elif name in ("server-default", "rules"):
                a = "high"
            elif name == "random":
                a = str(rng.choice(arms))
            elif name == "oracle":
                a = max(arms, key=lambda k: observations_by_arm[k]["success"])
            else:
                a = models[name][i]["proposal"]
            selections[a] += 1
            rows.append((task["group"], observations_by_arm["high"], observations_by_arm[a]))
        paired_stats = paired([(g, b["success"], r["success"]) for g, b, r in rows])
        rs = [r for _, _, r in rows]
        wall = sum(r["seconds"] for r in rs)
        paired_stats.update(
            task_families=len({i for i, _ in pairs}),
            selections=dict(selections),
            official_paired=paired([(g, b["resolved"], r["resolved"]) for g, b, r in rows]),
            per_budget_hour=3600 * sum(r["success"] for r in rs) / (len(rs) * horizon),
            capped_tokens=sum(
                r["tokens"] if r["success"] else data["cfg"]["limits"]["generated"] for r in rs
            ),
            resolved=sum(r["resolved"] for r in rs),
            success=sum(r["success"] for r in rs),
            wall_s=wall,
            grading_s=sum(r["grading_s"] or 0 for r in rs),
            tokens=sum(r["tokens"] for r in rs),
            per_active_hour=3600 * sum(r["success"] for r in rs) / wall,
            capped_s=float(
                np.mean([min(horizon, r["seconds"]) if r["success"] else horizon for r in rs])
            ),
        )
        paired_stats["regressions"] = sum(r["regressions"] or 0 for r in rs)
        paired_stats["model_failures"] = sum(r["stop"] != "complete" for r in rs)
        paired_stats["quality_gate"] = False
        # The same narrow cohort is never enough to authorize downgrades.
        ci = paired_stats["interval"]
        if (
            ci
            and split in ("calibration", "validation")
            and paired_stats["groups"] >= 5
            and paired_stats["task_families"] >= paired_stats["independent_pairs_estimate"]
        ):
            base = results["arms"].get("high")
            if (
                base
                and ci[0] > data["cfg"]["policy"]["margin"]
                and paired_stats["capped_s"]
                <= base["capped_s"] * (1 - data["cfg"]["policy"]["time_gain"])
            ):
                paired_stats["quality_gate"] = True
        results["arms"][name] = paired_stats
    write(out / ("evaluation-" + split + ".json"), results)
    return results
