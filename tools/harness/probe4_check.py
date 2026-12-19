"""One real CLI run_check in a disposable, offline replay. No host fallback."""

import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "cli"))
from h20_gate import GATE, stopped_check

now = time.monotonic_ns


def check(cli, delay, work=None, cancel=None):
    call = {
        "id": "local",
        "type": "function",
        "function": {"name": "run_check", "arguments": "{}"},
    }
    tape = [
        {
            "choices": [{"message": msg, "finish_reason": reason}],
            "usage": {"completion_tokens": 5},
        }
        for msg, reason in [
            ({"tool_calls": [call]}, "tool_calls"),
            ({"content": "Done."}, "stop"),
        ]
    ]
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        project = root / "project"
        project.mkdir()
        (project / "test_gate.py").write_text(
            GATE + "        self.assertEqual(2 + 3, 5)\n"
        )
        replay = root / "tape.json"
        replay.write_text(json.dumps(tape))
        env = {
            "PATH": "/usr/bin",
            "LANG": "C.UTF-8",
            "AMD_AGENT_HOME": str(root / "sessions"),
        }
        p = subprocess.Popen(
            [
                Path(cli).resolve(),
                "agent",
                "chat",
                "--workspace",
                project,
                "--events",
                "--check",
                "python",
                "--mode",
                "isolated-edit",
                "--replay",
                replay,
            ],
            env=env,
            cwd=root,
            stderr=subprocess.DEVNULL,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        try:
            print("Run the local check.\n/quit", file=p.stdin, flush=True)
            p.stdin.close()
            gate = stopped_check(p.pid)
            started = now()
            times = {}

            def finish():
                time.sleep(max(0, (started + delay * 10**6 - now()) / 1e9))
                os.kill(gate, signal.SIGCONT)
                times["continued_ns"] = now()
                for line in p.stdout:
                    event = json.loads(line)
                    if event["event"] == "tool_end":
                        times["end_ns"] = now()
                        times["receipts"] = times.get("receipts", 0) + 1
                        times["proof"] = event["data"]
                        if cancel:
                            cancel()

            thread = threading.Thread(target=finish)
            thread.start()
            try:
                result = work() if work else None
            finally:
                thread.join(10)
            if thread.is_alive() or p.wait(timeout=5) or times.get("receipts") != 1:
                raise ValueError("missing or duplicate tool receipt")
            proof = times.pop("proof")
            output = proof["output"]
            if (
                proof["name"] != "run_check"
                or "Ran 1 test" not in output["tail"]
                or not output["valid"]
                or not output["passed"]
                or output["exit"] != 0
                or output["environment"] != "bwrap-v1 /work"
            ):
                raise ValueError("unverified sandbox check")
            times.update(
                {
                    k: output[k]
                    for k in (
                        "duration_ms",
                        "snapshot",
                        "artifact",
                        "passed",
                        "valid",
                        "exit",
                    )
                }
            )
            return dict(times, start_ns=started, delay_ms=delay), result
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
            p.stdout.close()


if __name__ == "__main__":
    print(check(sys.argv[1], 500))
