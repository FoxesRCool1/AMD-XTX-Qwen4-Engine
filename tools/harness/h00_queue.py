#!/usr/bin/env python3
"""Step 09, T19 and Q-T04. A real terminal, a held first response and independent request IDs."""

import argparse
import contextlib
import json
import os
import pathlib
import sys

from h00_checks import check, finish
from h00_control_cli import quiet
from h00_lab import Lab, manifest, read
from h00_run_idle import opened
from h00_server import Handler, Hold, server

ESC, ALT_ENTER, PALETTE = "\x1b", "\x1b\r", "\x10queue\r"
DELETE, RIGHT, DOWN = "\x1b[3~", "\x1b[C", "\x1b[B"
DRAFT = "Grüße 水á"
PASTE = f"\x1b[200~{DRAFT}\x1b[201~"
PANEL = "Queue · Del"


def expect(term, text, timeout=4):
    try:
        return term.until(text, timeout)
    except AssertionError:
        reason = "Queue full" if b"Queue full" in term.data else "missing frame"
        raise AssertionError(f"expected {text!r}, got {reason}") from None


@contextlib.contextmanager
def client(lab, cli, port, *args):
    before = manifest(lab.project)
    term = opened(lab, lab.observed(cli), "--port", str(port), *args, w=120)
    try:
        yield term
    except BaseException:
        # A failed assertion can leave a modal panel and a blocked turn.
        term.proc.kill()
        term.proc.wait()
        os.close(term.master)
        os.close(term.slave)
        raise
    term.close()
    assert before == manifest(lab.project)
    events = read(lab.log(term.proc))
    quiet(lab, events, port)
    assert next(e for e in events if e.get("main"))["left"] == []


@contextlib.contextmanager
def blocked(cli, row, count, live=False):
    first = Hold("Finished first.")
    seen = []
    http = server([first, *[f"Done-{i:02}." for i in range(1, 34)]], seen)
    try:
        with Lab() as lab:
            if live:
                lab.env["AMD_H20_LIVE"] = "explicit"
            with client(lab, cli, http.server_port) as term:
                expect(term, "fixture")
                term.send("first\r")
                assert first.entered.wait(5), "first request missing"
                jobs = [f"item-{i:02}" for i in range(1, count + 1)]
                prefix = "/run " if live else ""
                term.send("".join(f"{prefix}{job}\r" for job in jobs))
                expect(term, f"| {count} queued")
                row["waiting"] = count
                yield term, first, jobs
                first.release.set()
                if jobs:
                    frames = expect(term, f"Done-{len(jobs):02}.", 30)
                    if b"Ready  | test / main  | 0 queued" not in frames:
                        expect(term, "Ready  | test / main  | 0 queued")
            actual = [r["messages"][-1]["content"] for r in seen]
            row["requests"] = actual
            assert actual == ["first", *jobs], actual
    finally:
        first.release.set()
        http.shutdown()
        http.server_close()


def edit(cli, count, palette, race):
    path = "palette" if palette else "typed"
    end = "finish in panel" if race else "finish after edit"
    with (
        check(f"T19 {count} attempts, {path}, {end}") as row,
        blocked(cli, row, min(count, 32)) as (term, first, jobs),
    ):
        if count == 33:
            term.send(PASTE + "\r")
            expect(term, "Queue full")
            expect(term, f"> {DRAFT}▏")
        elif palette:
            term.send(PASTE)
            expect(term, f"> {DRAFT}▏")
        if not palette and count == 33:
            term.send("\x15")
        term.send(PALETTE if palette else "/queue\r")
        expect(term, PANEL)
        expect(term, "> item-01")
        if palette:
            expect(term, f"> {DRAFT}▏")
        if race:
            first.release.set()
            expect(term, "Ready")
            expect(term, PANEL)
        term.send(DOWN + DELETE)
        jobs.pop(1)
        expect(term, f"| {len(jobs)} queued")
        # Move item 04 past 05 and 06. No turn may start in the open panel.
        term.send(RIGHT * 2)
        jobs.insert(4, jobs.pop(2))
        expect(term, "  item-06")
        expect(term, "> item-04")
        term.send(ESC)
        # A draft is visible under a panel too. Wait for the transcript before
        # sending Enter or the terminal can read Esc + Enter as Alt+Enter.
        expect(term, "Turn finished" if race else "Crimson")
        if palette:
            expect(term, f"> {DRAFT}▏")
            term.send("\r")
        else:
            term.send(PASTE + "\r")
        jobs.append(DRAFT)
        if not race:
            expect(term, f"| {len(jobs)} queued")
            assert not first.closed.is_set()


def correction(cli, count):
    with (
        check(f"T19 Alt+Enter with {count} waiting") as row,
        blocked(cli, row, count) as (term, first, jobs),
    ):
        term.send(PASTE + ALT_ENTER)
        if count < 32:
            expect(term, "cancelled")
            assert first.closed.wait(2)
            jobs.insert(0, "Correction: " + DRAFT)
        else:
            expect(term, "Queue full")
            expect(term, f"> {DRAFT}▏")
            term.send("\x12")
            expect(term, "History ")
            expect(term, "> item-32")
            expect(term, f"> {DRAFT}▏")
            assert not first.closed.is_set()
            term.send(ESC)


def stop(cli, live):
    with (
        check("T19 live /stop" if live else "T19 Ctrl+C in full panel") as row,
        blocked(cli, row, 32, live) as (term, first, jobs),
    ):
        if live:
            term.send("/stop\r")
            expect(term, "Dispatch locked")
            jobs.clear()
        else:
            term.send(PASTE + PALETTE)
            expect(term, PANEL)
            term.send("\x03")
            expect(term, "Ready")
            expect(term, PANEL)
            expect(term, f"> {DRAFT}▏")
            term.send(ESC)
        assert first.closed.wait(2)


def shortcuts(cli):
    with (
        check("T19 tools, context, swarm and status with a full queue") as row,
        blocked(cli, row, 32) as (term, _, _),
    ):
        term.send(PASTE)
        for key, title in (
            ("\x0f", "Tool results"),
            ("\x1bOR", "Context · F3"),
            ("\x1bOS", "Swarm ·"),
            ("\x1b[18~", "Status · active job"),
        ):
            term.send(key)
            expect(term, title)
            expect(term, f"> {DRAFT}▏")
            term.send(ESC)
            expect(term, "Crimson")


def private(cli):
    with (
        check("T19 private command and Ctrl+R at capacity") as row,
        blocked(cli, row, 31) as (term, _, _),
    ):
        term.send('/mcp call demo lookup {"key":"marker"}\r')
        expect(term, "| 32 queued")
        term.send(PASTE + "\x12")
        expect(term, "History ")
        shown = expect(term, f"> {DRAFT}▏")
        assert b"marker" not in shown and b"> item-31" in shown
        term.send(ESC)
        expect(term, "Crimson")
        term.send(PALETTE)
        expect(term, PANEL)
        term.send("\x1b[A" + DELETE)
        expect(term, "| 31 queued")
        term.send(ESC)


def card(cli, binary, row):
    """Hold only the delivery of the first real answer. Forward all requests unchanged."""
    from h00_control_cli import MODEL
    from h00_run_card import started, vram

    first = Hold()
    requests, answers = [], []

    class Relay(Handler):
        def route(self, request):
            status, body, _ = engine.call(self.path, request)
            barrier = None
            if self.path == "/v1/chat/completions" and status == 200:
                requests.append(request["messages"][-1]["content"])
                answers.append(body["choices"][0]["message"]["content"])
                if len(requests) == 1:
                    barrier = first
            self.send(json.dumps(body).encode(), status=status, fault=barrier)

    row["before MiB"] = vram()
    with started(binary, MODEL, options=["--offline"]) as engine, Lab() as lab:
        http = server([], [], listen=False)
        http.RequestHandlerClass = Relay
        http.listen()
        try:
            args = ["--effort", "off", "--non-stream", "--per-call", "64"]
            with client(lab, cli, http.server_port, *args) as term:
                expect(term, "amd-engine  off", 20)
                jobs = [
                    f"ID-{n:02}. Reply only MAPLE without tools." for n in range(34)
                ]
                term.send(jobs[0] + "\r")
                assert first.entered.wait(90), "no model answer"
                assert engine.health()["loaded"]
                row["loaded MiB"] = vram()
                term.send("".join(job + "\r" for job in jobs[1:33]))
                expect(term, "| 32 queued")
                term.send(jobs[33] + ALT_ENTER)
                expect(term, "Queue full")
                expect(term, f"> {jobs[33]}▏")
                term.send(PALETTE)
                expect(term, PANEL)
                assert not first.closed.is_set()
                term.send(DOWN + DELETE)
                expect(term, "| 31 queued")
                term.send(RIGHT * 2)
                expect(term, "> ID-04")
                term.send(ESC)
                expect(term, "Crimson")
                expect(term, f"> {jobs[33]}▏")
                term.send("\r")
                expect(term, "| 32 queued")
                first.release.set()
                expect(term, "Ready  | test / main  | 0 queued", 120)
            row["ids"] = [s[:5] for s in requests]
            row["MAPLE replies"] = sum(s.strip() == "MAPLE" for s in answers)
            assert requests == [jobs[i] for i in [0, 1, 3, 5, 6, 4, *range(7, 34)]], row
            assert row["MAPLE replies"] == 33, row
        finally:
            first.release.set()
            http.shutdown()
            http.server_close()
    row["after MiB"] = vram()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=pathlib.Path)
    parser.add_argument("--out", type=pathlib.Path)
    parser.add_argument(
        "--card",
        type=pathlib.Path,
        help="run only the XTX check with this local server",
    )
    args = parser.parse_args()
    cli = args.cli.resolve()
    if args.card:
        with check("T19 full queue on the local XTX") as row:
            card(cli, args.card.resolve(), row)
        sys.exit(finish(args.out))
    for count in (31, 32, 33):
        for palette in (False, True):
            for race in (False, True):
                edit(cli, count, palette, race)
    for count in (0, 31, 32):
        correction(cli, count)
    shortcuts(cli)
    private(cli)
    stop(cli, False)
    stop(cli, True)
    sys.exit(finish(args.out))


if __name__ == "__main__":
    main()
