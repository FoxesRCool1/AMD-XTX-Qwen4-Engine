"""One real CLI per problem, identical read-only permissions. No model text exported."""

import json
import os
import subprocess
import sys
import time
from pathlib import Path

from h00_25_models import cpu_worker
from h00_29_measure import BUILDS, CLIS, ROOT, emit, events, gpu, verify
from h00_29_tasks import digest, external, freeze, grade, internal
from h00_lab import Lab
from h19 import digest as checksum

PLAN = Path("bench/results/H00-20261216/step29/tasks.jsonl")
BINARY = Path.home() / "llama.cpp-qwen4/build/bin/llama-server"
WEIGHTS = Path.home() / "Downloads/Qwen3.8-27B-UD-Q4_K_M.gguf"


def ask(lab, port, arm, case, cap, seconds):
    flags = ["--adapter", "messages"] if arm == "D" else ["--effort", "off"]
    cmd = [
        CLIS["C"],
        "agent",
        "run",
        "--json",
        "--port",
        str(port),
        "--no-tools",
        "--non-stream",
        "--mode",
        "read-only",
        "--seed",
        "11",
        "--seconds",
        str(seconds),
        "--per-call",
        str(cap),
        "--tokens",
        str(cap),
        "--rounds",
        "1",
        *flags,
        case.prompt,
    ]
    start = time.monotonic_ns()
    try:
        p = subprocess.run(
            cmd,
            cwd=lab.project,
            env=lab.env,
            text=True,
            capture_output=True,
            timeout=seconds + 3,
            check=False,
        )
    except subprocess.TimeoutExpired:
        p = None
    ms = (time.monotonic_ns() - start) / 1e6
    rows = events(lab) if list(lab.sessions.rglob("history.sqlite")) else []
    tools = [v["name"] for k, v in rows if k == "tool_start"]
    replies = [v for k, v in rows if k == "reply"]
    actions = sum(k == "request" for k, v in rows)
    errors = sum(k == "tool_end" and bool(v.get("error")) for k, v in rows)
    if tools or any(lab.project.iterdir()):
        raise RuntimeError("unexpected tool or project mutation")
    answer = ""
    if p is None or ms > seconds * 1000:
        why = "wall budget"
    elif p.returncode:
        # Keep raw output private and differentiate preflight from generation.
        why = (
            "length"
            if "length" in p.stderr
            else ("backend/adapter" if not actions else "request failed")
        )
        if not actions:
            print(p.stderr[-280:], file=sys.stderr)
    elif actions != 1 or len(replies) != 1:
        why = "request count"
    else:
        answer = json.loads(p.stdout)["data"]["answer"]
        why = (
            ""
            if grade(case, answer)
            else "test failure"
            if case.tests
            else "answer mismatch"
        )
    usage = replies[0]["usage"] if replies else {}
    return {
        "wall_ms": ms,
        "status": "FAIL" if why else "PASS",
        "reason": why,
        "requests": actions,
        "repeat": max(0, actions - 1),
        "tool_calls": len(tools),
        "tool_errors": errors,
        "result": digest(answer),
        "source_exact": answer.strip().endswith(case.answer.split()[-1])
        if case.group == "sources"
        else None,
        "input": usage.get("prompt_tokens"),
        "generated": usage.get("completion_tokens"),
        "cached": usage.get("prompt_tokens_details", {}).get("cached_tokens"),
        "seconds": seconds,
        "token_cap": cap,
    }


def suite(arm, port, identity):
    for case in [*internal(), *external()]:
        cap = (512 if arm == "C" else 384) if case.tests else (96 if arm == "C" else 64)
        with Lab() as lab:
            result = ask(lab, port, arm, case, cap, 120 if case.tests else 30)
        emit(
            **case.record(),
            **result,
            arm=arm,
            seed=11,
            build=BUILDS["C"],
            **identity,
            **(gpu() if arm == "C" else {}),
        )
        if not result["requests"] and result["reason"] == "backend/adapter":
            raise RuntimeError("no request sent, inspect worker")


def main():
    verify()
    if freeze() != PLAN.read_text():
        raise ValueError("manifest changed")
    if sys.argv[1] == "C":
        if Path(os.environ["DECISION_SERVER"]).absolute() != ROOT / "server":
            raise ValueError("dedicated local worker required")
        suite("C", 18971, {"server": BUILDS["server"], "profile": "35B engine"})
    elif sys.argv[1] == "D":
        identity = {
            "server": checksum(BINARY),
            "model": checksum(WEIGHTS),
            "profile": "27B messages CPU",
        }
        with Lab() as lab, cpu_worker(lab, BINARY, WEIGHTS) as port:
            suite("D", port, identity)
    elif sys.argv[1] == "controls":
        for task in external():
            ok = grade(task, task.answer) and not grade(task, "")
            emit(**task.record(), status="PASS" if ok else "FAIL")
            if not ok:
                raise RuntimeError(task.key)
    else:
        raise ValueError("expected C, D or controls")


if __name__ == "__main__":
    main()
