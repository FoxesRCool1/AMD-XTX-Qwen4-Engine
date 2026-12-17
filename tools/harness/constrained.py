"""Single-CPU replay test with a 128 MiB address-space cap. No model is loaded."""

import json
import os
import resource
import subprocess
import tempfile
from pathlib import Path


def main():
    core = min(os.sched_getaffinity(0))
    binary = Path("target/release/amd-engine").resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        root = base / "project"
        root.mkdir()
        for i in range(24):
            (root / f"part{i}.py").write_text(f"value = {i}\n" * 1000)
        calls = [
            {
                "id": f"read{i}",
                "function": {
                    "name": "read_range",
                    "arguments": json.dumps({"path": f"part{i}.py", "end": 2}),
                },
            }
            for i in [3, 5]
        ]
        turns = [
            {
                "choices": [
                    {"message": {"tool_calls": calls}, "finish_reason": "tool_calls"}
                ],
                "usage": {"completion_tokens": 30},
            },
            {
                "choices": [{"message": {"content": "done"}, "finish_reason": "stop"}],
                "usage": {"completion_tokens": 2},
            },
        ]
        replay = base / "fixture.json"
        replay.write_text(json.dumps(turns))
        limit = 128 << 20

        def run(*args):
            cmd = [
                "taskset",
                "-c",
                str(core),
                "prlimit",
                f"--as={limit}",
                "--",
                binary,
                "agent",
                *args,
                "--workspace",
                root,
                "--json",
            ]
            row = subprocess.check_output(
                cmd,
                env=dict(os.environ, AMD_AGENT_HOME=str(base / "history")),
                text=True,
                timeout=15,
            )
            return json.loads(row)["data"]

        report = run("run", "--tool-overlap", "--replay", replay, "Read two files.")
        state = run("status")
        assert state == report["status"] and state["counters"]["tools"] == 2
        assert state["counters"]["generated"] == 32 and not state["changed"]
        print(
            json.dumps(
                {
                    "kind": "replay",
                    "cpus": 1,
                    "as_bytes": limit,
                    "peak_child_kib": resource.getrusage(
                        resource.RUSAGE_CHILDREN
                    ).ru_maxrss,
                    "counters": state["counters"],
                }
            )
        )


if __name__ == "__main__":
    main()
