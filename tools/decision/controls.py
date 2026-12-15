"""Audit-only: unchanged and official reference patches, separate from the agent."""

import subprocess

from adapters import gym
from common import load, problems, write
from plan import read


def run(out):
    data = read(out)
    bank = problems(data["cfg"], grader=True)
    pins = load(out / "images.json")
    for item in data["tasks"]:
        key = item["id"]
        image = pins[key]["image"]
        path = out / "controls" / (key + ".json")
        if not path.exists():
            if subprocess.run(
                ["docker", "image", "inspect", image], capture_output=True, check=False
            ).returncode:
                continue
            try:
                pair = gym.controls(bank[key], image)
            except (subprocess.SubprocessError, RuntimeError) as exc:
                write(path.with_suffix(".error"), {"error": type(exc).__name__})
                print(key, "blocked", type(exc).__name__, flush=True)
                continue
            write(path, pair)
        neg, pos = load(path)
        ok = neg["valid"] and pos["valid"] and not neg["resolved"] and pos["resolved"]
        print(key, "passed" if ok else "failed", neg.get("exit"), pos.get("exit"), flush=True)
