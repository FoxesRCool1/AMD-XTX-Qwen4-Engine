"""Freeze repository splits and job order before any outcomes."""

import random
import re
import shutil
import subprocess

from common import digest, load, problems, write

# Fixed in advance. Use repositories with CPU environments and upstream pytest parsers.
QUOTAS = {
    "train": {"getmoto/moto": 5, "facebookresearch/hydra": 5, "python/mypy": 5, "dask/dask": 5},
    "calibration": {"pydantic/pydantic": 3, "conan-io/conan": 2},
    "validation": {"iterative/dvc": 3, "pandas-dev/pandas": 2},
}


def freeze(cfg, out, tasks, arms, seeds):
    if not (
        2 <= tasks <= 30
        and len(set(arms)) == len(arms)
        and set(arms) <= {"off", "low", "high", "xhigh", "default"}
        and len(set(seeds)) == len(seeds)
        and all(0 <= s < 2**32 for s in seeds)
    ):
        raise ValueError("invalid pilot")
    bank = problems(cfg)
    selected, seen = [], set()
    for split, groups in QUOTAS.items():
        for repo, count in groups.items():
            items = sorted((i for i in bank if bank[i]["repo"] == repo), key=digest)
            for i in items:
                task = bank[i]
                keys = {
                    task["base_commit"],
                    digest(re.sub(r"\W+", "", task["problem_statement"].lower())),
                }
                if keys & seen:
                    continue
                seen.update(keys)
                selected.append({"id": i, "group": repo, "split": split, "hash": digest(task)})
                count -= 1
                if count == 0:
                    break
            if count:
                raise ValueError("insufficient independent instances")
    selected = selected[:tasks]
    rng = random.Random(407)
    blocks = [(t["id"], s) for t in selected for s in seeds]
    rng.shuffle(blocks)
    jobs = []
    for i, s in blocks:
        for a in rng.sample(arms, len(arms)):
            jobs.append({"id": i, "arm": a, "seed": s, "run": digest([cfg, i, s, a])[:32]})
    data = {
        "version": 1,
        "suite": "swe-gym-lite",
        "cfg": cfg,
        "tasks": selected,
        "arms": arms,
        "seeds": seeds,
        "jobs": jobs,
    }
    p = out / "plan.json"
    if p.exists() and load(p) != data:
        raise ValueError("plan already frozen")
    write(p, data)
    write(out / "lock.json", digest(data))
    return data


def replication_blocks(base, seed):
    if "replication" in base or "parent" in base:
        raise ValueError("expected an original pilot")
    if type(seed) is not int or not 0 <= seed < 2**32 or seed in base["seeds"]:
        raise ValueError("expected an unused generation seed")
    groups = {}
    for task in base["tasks"]:
        if task["split"] == "train":
            groups.setdefault(task["group"], task)
    tasks = list(groups.values())
    if not tasks:
        raise ValueError("no training groups")
    rng = random.Random(407)
    jobs = []
    for task in rng.sample(tasks, len(tasks)):
        i = task["id"]
        for arm in rng.sample(base["arms"], len(base["arms"])):
            jobs.append(
                {
                    "id": i,
                    "seed": seed,
                    "arm": arm,
                    "run": digest([base["cfg"], i, seed, arm])[:32],
                }
            )
    return dict(base, tasks=tasks, seeds=[seed], jobs=jobs, parent=digest(base))


def read(out):
    data = load(out / "plan.json")
    if digest(data) != load(out / "lock.json") or data["suite"] != "swe-gym-lite":
        raise ValueError("plan changed")
    return data


def images(out, pull=False, limit=None):
    from common import CFG

    pins = load(CFG / "images.json")
    chosen = {task["id"]: pins[task["id"]] for task in read(out)["tasks"]}
    path = out / "images.json"
    if path.exists() and load(path) != chosen:
        raise ValueError("frozen development images changed")
    write(path, chosen)
    for i, pin in list(chosen.items())[:limit]:
        print(i, pin["size"], flush=True)
        if pull:
            if shutil.disk_usage(out).free < pin["size"] * 4 + 30 * 2**30:
                raise RuntimeError("disk reserve")
            subprocess.run(["docker", "pull", "--quiet", pin["image"]], check=True)
