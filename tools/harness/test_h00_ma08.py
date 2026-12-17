"""MA08. Single-slot scheduling with a blocked Main and independent receipts."""

import json
import os
import select
import sqlite3
import subprocess
import threading
import time
import unittest
from contextlib import closing, contextmanager
from pathlib import Path

from h00_23_verify import worker
from h00_lab import Lab
from h00_live_safety import Client, plan
from h00_server import QUEUE_FULL, Fail, Handler, Hold, server

CLI = Path(os.getenv("HARNESS_CLI", "target/release/crimson")).resolve()


class Serial(Handler):
    def do_GET(self):
        meta = {
            "chat_protocol": "amd-engine-chat-v1",
            "engine": {"seqs": 1, "seq_ctx": 4096},
            "capabilities": {
                "schema": 1,
                "streaming": self.server.streaming,
                "max_output_tokens": 64,
            },
        }
        self.send(json.dumps({"data": [{"id": "serial", "meta": meta}]}).encode())


class Fork(Handler):
    def do_GET(self):
        engine = {"seqs": 1, "seq_ctx": 32768, "h20_side": True}
        meta = {"chat_protocol": "amd-engine-chat-v1", "engine": engine}
        self.send(json.dumps({"data": [{"id": "fork", "meta": meta}]}).encode())

    def fail(self, fault):
        super().fail(fault)
        self.server.refused.set()


@contextmanager
def fork_server(replies):
    with server(replies, [], listen=False) as http:
        http.RequestHandlerClass = Fork
        http.refused = threading.Event()
        http.listen()
        try:
            yield http
        finally:
            http.shutdown()


class Admission(unittest.TestCase):
    def test_idle_fork_keeps_the_last_main_template(self):
        for options in [(), ("--no-tools", "--effort", "low")]:
            with (
                self.subTest(options=options),
                Lab() as lab,
                fork_server(["MAIN", "SIDE"]) as http,
            ):
                with closing(Client(CLI, lab, http, options=options)) as client:
                    client.send("Answer once.")
                    client.receive("result")
                    client.send("/engine effort=xhigh")
                    client.receive("result")
                    client.send("/btw Which option?")
                    client.receive("result")
                main, side = http.seen
                self.assertIn("h20_side", side)
                self.assertEqual(main["messages"][0], side["messages"][0])
                self.assertEqual(bool(main["tools"]), not options)
                for field in (
                    "tools",
                    "tool_choice",
                    "reasoning_effort",
                    "chat_template_kwargs",
                ):
                    self.assertEqual(main.get(field), side.get(field))

    def test_idle_cold_worker_retries_once_with_effort_off(self):
        cold = Fail(503, "side_checkpoint_unavailable", "no resident side snapshot")
        with (
            Lab() as lab,
            fork_server(["MAIN", cold, "SERIAL"]) as http,
            closing(Client(CLI, lab, http, options=("--effort", "off"))) as client,
        ):
            client.send("Answer once.")
            client.receive("result")
            client.send("/btw Which option?")
            self.assertEqual(client.receive("result")["data"]["answer"], "SERIAL")
            main, side, serial = http.seen
            self.assertIn("h20_side", side)
            self.assertNotIn("h20_side", serial)
            self.assertFalse(serial["cache_prompt"])
            for req in (main, side, serial):
                self.assertFalse(req["chat_template_kwargs"]["enable_thinking"])

    def test_checkpoint_miss_waits_for_main_and_never_retries_other_errors(self):
        miss = Fail(
            503, "side_checkpoint_unavailable", "no common recurrent checkpoint"
        )
        for fault, cancel in [(miss, False), (miss, True), (QUEUE_FULL, False)]:
            main = Hold(after=0)  # admit Main but withhold every token
            with (
                self.subTest(fault=fault, cancel=cancel),
                Lab() as lab,
                fork_server([main, fault, "SERIAL"]) as http,
                closing(Client(CLI, lab, http, options=("--effort", "high"))) as client,
            ):
                try:
                    client.send("Answer once.")
                    self.assertTrue(main.entered.wait(5))
                    client.send("/btw Which option?")
                    client.receive("side")
                    self.assertTrue(http.refused.wait(5))
                    client.send("/status")
                    if fault is QUEUE_FULL:
                        client.receive("side_failed")
                    else:
                        client.receive("status")
                    self.assertEqual(len(http.seen), 2)
                    first, side = http.seen
                    self.assertIn("h20_side", side)
                    self.assertEqual(side["reasoning_effort"], "high")
                    self.assertEqual(side["messages"][:-1], first["messages"])
                    self.assertEqual(side["tools"], first["tools"])
                    if cancel:
                        client.send("/side-cancel")
                        client.receive("cancelled")
                    main.release.set()
                    retry = fault is miss and not cancel
                    if retry:
                        self.assertEqual(client.receive("side_text")["data"], "SERIAL")
                        client.receive("side_done")
                        serial = http.seen[2]
                        self.assertNotIn("h20_side", serial)
                        self.assertEqual(serial["reasoning_effort"], "high")
                        self.assertNotIn("thinking_budget_tokens", serial)
                        self.assertFalse(serial["cache_prompt"])
                        self.assertFalse(serial.get("tools"))
                        self.assertEqual(serial["tool_choice"], "none")
                        self.assertEqual(serial["messages"][:-1], first["messages"])
                        self.assertEqual(
                            str(serial["messages"]).count("Which option?"), 1
                        )
                    client.receive("result")
                    self.assertEqual(len(http.seen), 3 if retry else 2)
                finally:
                    main.release.set()

    def serial(self, streaming, forged=False, cancel=False):
        gate = Hold()
        call = [{"id": "forged", "name": "run_check", "arguments": "{}"}]
        with (
            Lab() as lab,
            server([gate, call if forged else "SIDE"], [], listen=False) as http,
        ):
            http.RequestHandlerClass = Serial
            http.streaming = streaming
            http.listen()
            with closing(Client(CLI, lab, http)) as client:
                try:
                    client.send("Answer once.")
                    client.receive("request")
                    self.assertTrue(gate.entered.wait(5))
                    start = time.perf_counter()
                    client.send("/btw Which option?")
                    self.assertIn(
                        "queued", client.receive("side")["data"]["text"].lower()
                    )
                    client.send("/status")
                    client.receive("status")
                    self.assertEqual(len(http.seen), 1)
                    if cancel:
                        client.send("/side-cancel")
                        client.receive("cancelled")
                    gate.release.set()
                    if not cancel:
                        if forged:
                            client.receive("side_failed")
                        else:
                            self.assertEqual(
                                client.receive("side_text")["data"], "SIDE"
                            )
                            client.receive("side_done")
                        print(
                            "serial Side elapsed_ms",
                            round((time.perf_counter() - start) * 1000, 3),
                        )
                        side = http.seen[1]
                        self.assertFalse(side.get("tools"))
                        self.assertNotIn("h20_side", side)
                        self.assertFalse(side["cache_prompt"])
                        self.assertEqual(side["stream"], streaming)
                        self.assertLessEqual(side["max_tokens"], 64)
                    client.receive("result")
                    self.assertEqual(len(http.seen), 1 if cancel else 2)
                    with closing(
                        sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
                    ) as db:
                        self.assertEqual(len(plan(db)["steps"]), 1)
                        self.assertEqual(
                            db.execute(
                                "select count(*) from events where kind='tool_start'"
                            ).fetchone()[0],
                            0,
                        )
                finally:
                    gate.release.set()
                    http.shutdown()

    def test_stop_after_main_cancels_queued_side(self):
        main, side = Hold(), Hold()
        with (
            Lab() as lab,
            server([main, side], []) as http,
            closing(Client(CLI, lab, http)) as client,
        ):
            try:
                client.send("Answer once.")
                self.assertTrue(main.entered.wait(5))
                client.send("/btw Which option?")
                client.receive("side")
                client.send("/btw Another?")
                client.receive("side")
                main.release.set()
                self.assertTrue(side.entered.wait(5))
                client.send("/status")
                client.receive("status")
                client.send("/stop")
                client.receive("stopped")
                client.receive("result")
                self.assertTrue(side.closed.wait(2))
                self.assertEqual(len(http.seen), 2)
            finally:
                main.release.set()
                side.release.set()
                http.shutdown()

    def test_stopped_append_survives_new_adapter(self):
        main = Hold()
        with Lab() as lab, server([main], []) as first, worker(True) as second:
            with closing(Client(CLI, lab, first)) as old:
                try:
                    old.send("Prepare.")
                    self.assertTrue(main.entered.wait(5))
                    old.send("/append Verify amber.")
                    step = old.receive("pending")["data"]["id"]
                    old.send("/stop")
                    old.receive("stopped")
                    old.receive("error")
                finally:
                    main.release.set()
                    first.shutdown()
            with closing(Client(CLI, lab, second)) as new:
                new.send("/live-plan 1")
                saved = new.receive("result")["data"]["plan"]
                self.assertTrue(saved["stopped"])
                self.assertEqual(
                    [x["phase"] for x in saved["steps"]], ["cancelled", "blocked"]
                )
                self.assertFalse(second.seen)
                new.send(f"/live-resume 1 {step}")
                self.assertIn("pending queue entry", new.receive("error")["error"])
                new.send("A separate request.")
                new.receive("result")
                self.assertEqual(len(second.seen), 1)
                self.assertNotIn("Verify amber.", str(second.seen[0]["messages"]))
                new.send("/live-plan 1")
                self.assertEqual(saved, new.receive("result")["data"]["plan"])
                self.assertNotIn("tools", second.seen[0])

    def test_m34_changed_head_discards_draft_before_dispatch(self):
        with Lab() as lab, worker(True) as second:
            source = lab.project / "unchanged.py"
            source.write_text("answer = 42\n")
            with subprocess.Popen(
                [
                    CLI,
                    "agent",
                    "chat",
                    "--json",
                    "--draft-context",
                    "--port",
                    str(second.server_port),
                ],
                cwd=lab.project,
                env=lab.env,
                text=True,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
            ) as cli:

                def line(text):
                    print(text, file=cli.stdin, flush=True)
                    self.assertTrue(select.select([cli.stdout], [], [], 5)[0])
                    return json.loads(cli.stdout.readline())

                try:
                    first = line("/pin Keep this correction.")["commit"]
                    self.assertNotEqual(
                        first, line("/pin Keep the newer goal.")["commit"]
                    )
                    self.assertTrue(line("/draft Change the answer.")["data"]["draft"])
                    # Emulate a competing restore to a valid, different revision.
                    with closing(
                        sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
                    ) as db:
                        db.execute(
                            "update heads set head=? where branch='main'", [first]
                        )
                        db.commit()
                        self.assertIn("draft stale", line("/submit")["error"])
                        self.assertEqual(
                            db.execute(
                                "select count(*) from events where kind in ('request','tool_start')"
                            ).fetchone()[0],
                            0,
                        )
                    self.assertFalse(second.seen)
                    self.assertEqual(source.read_text(), "answer = 42\n")
                finally:
                    cli.stdin.close()
                    if cli.poll() is None:
                        cli.terminate()

    def test_serial(self):
        self.serial(True)

    def test_non_stream(self):
        self.serial(False)

    def test_forged_action(self):
        self.serial(True, forged=True)

    def test_cancel(self):
        self.serial(True, cancel=True)


if __name__ == "__main__":
    unittest.main()
