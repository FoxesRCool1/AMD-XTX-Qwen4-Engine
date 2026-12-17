"""One infrastructure retry for a failed development control. No trajectory feedback."""

import subprocess

from adapters import gym
from common import load, problems, write
from plan import read


def retry(out):
    data = read(out)
    bank = problems(data["cfg"], grader=True)
    for task in data["tasks"]:
        key = task["id"]
        path = out / "controls" / (key + ".json")
        target = out / "retries" / (key + ".json")
        if target.exists() or not (path.exists() or path.with_suffix(".error").exists()):
            continue
        if path.exists():
            a, b = load(path)
            if a["valid"] and b["valid"] and not a["resolved"] and b["resolved"]:
                continue
        image = load(out / "images.json")[key]["image"]
        try:
            a, b = gym.controls(bank[key], image)
        except (RuntimeError, subprocess.SubprocessError) as e:
            write(target, {"error": type(e).__name__})
            print(key, "blocked", type(e).__name__, flush=True)
            continue
        write(target, [a, b])
        print(
            key,
            "passed" if a["valid"] and b["valid"] and not a["resolved"] and b["resolved"] else "failed",
            flush=True,
        )


def regrade(out):
    """Retry technical grader failures exactly once on the same saved bytes."""
    from common import CFG, checksum

    data = read(out)
    bank = problems(data["cfg"], grader=True)
    pins = load(CFG / "images.json")
    for j in data["jobs"]:
        d = out / "jobs" / j["run"]
        after = d / "after.json"
        if not (after.exists() or (d / "grader.error").exists()) or (d / "regrade.json").exists():
            continue
        if after.exists() and load(after)["valid"]:
            continue
        ex = load(d / "execution.json")
        image = pins[j["id"]]["image"]
        if ex["image"] != image or ex["run_id"] != j["run"]:
            raise ValueError("unapproved environment")
        saved = d / "workspace.diff"
        if after.exists():
            write(d / "original.json", load(after))
        retry = {"diff": checksum(saved), "status": "attempted"}
        write(d / "regrade.json", retry)
        try:
            label = gym.grade(bank[j["id"]], image, saved.read_bytes())
        except (RuntimeError, subprocess.SubprocessError) as e:
            write(d / "regrade.json", retry | {"status": "error", "error": type(e).__name__})
            continue
        label["grading_s"] = label.pop("seconds", None)
        label.update(
            schema_version=1,
            run_id=j["run"],
            reward=int(label["resolved"]),
            timeout=ex["stop"] == "timeout",
            seconds=ex["wall_s"],
            success=bool(saved.stat().st_size) and label["resolved"] and ex["stop"] == "complete",
        )
        write(after, label)
        write(d / "regrade.json", retry | {"status": "valid" if label["valid"] else "invalid"})
        print(j["run"], "regraded", label["valid"], flush=True)
