"""Cross-process replay checks for stable model inputs and unmodified evidence."""

import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent))
import h14
import h14_report
import h14_resume


class Trajectories(unittest.TestCase):
    def test_schedule(self):
        tasks = ["demo", "a", "b", "c", "d"]
        blocks = list(h14.schedule(tasks))
        self.assertEqual(len(blocks), 6)
        self.assertEqual(len({b["name"] for b in blocks}), 6)
        for i in range(0, 6, 2):
            left, right = blocks[i : i + 2]
            self.assertEqual({left["mode"], right["mode"]}, {"http", "native"})
            self.assertCountEqual(
                left["jobs"], [[key, arm] for key in tasks for arm in ("before", "stable")]
            )
            for j in range(0, 10, 2):
                self.assertEqual(left["jobs"][j : j + 2], right["jobs"][j : j + 2][::-1])
        self.assertEqual(blocks[0]["mode"], blocks[3]["mode"])
        self.assertNotEqual(blocks[0]["jobs"][0], blocks[3]["jobs"][0])

    def setUp(self):
        self.runs = [
            {
                "mode": mode,
                "prompts": ["first", "second", "third"],
                "stop": "complete",
                "missing_usage": 0,
                "generated": 15,
                "assistant": "text",
                "usage": "tokens",
                "file": "solution",
                "tree": "tree",
                "check_results": "checks",
            }
            for mode in ["http", "native"] * 3
        ]

    def test_exact_order_and_length(self):
        self.assertEqual(h14_report.compare(self.runs)["status"], "passed")
        self.assertEqual(h14_report.compare(self.runs[:-1])["status"], "inconclusive")
        last = self.runs[-1]
        last["prompts"][2] = "changed"
        result = h14_report.compare(self.runs)
        self.assertEqual(result["common_prefix"], 2)
        self.assertEqual(result["status"], "failed")
        last["prompts"].pop()
        last["stop"] = "response_length"
        self.assertEqual(h14_report.compare(self.runs)["status"], "failed")

    def test_only_timeouts_excluded(self):
        self.runs[0].update(stop="timeout", prompts=["other"])
        result = h14_report.compare(self.runs)
        self.assertEqual(result["status"], "passed")
        self.assertEqual(result["time_excluded"], 1)
        self.assertEqual(result["stops"], {"complete": 5, "timeout": 1})
        self.runs[2]["stop"] = "timeout"
        self.assertEqual(h14_report.compare(self.runs)["status"], "inconclusive")

    def test_interrupted_block(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            plan = {
                "blocks": list(h14.schedule(["demo", "a", "b", "c", "d"])),
                "sha256": {"before-cli": "old"},
            }
            h14.q.write(root / "plan.json", plan)
            first = root / "1-http/demo/before"
            first.mkdir(parents=True)
            row = {"mode": "http", "key": "demo", "arm": "before", "clock": "high", "binary": "old"}
            h14.q.write(first / "record.json", row)
            with (
                patch.object(h14, "plan", return_value=plan),
                patch.object(h14_report, "guard"),
                patch.object(h14_report, "trace", return_value=self.runs[0]),
            ):
                _, runs = h14_report.verified(root, 1)
                prior = h14_report.checkpoint(root, runs, 1)
                (first / "record.json").write_text(json.dumps({**row, "generated": 7}))
                self.assertNotEqual(prior, h14_report.checkpoint(root, runs, 1))
                (first.parent / "stable").mkdir()
                with self.assertRaisesRegex(ValueError, "missing or duplicate"):
                    h14_resume.resume(root, 1)


class StableResults(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.project = self.root / "project"
        self.project.mkdir()
        self.cli = os.getenv("HARNESS_CLI", "target/release/crimson")

    def replay(self, name, call_id, pipe=None, stable=True):
        tool, args = ("run_check", {}) if pipe is None else ("read", {"path": "data.py"})
        frames = []
        for i in range(2):
            call = {
                "id": call_id + str(i),
                "function": {"name": tool, "arguments": json.dumps(args)},
            }
            frames.append(
                {
                    "choices": [{"message": {"tool_calls": [call]}, "finish_reason": "tool_calls"}],
                    "usage": {"completion_tokens": 2},
                }
            )
        frames.append(
            {
                "choices": [{"message": {"content": "done"}, "finish_reason": "stop"}],
                "usage": {"completion_tokens": 1},
            }
        )
        replay = self.root / "responses.json"
        replay.write_text(json.dumps(frames))
        state = self.root / name
        flags = ["--stable-tool-results"] if stable and not os.getenv("H14_BASELINE") else []
        options = ["--task-pipe"] if pipe is not None else ["--check", "python"]
        output = subprocess.check_output(
            [
                self.cli,
                "agent",
                "run",
                "--json",
                "--workspace",
                self.project,
                "--replay",
                replay,
                *options,
                *flags,
                "inspect",
            ],
            input=(json.dumps(pipe) + "\n").encode() if pipe is not None else b"",
            env=dict(os.environ, AMD_AGENT_HOME=str(state)),
            timeout=15,
        )
        if pipe is not None:
            self.assertEqual(json.loads(output.splitlines()[0])["id"], pipe["id"])
        dbpath = next(state.rglob("history.sqlite"))
        with closing(sqlite3.connect(dbpath.as_uri() + "?mode=ro", uri=True)) as db:
            events = [
                (kind, json.loads(data), head)
                for kind, data, head in db.execute(
                    "select kind,data,state from events order by seq"
                )
            ]
        evidence = [v["output"] for k, v, _ in events if k == "tool_end"]
        self.assertEqual(len(evidence), 1)
        ids = [v["id"] for k, v, _ in events if k in ("tool_end", "tool_reuse")]
        self.assertEqual(ids, [call_id + "0", call_id + "1"])
        self.assertEqual(sum(k == "tool_reuse" for k, _, _ in events), 1)
        obj = dbpath.parent / "objects"
        saved = h14_report.saved(dbpath, events[-1][2])
        messages = saved["messages"]
        for i in (2, 4):
            self.assertEqual(messages[i - 1]["tool_calls"][0]["id"], messages[i]["tool_call_id"])
        if pipe is None:
            self.assertEqual(saved["tests"][-1], evidence[0])
            log = (obj / evidence[0]["artifact"]).read_bytes()
            self.assertEqual(hashlib.sha256(log).hexdigest(), evidence[0]["artifact"])
            self.assertRegex(log, rb"Ran [1-9]\d* tests? in ")
        prompts = [v["prompt"] for k, v, _ in events if k == "request"]
        self.assertEqual(len(prompts), 3)
        return prompts, messages, evidence[0]

    def test_long_failed_check(self):
        (self.project / "test_failure.py").write_text(
            "import unittest\nclass Test(unittest.TestCase):\n"
            "    def test_failure(self): self.fail('x' * 3000 + ' incorrect count')\n"
        )
        _, messages, evidence = self.replay("failed", "one")
        for msg in (messages[2], messages[4]):
            view = json.loads(msg["content"])
            self.assertFalse(view["passed"])
            self.assertEqual(view["exit"], 1)
            self.assertIn("incorrect count", view["tail"])
            self.assertEqual(len(view["tail"].encode()), 2048)
            if not os.getenv("H14_BASELINE"):
                self.assertNotIn("Ran 1 test in ", view["tail"])
        self.assertIn("Ran 1 test in ", evidence["tail"])
        _, old, raw = self.replay("control", "two", stable=False)
        self.assertEqual(json.loads(old[2]["content"]), raw)

    def test_middle_failure_and_outcome_share_the_existing_budget(self):
        (self.project / "test_failure.py").write_text(
            "import unittest\nclass Test(unittest.TestCase):\n"
            "    def test_first(self): self.fail('expected 712')\n"
            "    def test_second(self): self.fail('後' * 2000)\n"
        )
        _, messages, evidence = self.replay("diagnostic", "two")
        for result in [evidence, json.loads(messages[2]["content"]), json.loads(messages[4]["content"])]:
            self.assertLessEqual(len(result["tail"].encode()), 2048)
            self.assertIn("expected 712", result["tail"])
            self.assertIn("FAILED (failures=2)", result["tail"])

    def test_check_timing(self):
        # The same immutable file sleeps for different durations across the two
        # processes. Changing its bytes would change the snapshot independently.
        split = time.time() + 1.5
        (self.project / "test_delay.py").write_text(
            "import time, unittest\nclass Test(unittest.TestCase):\n"
            f"    def test_delay(self): time.sleep(0.20 if time.time() >= {split!r} else 0.01)\n"
        )
        first = self.replay("early", "call_11_")
        time.sleep(max(0, split - time.time()))
        second = self.replay("late", "call_11_")
        self.assertEqual(first[2]["snapshot"], second[2]["snapshot"])
        self.assertNotEqual(first[2]["finished"], second[2]["finished"])
        self.assertNotEqual(first[2]["artifact"], second[2]["artifact"])
        self.assertNotEqual(first[2]["duration_ms"], second[2]["duration_ms"])
        self.assertEqual(first[0], second[0])
        self.assertEqual(json.dumps(first[1]).encode(), json.dumps(second[1]).encode())
        for msg in (m for m in first[1] if m["role"] == "tool"):
            result = json.loads(msg["content"])
            self.assertTrue(result["passed"])
            self.assertIn("test_delay", result["tail"])
            self.assertNotIn("test in ", result["tail"])
            for key in ("finished", "duration_ms", "artifact", "run"):
                self.assertNotIn(key, result)

    def test_task_pipe(self):
        text = "duration_ms = 25  # ordinary source bytes"
        a = {
            "id": "a0",
            "exit": 0,
            "output": text,
            "seconds": 0.1,
            "duration_ms": 100,
            "finished": 1000,
        }
        b = dict(a, id="b0", seconds=0.2, duration_ms=200, finished=2000)
        first = self.replay("first", "a", a)
        second = self.replay("second", "b", b)
        self.assertEqual(first[2], a)
        self.assertEqual(second[2], b)
        self.assertEqual(first[:2], second[:2])
        for msg in (m for m in first[1] if m["role"] == "tool"):
            result = json.loads(msg["content"])
            self.assertEqual(result["output"], text)
            self.assertFalse({"seconds", "finished", "duration_ms"} & result.keys())
        changed = self.replay("changed", "b", dict(b, output="different"))
        self.assertNotEqual(first[0][1], changed[0][1])

    def test_default_preserves_pipe(self):
        tool = {"id": "c0", "exit": 0, "output": "text", "duration_ms": 101}
        _, messages, raw = self.replay("default", "c", tool, stable=False)
        self.assertEqual(json.loads(messages[2]["content"]), tool)
        self.assertEqual(raw, tool)
