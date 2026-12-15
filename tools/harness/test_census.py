"""Small labelled histories. No model, task fixtures or held-out jobs."""

import hashlib
import itertools
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from census import summarize
from census_history import history
from census_records import batch_bounds, flat, training


class Census(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def fixture(self, rows):
        path = self.root / "history.sqlite"
        objects = self.root / "objects"
        objects.mkdir(exist_ok=True)
        with closing(sqlite3.connect(path)) as db:
            db.execute("create table events (seq,branch,kind,state,data)")
            for i, (branch, kind, tools, reused, data) in enumerate(rows):
                content = json.dumps({"counters": {"tools": tools, "reused": reused}}).encode()
                key = hashlib.sha256(content).hexdigest()
                (objects / key).write_bytes(content)
                db.execute(
                    "insert into events values (?,?,?,?,?)",
                    (i, branch, kind, key, json.dumps(data)),
                )
            db.commit()
        return path

    def test_batch_and_reuse(self):
        path = self.fixture(
            [
                ("main", "user", 0, 0, {}),
                ("main", "reply", 0, 0, {}),
                ("main", "tool_start", 0, 0, {"name": "apply_patch", "id": "a"}),
                (
                    "main",
                    "tool_end",
                    1,
                    0,
                    {"id": "a", "output": {"error": "version conflict, read again"}},
                ),
                ("main", "tool_start", 1, 0, {"name": "apply_patch", "id": "b"}),
                (
                    "main",
                    "tool_end",
                    2,
                    0,
                    {"id": "b", "output": {"error": "old must match exactly once"}},
                ),
                ("main", "tool_reuse", 2, 1, {"name": "read_range", "id": "c"}),
                ("main", "reply", 2, 1, {}),
                ("main", "tool_start", 2, 1, {"name": "run_check", "id": "d"}),
                ("main", "tool_end", 3, 1, {"id": "d", "output": {"passed": False, "exit": 1}}),
                ("main", "reply", 3, 1, {}),
                ("main", "turn", 3, 1, {}),
            ]
        )
        row = summarize([history(path)])
        self.assertEqual(
            row["outcomes"],
            {"version_conflict": 1, "no_unique_match": 1, "nonzero_exit": 1, "reused": 1},
        )
        self.assertEqual((row["executed"], row["failed"], row["failed_rounds"]), (3, 3, [2, 2]))
        self.assertEqual(row["endings"], {"answer": 1})
        with closing(sqlite3.connect(path)) as db:
            db.execute(
                "update events set state=(select state from events where seq=1) where seq=10"
            )
            db.commit()
        with self.assertRaisesRegex(ValueError, "counter"):
            history(path)

    def test_interleaved_rejected_roles(self):
        path = self.fixture(
            [
                ("main", "workflow", 0, 0, {}),
                ("A", "user", 0, 0, {}),
                ("B", "user", 0, 0, {}),
                ("A", "reply", 0, 0, {}),
                ("B", "reply", 0, 0, {}),
                ("A", "tool_start", 0, 0, {"name": "read_range", "id": "same"}),
                ("B", "tool_start", 0, 0, {"name": "apply_patch", "id": "same"}),
                (
                    "B",
                    "tool_end",
                    1,
                    0,
                    {
                        "id": "same",
                        "output": {"error": "Only new regression test paths permitted."},
                    },
                ),
                ("A", "tool_end", 1, 0, {"id": "same", "output": {"preview": "redacted"}}),
                ("A", "reply", 1, 0, {}),
                ("A", "turn", 1, 0, {}),
                ("main", "rejected", 0, 0, {"reason": "tool round limit"}),
            ]
        )
        row = summarize([history(path)])
        self.assertEqual(row["outcomes"], {"denied": 1, "ok": 1})
        self.assertEqual(row["endings"], {"rejected:round_limit": 1})
        self.assertEqual(row["role_endings"], {"answer": 1, "workflow_aborted": 1})
        self.assertEqual(row["failed_rounds"], [1, 1])

    def test_several_turns_and_bad_pairs(self):
        path = self.fixture(
            [
                ("main", "user", 0, 0, {}),
                ("main", "reply", 0, 0, {}),
                ("main", "tool_start", 0, 0, {"name": "run_check", "id": "a"}),
                ("main", "tool_end", 1, 0, {"id": "a", "output": {"exit": 124}}),
                ("main", "interrupted", 1, 0, {"error": "deadline exceeded"}),
                ("main", "user", 1, 0, {}),
                ("main", "reply", 1, 0, {}),
                ("main", "tool_start", 1, 0, {"name": "apply_patch", "id": "a"}),
                (
                    "main",
                    "tool_end",
                    2,
                    0,
                    {"id": "a", "output": {"error": "new file needs empty old"}},
                ),
                ("main", "interrupted", 2, 0, {"error": "generation budget exhausted"}),
                ("main", "user", 2, 0, {}),
                ("main", "reply", 2, 0, {}),
                ("main", "interrupted", 2, 0, {"error": "unexpected argument private_text"}),
            ]
        )
        row = summarize([history(path)])
        self.assertEqual(row["endings"], {"timeout": 1, "token_limit": 1, "invalid_arguments": 1})
        self.assertEqual(row["outcomes"], {"timeout": 1, "invalid_arguments": 1})
        self.assertEqual(row["without_answer"], 3)
        self.assertNotIn("private_text", json.dumps(row))
        with closing(sqlite3.connect(path)) as db:
            db.execute("delete from events where seq=8")
            db.commit()
        with self.assertRaises(ValueError):
            history(path)

    def test_archived_round_bounds_and_missing_telemetry(self):
        job = {
            "tools": [["search", 141], ["terminal", 124], ["read", 0]],
            "stop": "round_limit",
            "calls": [{}, {}, {}],
        }
        row = summarize([flat(job, True)])
        self.assertEqual(row["failed_rounds"], [1, 2])
        self.assertEqual(row["resolved_without_answer"], 1)
        self.assertEqual(row["outcomes"], {"nonzero_exit": 1, "timeout": 1, "ok": 1})
        # Two rounds, with a success between the two failures. Either
        # possible boundary must put the failures in different rounds.
        tools = [job["tools"][i] for i in [0, 2, 1]]
        ordered = flat(dict(job, tools=tools), True)
        self.assertEqual(ordered.rounds, (2, 2))
        row = summarize([flat({"tools": 4, "calls": 3, "stop": "complete"}, False)])
        self.assertEqual(row["unobserved"], 4)
        self.assertIsNone(row["failed_share"])
        self.assertEqual(row["failed_share_bounds"], [0, 1])
        with self.assertRaisesRegex(ValueError, "counter"):
            flat(dict(job, counters={"tools": 4}), True)

    def test_truncation_at_budget_requires_usage(self):
        job = {
            "tools": [],
            "stop": "truncated_or_empty",
            "calls": [{"predicted_n": 12}],
            "generated": 12,
        }
        self.assertEqual(
            flat(job, False, {"generated": 12, "call": 12}).ends, {"truncated_at_token_limit": 1}
        )
        self.assertEqual(
            flat(job, False, {"generated": 30, "call": 12}).ends, {"truncated_at_call_limit": 1}
        )
        self.assertEqual(
            flat(job, False, {"generated": 30, "call": 20}).ends, {"truncated_or_empty": 1}
        )

    def test_wal_recovery_preserves_original(self):
        path = self.fixture([("main", "user", 0, 0, {})])
        with closing(sqlite3.connect(path)) as db:
            db.execute("pragma journal_mode=wal")
            db.execute("insert into events select 1,branch,'turn',state,data from events")
            db.commit()
            files = [path, Path(str(path) + "-wal"), Path(str(path) + "-shm")]
            before = [p.read_bytes() for p in files]
            self.assertEqual(history(path).ends, {"answer": 1})
            self.assertEqual(before, [p.read_bytes() for p in files])

    def test_round_bounds_against_all_small_partitions(self):
        # Enumerate independently, allowing up to three tools per model reply.
        for n in range(1, 7):
            for flags in itertools.product((False, True), repeat=n):
                for count in range(1, n + 1):
                    possible = []
                    for cuts in itertools.combinations(range(1, n), count - 1):
                        batches = list(itertools.pairwise((0, *cuts, n)))
                        if all(b - a <= 3 for a, b in batches):
                            possible.append(sum(any(flags[a:b]) for a, b in batches))
                    if possible:
                        self.assertEqual(
                            batch_bounds(flags, count, count, 3), (min(possible), max(possible))
                        )
                    else:
                        with self.assertRaises(ValueError):
                            batch_bounds(flags, count, count, 3)

    def test_training_filter(self):
        tasks = [{"id": s, "split": s, "group": s} for s in ["train", "validation", "calibration"]]
        jobs = [{"id": s["id"], "arm": "high", "run": str(i) * 32} for i, s in enumerate(tasks)]
        plan = {"tasks": tasks, "jobs": jobs, "suite": "swe-gym-lite"}
        data = json.dumps(plan, sort_keys=True)
        (self.root / "plan.json").write_text(data)
        (self.root / "lock.json").write_text(json.dumps(hashlib.sha256(data.encode()).hexdigest()))
        for j in jobs[1:]:
            path = self.root / "jobs" / j["run"]
            path.mkdir(parents=True)
            (path / "execution.json").write_text("never parse this")
        rows = list(training(self.root))
        self.assertEqual(len(rows), 1)
        self.assertEqual(summarize([rows[0][1]])["unstarted"], 1)

    def test_cli_replay(self):
        project = self.root / "project"
        project.mkdir()
        (project / "empty.py").touch()
        args = {"path": "empty.py", "version": "new", "old": "", "new": "abc"}
        tools = [{"id": "1", "function": {"name": "apply_patch", "arguments": json.dumps(args)}}]
        replay = self.root / "responses.json"
        replay.write_text(
            json.dumps(
                [
                    {
                        "choices": [
                            {"message": {"tool_calls": tools}, "finish_reason": "tool_calls"}
                        ],
                        "usage": {"completion_tokens": 2},
                    },
                    {
                        "choices": [{"message": {"content": "done"}, "finish_reason": "stop"}],
                        "usage": {"completion_tokens": 1},
                    },
                ]
            )
        )
        result = subprocess.check_output(
            [
                os.getenv("HARNESS_CLI", "target/release/amd-engine"),
                "agent",
                "run",
                "--json",
                "--workspace",
                project,
                "--mode",
                "isolated-edit",
                "--replay",
                replay,
                "fix",
            ],
            env=dict(os.environ, AMD_AGENT_HOME=str(self.root / "state")),
        )
        row = summarize([history(next(self.root.rglob("history.sqlite")))])
        self.assertEqual(row["outcomes"], {"version_conflict": 1})
        self.assertEqual(row["executed"], json.loads(result)["data"]["status"]["counters"]["tools"])
