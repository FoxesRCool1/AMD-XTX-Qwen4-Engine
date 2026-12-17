"""Collect independent XTX calibration, blind A/A pairs and depth-zero controls."""

import argparse
import os
import re
import subprocess
import time
from pathlib import Path

import h12_matrix as matrix
import quality as q

SPEC0 = Path(__file__).with_name("spec0.sh")
GPU = matrix.trials.GPU
CLIENT = Path("target/decision-ref/bench-endpoint")
PROMPTS = {"copy": 1307, "long": 19505, "reason": 407}


def safety(since):
    logs = subprocess.check_output(
        ["journalctl", "-k", "--since", f"@{since}", "--no-pager"]
    )
    if re.search(
        rb"gpu reset|ring .*tim(e|ed)out|amdgpu.*(fault|error)", logs, re.IGNORECASE
    ):
        raise RuntimeError("GPU diagnostic stop")
    if (GPU / "power_dpm_force_performance_level").read_text().strip() != "auto":
        raise RuntimeError("expected automatic clocks outside guard")
    jobs = subprocess.check_output(["ps", "-eo", "comm="]).splitlines()
    if any(
        n.startswith((b"amd-engine", b"crimson", b"llama-", b"bench-endpoint")) or n == b"server"
        for n in jobs
    ):
        raise RuntimeError("another job is running")
    q.wait_for_release()


def guarded(server, dest, command, since, **env):
    if dest.exists():
        raise ValueError("use a fresh guard directory")
    safety(since)
    settings = dict(os.environ, **env)
    for var in ("DECISION_CTX", "DECISION_SLOTS", "DECISION_VISION"):
        settings.pop(var, None)
    subprocess.run(
        ["bash", matrix.GUARD, server, dest, *command], env=settings, check=True
    )
    if (dest / "diagnostic.log").read_bytes():
        raise RuntimeError("GPU diagnostic stop")
    safety(since)


def schedule():
    # Calibration is disjoint from all five test blocks. Share only A within a block.
    for i in range(4):
        yield f"cal-{i + 1}", False
    for i in range(5):
        for arm in ["a", "b", "fault"] if i % 2 == 0 else ["fault", "b", "a"]:
            yield f"{i + 1}-{arm}", arm == "fault"


def plan(root):
    paths = [
        root / "server",
        root / "bench-endpoint",
        matrix.GUARD,
        SPEC0,
        Path(__file__),
    ]
    return {
        "sha256": {p.name: q.checksum(p) for p in paths},
        "prompts": PROMPTS,
        "seeds": list(range(1, 6)),
        "order": [list(x) for x in schedule()],
        "prefill_chunk": 1024,
    }


def collect(root, dest):
    start = int(time.time())
    spec = plan(root)
    if spec["sha256"]["bench-endpoint"] != q.checksum(CLIENT):
        raise ValueError("unexpected client")
    dest.mkdir()
    q.write(dest / "plan.json", spec)
    for name, fault in schedule():
        if plan(root) != spec:
            raise ValueError("changed plan")
        print(name, "starting", flush=True)
        guard = dest / name
        command = [
            root / "bench-endpoint",
            "--url",
            q.URL,
            "--model",
            "amd-engine",
            "--prompts",
            ",".join(PROMPTS),
            "--expect-prompt-tokens",
            ",".join(map(str, PROMPTS.values())),
            "--seeds",
            "5",
            "--out",
            guard / "cold.jsonl",
        ]
        guarded(
            SPEC0 if fault else root / "server",
            guard,
            command,
            start,
            PF_MAX_TOK="1024",
            H15_SERVER=str((root / "server").resolve()),
        )
        model = q.load(guard / "models")["data"][0]["meta"]["engine"]
        if model["spec_depth"] != (0 if fault else 2):
            raise ValueError("wrong depth")
        q.write(guard / "checksum.json", q.checksum(guard / "cold.jsonl"))
        print(name, "clean, clocks auto", flush=True)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    collect(args.root, args.out)
