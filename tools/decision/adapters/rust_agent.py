"""One disposable Rust child. All task operations go through the supplied capability."""

import json
import os
import sqlite3
import subprocess
import tempfile
import threading
import time
from contextlib import closing
from pathlib import Path


def solve(statement, arm, seed, limits, url, tool, *, native=False, diagnostic=None):
    pair = native and arm == "default"
    if url != "http://127.0.0.1:18971" or (
        not pair and arm not in {"high", "low", "off", "xhigh"}
    ):
        raise ValueError("unsupported experiment")
    if diagnostic is not None and not pair:
        raise ValueError("diagnostic requires native development pair")
    if not isinstance(statement, str) or not statement.strip():
        raise ValueError("missing instruction")
    binary = Path(os.environ["AMD_AGENT_BINARY"]).resolve(strict=True)
    with tempfile.TemporaryDirectory() as work, tempfile.TemporaryDirectory() as home:
        args = [
            binary,
            "agent",
            "run",
            "--workspace",
            work,
            "--task-pipe",
            "--port",
            "18971",
            *(["--hash-weights"] if pair else ["--effort", arm]),
            "--seed",
            str(seed),
            "--tokens",
            str(limits["generated"]),
            "--seconds",
            str(limits["seconds"]),
            "--per-call",
            str(limits["call"]),
            "--rounds",
            str(limits["rounds"]),
            "--",
            statement,
        ]
        env = {"AMD_AGENT_HOME": home}
        if native:
            args[3:3] = ["--backend", "native"]
            env.update(
                {k: os.environ[k] for k in ("AMD_ENGINE_MODEL", "AMD_ENGINE_DEVICE")}
            )
        if diagnostic is not None:
            bundle, assets = diagnostic
            args[3:3] = ["--shadow", str(bundle.resolve(strict=True))]
            env["AMD_DECISION_ASSETS"] = str(assets.resolve(strict=True))
        with subprocess.Popen(
            args,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            cwd=work,
            stderr=subprocess.DEVNULL,
            env=env,
            text=True,
        ) as p:
            tools, final = [], None
            start = time.monotonic()
            deadline = start + limits["seconds"]
            deadline_kill = threading.Timer(limits["seconds"], p.kill)
            deadline_kill.start()
            try:
                for line in p.stdout:
                    row = json.loads(line)
                    if "tool" not in row:
                        final = row["data"]["status"]["counters"]
                        continue
                    left = deadline - time.monotonic()
                    if left < 1:
                        p.kill()
                        break
                    then = time.monotonic()
                    code, text = tool(
                        row["tool"], row["args"], min(left, 30), limits["tool_bytes"]
                    )
                    tools.append(
                        {
                            "name": row["tool"],
                            "exit": code,
                            "seconds": time.monotonic() - then,
                        }
                    )
                    if time.monotonic() >= deadline:
                        break
                    print(
                        json.dumps({"id": row["id"], "exit": code, "output": text}),
                        file=p.stdin,
                        flush=True,
                    )
                status = p.wait()
                elapsed = time.monotonic() - start
                stop = "complete" if status == 0 and final else "incomplete"
                decisions = []
                if pair:
                    for db in Path(home).glob("*/*/history.sqlite"):
                        with closing(
                            sqlite3.connect(f"file:{db}?mode=ro", uri=True)
                        ) as conn:
                            for (body,) in conn.execute(
                                "select data from events where kind='decision'"
                            ):
                                record = json.loads(body)
                                decisions.append(
                                    {
                                        key: record.get(key)
                                        for key in ("proposal", "applied", "fallback")
                                    }
                                )
                return {
                    "decisions": decisions,
                    "tools": tools,
                    "exit": status,
                    "counters": final,
                    "seconds": elapsed,
                    "stop": "timeout" if elapsed > limits["seconds"] else stop,
                    "generated": final["generated"] if final else None,
                }
            finally:
                deadline_kill.cancel()
                if p.poll() is None:
                    p.kill()
