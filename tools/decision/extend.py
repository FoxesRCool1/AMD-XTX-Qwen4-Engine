"""Make the fourth arm comparable without rerunning the first three or changing the pilot grid."""

import shutil

from audit import audit
from common import checksum, load, write
from plan import read


def transfer(src, dst):
    if dst.exists():
        if checksum(src) != checksum(dst):
            raise ValueError(f"immutable file mismatch {dst}")
        return
    dst.parent.mkdir(exist_ok=True, parents=True)
    shutil.copyfile(src, dst)


def verify_match(left, right):
    a, b = read(left), read(right)
    if any(a[k] != b[k] for k in ("tasks", "seeds", "cfg", "version", "suite")):
        raise ValueError("different protocols")
    if load(left / "images.json") != load(right / "images.json"):
        raise ValueError("different environments")


def controls(src, dst):
    verify_match(src, dst)
    for folder in ("controls", "retries"):
        for f in (src / folder).glob("*"):
            if f.suffix in (".json", ".error"):
                transfer(f, dst / folder / f.name)


def combine(pilot, xhigh, dest):
    four = read(dest)
    if (
        read(pilot)["arms"] != ["off", "low", "high"]
        or read(xhigh)["arms"] != ["xhigh"]
        or four["arms"] != ["off", "low", "high", "xhigh"]
    ):
        raise ValueError("expected pilot and fourth action")
    source = {}
    for root in (pilot, xhigh):
        audit(root)
        controls(root, dest)
        for f in (root / "features").glob("*.json"):
            transfer(f, dest / "features" / f.name)
        for job in read(root)["jobs"]:
            source[job["run"]] = (root, job)
    for j in four["jobs"]:
        rid = j["run"]
        root, old = source[rid]
        if old != j:
            raise ValueError("wrong job")
        for f in (root / "jobs" / rid).glob("*"):
            if f.is_file():
                transfer(f, dest / "jobs" / rid / f.name)
    if (pilot / "external.json").exists():
        extra = load(pilot / "external.json")
        if extra["plan"] != load(pilot / "lock.json"):
            raise ValueError("classifier plan mismatch")
        write(dest / "external.json", extra | {"plan": load(dest / "lock.json")})
    write(
        dest / "sources.json",
        [
            {"plan": load(root / "lock.json"), "execution_order": read(root)["jobs"]}
            for root in (pilot, xhigh)
        ],
    )
    return audit(dest)
