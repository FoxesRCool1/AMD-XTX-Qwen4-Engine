"""One public development attempt. No test cases or reference code enter this API."""

import json
import os
import sqlite3
import subprocess
import threading
import time
from contextlib import closing, contextmanager
from pathlib import Path

import quality as q
from session_state import saved

GPU = Path("/sys/class/drm/card1/device")
BUNDLE = Path("runs/decision/harness-h11/diagnostic")
H04 = Path("target/harness-ref/h04")
CLI = Path(os.getenv("HARNESS_CLI", "target/h11/final-cli"))


def rss(pid):
    try:
        lines = Path(f"/proc/{pid}/status").read_text().splitlines()
    except (FileNotFoundError, ProcessLookupError):
        return 0
    return next((int(s.split()[1]) for s in lines if s.startswith("VmRSS:")), 0)


@contextmanager
def observe():
    # HTTP server is a sibling of this Python process. The CLI (including
    # native worker) is a child. Exclude the separate Docker daemon.
    peak = {"rss_kib": 0, "vram_bytes": 0}
    stop = threading.Event()
    pid = os.getpid()
    children = Path(f"/proc/{pid}/task/{pid}/children")
    server = os.getenv("DECISION_SERVER_PID")

    def sample():
        while not stop.is_set():
            pids = [pid, *children.read_text().split()]
            if server:
                pids.append(server)
            peak["rss_kib"] = max(peak["rss_kib"], sum(map(rss, pids)))
            used = int((GPU / "mem_info_vram_used").read_text())
            peak["vram_bytes"] = max(peak["vram_bytes"], used)
            stop.wait(0.05)

    thread = threading.Thread(target=sample)
    thread.start()
    try:
        yield peak
    finally:
        stop.set()
        thread.join()


def remote(arm, prompt, limits):
    paths = []

    with q.box() as execute:
        execute("git init -q && touch solution.py && git add solution.py")

        def tool(name, args, timeout, size):
            if name == "read":
                paths.append(args["path"])
            return q.gym.tool(execute, name, args, timeout, size)

        solve = q.agent.solve
        if arm != "A":
            os.environ["AMD_AGENT_BINARY"] = str((H04 if arm == "B" else CLI).resolve())
            solve = q.rust_agent.solve
        with observe() as peak:
            run = solve(prompt, "high", 11, limits, q.URL, tool)
        p = execute(
            "test -f solution.py && test ! -L solution.py && head -c 65537 solution.py",
            check=False,
        )
        code = p.stdout if p.returncode == 0 and len(p.stdout) <= 65536 else b""
    calls = run.get("calls", [])
    counts = run.get("counters") or {}
    return {
        **peak,
        "stop": run["stop"],
        "seconds": run["seconds"],
        "generated": run["generated"],
        "tools": len(run["tools"]),
        "rereads": len(paths) - len(set(paths)),
        "fresh": sum(c["prompt_n"] for c in calls)
        if arm == "A"
        else counts.get("prefill"),
        "calls": len(calls) if arm == "A" else counts.get("calls"),
        "visible_ms": [c["visible_s"] * 1000 for c in calls if "visible_s" in c]
        if arm == "A"
        else None,
    }, code


def profile_rows(events):
    # Local schema counts come from a second template preview, never from
    # a second generation. Leave uninstrumented historical rows unknown.
    requests = [data for kind, data, _ in events if kind == "request"]
    profiles = [data.get("evaluation") for data in requests]
    if not any(profiles):
        return {}
    if not all(profiles):
        raise ValueError("partial evaluation profile")
    if len({(p["adapter"], p["model_hash"]) for p in profiles}) != 1:
        raise ValueError("mixed models in one trial")
    return {
        "adapter": profiles[0]["adapter"],
        "model_hash": profiles[0]["model_hash"],
        "request_profiles": profiles,
    }


def history(state, arm, exit_code, limits):
    path = next(state.rglob("history.sqlite"))
    with closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True)) as db:
        events = [
            (kind, json.loads(data), stamp)
            for kind, data, stamp in db.execute(
                "select kind,data,created from events order by seq"
            )
        ]
        head = db.execute(
            "select state from events where branch='main' order by seq desc limit 1"
        ).fetchone()[0]
    start = next(t for k, _, t in events if k in ("user", "workflow"))
    seconds = (events[-1][2] - start) / 1000
    replies = [v for k, v, _ in events if k == "reply"]
    if (not replies and not exit_code) or (
        replies and replies[0]["timings"]["cache_n"]
    ):
        raise RuntimeError("no measured reply or nonempty initial cache")
    decisions = [v for k, v, _ in events if k == "decision"]
    if (not exit_code and len(decisions) != int(arm == "F")) or any(
        d.get("applied") is not False or d.get("proposal") not in {"high", "low", "off"}
        for d in decisions
    ):
        raise RuntimeError("unexpected controller result")
    reads = {
        v["id"] for k, v, _ in events if k == "tool_start" and v["name"] == "read_range"
    }
    paths = [
        v["output"]["path"]
        for k, v, _ in events
        if k == "tool_end" and v["id"] in reads and "path" in v["output"]
    ]
    stop = "complete" if exit_code == 0 else events[-1][0]
    if seconds > limits["seconds"]:
        stop = "timeout"
    # Only the main tree is deliverable. A rejected Swarm restores its
    # original state, even when an individual branch contains a solution.
    objects = path.parent / "objects"
    tree = saved(path, head)["tree"]
    code = (objects / tree["solution.py"]).read_bytes()
    if q.sha(code) != tree["solution.py"]:
        raise ValueError("unverified workspace")
    return {
        **profile_rows(events),
        "exit_code": exit_code,
        "stop": stop,
        "seconds": seconds,
        "generated": sum(r["usage"]["completion_tokens"] for r in replies),
        "calls": len(replies),
        "fresh": sum(r["timings"]["prompt_n"] for r in replies),
        "tools": sum(k == "tool_start" for k, _, _ in events),
        "rereads": len(paths) - len(set(paths)),
        "visible_ms": [
            r["visible_ms"] for r in replies if r.get("visible_ms") is not None
        ],
        "proposal": decisions[0]["proposal"] if decisions else None,
        "outstanding_requests": sum(k == "request" for k, _, _ in events)
        - len(replies),
    }, code if len(code) <= 65536 else b""


def local(arm, prompt, limits, dest):
    project, state = dest / "project", dest / "state"
    project.mkdir()
    (project / "solution.py").touch()
    cmd = [
        CLI,
        "agent",
        "swarm" if arm == "E" else "run",
        "--json",
        "--diagnostics",
        "--workspace",
        project,
        "--mode",
        "isolated-edit",
        "--check",
        "python",
        "--seed",
        "11",
        "--rounds",
        str(limits["rounds"]),
        "--seconds",
        str(limits["seconds"]),
        "--tokens",
        str(limits["generated"]),
        "--per-call",
        str(limits["call"]),
    ]
    if arm == "C":
        cmd.extend(["--backend", "http", "--port", "18971", "--effort", "high"])
    else:
        cmd.extend(
            ["--backend", "native", "--seqs", "1", "--ctx", "131072", "--kv", "q8"]
        )
    if arm == "F":
        cmd.extend(["--hash-weights", "--shadow", BUNDLE])
    if arm == "E":
        cmd.append("--feature")
    env = dict(
        os.environ,
        AMD_AGENT_HOME=str(state.resolve()),
        AMD_DECISION_ASSETS="runs/decision/assets",
    )
    with observe() as peak, (dest / "engine.log").open("xb") as log:
        start = time.monotonic()
        p = subprocess.run(
            [*cmd, "--", prompt],
            env=env,
            stdout=subprocess.PIPE,
            stderr=log,
            timeout=limits["seconds"] + 90,
            check=False,
        )
        elapsed = time.monotonic() - start
    if (
        list(project.iterdir()) != [project / "solution.py"]
        or (project / "solution.py").read_bytes()
    ):
        raise RuntimeError("changed original")
    record, code = history(state, arm, p.returncode, limits)
    if p.returncode == 0:
        data = json.loads(p.stdout)["data"]
        if data["status"]["counters"]["generated"] != record["generated"]:
            raise ValueError("inconsistent role totals")
        q.write(dest / "answer.json", data)
    return {**peak, **record, "process_seconds": elapsed}, code
