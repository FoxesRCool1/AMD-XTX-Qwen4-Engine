"""Local MA10 correctness checks with installed weights. No speed comparison."""

import argparse
import contextlib
import hashlib
import json
import socket
import subprocess
import time
from contextlib import contextmanager
from pathlib import Path

import h00_card
from h00_18_model import request
from h00_control_cli import MODEL
from h00_effects_card import ready
from h00_lab import Lab
from h00_run_card import ROOM, Server, until, vram
from h00_server import NOT_LOADED, server

ASK = "Reply with just the word MAPLE without using tools."


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def render(req):
    return "\n".join(m["content"] for m in req["messages"])


@contextmanager
def process(cmd, lab, extra=None):
    with (
        (lab.root / "engine.log").open("w+") as log,
        subprocess.Popen(
            cmd,
            cwd=lab.project,
            env=lab.env | (extra or {}),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
            text=True,
        ) as proc,
    ):
        try:
            yield proc
        finally:
            proc.terminate()
            try:
                proc.wait(10)
            except subprocess.TimeoutExpired:
                proc.kill()


def native(cli, lab, transfer=None):
    ready(MODEL)
    start, before = time.time(), vram()
    clock = (h00_card.CARD / "power_dpm_force_performance_level").read_text().strip()
    http = server([NOT_LOADED, "OK", "B"], [], render=render)
    cmd = [
        cli,
        "agent",
        "chat",
        "--json",
        "--backend",
        "native",
        "--ctx",
        "65536",
        "--kv",
        "q8",
        "--effort",
        "off",
        "--per-call",
        "128",
        "--seed",
        "11",
    ]
    try:
        with process(cmd, lab, {"AMD_ENGINE_MODEL": str(MODEL)}) as p:

            def ask(line):
                print(line, file=p.stdin, flush=True)
                row = p.stdout.readline()
                assert row, (lab.root / "engine.log").read_text()[-500:]
                assert not h00_card.kernel(start), (
                    "check kernel messages before continuing"
                )
                return json.loads(row)

            switch = f"/model-switch {http.server_port}"
            a = ask(ASK)
            assert a.get("data", {}).get("answer", "").strip() == "MAPLE", a
            loaded = vram()
            assert loaded > before + 12000
            assert not ask(switch)["data"]["applied"]
            assert not http.seen
            fail = ask(switch + " --apply")
            assert (
                "cannot load" in fail["error"]
                and "rollback failed" not in fail["error"]
            ), fail
            assert fail["commit"] == a["commit"]
            reloaded = vram()
            assert reloaded > before + 12000
            again = ask(ASK)
            assert again["data"]["answer"] == a["data"]["answer"], again
            with contextlib.ExitStack() as stack:
                if transfer:
                    port = stack.enter_context(cpu_worker(lab, *transfer[:2]))
                    switch = f"/model-switch {port} messages"
                ok = ask(switch + " --apply")
                assert ok.get("data", {}).get("applied"), ok
                assert until(lambda: vram() < before + ROOM, 10), vram()
                released = vram()
                if transfer:
                    other = ask(ASK)
                    assert other["data"]["answer"].strip() == "MAPLE", other
                else:
                    assert ask("Confirm.")["data"]["answer"] == "B"
                    assert len(http.seen) == 3
            print("/quit", file=p.stdin, flush=True)
            assert p.wait(30) == 0
    finally:
        http.shutdown()
        http.server_close()
    assert not h00_card.kernel(start)
    if transfer:
        ready(MODEL)
        with Server(
            lab, transfer[2].resolve(), MODEL, options=("--offline",), ctx=65536
        ) as local:
            back = invoke(lab, cli, "model-switch", str(local.port), "--apply")
            assert back["applied"] and back["epoch"] > ok["data"]["epoch"]
            assert not h00_card.kernel(start)
            answer = invoke(lab, cli, "run", "--effort", "off", ASK)["answer"]
            assert answer == a["data"]["answer"], answer
        assert until(lambda: vram() < before + ROOM, 10)
        assert not h00_card.kernel(start)
        assert invoke(lab, cli, "migrate", "--dry-run")["open_effects"] == 0
    return {
        "transfer": {
            "path": ["native 35B", "CPU 27B", "HTTP 35B"],
            "answer_b": digest(other["data"]["answer"]),
            "return_epoch": back["epoch"],
            "return_answer": digest(answer),
        }
        if transfer
        else None,
        "case": "M40",
        "profile": "XTX 35B Q8 65536",
        "failure": "injected OOM",
        "clock": clock,
        "seed": 11,
        "answer": digest(a["data"]["answer"]),
        "vram_mib": [before, loaded, reloaded, released, vram()],
        "epoch": ok["data"]["epoch"],
    }


@contextmanager
def cpu_worker(lab, binary, weights):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    command = [
        binary.resolve(),
        "-m",
        weights.resolve(),
        "--offline",
        "--no-webui",
        "--host",
        "127.0.0.1",
        "--port",
        str(port),
        "--alias",
        "ma10-local",
        "--device",
        "none",
        "-ngl",
        "0",
        "-t",
        "8",
        "-np",
        "1",
        "-c",
        "4096",
        "--no-warmup",
        "--reasoning",
        "off",
    ]

    with process(command, lab) as proc:
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            assert proc.poll() is None, "CPU server exited"
            try:
                if request(port, "/health").get("status") == "ok":
                    break
            except (OSError, AssertionError):
                pass
            time.sleep(0.1)
        else:
            raise TimeoutError("CPU server startup")
        yield port


def invoke(lab, cli, *args):
    p = subprocess.run(
        [cli, "agent", *args, "--per-call", "96", "--json"],
        env=lab.env,
        cwd=lab.project,
        text=True,
        capture_output=True,
        check=False,
        timeout=120,
    )
    assert not p.returncode, p.stderr[-500:]
    return json.loads(p.stdout)["data"]


def cpu(cli, lab, binary, weights):
    with cpu_worker(lab, binary, weights) as port:
        invoke(lab, cli, "pin", "The project name is MAPLE.")
        preview = invoke(lab, cli, "model-switch", str(port), "messages", "--dry-run")
        assert not preview["applied"]
        switched = invoke(lab, cli, "model-switch", str(port), "messages", "--apply")
        assert switched["applied"]
        answer = invoke(
            lab,
            cli,
            "run",
            "--non-stream",
            "Reply with just the project name from my pins.",
        )["answer"]
        assert answer.strip() == "MAPLE", answer
        return {
            "case": "MA10-text",
            "profile": "Qwen3.8 27B CPU, messages",
            "seed": 11,
            "answer": digest(answer),
            "epoch": switched["epoch"],
            "cold_prefill_tokens": switched["cold_prefill_tokens"],
        }


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=Path)
    parser.add_argument("--cpu", nargs=2, type=Path, metavar=("SERVER", "GGUF"))
    parser.add_argument(
        "--roundtrip", nargs=3, type=Path, metavar=("CPU_SERVER", "GGUF", "XTX_SERVER")
    )
    args = parser.parse_args()
    cli = args.cli.resolve()
    with Lab() as lab:
        record = (
            cpu(cli, lab, *args.cpu) if args.cpu else native(cli, lab, args.roundtrip)
        )
    print(
        json.dumps(
            record
            | {"build": hashlib.sha256(cli.read_bytes()).hexdigest(), "status": "PASS"}
        )
    )
