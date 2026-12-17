"""One private streaming correctness check on the XTX. No performance claim."""

import hashlib
import json
import pathlib
import subprocess
import sys
import time

import h00_card
from h00_control_cli import MODEL
from h00_effects_card import ready
from h00_lab import Lab
from h00_run_card import ROOM, until, vram


def run(cli):
    ready(MODEL)
    start, before = time.time(), vram()
    with Lab() as lab:
        cmd = [
            cli,
            "agent",
            "chat",
            "--json",
            "--backend",
            "native",
            "--ctx",
            "65536",
            "--kv",
            "q8",
            "--effort",
            "off",
            "--per-call",
            "128",
            "--seed",
            "11",
        ]
        result = subprocess.run(
            cmd,
            env=lab.env | {"AMD_ENGINE_MODEL": str(MODEL)},
            cwd=lab.project,
            input="Reply with just the word MAPLE without using tools.\n/quit\n",
            text=True,
            capture_output=True,
            timeout=120,
            check=False,
        )
        assert not h00_card.kernel(start), "check kernel messages before continuing"
        assert result.returncode == 0, result.stderr[-500:]
        answer = json.loads(result.stdout.splitlines()[0])["data"]["answer"]
        assert answer.strip() == "MAPLE", answer
        assert until(lambda: vram() < before + ROOM, 10)
        return {
            "build": hashlib.sha256(cli.read_bytes()).hexdigest(),
            "profile": "xtx-35b-q8-65536",
            "case": "native-stream",
            "seed": 11,
            "status": "PASS",
            "reason": "MAPLE",
            "vram_mib": [before, vram()],
            "wall_ms": round((time.time() - start) * 1000),
            "result": hashlib.sha256(answer.encode()).hexdigest(),
        }


if __name__ == "__main__":
    print(json.dumps(run(pathlib.Path(sys.argv[1]).resolve())))
