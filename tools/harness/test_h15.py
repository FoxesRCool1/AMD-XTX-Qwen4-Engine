"""Offline checks for the paired decision rule and frozen task sets."""

import json
import os
import sqlite3
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent))
import cohort
import cohort_evidence
import cohort_speed
import cohort_tasks
import cohort_trial
import gate
import gate_speed


class Gate(unittest.TestCase):
    def test_exact_sign(self):
        self.assertEqual(gate.sign(0, 0), 1)
        self.assertEqual(gate.sign(0, 2), 0.5)
        self.assertEqual(gate.sign(6, 0), 0.03125)
        self.assertEqual(gate.sign(1, 3), 0.625)

    def test_timing(self):
        baseline = [100] * 5
        band = gate.noise([baseline, [101] * 5, [99] * 5, baseline])
        self.assertFalse(gate.timing(baseline, [99, 101, 100, 99, 100], band)["flag"])
        self.assertFalse(gate.timing(baseline, [50, 50, 100, 100, 100], band)["flag"])
        self.assertTrue(gate.timing(baseline, [80, 80, 80, 120, 120], band)["flag"])
        self.assertTrue(gate.timing(baseline, [120] * 5, band, latency=True)["flag"])
        self.assertFalse(gate.timing(baseline, [120] * 5, band)["flag"])
        with self.assertRaises(ValueError):
            gate.timing(baseline, [100] * 4, band)

    def test_paired_band_uses_second_largest_of_thirty(self):
        import math

        # Six ratios for seed 5 include 16, 8, 4 and three smaller
        # values. The other four seeds are constant across all runs.
        runs = [[5, 50, 500, 5000, v] for v in (1, 2, 4, 16)]
        self.assertAlmostEqual(gate.noise(runs), math.log(8))
        with self.assertRaises(ValueError):
            gate.noise(runs[:3])
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "one"
            path.write_bytes(b"same observation")
            copy = Path(tmp) / "two"
            copy.write_bytes(path.read_bytes())
            with self.assertRaisesRegex(ValueError, "reused"):
                gate_speed.distinct([path, copy])


class Pairs(unittest.TestCase):
    def setUp(self):
        self.row = {
            "key": "task",
            "group": "repo",
            "mode": "pipe",
            "seed": 11,
            "resolved": True,
            "valid": True,
            "complete": False,
            "rounds": 5,
            "tools": 4,
            "failed": 1,
            "generated": 20,
            "fresh": 100,
            "wall_s": 1.1,
        }

    def test_exact_and_fault(self):
        row = self.row
        same = gate.agents([(row, dict(row, wall_s=2))])
        self.assertEqual(same["changed"], [])
        self.assertFalse(same["flag"])
        self.assertIsNone(same["mean_change_95"]["fresh"])
        changed = gate.agents([(row, dict(row, failed=2, wall_s=2))])
        self.assertTrue(changed["flag"])
        self.assertEqual(changed["totals"]["complete"], [0, 0])
        self.assertEqual(changed["totals"]["resolved"], [1, 1])
        self.assertEqual(changed["changed"][0]["fields"], ["failed"])
        self.assertFalse(gate.agents([(row, dict(row, failed=2, tools=8))])["flag"])

    def test_paired_clusters_and_unresolved_trials(self):
        pairs = []
        for i in range(8):
            row = dict(self.row, key=str(i), group="a" if i < 6 else "b")
            pairs.append((row, dict(row, resolved=i >= 6, rounds=7 if i >= 6 else 3)))
        result = gate.agents(pairs)
        self.assertEqual(result["mean_change_95"]["rounds"], [-2, 2])
        self.assertEqual(result["mean_change_95"]["resolved"], [-1, 0])
        self.assertEqual(result["totals"]["rounds"], [40, 32])
        self.assertEqual(result["losses"], 6)
        self.assertTrue(result["flag"])

    def test_bad_pairs(self):
        r = self.row
        for changes in [
            {"key": "other"},
            {"mode": "local"},
            {"seed": 47},
            {"resolved": 1},
            {"failed": 5},
            {"wall_s": float("nan")},
        ]:
            with self.assertRaises(ValueError):
                gate.agents([(r, dict(r, **changes))])
        for invalid in [[], [(r, r)] * 2]:
            with self.assertRaises(ValueError):
                gate.agents(invalid)

    def test_exact_gate_and_blind_fault_detection(self):
        a = dict(
            self.row,
            injected=0,
            calls_by_tool={"terminal": 4},
            failures_by_tool={"terminal": 1},
            prompts="same",
        )
        b = dict(a, wall_s=2)
        fault = dict(b, injected=1, failed=2, failures_by_tool={"terminal": 2})

        def flagged(after, control, exact=True):
            rows = {}
            for mode in ("local", "pipe"):
                rows["task", mode, "before"] = dict(a, mode=mode)
                rows["task", mode, "after"] = dict(after, mode=mode)
            rows["task", "pipe", "fault"] = control
            return cohort.comparisons(rows, "quick", ["task"], exact, True)[1]

        self.assertFalse(flagged(b, fault))
        self.assertTrue(flagged(dict(b, prompts="different"), fault))
        self.assertFalse(flagged(dict(b, prompts="different"), fault, exact=False))
        self.assertTrue(
            flagged(dict(b, valid=False, resolved=False), fault, exact=False)
        )
        # The injected label alone cannot satisfy the control, and a
        # spontaneous increase in errors cannot stand in for injection.
        self.assertTrue(flagged(b, dict(b, injected=1)))
        self.assertTrue(flagged(b, dict(fault, injected=0)))


class Cohorts(unittest.TestCase):
    def test_order_and_negative_controls(self):
        tasks = [
            cohort_tasks.Task(str(i), "group", "show", "image", "pin") for i in range(4)
        ]
        blocks = [
            list(cohort_tasks.schedule("quick", tasks, rep, True)) for rep in range(5)
        ]
        self.assertEqual([len(x) for x in blocks], [20] * 5)
        for i, block in enumerate(blocks):
            for j, t in enumerate(tasks):
                for offset, mode in enumerate(("local", "pipe")):
                    order = [arm for key, m, arm in block if key == t.key and mode == m]
                    expected = ["before", "after"] + ["fault"] * offset
                    self.assertEqual(
                        order, expected[::-1] if (i + j + offset) % 2 else expected
                    )
        for tier, modes in cohort_tasks.TIERS.items():
            jobs = list(cohort_tasks.schedule(tier, tasks, 0, False))
            self.assertEqual(len(jobs), len(tasks) * len(modes) * 2)
            self.assertEqual({j[1] for j in jobs}, set(modes))
            self.assertEqual({j[2] for j in jobs}, {"before", "after"})

    def test_training_only(self):
        with patch.object(cohort_tasks.q, "load") as reader:
            reader.return_value = {"tasks": [{"split": "train", "group": "other"}] * 20}
            with patch.object(cohort_tasks.q, "digest", return_value=cohort_tasks.PLAN):
                reader.side_effect = [reader.return_value, cohort_tasks.PLAN]
                with self.assertRaisesRegex(ValueError, "repositories"):
                    cohort_tasks.training()

    def test_speed_orders(self):
        jobs = list(cohort_speed.schedule())
        self.assertEqual(len(jobs), 19)
        self.assertEqual(sum(fault for _, fault in jobs), 5)
        self.assertEqual(len({n for n, _ in jobs}), 19)
        for i in range(5):
            arm = [n.split("-")[1] for n, _ in jobs[4 + 3 * i : 7 + 3 * i]]
            self.assertEqual(arm, ["a", "b", "fault"][:: -1 if i % 2 else 1])

    def test_output_mismatch(self):
        base = {"engine": {"spec_depth": 2}, "context": 131072}
        row = {
            "prompt": "copy",
            "seed": 1,
            "text_hash": "x",
            "predicted_n": 512,
            "finish_reason": "length",
            "draft_n": 1,
            "draft_n_accepted": 1,
            "draft_n_short_miss": 0,
            "timings": {"rounds": 500},
        }
        a = base, [row]
        with self.assertRaisesRegex(ValueError, "unmatched"):
            gate_speed.parity(a, (base, [dict(row, text_hash="y")]))
        fault = dict(base, engine=gate_speed.FAULT)
        b = fault, [dict(row, text_hash="y")]
        with self.assertRaisesRegex(ValueError, "configuration"):
            gate_speed.parity(a, b)
        self.assertEqual(gate_speed.parity(a, b, True), [["copy", 1, ["text_hash"]]])
        with self.assertRaisesRegex(ValueError, "configuration"):
            gate_speed.parity(a, (dict(fault, context=65536), b[1]), True)

    def test_clock_scope(self):
        raw = "duration_ms = 24\nRan 1 test in 0.001s\n==== 2 passed in 1.242s ====\n"
        self.assertEqual(
            cohort_trial.visible("terminal", {"command": "python -m unittest"}, raw),
            "duration_ms = 24\nRan 1 test\n2 passed\n",
        )
        self.assertEqual(
            cohort_trial.visible("terminal", {"command": "cat test.py"}, raw), raw
        )
        self.assertEqual(cohort_trial.visible("read", {"path": "tests.py"}, raw), raw)

    def test_real_task_pipe_injection(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            frames = []
            for i in range(6):
                call = {
                    "id": str(i),
                    "function": {
                        "name": "read",
                        "arguments": json.dumps({"path": str(i)}),
                    },
                }
                frames.append(
                    {
                        "choices": [
                            {
                                "message": {"tool_calls": [call]},
                                "finish_reason": "tool_calls",
                            }
                        ],
                        "usage": {"completion_tokens": 2},
                    }
                )
            frames.append(
                {
                    "choices": [
                        {"message": {"content": "done"}, "finish_reason": "stop"}
                    ],
                    "usage": {"completion_tokens": 1},
                }
            )
            replay = root / "responses.json"
            replay.write_text(json.dumps(frames))
            cli = os.getenv("HARNESS_CLI", "target/release/amd-engine")
            limits = cohort_tasks.matrix.LIMITS["tokens"]
            with patch.object(
                cohort_trial.q.gym, "tool", return_value=(0, "ok")
            ) as execute:
                status = cohort_trial.invoke(
                    root, cli, "solve", limits, execute, True, ["--replay", replay]
                )
            self.assertEqual(status, 0, (root / "stderr").read_text())
            self.assertEqual(execute.call_count, 4)
            self.assertEqual(
                [r[1] for r in cohort_trial.q.load(root / "pipe.json")],
                [0, 0, 86, 0, 0, 86],
            )

    def test_grades_are_bound_and_complete(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp)
            rows = {("task", "pipe", "before"): (dest, {}, "digest")}
            grade = {"trial": "digest", "verdict": {"resolved": False, "valid": True}}
            for invalid in [[], [grade, grade], [dict(grade, trial="changed")]]:
                cohort_trial.q.write(dest / "grades.json", invalid)
                with self.assertRaises(ValueError):
                    cohort_evidence.graded(dest, rows)


class Evidence(unittest.TestCase):
    def test_interrupted_usage_and_pipe_audit(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp)
            q = cohort_trial.q
            task = cohort_tasks.Task("key", "repo", "solve", "image", "pin")
            state = {
                "task": task.prompt,
                "tree": {},
                "counters": {
                    "calls": 2,
                    "tools": 1,
                    "reused": 0,
                    "prefill": 11,
                    "generated": 7,
                },
                "messages": [{"role": "assistant", "content": "look"}],
            }
            head = q.digest(state)
            store = dest / "state"
            q.write(
                store / "objects" / head, json.dumps(state, sort_keys=True).encode()
            )
            call = {"id": "a", "tool": "read", "args": {"path": "f.py"}}
            q.write(dest / "pipe.json", [[call, 1, "missing"]])
            q.write(dest / "submission", b"")
            events = [
                ("user", {"instruction": task.prompt}),
                ("request", {"request_id": 1, "prompt": "one"}),
                (
                    "reply",
                    {
                        "request_id": 1,
                        "usage": {
                            "prompt_tokens": 11,
                            "prompt_tokens_details": {"cached_tokens": 0},
                            "completion_tokens": 7,
                        },
                    },
                ),
                ("tool_start", {"name": "read", "id": "a", "input_hash": "read-f"}),
                (
                    "tool_end",
                    {"id": "a", "output": {"id": "a", "exit": 1, "output": "missing"}},
                ),
                ("round", {}),
                ("request", {"request_id": 2, "prompt": "two"}),
                ("interrupted", {"error": "deadline exceeded"}),
            ]
            with closing(sqlite3.connect(store / "history.sqlite")) as db:
                db.execute("create table events(seq, kind, data, state, branch)")
                db.executemany(
                    "insert into events values (?,?,?,?, 'main')",
                    [(i, k, json.dumps(d), head) for i, (k, d) in enumerate(events)],
                )
                db.commit()

            def trace():
                return cohort_evidence.trace(
                    dest, task, "pipe", "before", cohort_tasks.matrix.LIMITS["tokens"]
                )

            result = trace()
            self.assertFalse(result["complete"])
            self.assertEqual(
                (result["rounds"], result["failed"], result["missing_usage"]), (2, 1, 1)
            )
            self.assertEqual((result["generated"], result["fresh"]), (7, 11))
            q.write(dest / "pipe.json", [[call, 0, "ok"]])
            with self.assertRaisesRegex(ValueError, "evidence mismatch"):
                trace()
