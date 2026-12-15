"""One observation per task and action after aggregating seeds. Diagnostic exports only."""

import os
import shutil
import tempfile
from pathlib import Path

import model
import numpy as np
import plan
from audit import audit
from collect import encode, initial
from common import CFG, PINS, checksum, digest, load, problems, sha, write

KINDS = ("ngram", "blink-linear", "blink-mlp")


def observations(out):
    data = plan.read(out)
    info = audit(out)
    labels = {}
    for job in data["jobs"]:
        d = out / "jobs" / job["run"]
        if not (d / "after.json").exists():
            continue
        r = load(d / "after.json")
        if not r["valid"]:
            continue
        ex = load(d / "execution.json")
        if not r["success"] == (
            r["resolved"] and ex["stop"] == "complete" and bool((d / "workspace.diff").stat().st_size)
        ):
            raise ValueError("inconsistent completion")
        labels[job["id"], job["arm"], job["seed"]] = dict(**r, tokens=ex["generated"], stop=ex["stop"])
    return data, info, labels


def matrix(data, labels, target="success"):
    tasks = data["tasks"]
    arms = data["arms"]
    y = np.full((len(tasks), len(arms)), np.nan)
    t = y.copy()
    horizon = data["cfg"]["limits"]["seconds"]
    for i, task in enumerate(tasks):
        for j, arm in enumerate(arms):
            rows = [labels[task["id"], arm, s] for s in data["seeds"] if (task["id"], arm, s) in labels]
            if rows:
                # Official resolution is necessary. A missing final answer is still a failure.
                y[i, j] = np.mean([r[target] for r in rows])
                t[i, j] = np.mean([min(horizon, r["seconds"]) for r in rows])
    return y, t


def bundle(path, kind, weights, stats, data):
    if kind not in KINDS:
        raise ValueError("unapproved kind")
    raw = b"".join(w.astype("<f4").tobytes() for w in weights)
    meta = dict(
        version=1,
        kind=kind,
        dtype="F32LE",
        schema=checksum(CFG / "features.json"),
        engine="9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832",
        ple="419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4",
        template="50383841da44f207c2963a785171af043576cd160e905140878537cf72dd4e78",
        encoder=PINS["model.safetensors"]["sha256"],
        tokenizer=PINS["tokenizer.json"]["sha256"],
        revision="6221f95907a4522e78e9e7663ec65bf86edcffa7",
        actions=data["arms"],
        seconds=data["cfg"]["limits"]["seconds"],
        weights=sha(raw),
        calibration="identity",
        approved=[],
        purpose="diagnostic",
        fallback="high",
        plan=digest(data),
        **{k: v.tolist() for k, v in stats.items()},
    )
    write(path / "weights.bin", raw)
    write(path / "manifest.json", meta)


def install(source, dest, cfg):
    """Atomic link switch. Invalid bundles never replace the running version."""
    if dest.exists() and not dest.is_symlink():
        raise ValueError("expected an install symlink or unused path")
    dest.parent.mkdir(parents=True, exist_ok=True)
    stage = Path(tempfile.mkdtemp(dir=dest.parent, prefix=".decision-"))
    for name in ("weights.bin", "manifest.json"):
        shutil.copyfile(source / name, stage / name)
    encode(cfg, [{"text": "check"}], bundle=stage)
    link = stage.with_suffix(".next")
    if dest.is_symlink():
        link.symlink_to(os.readlink(dest))
        link.replace(dest.with_name(dest.name + ".previous"))
    link.symlink_to(stage.name)
    link.replace(dest)


def proposed(p, t):
    result = np.full(len(p), 2)
    for j in (0, 1):
        chosen = (p[:, j] >= p[:, 2]) & (t[:, j] < t[np.arange(len(t)), result])
        result[chosen] = j
    return result


def learning(data, y, t, mask, groups):
    """Fixed C, leave-one-training-repository-out. No calibration or validation labels."""
    result = {}
    if len(set(groups[mask])) < 2:
        return result
    for kind in ("ngram", "blink"):
        errors = {}
        for g in sorted(set(groups[mask])):
            available = np.flatnonzero(mask & (groups != g))
            inner = mask & (groups == g)
            for n in sorted({min(limit, len(available)) for limit in (2, 5, 10, 15, 20)}):
                fit = np.zeros(len(groups), bool)
                fit[available[:n]] = True
                if not np.isfinite(y[fit]).any(axis=0).all():
                    continue
                x, _ = model.transform(data[kind], fit)
                w, _ = model.linear(x, y, t, fit, 0.1)
                p, _ = model.predict(x[inner], w, 1)
                err = float(np.nanmean((p - y[inner]) ** 2))
                errors.setdefault(n, []).append(err)
        result[kind] = {n: {"folds": len(e), "rate_mse": float(np.mean(e))} for n, e in errors.items()}
    return result


def train(out, kinds, target="success"):
    data, counts, labels = observations(out)
    if target not in ("success", "resolved"):
        raise ValueError("invalid training target")
    y, t = matrix(data, labels, target)
    bank = problems(data["cfg"])
    inputs = [
        initial(bank[task["id"]]["problem_statement"], data["cfg"]["limits"]) for task in data["tasks"]
    ]
    from parity import FIXTURES

    fixtures = [{"text": v, "previous": FIXTURES[i - 1] if i else None} for i, v in enumerate(FIXTURES)]
    groups = np.array([task["group"] for task in data["tasks"]])
    mask = np.array([task["split"] == "train" for task in data["tasks"]]) & np.isfinite(y).any(axis=1)
    if not mask.any() or not np.isfinite(y[mask]).any(axis=0).all():
        raise ValueError("blocked: need at least one real training observation per arm")
    horizon = data["cfg"]["limits"]["seconds"]
    stats = {
        "counts": counts,
        "train_tasks": int(mask.sum()),
        "target": target,
        "train_attempts": sum(
            1 for i, a, s in labels if any(t["id"] == i and t["split"] == "train" for t in data["tasks"])
        ),
        "train_groups": len(set(groups[mask])),
        "source": digest(
            [
                "complete-v1" if target == "success" else "upstream-v1",
                sorted((str(k), v) for k, v in labels.items()),
            ]
        ),
        "fits": {},
    }
    root = out / "models" / stats["source"]
    for kind in kinds:
        if kind not in KINDS:
            raise ValueError("unknown model")
        key = "ngram" if kind == "ngram" else "blink"
        raw = [load(out / "features" / (t["hash"] + ".json"))[key]["values"] for t in data["tasks"]]
        if kind == "blink-linear":
            for variant, columns in (("state-only", slice(0, 512)), ("blink-only", slice(512, 544))):
                ablated = np.array(raw, dtype=np.float32)
                ablated[:, columns] = 0
                w, s, fit = model.fit_linear(ablated, y, t, mask, groups, horizon)
                x, _ = model.transform(ablated, mask, s)
                p, cost = model.predict(x, w, horizon)
                decisions = proposed(p, cost)
                pred = [
                    {"success": a.tolist(), "seconds": b.tolist(), "proposal": data["arms"][j]}
                    for a, b, j in zip(p, cost, decisions, strict=True)
                ]
                write(root / variant / "predictions.json", pred)
                stats["fits"][variant] = dict(status="passed", offline_only=True, **fit)
        for seed in [11, 29, 47] if kind == "blink-mlp" else [11]:
            name = kind if seed == 11 else kind + str(seed)
            if kind == "blink-mlp":
                if stats["train_groups"] < 2:
                    stats["fits"][name] = {"status": "blocked", "reason": "single group"}
                    continue
                w, s, fit = model.mlp(raw, y, t, mask, groups, horizon, seed)
            else:
                w, s, fit = model.fit_linear(raw, y, t, mask, groups, horizon)
            x, _ = model.transform(raw, mask, s)
            p, cost = model.predict(x, w, horizon)
            bundle(root / name, kind, w, s, data)
            scores = encode(data["cfg"], inputs, key, root / name)
            rs = np.asarray([a["success"] for a in scores])
            rt = np.asarray([a["seconds"] for a in scores])
            err = float(np.abs(rs - p).max())
            time_err = float(np.abs(rt - cost).max())
            if err > data["cfg"]["policy"]["score_atol"] or time_err / horizon > 1e-5:
                raise ValueError(("roundtrip", err, time_err))
            actions = [data["arms"][j] for j in proposed(p, cost)]
            if actions != [a["proposal"] for a in scores]:
                raise ValueError("decision parity")
            probe = encode(data["cfg"], fixtures, key, root / name)
            reverse = encode(data["cfg"], fixtures[::-1], key, root / name)
            test_raw = [v["values"] for v in encode(data["cfg"], fixtures, key)]
            fixture_x, _ = model.transform(test_raw, None, s)
            fixture_p, fixture_time = model.predict(fixture_x, w, horizon)
            f_err = float(np.abs(np.array([r["success"] for r in probe]) - fixture_p).max())
            ft_err = float(np.abs(np.array([r["seconds"] for r in probe]) - fixture_time).max())
            if (
                probe != reverse[::-1]
                or f_err > 1e-5
                or ft_err / horizon > 1e-5
                or [data["arms"][j] for j in proposed(fixture_p, fixture_time)]
                != [r["proposal"] for r in probe]
            ):
                raise ValueError(("fixed fixture parity", name, f_err, ft_err))
            stats["fits"][name] = dict(
                status="passed",
                max_abs=err,
                max_time_abs=time_err,
                fixture_max_abs=f_err,
                fixture_max_time_abs=ft_err,
                **fit,
            )
            write(root / name / "predictions.json", scores)
    raws = {
        k: [load(out / "features" / (r["hash"] + ".json"))[k]["values"] for r in data["tasks"]]
        for k in ("ngram", "blink")
    }
    stats["learning_curve"] = learning(raws, y, t, mask, groups)
    write(root / "record.json", stats)
    write(out / ("trained.json" if target == "success" else "upstream.json"), stats)
    return stats


def trained(out, name):
    record = load(out / "trained.json")
    if record["fits"][name]["status"] != "passed":
        raise ValueError("model not trained")
    return out / "models" / record["source"] / name
