#!/usr/bin/env python3
"""Step 10 on the local XTX. Only our own fixtures hold the card during a refusal."""

import argparse
import json
import pathlib
import select
import shutil
import subprocess
import sys
import time

import h00_card
from h00_checks import check, finish
from h00_control_cli import MODEL
from h00_effects_card import ready
from h00_lab import Lab
from h00_run_card import PORT, ROOM, Server, occupied, refusal, started, until, vram


def probe(lab, cli, server, state):
    cmd = [cli, "agent", "doctor", "--port", str(server.port)]
    result = subprocess.run(
        cmd,
        env=lab.env,
        cwd=lab.project,
        text=True,
        capture_output=True,
        timeout=10,
        check=True,
    )
    observed = json.loads(result.stdout)["engine"]["availability"]
    assert observed["state"] == state and observed["inference"] == "untested", observed


def foreign(cli, srv):
    with check("F09 unrecognised executable, real model") as row, Lab() as lab:
        # A renamed copy exercises the unknown program path with real allocations.
        other = shutil.copy2(srv, lab.root / "foreign")
        with (
            started(other, MODEL, options=["--offline"]) as first,
            Server(lab, srv, MODEL, PORT + 1) as second,
        ):
            before = vram()
            probe(lab, cli, first, "unloaded")
            assert not first.health()["loaded"]
            answer = first.answer()
            probe(lab, cli, first, "loaded")
            row["card MiB"] = [before, vram()]
            refusal(
                row,
                lab,
                cli,
                second,
                first.proc.pid,
                "foreign",
                "release memory in that application",
            )
            probe(lab, cli, second, "load refused")
            assert first.health()["loaded"] and first.answer() == answer
            assert first.call("/unload", {})[0] == 200
            assert second.answer() == answer
            probe(lab, cli, second, "loaded")
            row["reload verified"] = True


def turn(proc, line):
    proc.stdin.write(line + "\n")
    proc.stdin.flush()
    assert select.select([proc.stdout], [], [], 90)[0], "native timeout"
    reply = json.loads(proc.stdout.readline())
    assert "data" in reply, "native command failed"
    return reply["data"]


def private(cli, srv, native):
    with check("F09 private native worker, sleep and lazy wake") as row, Lab() as lab:
        ready(MODEL)
        start, before = time.time(), vram()
        cmd = [
            native,
            "agent",
            "chat",
            "--json",
            "--backend",
            "native",
            "--non-stream",
            "--ctx",
            "65536",
            "--kv",
            "q8",
            "--effort",
            "off",
            "--per-call",
            "128",
        ]
        with (
            (lab.root / "native.log").open("wb") as log,
            subprocess.Popen(
                cmd,
                env=lab.env | {"AMD_ENGINE_MODEL": str(MODEL)},
                cwd=lab.project,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=log,
                text=True,
            ) as proc,
        ):
            try:
                task = "Reply with just the word MAPLE without using tools."
                assert turn(proc, task)["answer"]
                row["card MiB"] = [before, vram()]
                with Server(lab, srv, MODEL, PORT + 1) as second:
                    refusal(row, lab, cli, second, proc.pid, "crimson", "/sleep")
                    assert (
                        turn(proc, "/engine refresh")["availability"]["state"]
                        == "loaded"
                    )
                    assert turn(proc, "/sleep")["asleep"]
                    assert until(lambda: vram() < before + ROOM, 10)
                    row["card MiB"].append(vram())
                    assert second.answer()
                    assert second.call("/unload", {})[0] == 200
                    assert until(lambda: vram() < before + ROOM, 10)
                assert turn(proc, "/wake")["loaded"] is False
                assert turn(proc, "/engine")["availability"]["state"] == "unloaded"
                assert turn(proc, task)["answer"]
                row["card MiB"].append(vram())
                proc.stdin.close()
                assert proc.wait(30) == 0
            finally:
                if proc.poll() is None:
                    proc.kill()
        assert until(lambda: vram() < before + ROOM, 10)
        assert not h00_card.kernel(start)
        row["card MiB"].append(vram())


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for arg in ("cli", "server", "native", "out"):
        parser.add_argument(arg, type=pathlib.Path)
    args = parser.parse_args()
    cli, srv = args.cli.resolve(), args.server.resolve()
    began = time.time()
    occupied(srv, cli, MODEL)
    if not h00_card.kernel(began):
        foreign(cli, srv)
    if not h00_card.kernel(began):
        private(cli, srv, args.native.resolve())
    sys.exit(finish(args.out))
