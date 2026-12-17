"""Public paired coding evaluation. No training or private operator inputs."""

import argparse
import gzip
import json
import os
import re
import secrets
import subprocess
import sys
import time
import urllib.request
from contextlib import contextmanager
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decision"))
import agent
from adapters import gym, rust_agent
from common import checksum, digest, load, sha, write

FILES = {
    "humaneval.gz": "b796127e635a67f93fb35c04f4cb03cf06f38c8072ee7cee8833d7bee06979ef",
    "mbpp.json": "ca95deaa9a01ef0a6f439f88bcf0dd3db3563d22f22aad6cae04ebb9a8d8c8e9",
}
IMAGE = "xingyaoww/sweb.eval.x86_64.getmoto_s_moto-4990@sha256:0baab6251654a93bc2de5cf4ac5d6d6dad3ab07a77bc21924ce650aadcbce388"
URL = "http://127.0.0.1:18971"
LIMITS = {"seconds": 60, "generated": 3072, "call": 2048, "rounds": 12, "tool_bytes": 6000}
ARMS = ["python", "rust"]


def cases(root):
    for name, pin in FILES.items():
        if checksum(root / name) != pin:
            raise ValueError("dataset checksum mismatch")
    with gzip.open(root / "humaneval.gz") as f:
        banks = {"humaneval": [json.loads(s) for s in f], "mbpp": load(root / "mbpp.json")}
    for suite, bank in banks.items():

        def key(t, suite=suite):
            return sha(f"{suite}:{t['task_id']}".encode())

        for i, t in enumerate(sorted(bank, key=key)[:10]):
            if suite == "humaneval":
                prompt = t["prompt"]
                tests = t["test"] + "\ncheck(" + t["entry_point"] + ")"
                gold = prompt + t["canonical_solution"]
            else:
                prompt = t["prompt"] + "\nExample:\n" + t["test_list"][0]
                tests = "\n".join(t["test_imports"] + t["test_list"])
                gold = t["code"]
            statement = (
                "Write the complete Python implementation in solution.py. Use the standard library. "
                "Check your work and give a brief final answer.\n\n" + prompt
            )
            yield suite, key(t), ARMS[:: 1 if i % 2 == 0 else -1], statement, tests, gold


@contextmanager
def box():
    # An empty work directory hides the image's unrelated repository.
    cid = (
        gym.docker(
            [*gym.DOCKER, "--tmpfs", "/testbed:rw,size=32m,mode=1777", "-d", IMAGE, "-c", "exec sleep 120"]
        )
        .stdout.decode()
        .strip()
    )
    if not re.fullmatch("[0-9a-f]{64}", cid):
        raise RuntimeError("bad container id")
    try:

        def execute(cmd, timeout=30, data=None, check=True):
            return gym.docker(["docker", "exec", "-i", cid, "bash", "-c", cmd], timeout, data, check)

        execute('test ! -e /var/run/docker.sock && test -z "$(ls -A)"')
        yield execute
    finally:
        gym.docker(["docker", "rm", "-f", "-v", cid])


def grade(code, tests):
    marker = secrets.token_hex(24)
    script = (
        "ns = {}\nexec(compile(" + repr(code) + ", 'solution.py', 'exec'), ns)\n"
        "exec(" + repr(tests) + ", ns)\nprint(" + repr(marker) + ")\n"
    )
    with box() as execute:
        result = execute(
            "set -o pipefail; " + gym.ACTIVATE + "timeout -k 1 5 python -I -S - 2>&1 | head -c 8192",
            data=script.encode(),
            check=False,
        )
    return result.returncode == 0 and result.stdout.rstrip().endswith(marker.encode())


def wait_for_release():
    # /unload confirms worker teardown before the driver necessarily
    # returns the backing VRAM to its heap budget.
    used = Path("/sys/class/drm/card1/device/mem_info_vram_used")
    deadline = time.monotonic() + 30
    stable = 0
    while time.monotonic() < deadline:
        time.sleep(0.25)
        stable = stable + 1 if int(used.read_text()) < 3 * 2**30 else 0
        if stable == 8:
            return
    raise RuntimeError("VRAM did not return to the XTX admission threshold")


def trial(arm, prompt):
    with agent.post(URL, "unload", {}, 60) as response:
        if not json.load(response)["ok"]:
            raise RuntimeError("session reset failed")
    wait_for_release()
    with box() as execute:
        execute("git init -q && touch solution.py && git add solution.py")
        solve = agent.solve if arm == "python" else rust_agent.solve
        record = solve(prompt, "high", 11, LIMITS, URL, lambda *args: gym.tool(execute, *args))
        p = execute("test -f solution.py && test ! -L solution.py && head -c 65537 solution.py", check=False)
        code = p.stdout if p.returncode == 0 and len(p.stdout) <= 65536 else b""
    with urllib.request.urlopen(URL + "/health", timeout=5) as response:
        if not json.load(response)["loaded"]:
            raise RuntimeError("model did not load, inspect server log before resuming")
    return record, code


def summary(rows):
    report = {}
    for suite in ("humaneval", "mbpp", "all"):
        pairs = [p for p in rows if suite == "all" or p["suite"] == suite]
        result = {"pairs": len(pairs)}
        for metric in ("passed", "complete"):
            a, b = ARMS
            result[metric] = {arm: sum(p[arm][metric] for p in pairs) for arm in ARMS} | {
                "wins": sum(p[b][metric] and not p[a][metric] for p in pairs),
                "losses": sum(p[a][metric] and not p[b][metric] for p in pairs),
            }
        report[suite] = result
    return report


def checkpoint(path):
    return {f: checksum(path / f) for f in ("solution.py", "record.json")}


def run(root, out, binary, server, freeze, resume):
    inputs = list(cases(root))
    plan = {
        "datasets": FILES,
        "image": IMAGE,
        "limits": LIMITS,
        "seed": 11,
        "effort": "high",
        "binary": checksum(binary),
        "server": checksum(server),
        "sources": {
            Path(f).name: checksum(Path(f))
            for f in (__file__, agent.__file__, rust_agent.__file__, gym.__file__)
        },
        "tasks": [[s, k, arms, digest([prompt, tests])] for s, k, arms, prompt, tests, _ in inputs],
    }
    if freeze:
        out.mkdir(parents=True, exist_ok=False)
        write(out / "plan.json", plan)
        for suite, key, _, _, tests, gold in inputs:
            if not grade(gold.encode(), tests) or grade(b"", tests):
                raise RuntimeError(f"invalid controls {suite} {key}")
        write(out / "controls.json", digest(plan))
        print("controls passed", len(inputs), digest(plan))
        return
    if (
        load(out / "plan.json") != plan
        or load(out / "controls.json") != digest(plan)
        or Path(os.environ["DECISION_SERVER"]).resolve() != server.resolve()
    ):
        raise RuntimeError("frozen plan changed")
    os.environ["AMD_AGENT_BINARY"] = str(binary.resolve())
    (out / "jobs").mkdir(exist_ok=resume)
    if (out / "pairs.json").exists():
        raise ValueError("already graded")
    for suite, key, arms, prompt, _, _ in inputs:
        for arm in arms:
            path = out / "jobs" / key / arm
            if path.exists():
                if not resume or load(path / "checkpoint.json") != checkpoint(path):
                    raise ValueError("unverified job")
                continue
            logs = subprocess.check_output(
                ["journalctl", "-k", "--since", "@" + os.environ["DECISION_START"], "--no-pager"]
            )
            if re.search(rb"gpu reset|ring .*tim(e|ed)out|amdgpu.*(fault|error)", logs, re.IGNORECASE):
                raise RuntimeError("GPU diagnostic stop")
            record, code = trial(arm, prompt)
            write(path / "solution.py", code)
            write(path / "record.json", record)
            write(path / "checkpoint.json", checkpoint(path))
            print(suite, key[:8], arm, record["stop"], record["generated"], flush=True)
    # No verifier feedback during generation, including between arms.
    rows = []
    for suite, key, arms, _, tests, _ in inputs:
        pair = {"suite": suite, "key": key}
        for arm in arms:
            path = out / "jobs" / key / arm
            passed = grade((path / "solution.py").read_bytes(), tests)
            pair[arm] = {
                "passed": passed,
                "complete": passed and load(path / "record.json")["stop"] == "complete",
            }
        rows.append(pair)
    write(out / "pairs.json", rows)
    write(out / "summary.json", summary(rows))
    print(summary(rows))


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("server", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--freeze", action="store_true")
    mode.add_argument("--resume", action="store_true")
    args = parser.parse_args()
    run(args.root, args.out, args.binary, args.server, args.freeze, args.resume)
