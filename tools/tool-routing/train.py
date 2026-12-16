"""Relevance head for (request, tool) pairs on frozen features. CPU, numpy and scikit-learn."""

import json

import common
import evaluate
import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.neural_network import MLPClassifier

HARD, SAMPLED, MAX_K, TARGET = 40, 15, 8, 0.95


def pairs(rows, results, seed):
    """All needed tools, and hard negatives from the top of the same ranking."""
    rng, x, y = np.random.default_rng(seed), [], []
    for row, res in zip(rows, results, strict=True):
        good = {t for s in row["needs"] for t in s}
        bad = [r for r in res["ranked"][:HARD] if r["id"] not in good]
        pick = rng.choice(len(bad), size=min(SAMPLED, len(bad)), replace=False)
        for r in [r for r in res["ranked"] if r["id"] in good] + [bad[i] for i in sorted(pick)]:
            x.append(r["features"])
            y.append(r["id"] in good)
    return np.array(x, dtype=np.float64), np.array(y)


def fit(kind, x, y, seed):
    if kind == "linear":
        return LogisticRegression(alpha=2.0, class_weight="balanced", max_iter=2000).fit(x, y)
    return MLPClassifier((16,), alpha=0.01, early_stopping=True, validation_fraction=0.2,
                         n_iter_no_change=20, max_iter=600, random_state=seed).fit(x, y)


def layers(kind, model):
    if kind == "linear":
        return [np.hstack([model.coef_, model.intercept_[:, None]])]
    return [np.hstack([w.T, b[:, None]]) for w, b in zip(model.coefs_, model.intercepts_)]


def logits(weights, x):
    for i, w in enumerate(weights):
        x = x @ w[:, :-1].T + w[:, -1]
        if i + 1 < len(weights):
            x = np.maximum(x, 0)
    return x[:, 0]


def probabilities(model, res):
    x = (np.array([r["features"] for r in res["ranked"][:HARD]]) - model["mean"]) / model["scale"]
    a, b = model["calibration"]
    return 1 / (1 + np.exp(-(a * logits(model["weights"], x) + b)))


def coverage(rows, results, model, threshold, limit=MAX_K):
    hits, shown = [], []
    for row, res in zip(rows, results, strict=True):
        p = probabilities(model, res)
        order = sorted(range(len(p)), key=lambda i: (-p[i], res["ranked"][i]["id"]))[:limit]
        ids = {res["ranked"][i]["id"] for i in order if p[i] >= threshold}
        if row["needs"]:
            hits.append(evaluate.covered(row, ids))
            shown.append(len(ids))
    return float(np.mean(hits)), float(np.mean(shown))


def train(seeds, out):
    rows = common.verify()
    part = {s: [r for r in rows if r["split"] == s] for s in ("train", "calibration")}
    res = {s: common.rank(part[s], "hybrid", features=True) for s in part}
    log, models = [], {}
    for kind in ("linear", "mlp"):
        for seed in seeds:
            x, y = pairs(part["train"], res["train"], seed)
            mean, scale = x.mean(0), np.where(x.std(0) > 1e-6, x.std(0), 1.0)
            weights = layers(kind, fit(kind, (x - mean) / scale, y, seed))
            model = {"mean": mean, "scale": scale, "weights": weights, "calibration": (1.0, 0.0)}
            cx, cy = pairs(part["calibration"], res["calibration"], seed)
            raw = logits(weights, (cx - mean) / scale)
            platt = LogisticRegression(alpha=1e-6).fit(raw[:, None], cy)
            model["calibration"] = (float(platt.coef_[0, 0]), float(platt.intercept_[0]))
            p = 1 / (1 + np.exp(-(model["calibration"][0] * raw + model["calibration"][1])))
            best = coverage(part["calibration"], res["calibration"], model, 0.0)[0]
            # The highest threshold that loses nothing the eight best places could cover.
            grid = [t for t in np.linspace(0, 0.9, 181)
                    if coverage(part["calibration"], res["calibration"], model, t)[0]
                    >= min(best, TARGET)]
            threshold = float(max(grid))
            cover, shown = coverage(part["calibration"], res["calibration"], model, threshold)
            models[kind, seed] = (model, threshold)
            bins = [(p[(p >= lo) & (p < lo + 0.2)], cy[(p >= lo) & (p < lo + 0.2)])
                    for lo in (0, 0.2, 0.4, 0.6, 0.8)]
            log.append({"kind": kind, "seed": seed, "pairs": len(y), "positive": int(y.sum()),
                        "brier": float(np.mean((p - cy) ** 2)), "threshold": threshold,
                        "covered_at_8": best, "covered": cover, "shown": shown,
                        "reliability": [[float(a.mean()), float(b.mean()), len(a)]
                                        for a, b in bins if len(a)]})
    # Kind by mean over seeds, then the seed in the middle. Not the luckiest run.
    def quality(kind):
        return np.mean([r["covered"] - 0.01 * r["shown"] for r in log if r["kind"] == kind])
    kind = max(("linear", "mlp"), key=quality)
    ordered = sorted((r for r in log if r["kind"] == kind), key=lambda r: (r["brier"], r["seed"]))
    seed = ordered[len(ordered) // 2]["seed"]
    model, threshold = models[kind, seed]
    encoder = (common.REPO / "crates/decision/src/lib.rs").read_text()
    pin = {n: encoder.split(f'pub const {n}: &str = "')[1].split('"')[0]
           for n in ("MODEL", "TOKENIZER")}
    source = (common.REPO / "crates/routing/src/features.rs").read_text()
    names = [line.strip(' ",') for line in
             source.split("= [\n")[1].split("];")[0].splitlines() if line.strip()]
    bundle = {"version": 1, "kind": kind, "features": names, "tokens": "text-1",
              "encoder": pin["MODEL"], "tokenizer": pin["TOKENIZER"],
              "mean": model["mean"].tolist(), "scale": model["scale"].tolist(),
              "layers": [{"inputs": w.shape[1] - 1, "rows": w.tolist()} for w in model["weights"]],
              "calibration": model["calibration"], "threshold": threshold, "max_k": MAX_K,
              "purpose": "shadow", "data": common.sha(common.CONFIG / "splits.json"),
              "seeds": list(seeds)}
    out.mkdir(parents=True, exist_ok=True)
    text = json.dumps(bundle, indent=1)
    if (out / "bundle.json").is_file():
        (out / "previous").mkdir(exist_ok=True)
        for name in ("bundle.json", "bundle.sha256"):
            (out / name).replace(out / "previous" / name)
    (out / "bundle.json").write_text(text)
    (out / "bundle.sha256").write_text(common.sha(text.encode()) + "\n")
    # The same rows through Rust. A bundle that scores differently there is not a result.
    rust = common.rank(part["calibration"], "adaptive", bundle=out, features=True)
    worst = 0.0
    for a in rust:
        if a["used"] != "adaptive":
            raise ValueError(f"Rust refused the bundle: {a['fallback']}")
        scored = [r for r in a["ranked"] if r["probability"] is not None]
        want = probabilities(model, {"ranked": scored})
        worst = max([worst, *(abs(p - r["probability"]) for p, r in zip(want, scored, strict=True))])
    if worst > 1e-5:
        raise ValueError(f"Python and Rust differ by {worst}")
    report = {"chosen": {"kind": kind, "seed": seed, "threshold": threshold}, "runs": log,
              "parity_max_abs": worst, "purpose": "shadow",
              "labels": "synthetic requests written for this repository, not observed use"}
    (out / "training.json").write_text(json.dumps(report, indent=1))
    return report
