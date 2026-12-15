"""Offline diagnostic commands and explicit, isolated live comparison."""

import os
import platform
import shutil
import subprocess
from pathlib import Path

import collect
import plan
from common import BIN, checksum, load, problems, write


def doctor(cfg):
    gpu = Path("/sys/class/drm/card1/device")
    info = {
        "python": platform.python_version(),
        "rust": subprocess.check_output(["rustc", "-V"], text=True).strip(),
        "disk_free_gib": shutil.disk_usage(".").free / 2**30,
        "encoder": BIN.exists(),
        "assets": Path(cfg["assets"]).is_dir(),
        "grader": (Path("target/decision-gym/upstream.tar.gz")).exists(),
        "docker": shutil.which("docker") is not None,
        "mode": os.getenv("AMD_DECISION", "disabled"),
        "vram_free_mib": (
            int((gpu / "mem_info_vram_total").read_text())
            - int((gpu / "mem_info_vram_used").read_text())
        )
        / 2**20
        if gpu.exists()
        else None,
    }
    if BIN.exists():
        info["exporter"] = checksum(BIN)
    return info


def replay(out, bundle, split):
    data = plan.read(out)
    meta = load(bundle / "manifest.json")
    if meta["plan"] != load(out / "lock.json"):
        raise ValueError("unrelated bundle")
    bank = problems(data["cfg"])
    inputs = [
        collect.initial(bank[t["id"]]["problem_statement"], data["cfg"]["limits"])
        for t in data["tasks"]
        if t["split"] == split
    ]
    if not inputs:
        raise ValueError("empty split")
    predicted = collect.encode(data["cfg"], inputs, bundle=bundle)
    return {
        "decisions": len(inputs),
        "mode": "shadow",
        "applied": 0,
        "proposed": {a: sum(p["proposal"] == a for p in predicted) for a in data["arms"]},
    }


def report(out):
    from collections import Counter

    from train import observations

    data, counts, labels = observations(out)
    state = {
        "plan": load(out / "lock.json"),
        "counts": counts,
        "blind": "not_run",
        "stop": dict(Counter(r["stop"] for r in labels.values())),
        "arms": {},
    }
    for a in data["arms"]:
        rows = [r for (_, arm, _), r in labels.items() if arm == a]
        state["arms"][a] = {
            "n": len(rows),
            "completed": sum(r["success"] for r in rows),
            "resolved": sum(r["resolved"] for r in rows),
            "tokens": sum(r["tokens"] for r in rows),
            "seconds": sum(r["seconds"] for r in rows),
            "grading_s": sum(r["grading_s"] or 0 for r in rows),
        }
    for f in ("trained", "evaluation-calibration", "evaluation-validation"):
        if (out / (f + ".json")).exists():
            state[f] = load(out / (f + ".json"))
    write(out / "report.json", state)
    return state
