"""Small CPU estimators. Rows here are independent tasks. Missing task/arm pairs remain NaN."""

import sys
import warnings

import numpy as np
from common import CFG, load
from scipy.special import expit, logit
from sklearn.exceptions import ConvergenceWarning
from sklearn.linear_model import LogisticRegression, Ridge

LOG = load(CFG / "features.json")["log1p"]


def transform(raw, train, stats=None):
    v = np.asarray(raw, dtype=np.float32).copy()
    s = v[:, 512:]
    if stats is None:
        median = np.array(
            [np.nanmedian(c) if np.isfinite(c).any() else 0 for c in s[train].T], np.float32
        )
    else:
        median = stats["median"]
    s[:] = np.where(np.isnan(s), median, s)
    s[:, LOG] = np.log1p(s[:, LOG])
    if stats is None:
        sd = s[train].std(axis=0)
        stats = {"median": median, "mean": s[train].mean(axis=0), "scale": np.where(sd > 1e-6, sd, 1)}
    s[:] = (s - stats["mean"]) / stats["scale"]
    s[:, 24:] = 0
    if not np.isfinite(v).all():
        raise ValueError("nonfinite data")
    return v, stats


def predict(x, weights, horizon):
    def dense(a, w):
        return a @ w[:, :-1].T + w[:, -1]

    if len(weights) == 2:
        x = np.maximum(0, dense(x, weights[0]))
    p, t = np.split(dense(x, weights[-1]), 2, axis=1)
    return expit(p), np.clip(t, 0, horizon) if len(weights) == 1 else expit(t) * horizon


def linear(x, y, t, mask, c):
    k = y.shape[1]
    weights = np.zeros((2 * k, x.shape[1] + 1), np.float32)
    constants = []
    for j in range(k):
        m = mask & np.isfinite(y[:, j])
        a = x[m]
        target = y[m, j]
        if not len(a):
            raise ValueError("no training observations for an action")
        if target.sum() == 0 or target.sum() == len(target):
            weights[j, -1] = logit((target.sum() + 1) / (len(target) + 2))
            constants.append(j)
        else:
            # One fractional success rate per task, total task weight one.
            with warnings.catch_warnings():
                warnings.filterwarnings("error", category=ConvergenceWarning)
                for solver in ("lbfgs", "newton-cg"):
                    model = LogisticRegression(solver=solver, alpha=1 / c, max_iter=500, tol=1.0e-8)
                    try:
                        model.fit(
                            np.vstack([a, a]).astype(np.float64),
                            np.repeat([1, 0], len(a)),
                            sample_weight=np.r_[target, 1 - target],
                        )
                    except ConvergenceWarning:
                        if solver == "newton-cg":
                            raise
                        print(
                            f"L-BFGS stalled (tasks={len(a)}, C={c}, head={j}). Retrying same objective with Newton-CG.",
                            file=sys.stderr,
                        )
                    else:
                        break
            weights[j] = np.r_[model.coef_[0], model.intercept_[0]]
        cost = Ridge(alpha=1 / c).fit(a.astype(float), t[m, j])
        weights[j + k] = np.r_[cost.coef_, cost.intercept_]
    return [weights], constants


def fit_linear(raw, y, t, train, groups, horizon):
    cv = {}
    for c in (0.01, 0.1, 1.0):
        losses = []
        for g in sorted(set(groups[train])):
            fit = train & (groups != g)
            test = train & (groups == g)
            if not fit.any() or not np.isfinite(y[fit]).any(axis=0).all():
                continue
            x, _ = transform(raw, fit)
            w, _ = linear(x, y, t, fit, c)
            p, _ = predict(x[test], w, horizon)
            losses.append(float(np.nanmean((p - y[test]) ** 2)))
        if losses:
            cv[c] = float(np.mean(losses))
    c = min(cv, key=cv.get) if cv else 0.1
    x, stats = transform(raw, train)
    w, constants = linear(x, y, t, train, c)
    return w, stats, {"c": c, "cv": cv, "constant_heads": constants}


def mlp(raw, y, t, train, groups, horizon, seed):
    """544-64-2K. Masked BCE + 0.2 Huber on horizon-normalized cost, AdamW."""
    names = sorted(set(groups[train]))
    if len(names) < 2:
        raise ValueError("need grouped inner validation")
    fit = train & (groups != names[-1])
    val = train & ~fit
    x, stats = transform(raw, fit)
    rng = np.random.default_rng(seed)
    k = y.shape[1]
    weights = [
        np.c_[rng.normal(0, np.sqrt(2 / n), (m, n)), np.zeros(m)].astype(np.float32)
        for n, m in [(544, 64), (64, 2 * k)]
    ]
    first = [np.zeros_like(w) for w in weights]
    second = [np.zeros_like(w) for w in weights]
    best, loss, epoch_best, step = None, np.inf, 0, 0
    for epoch in range(1, 61):
        order = rng.permutation(np.flatnonzero(fit))
        for pos in range(0, len(order), 32):
            idx = order[pos : pos + 32]
            a = x[idx]
            h = np.maximum(0, a @ weights[0][:, :-1].T + weights[0][:, -1])
            p, q = np.split(expit(h @ weights[1][:, :-1].T + weights[1][:, -1]), 2, axis=1)
            err = np.c_[p - y[idx], 0.2 * np.clip(q - t[idx] / horizon, -1, 1) * q * (1 - q)]
            err = np.nan_to_num(err) / max(1, np.isfinite(y[idx]).sum())
            dh = (err @ weights[1][:, :-1]) * (h > 0)
            grads = [np.c_[dh.T @ a, dh.sum(0)], np.c_[err.T @ h, err.sum(0)]]
            step += 1
            for j, w in enumerate(weights):
                first[j] = 0.9 * first[j] + 0.1 * grads[j]
                second[j] = 0.999 * second[j] + 0.001 * grads[j] ** 2
                update = (first[j] / (1 - 0.9**step)) / (np.sqrt(second[j] / (1 - 0.999**step)) + 1.0e-8)
                w -= 0.001 * (update + 0.01 * w)
        p, q = predict(x[val], weights, horizon)
        p = np.clip(p, 1.0e-6, 1 - 1.0e-6)
        score = np.nanmean(
            -y[val] * np.log(p) - (1 - y[val]) * np.log1p(-p) + 0.1 * ((q - t[val]) / horizon) ** 2
        )
        if score < loss:
            best, loss, epoch_best = [w.copy() for w in weights], score, epoch
        if epoch - epoch_best >= 8:
            break
    if best is None:
        raise ValueError("empty validation fold")
    return best, stats, {"seed": seed, "epochs": epoch_best, "loss": float(loss), "holdout": names[-1]}
