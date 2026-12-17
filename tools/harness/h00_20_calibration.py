"""Measure explicit MA05 calibration on a private worker. Preserve no model text."""

import json
import subprocess
import sys
import time
from pathlib import Path

from h00_18_verify import sha
from h00_card import CARD, kernel
from h00_control_cli import MODEL
from h00_effects_card import ready
from h00_lab import Lab
from h00_run_card import ROOM, until, vram


def measure(cli, lab, options):
    start = time.monotonic()
    p = subprocess.run(
        [cli, "agent", "doctor", "--calibrate", *options],
        env=lab.env,
        cwd=lab.project,
        capture_output=True,
        timeout=240,
        check=False,
    )
    assert p.returncode == 0, p.stderr[-500:]
    assert not lab.sessions.exists()
    c = json.loads(p.stdout)["engine"]
    rows = c["capabilities"]["measurements"]
    assert len(rows) == 6 and len({r["context"] for r in rows}) == 3
    assert all(
        r["profile"] == c["performance"]["id"]
        and r["synthetic"]
        and r["ttft_ms"] is not None
        and r["generated"] <= 64
        for r in rows
    )
    return {
        "build": sha(cli),
        "seed": 11,
        "measurements": rows,
        "performance": c["performance"],
        "resources": c.get("resources"),
        "wall_ms": round((time.monotonic() - start) * 1000),
    }


def native(cli):
    ready(MODEL)
    assert (
        subprocess.run(
            ["systemctl", "--user", "is-active", "--quiet", "llama-swap.service"],
            check=False,
        ).returncode
        == 3
    )
    start, before = time.time(), vram()
    change = (CARD / "power_dpm_force_performance_level").read_text().strip() != "high"
    if change:
        subprocess.run(["systemctl", "start", "amdgpu-perf-high.service"], check=True)
    try:
        assert (
            CARD / "power_dpm_force_performance_level"
        ).read_text().strip() == "high"
        with Lab() as lab:
            lab.env["AMD_ENGINE_MODEL"] = str(MODEL)
            report = measure(
                cli, lab, ["--backend", "native", "--ctx", "131072", "--kv", "q8"]
            )
            assert report["performance"]["resident"]["device_bytes"] > 0
        assert until(lambda: vram() < before + ROOM, 15)
        assert not kernel(start)
        print(
            json.dumps(
                dict(
                    case="native-calibration",
                    status="PASS",
                    vram_mib=[before, vram()],
                    clock="high",
                    **report,
                )
            )
        )
    finally:
        if change:
            subprocess.run(
                ["systemctl", "stop", "amdgpu-perf-high.service"], check=True
            )


if __name__ == "__main__":
    native(Path(sys.argv[1]).resolve())
