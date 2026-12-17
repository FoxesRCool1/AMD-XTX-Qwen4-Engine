"""Offline regression tests for development-only H12 accounting."""

import json
import sqlite3
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent))
import h12_matrix as matrix
import h12_report as report
import quality as q


class Matrix(unittest.TestCase):
    def setUp(self):
        self.cases = [
            (s, str(i), "visible", "hidden", "gold")
            for i, s in enumerate(("one", "two", "one", "two"))
        ]

    def test_profile_accounting(self):
        profile = {"adapter": "engine", "model_hash": "one", "schema_delta": 32}
        read = matrix.trials.profile_rows
        one = ("request", {"evaluation": profile}, 1)
        old = ("request", {}, 2)
        assert read([old]) == {}
        self.assertEqual(read([one, one])["request_profiles"], [profile] * 2)
        with self.assertRaises(ValueError):
            read([one, old])
        with self.assertRaises(ValueError):
            read([one, ("request", {"evaluation": dict(profile, model_hash="two")}, 2)])

    def test_schedule(self):
        for mode, arms in matrix.ARMS.items():
            jobs = list(matrix.jobs(mode, self.cases))
            self.assertEqual(len(jobs), 2 * len(arms) * len(self.cases))
            self.assertEqual(len(set(jobs)), len(jobs))
            self.assertEqual({prompt for *_, prompt in jobs}, {"visible"})
            for _, key, *_ in self.cases:
                time, tokens = [
                    [a for b, k, a, _ in jobs if k == key and b == budget]
                    for budget in matrix.LIMITS
                ]
                self.assertEqual(time, tokens[::-1])

    def test_failures_remain_paired(self):
        rows = [
            {
                "key": key,
                "arm": arm,
                "seconds": 2,
                "passed": True,
                "stop": "complete",
                "generated": 12,
                "fresh": 89,
                "tools": 1,
                "calls": 2,
                "rereads": 0,
                "visible_ms": [4],
                "vram_bytes": 100,
                "rss_kib": 2,
            }
            for arms in matrix.ARMS.values()
            for arm in arms
            for _, key, *_ in self.cases
        ]
        for row in rows:
            if row["arm"] == "D":
                if row["key"] == "0":
                    row.update(stop="interrupted", generated=None)
                if row["key"] == "1":
                    row.update(seconds=31)
                if row["key"] == "2":
                    row.update(passed=False)
        stats = report.compare(rows, self.cases, 30)
        native = stats["arms"]["D"]
        self.assertEqual(
            (native["passed"], native["solved"], native["attempts"]), (3, 1, 4)
        )
        self.assertEqual(native["capped_mean_seconds"], 23)
        self.assertIsNone(native["generated"])
        self.assertEqual(stats["paired"]["D vs C"]["losses"], 3)
        self.assertIsNone(stats["paired"]["D vs C"]["interval"])
        for bad in (rows[:-1], [*rows, rows[0]], [*rows[1:], dict(rows[0], passed=1)]):
            with self.assertRaises(ValueError):
                report.compare(bad, self.cases, 30)

    def test_no_grade_until_every_record_verified(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        for mode in matrix.ARMS:
            for budget, key, arm, _ in matrix.jobs(mode, self.cases):
                dest = root / mode / budget / key / arm
                q.write(
                    dest / "record.json",
                    {
                        "budget": budget,
                        "key": key,
                        "arm": arm,
                        "generated": 1,
                        "clock": "high",
                    },
                )
                q.write(dest / "solution.py", b"code")
                q.write(dest / "checkpoint.json", q.checkpoint(dest))
        with patch.object(q, "grade", return_value=False) as grade:
            (dest / "solution.py").write_bytes(b"changed")
            with self.assertRaises(ValueError):
                matrix.grade(root, self.cases)
            grade.assert_not_called()
            (dest / "solution.py").write_bytes(b"code")
            matrix.grade(root, self.cases)
            self.assertEqual(grade.call_count, 56)
            self.assertEqual(len(json.loads((root / "grades.json").read_bytes())), 56)

    def test_percentiles_are_nearest_rank(self):
        self.assertEqual(
            report.percentiles(range(1, 21)), {"n": 20, "p50": 10, "p95": 19}
        )
        self.assertIsNone(report.percentiles([])["p50"])

    def test_only_current_main_evidence_counts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            code = b"x = 1"
            q.write(root / "solution.py", code)
            obj = root / "state" / "objects"
            obj.mkdir(parents=True)
            check = {
                "branch": "main",
                "snapshot": "current",
                "scope": "python",
                "valid": True,
                "passed": True,
            }
            state = {
                "tree": {"solution.py": q.sha(code), "test_solution.py": q.sha(b"")},
                "tests": [
                    dict(check, passed=False),
                    dict(check, snapshot="old"),
                    dict(check, branch="other"),
                    dict(check, scope="node"),
                    dict(check, valid=False),
                ],
            }
            data = json.dumps(state).encode()
            head = q.sha(data)
            q.write(obj / head, data)
            with closing(sqlite3.connect(obj.parent / "history.sqlite")) as db:
                db.execute("create table events (seq,branch,state,data,kind)")
                db.execute(
                    "insert into events values (-1,'main',null,?,'tool_start')",
                    ('{"id":"a","name":"apply_patch"}',),
                )
                db.execute(
                    "insert into events values (0,'main',null,?,'tool_end')",
                    ('{"id":"a","output":{"error":"old must match exactly once"}}',),
                )
                db.execute(
                    "insert into events values (1,'main',?,?,'turn')",
                    (head, '{"snapshot_id":"current"}'),
                )
                db.execute(
                    "insert into events values (2,'other','ignored','{}','turn')"
                )
                db.commit()
            self.assertEqual(
                report.local_evidence(root),
                {
                    "test_file": False,
                    "checked": True,
                    "green": False,
                    "patches": {"match": 1},
                },
            )
            (root / "solution.py").write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "submission"):
                report.local_evidence(root)
            (obj / head).write_bytes(b"{}")
            with self.assertRaisesRegex(ValueError, "hash"):
                report.local_evidence(root)
