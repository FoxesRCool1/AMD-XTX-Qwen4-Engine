"""Additional independent controls for T21 and T23."""

import json
import subprocess

from h00_checks import check
from h00_lab import Lab
from h00_server import Handler, Hold


class Preview(Handler):
    def route(self, request):
        mode = self.server.mode
        if self.path == "/v1/models":
            config = {"seq_ctx": 32768, "amd_preview": mode != "template"}
            return self.send(
                json.dumps({"data": [{"meta": {"chat_protocol": "amd-engine-chat-v1", "engine": config}}]}).encode()
            )
        if self.path == "/apply-template" and request.get("amd_preview"):
            reply = {"prompt": "."}
            if mode in ("matching", "mismatch"):
                reply["amd_preview"] = {
                    "effort": "low",
                    "temperature": 0.3 if mode == "matching" else 0.9,
                    "output": 256,
                    "capacity": 32768,
                }
            return self.send(json.dumps(reply).encode())
        return super().route(request)


def settings(cli, agent, endpoint):
    for mode in ("matching", "mismatch", "missing", "template"):
        with (
            check(f"T23 preview and next request, {mode}") as row,
            Lab() as lab,
            endpoint(["ok"]) as http,
        ):
            http.mode = mode
            http.RequestHandlerClass = Preview
            lines = "/engine effort=low temperature=0.3 output=256\n/engine\nGo\n"
            apply, status, answer = map(
                json.loads,
                agent(lab, cli, http, "chat", "--json", lines=lines).splitlines(),
            )
            assert answer["data"]["answer"] == "ok"
            assert len(http.seen) == 1
            request = http.seen[0]
            current = status["data"]
            row["settings"] = current["settings"]["effort"]
            row["sent"] = request.get("reasoning_effort")
            row["preview"] = current.get("last_preview")
            if mode in ("mismatch", "missing"):
                assert "error" in apply and row["settings"] == "auto"
                assert row["preview"] is None and row["sent"] is None
            else:
                assert row["settings"] == row["sent"] == "low"
                assert request["temperature"] == 0.3 and request["max_tokens"] == 256
                confirmed = apply["data"]["confirmed"]
                assert confirmed == (
                    "backend options verified"
                    if mode == "matching"
                    else "backend template accepted"
                )
                assert (apply["data"]["readback"] is None) == (mode == "template")
                assert row["preview"] == {
                    "confirmed": confirmed,
                    "readback": apply["data"]["readback"],
                }
    with (
        check("T23 profile defaults allow a single explicit override"),
        Lab() as lab,
        endpoint() as http,
    ):
        reply = json.loads(
            agent(
                lab,
                cli,
                http,
                "chat",
                "--json",
                lines="/profile coding context=16k effort=low\n",
            )
        )
        after = reply["data"]["preview"]["after"]
        assert after["effort"] == "low" and after["window"] == 16384 and not http.seen
    with check("T23 duplicate agent option"), Lab() as lab, endpoint() as http:
        agent(
            lab, cli, http, "run", "--effort", "low", "--effort", "high", "Go", code=2
        )
        assert not http.log


def stopped(cli, agent, endpoint):
    for cancel in (True, False):
        hold = Hold("word " * 200, 400)
        with (
            check(
                f"T21 {'cancel' if cancel else 'SIGKILL'} after a passing check"
            ) as row,
            Lab() as lab,
            endpoint([hold]) as http,
        ):
            (lab.project / "test_a.py").write_text(
                "import unittest\nclass T(unittest.TestCase):\n def test_a(self): pass\n"
            )
            assert json.loads(
                agent(lab, cli, http, "check", "--check", "python", "--json")
            )["data"]["passed"]
            cmd = [
                cli,
                "agent",
                "run",
                "--session",
                "test",
                "--port",
                str(http.server_port),
                "Go",
            ]
            with subprocess.Popen(
                cmd,
                cwd=lab.project,
                env=lab.env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            ) as proc:
                try:
                    assert hold.entered.wait(10)
                    if cancel:
                        agent(lab, cli, http, "cancel")
                    else:
                        proc.kill()
                    _, _ = proc.communicate(timeout=10)
                    row["exit"] = proc.returncode
                    assert row["exit"] == (2 if cancel else -9)
                finally:
                    hold.release.set()
                    if proc.poll() is None:
                        proc.kill()
            status = json.loads(agent(lab, cli, http, "status", "--json"))["data"]
            row["ending"] = status.get("ending")
            assert row["ending"] == ("cancelled" if cancel else "unfinished")
            assert status["result"] == "check passed"
            assert "Turn incomplete" in agent(lab, cli, http, "status")
