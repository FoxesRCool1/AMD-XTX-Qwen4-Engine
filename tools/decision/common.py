"""Private, atomic local records. The only network operation here is explicit setup."""

import hashlib
import json
import os
import subprocess
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CFG = ROOT / "configs/decision"
RUNS = ROOT / "runs/decision"
PINS = json.loads((CFG / "assets.json").read_text())
BIN = ROOT / "target/release/decision"
GYM = "242429c188fcfd06aad13fce9a54d450470bf0ac"


def load(path):
    return json.loads(path.read_text())


def sha(data):
    return hashlib.sha256(data).hexdigest()


def digest(x):
    return sha(json.dumps(x, sort_keys=True, allow_nan=False).encode())


def checksum(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        if not isinstance(data, bytes):
            data = (json.dumps(data, sort_keys=True, allow_nan=False) + "\n").encode()
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, path)


def config(path=CFG / "dev.toml"):
    return tomllib.loads(path.read_text())


def assets(cfg, fetch=False, archive=False):
    base = Path(cfg["assets"])
    base.mkdir(exist_ok=True, parents=True)
    for name, pin in PINS.items():
        if not archive and name.startswith(("OpenHands", "SWE-Gym-train")):
            continue
        file = base / name
        if not file.exists() and fetch:
            tmp = file.with_suffix(".download")
            subprocess.run(["curl", "-fsSL", "--retry", "2", pin["url"], "-o", tmp], check=True)
            if checksum(tmp) != pin["sha256"]:
                raise ValueError("download mismatch")
            tmp.replace(file)
        if file.stat().st_size != pin["bytes"] or checksum(file) != pin["sha256"]:
            raise ValueError(f"asset mismatch {name}")
    return base


def problems(cfg, full=False, grader=False):
    import pyarrow.parquet as pq

    name = "SWE-Gym" if full else "SWE-Gym-Lite"
    file = Path(cfg["assets"]) / (name + "-train-00000-of-00001.parquet")
    if checksum(file) != PINS[file.name]["sha256"]:
        raise ValueError("wrong development source")
    cols = None if grader else ["instance_id", "repo", "problem_statement", "base_commit"]
    return {r["instance_id"]: r for r in pq.read_table(file, columns=cols).to_pylist()}
