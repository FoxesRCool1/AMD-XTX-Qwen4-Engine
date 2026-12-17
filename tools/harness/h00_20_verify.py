"""M17–M20. Observe requests independently, including pre-generation rejection."""

import argparse
import json
import subprocess
import time
from pathlib import Path

from h00_19_verify import result, sha
from h00_lab import Lab
from h00_server import Handler, server, whole


class Window(Handler):
    def route(self, request):
        h = self.server
        if self.path == "/v1/models":
            engine = {"seq_ctx": h.window, "seqs": 1, "capabilities": h.caps}
            meta = {"chat_protocol": "amd-engine-chat-v1", "engine": engine}
            body = {"data": [{"id": "fixture", "meta": meta}]}
        elif self.path == "/tokenize":
            body = {"tokens": [7] * h.count}
        elif self.path == "/v1/chat/completions":
            h.seen.append(request)
            if len(h.seen) <= h.reject:
                error = {
                    "type": "context_length_exceeded",
                    "prompt_tokens": h.count + 13,
                    "message": "prompt too large",
                }
                if h.generated is not None:
                    error["generated_tokens"] = h.generated
                return self.send(json.dumps({"error": error}).encode(), status=400)
            n = h.count + h.delta
            usage = {"prompt_tokens": n, "completion_tokens": 1, "total_tokens": n + 1}
            return self.send(whole("ok", "stop", usage))
        else:
            return super().route(request)
        self.send(json.dumps(body).encode())


def check(cli, case, h, lab):
    def call(command, *args, ok=True):
        cmd = [
            cli,
            "agent",
            command,
            "--port",
            str(h.server_port),
            "--non-stream",
            "--json",
            *args,
        ]
        p = subprocess.run(
            cmd,
            cwd=lab.project,
            env=lab.env,
            capture_output=True,
            timeout=15,
            check=False,
        )
        assert (p.returncode == 0) == ok, (command, p.returncode, p.stderr[:300])
        return json.loads(p.stdout)["data"] if ok else p.stderr

    h.count, h.window, h.delta, h.reject = 4025, 4096, 0, 0
    h.caps = {"schema": 1, "internal_positions": 7, "max_output_tokens": 64}
    if case == "M17":
        call("run", "exact")
        assert h.seen[-1]["max_tokens"] == 64
        h.count += 1
        error = call("run", "one extra", ok=False)
        assert b"short by 1 token" in error and len(h.seen) == 1, error
        return "4025 + 7 + 64 fits, one more refused"
    if case == "M18":
        h.caps["max_input_tokens"] = 4000
        call("pin", "retain the sources")
        error = call("run", "protected", ok=False)
        assert b"short by 25 tokens" in error and not h.seen, error
        history = call("recall")
        assert history["messages"][-1]["content"] == "protected"
        assert history["pins"] == ["retain the sources"]
        return "independent input cap, no generation, pin and goal intact"
    if case == "M19":
        h.caps.update(estimated_count=True, uncertainty_tokens=2)
        h.count, h.delta, h.reject, h.generated = 4023, 13, 1, 0
        call("run", "once")
        assert [r["max_tokens"] for r in h.seen] == [64, 53]
        assert h.seen[0]["messages"] == h.seen[1]["messages"]
        assert len(call("recall")["messages"]) == 2
        h.reject = 10
        call("run", "reject twice", ok=False)
        assert len(h.seen) == 4
        for generated in (None, 1):
            h.generated = generated
            before = len(h.seen)
            call("run", "ambiguous or started", ok=False)
            assert len(h.seen) == before + 1
        h.caps["estimated_count"] = False
        h.generated = 0
        call("run", "exact counter", ok=False)
        assert len(h.seen) == 7
        return "one retry before generation, none on missing proof, started output or exact counts"
    h.window, h.count = 131072, 130000
    call("pin", "keep source A")
    call("run", "open task A")
    before = call("recall")
    h.window = 4096
    error = call("run", "still open", ok=False)
    assert b"short by" in error and len(h.seen) == 1
    after = call("recall")
    assert after["pins"] == before["pins"] == ["keep source A"]
    assert after["messages"][:-1] == before["messages"]
    assert after["messages"][-1]["content"] == "still open"
    return "128K to 4K refused with complete prior history and pending goal"


def calibration(cli, build):
    start = time.monotonic()
    h = server(["public answer"] * 6, [])
    try:
        with Lab() as lab:
            cmd = [cli, "agent", "doctor", "--port", str(h.server_port)]
            for args, ok, count in [
                ([], True, 0),
                (["--calibrate", "--tokens", "47"], False, 0),
                (["--calibrate"], True, 6),
            ]:
                p = subprocess.run(
                    [*cmd, *args],
                    check=False,
                    capture_output=True,
                    env=lab.env,
                    cwd=lab.project,
                    timeout=15,
                )
                assert (p.returncode == 0) == ok and not lab.sessions.exists(), (
                    p.stderr[-300:]
                )
                assert len(h.seen) == count
                if ok:
                    report = json.loads(p.stdout)["engine"]
                    rows = report["capabilities"]["measurements"]
                    assert (
                        len(rows) == count
                        and not report["performance"]["parallel_memory_ready"]
                    )
                    assert b"public answer" not in p.stdout
            assert len({r["context"] for r in rows}) == 3
            assert all("tools" not in r and "metadata" not in r for r in h.seen)
            result(
                start,
                "MA05",
                "loopback",
                build,
                "isolated calibration, no implicit generation",
                json.dumps(h.seen).encode(),
                seed=11,
                requests=6,
            )
    finally:
        h.shutdown()
        h.server_close()


def main(cli):
    build = sha(cli)
    calibration(cli, build)
    for case in ("M17", "M18", "M19", "M20"):
        start = time.monotonic()
        h = server([], [], listen=False)
        h.RequestHandlerClass = Window
        h.listen()
        try:
            with Lab() as lab:
                reason = check(cli, case, h, lab)
                verdict = [(r["max_tokens"], r["messages"]) for r in h.seen]
                result(
                    start,
                    case,
                    "loopback",
                    build,
                    reason,
                    json.dumps(verdict).encode(),
                    seed=11,
                    requests=len(h.seen),
                )
        finally:
            h.shutdown()
            h.server_close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    main(parser.parse_args().cli.resolve())
