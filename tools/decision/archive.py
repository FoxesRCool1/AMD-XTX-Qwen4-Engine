"""Exploratory non-Qwen task difficulty experiment. No trajectories or patches as features."""

import numpy as np
import pyarrow.parquet as pq
from collect import encode
from common import RUNS, assets, digest, problems, write
from evaluate import reliability
from model import linear, predict, transform
from plan import QUOTAS, read


def run(cfg, pilot):
    base = assets(cfg, archive=True)
    data = read(pilot)
    bank = problems(cfg, full=True)
    pilot_ids = {t["id"] for t in data["tasks"]}
    pilot_commits = {bank[i]["base_commit"] for i in pilot_ids}
    splits = {repo: s for s, q in QUOTAS.items() for repo in q}
    allowed = sorted(
        [
            i
            for i, t in bank.items()
            if t["repo"] in splits and i not in pilot_ids and t["base_commit"] not in pilot_commits
        ],
        key=digest,
    )
    labels = {}
    errors = 0
    for f in sorted(base.glob("OpenHands-*.parquet")):
        table = pq.read_table(f, columns=["instance_id", "run_id", "resolved", "test_result.report"])
        for row in table.to_pylist():
            i = row["instance_id"]
            if i not in allowed or not row["run_id"].startswith(
                "gpt-4o-2024-08-06_maxiter_50_N_v2.1-no-hint-train-"
            ):
                continue
            report = row["report"]
            if (
                not report
                or report["error_eval"]
                or report["test_timeout"]
                or report["resolved"] != row["resolved"]
            ):
                errors += 1
                continue
            labels.setdefault(i, []).append(int(row["resolved"]))
    ids = [i for i in allowed if i in labels]
    inputs = [{"text": bank[i]["problem_statement"]} for i in ids]
    y = np.array([np.mean(labels[i]) for i in ids])[:, None]
    split = np.array([splits[bank[i]["repo"]] for i in ids])
    train = split == "train"
    result = {
        "source": "SWE-Gym/OpenHands-Sampled-Trajectories",
        "purpose": "diagnostic-only",
        "tasks": {s: int(sum(split == s)) for s in QUOTAS},
        "excluded_infra": errors,
        "attempts": sum(map(len, labels.values())),
        "methods": {},
    }
    out = RUNS / "archive"
    for kind in ("ngram", "blink"):
        raw = [v["values"] for v in encode(cfg, inputs, kind)]
        fit = {}
        for count in sorted({min(n, int(train.sum())) for n in (30, 100, 300, len(ids))}):
            mask = train & (train.cumsum() <= count)
            x, stats = transform(raw, mask)
            w, _ = linear(x, y, np.zeros_like(y), mask, 0.1)
            p, _ = predict(x, w, 1)
            fit[count] = {}
            for s in ("calibration", "validation"):
                pred = []
                obs = []
                for j, i in enumerate(ids):
                    if split[j] == s:
                        pred.extend([float(p[j, 0])] * len(labels[i]))
                        obs.extend(labels[i])
                fit[count][s] = reliability(pred, obs)
        result["methods"][kind] = fit
        # Only the success coefficients exist for this external experiment. No made-up runtime target.
        write(out / (kind + ".f32"), w[0][0].astype("<f4").tobytes())
        write(out / (kind + ".json"), {k: v.tolist() for k, v in stats.items()})
    write(out / "evaluation.json", result)
    return result
