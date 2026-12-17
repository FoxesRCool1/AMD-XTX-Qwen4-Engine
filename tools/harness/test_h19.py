"""H19 turn timing and snapshot write regression tests."""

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
import h19
import h19_report as report
from session_state import read_object, saved


class RoundBudget(unittest.TestCase):
    def test_replay(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "case"
            cli = os.getenv("HARNESS_CLI", "target/release/crimson")
            history = h19.cell(cli, root, 100, 4000, host=True, repeats=2)
            records = [
                json.loads(s) for s in (root / "turns.jsonl").read_text().splitlines()
            ]
            with self.subTest("bytes"):
                self.assertLess(records[-1]["object_bytes"], 32768)
            rows = h19.timelines(history)
            self.assertEqual(len(rows), 5)
            self.assertEqual([r["round"] for r in rows], [0, 0, 1, 0, 1])
            for i, row in enumerate(rows):
                parts = row["ms"]
                self.assertTrue(all(v >= 0 for v in parts.values()))
                self.assertAlmostEqual(
                    sum(parts.values()), row["wall_ms"], delta=row["wall_ms"] * 0.02
                )
                self.assertGreater(parts["store"], 0)
                self.assertGreater(parts["template_tokenize"], 0)
                self.assertEqual(parts["check_copy"] > 0, i in [1, 3])
                self.assertEqual(parts["tool"] > 0, i in [1, 3])
                for name in ["queue", "prefill", "decode"]:
                    self.assertEqual(parts[name], 0)

    def test_schedule(self):
        arms = ["timed", "after"]
        first, second = [list(h19.schedule(arms, i)) for i in range(2)]
        self.assertEqual(len(first), 9)
        self.assertEqual(len({(d, n) for d, n, _ in first}), 9)
        for i, ((d, n, a), (depth, count, b)) in enumerate(
            zip(first, second, strict=True)
        ):
            self.assertEqual((d, n), (depth, count))
            self.assertEqual([a, b], arms[:: 1 if i % 2 == 0 else -1])

    def test_bad_clocks(self):
        ms = dict.fromkeys(report.PARTS, 0)
        row = {"wall_ms": 10, "server_timed": False, "ms": ms}
        ms["transport"] = 10
        self.assertEqual(report.timing(json.dumps(row)), row)
        self.assertIsNone(report.breakdown([row])["split_pct"])
        measured = dict(row, server_timed=True, ms={**ms, "transport": 2, "decode": 8})
        summary = report.breakdown([measured, row])
        self.assertEqual(summary["server_timed"], 1)
        self.assertEqual(summary["unsplit_ms"], 10)
        self.assertEqual(summary["split_pct"]["decode"], 80)
        for transport, decode in [(11, -1), (9, 1), (8, 0), (float("nan"), 0)]:
            ms.update(transport=transport, decode=decode)
            with self.assertRaisesRegex(ValueError, "invalid timeline"):
                report.timing(json.dumps(row))

    def test_parts_and_collection(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "case"
            cli = os.getenv("HARNESS_CLI", "target/release/crimson")
            history = h19.cell(cli, root, 100, 32000, host=True, repeats=2)

            def command(*args, ok=True):
                proc = subprocess.run(
                    [cli, "agent", *args, "--json", "--workspace", root / "project"],
                    capture_output=True,
                    check=False,
                    env=dict(os.environ, AMD_AGENT_HOME=str(root / "state")),
                )
                self.assertEqual(proc.returncode == 0, ok, proc.stderr)
                if ok:
                    return json.loads(proc.stdout)["data"]

            with closing(sqlite3.connect(history)) as db:
                rows = db.execute(
                    "select seq,state from events where kind='turn' order by seq"
                ).fetchall()
                self.assertEqual(db.execute("pragma user_version").fetchone()[0], 7)
                roots = [read_object(history, db, key) for _, key in rows]
            self.assertEqual(len({r["parts"]["tree"] for r in roots}), 1)
            self.assertEqual(len({r["parts"]["task"] for r in roots}), 1)
            state = saved(history, rows[-1][1])
            self.assertEqual(len(state["tree"]), 100)
            self.assertEqual(command("recall")["messages"], state["messages"])
            command("gc", "--apply", "--keep", "1")
            self.assertEqual(command("recall")["messages"], state["messages"])
            command("restore", str(rows[-1][0]))
            # A retired root can still own the head of the retained message chain.
            damaged = roots[0]["parts"]["messages"]

            def replace(data):
                with closing(sqlite3.connect(history)) as db:
                    old, = db.execute("select body from state_objects where key=?", (damaged,)).fetchone()
                    db.execute("update state_objects set body=? where key=?", (data, damaged))
                    db.commit()
                    return old

            original = replace(b"[]")
            command("recall", ok=False)
            command("gc", "--apply", ok=False)
            with self.assertRaisesRegex(ValueError, "hash mismatch"):
                saved(history, rows[-1][1])
            replace(original)
            self.assertEqual(command("recall")["messages"], state["messages"])

    def test_timing_reader(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "case"
            cli = os.getenv("HARNESS_CLI", "target/release/crimson")
            history = h19.cell(cli, root, 100, 4000, host=True)
            records = [
                json.loads(line)
                for line in (root / "turns.jsonl").read_text().splitlines()
            ]
            result = report.measure(history, records, False)
            self.assertEqual(result["rounds"], 10)
            # Ignoring packed payloads would spuriously improve the write ratio.
            changed = [*records[:-1], dict(records[-1], object_bytes=0)]
            with self.assertRaisesRegex(ValueError, "object growth mismatch"):
                report.measure(history, changed, False)
            # Override clock-dependent fields to exercise both exact boundaries.
            sample = dict(
                result,
                max_error_pct=2.0,
                non_model_pct=10.0,
                failed_turns=0,
                written_bytes=2 * result["new_bytes"],
            )
            self.assertEqual(report.compare(sample, sample, 4000), [])
            changed = dict(
                sample,
                usage="changed",
                non_model_pct=10.01,
                max_error_pct=2.1,
                written_bytes=sample["written_bytes"] + 1,
            )
            self.assertCountEqual(
                report.compare(sample, changed, 4000),
                ["timeline", "usage", "non_model", "bytes"],
            )
            with closing(sqlite3.connect(history)) as db:
                db.execute(
                    "delete from round_timings where seq=(select min(seq) from round_timings)"
                )
                db.commit()
            with self.assertRaisesRegex(ValueError, "missing or unexpected"):
                report.measure(history, records, False)
