"""Frozen public and pilot-training inputs. No operator data or controller use."""

from dataclasses import asdict, dataclass
from pathlib import Path

import h12_matrix as matrix
import quality as q
from common import CFG, GYM, PINS

PILOT = Path("runs/decision/pilot")
PLAN = "eec4dc8ac0a3be8d67a1733303330e4344072ac37fef63678497289d96561c3b"
IMAGES = "065f25e09c1aea7b777df1fb87c66bc1d6926b6af65e82934baf8d463b171bcf"
GROUPS = {"getmoto/moto", "facebookresearch/hydra", "python/mypy", "dask/dask"}
EXCLUDED = "getmoto__moto-5562"
DATA = Path("runs/decision/assets/SWE-Gym-Lite-train-00000-of-00001.parquet")
TIERS = {"quick": ("local", "pipe"), "local": ("local",), "gym": ("pipe",)}
SEED = 11


@dataclass(frozen=True)
class Task:
    key: str
    group: str
    prompt: str
    image: str
    control: str
    base: str | None = None

    def metadata(self):
        return {**asdict(self), "prompt": q.digest(self.prompt)}


def training():
    pilot = q.load(PILOT / "plan.json")
    if q.digest(pilot) != PLAN or q.load(PILOT / "lock.json") != PLAN:
        raise ValueError("pilot selection changed")
    tasks = [t for t in pilot["tasks"] if t["split"] == "train"]
    if len(tasks) != 20 or {t["group"] for t in tasks} != GROUPS:
        raise ValueError("unexpected training repositories")
    return tasks, pilot["cfg"]["limits"]


def gym_rows(keys, grade=False):
    import pyarrow.parquet as pq

    allowed = {t["id"] for t in training()[0]} - {EXCLUDED}
    if (
        set(keys) != allowed
        or len(keys) != 19
        or q.checksum(DATA) != PINS[DATA.name]["sha256"]
    ):
        raise ValueError("only the frozen training set is allowed")
    columns = (
        None if grade else ["instance_id", "repo", "problem_statement", "base_commit"]
    )
    table = pq.read_table(
        DATA, columns=columns, filters=[("instance_id", "in", list(keys))]
    )
    return {r["instance_id"]: r for r in table.to_pylist()}


def gym_tasks():
    tasks, limits = training()
    if q.checksum(CFG / "images.json") != IMAGES:
        raise ValueError("image pin changed")
    images = q.load(CFG / "images.json")
    pins = q.load(PILOT / "images.json")
    bank = gym_rows([t["id"] for t in tasks if t["id"] != EXCLUDED])
    selected = []
    for t in tasks:
        key = t["id"]
        path = PILOT / "retries" / (key + ".json")
        if not path.exists():
            path = PILOT / "controls" / path.name
        neg, pos = q.load(path)
        if (
            not all(row["valid"] and row["grader"] == GYM for row in (neg, pos))
            or neg["resolved"]
        ):
            raise ValueError("invalid pilot controls")
        if key == EXCLUDED and not pos["resolved"]:
            continue
        if key == EXCLUDED or not pos["resolved"] or images[key] != pins[key]:
            raise ValueError("unexpected control or image")
        row = bank[key]
        if q.digest(row) != t["hash"] or row["repo"] != t["group"]:
            raise ValueError("wrong task or repository")
        selected.append(
            Task(
                key,
                row["repo"],
                row["problem_statement"],
                images[key]["image"],
                q.checksum(path),
                row["base_commit"],
            )
        )
    return selected, limits


def public(tier):
    if tier == "quick":
        return list(matrix.cohort())
    if tier != "local":
        raise ValueError("unknown public tier")
    return [
        (s, k, prompt, tests, gold)
        for s, k, _, prompt, tests, gold in q.cases(matrix.COHORT)
    ]


def inputs(tier):
    if tier == "gym":
        return gym_tasks()
    rows = public(tier)
    if len({r[1] for r in rows}) != (4 if tier == "quick" else 20):
        raise ValueError("changed public coverage")
    return [
        Task(k, s, p, q.IMAGE, q.digest([t, gold])) for s, k, p, t, gold in rows
    ], matrix.LIMITS["tokens"]


def schedule(tier, tasks, rep, test):
    for i, t in enumerate(tasks):
        for j, mode in enumerate(TIERS[tier]):
            arms = ["before", "after"]
            if test and tier == "quick" and mode == "pipe":
                arms.append("fault")
            if (i + j + rep) % 2:
                arms.reverse()
            for arm in arms:
                yield [t.key, mode, arm]


def controls(tier):
    if tier == "gym":
        # gym_tasks has already checked the archived, pinned controls.
        return
    for _, _, _, check, gold in public(tier):
        if not q.grade(gold.encode(), check) or q.grade(b"", check):
            raise ValueError("invalid public controls")
