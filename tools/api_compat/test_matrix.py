"""Mutation tests for the evaluator. No network or generated results required."""

import copy
import csv
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import clients
from clients import projected
from run import evaluate, inventory
from wire import chat, messages


class Evaluation(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rows = [
            row
            for row in inventory(True)
            if row["clients"] == "one" and row["end"] == "disconnect"
        ][:2]
        cls.results = []
        for row in cls.rows:
            t = row["turns"][0]
            seen = {
                "total": 80,
                "max": t["request"]["max_tokens"],
                "budget": None,
                "cache": True,
                "images": int(row["input"] == "image"),
                "marked": False,
            }
            cls.results.append(
                {
                    "id": row["id"],
                    "status": "PASS",
                    "level": "HTTP",
                    "evidence": [{"cancelled": True, "seen": seen}],
                }
            )

    def test_sdk_event_mutations(self):
        delta = [{"choices": [{"delta": {"content": "ok"}}]}]
        projected(delta, [{"extra": None, "choices": [{"delta": {"content": "ok"}}]}])
        for bad in ([], [{}], [{"choices": [{"delta": {"content": "wrong"}}]}]):
            with self.assertRaises(ValueError):
                projected(delta, bad)

    def test_pr_compares_both_transports(self):
        rows = inventory(False)
        json_ids = {r["id"] for r in rows if r["wire"] == "json"}
        sse_ids = {
            r["id"].replace("/sse/", "/json/") for r in rows if r["wire"] == "sse"
        }
        self.assertTrue(json_ids)
        self.assertEqual(len(json_ids ^ sse_ids), 0)
        for field in ("api", "tools", "end", "clients", "input", "thinking", "cache"):
            self.assertEqual(
                {r[field] for r in rows}, {r[field] for r in inventory(True)}
            )

    def test_sdk_missing_module_is_blocked(self):
        missing = subprocess.CompletedProcess(
            [], 1, "", "ModuleNotFoundError: No module named 'openai'"
        )
        with (
            tempfile.TemporaryDirectory() as folder,
            patch.object(clients, "launch", return_value=missing),
        ):
            out = Path(folder)
            with self.assertRaises(ValueError):
                clients.run(Mock(port=1), out, out)
            with (out / "sdk-coverage.csv").open() as f:
                results = list(csv.DictReader(f))
            self.assertEqual(len(results), 56)
            self.assertEqual({r["status"] for r in results}, {"BLOCKED"})

    def test_control(self):
        evaluate(self.rows, self.results)

    def test_incomplete_or_duplicate(self):
        for rows in [
            self.results[:1],
            self.results * 2,
            [self.results[0]] * 2,
            [self.results[0], dict(self.results[1], id="unexpected")],
        ]:
            with self.assertRaises(ValueError):
                evaluate(self.rows, rows)

    def test_result_status_cannot_be_relabelled(self):
        for status in (
            "FAIL",
            "PENDING",
            "BLOCKED",
            "EXPECTED_REJECT",
            "NOT_APPLICABLE",
        ):
            with self.assertRaises(ValueError):
                evaluate(
                    self.rows, [self.results[0], dict(self.results[1], status=status)]
                )

    def test_missing_or_conflicting_evidence(self):
        for change in (
            {"response": {}},
            {"cancelled": False},
            {"http": 200},
            {"seen": {}},
        ):
            rows = copy.deepcopy(self.results)
            rows[0]["evidence"][0].update(change)
            with self.assertRaises((ValueError, KeyError)):
                evaluate(self.rows, rows)

    def test_contradictory_stream(self):
        with self.assertRaises(ValueError):
            chat("data: [DONE]\n\ndata: [DONE]\n\n", True)
        with self.assertRaises(ValueError):
            messages(
                'data: {"type":"error"}\n\ndata: {"type":"message_stop"}\n\n', True
            )


if __name__ == "__main__":
    unittest.main()
