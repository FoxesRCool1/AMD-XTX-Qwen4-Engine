"""Time the verified step 28 round trip. Keep process startup and control traffic distinct."""

import json
import time
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import h00_28_demo as demo
from h00_28_transport import Live
from h00_29_measure import CLIS, ROOT, verify
from h00_29_quality import BINARY, WEIGHTS
from h00_lab import Lab


def measure():
    verify()
    args = SimpleNamespace(
        fixture=False,
        cli=CLIS["C"],
        native=Path("target/step26/native").resolve(),
        server=(ROOT / "server").resolve(),
        cpu=BINARY,
        gguf=WEIGHTS,
    )
    times = []
    sent = {}
    send, receive, command = Live.send, Live.receive, demo.command

    def record(label, start):
        times.append(
            {"operation": label, "wall_ms": (time.monotonic_ns() - start) / 1e6}
        )

    def submit(self, line):
        if line.startswith("/model-switch") and line.endswith("--apply"):
            sent["switch"] = time.monotonic_ns()
        elif line == "/compact":
            sent["compact"] = time.monotonic_ns()
        send(self, line)

    def read(self, kind="result"):
        value = receive(self, kind)
        if kind == "result" and sent:
            label, start = sent.popitem()
            record(label, start)
        return value

    def invoke(lab, cli, op, *argv, **kwargs):
        start = time.monotonic_ns()
        out = command(lab, cli, op, *argv, **kwargs)
        if op in ("model-switch", "run"):
            record({"model-switch": "return", "run": "turn"}[op], start)
        return out

    with (
        Lab() as lab,
        patch.object(Live, "send", submit),
        patch.object(Live, "receive", read),
        patch.object(demo, "command", invoke),
    ):
        result = demo.run(lab, args)
    return result | {"case": "switch", "operations": times}


if __name__ == "__main__":
    print(json.dumps(measure()))
