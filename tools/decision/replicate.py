"""Freeze additional train-only SWE-Gym blocks without changing the pilot."""

import shutil

from audit import audit
from collect import validate_controls
from common import digest, load, write
from extend import transfer
from plan import read, replication_blocks


def freeze(pilot, out, seed):
    base = read(pilot)
    audit(pilot)
    data = replication_blocks(base, seed)
    images = load(pilot / "images.json")
    out.mkdir(parents=True, exist_ok=False)
    write(out / "images.json", {t["id"]: images[t["id"]] for t in data["tasks"]})
    for task in data["tasks"]:
        for folder in ("controls", "retries"):
            for suffix in (".json", ".error"):
                path = pilot / folder / (task["id"] + suffix)
                if path.exists():
                    transfer(path, out / folder / path.name)
    write(out / "plan.json", data)
    write(out / "lock.json", digest(data))
    return audit(out)


def merge(pilot, source, out):
    base, extra = read(pilot), read(source)
    if len(extra["seeds"]) != 1 or extra != replication_blocks(base, extra["seeds"][0]):
        raise ValueError("replication differs from the frozen training blocks")
    audit(pilot)
    audit(source, require_all=True)
    images = load(pilot / "images.json")
    if load(source / "images.json") != {t["id"]: images[t["id"]] for t in extra["tasks"]}:
        raise ValueError("replication images changed")
    for task in extra["tasks"]:
        key = task["id"]
        for folder in ("controls", "retries"):
            for suffix in (".json", ".error"):
                path = folder + "/" + key + suffix
                old, new = pilot / path, source / path
                if old.exists() != new.exists() or (old.exists() and old.read_bytes() != new.read_bytes()):
                    raise ValueError("replication controls changed")
        # Never invoke a fresh grader while merging offline records.
        if not any((source / f / (key + ".json")).is_file() for f in ("controls", "retries")):
            raise ValueError("missing environment controls")
        if not validate_controls(source, {"instance_id": key}, images[key]["image"]):
            raise ValueError("unverified environment")
    data = dict(
        base,
        jobs=base["jobs"] + extra["jobs"],
        seeds=base["seeds"] + extra["seeds"],
        replication=digest(extra),
    )
    out.mkdir(parents=True, exist_ok=False)
    for folder in ("controls", "retries", "features", "jobs"):
        if (pilot / folder).exists():
            shutil.copytree(pilot / folder, out / folder)
    for job in extra["jobs"]:
        path = "jobs/" + job["run"]
        shutil.copytree(source / path, out / path)
    write(out / "images.json", images)
    write(out / "plan.json", data)
    write(out / "lock.json", digest(data))
    return audit(out)
