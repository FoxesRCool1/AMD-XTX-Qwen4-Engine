"""Synthetic timing and report rejection cases, no model or hardware needed."""

import unittest

from kv_pairs import GOAL, assess, order
from kv_screen import selection


def fixture():
    rows = []
    for work in ("rf", "code"):
        a = [62, 60, 68, 65, 66]
        b = [59, 58, 60, 61, 59]
        for pair, (x, y) in enumerate(zip(a, b, strict=True), 1):
            for arm, t in ((280, x), (440, y)):
                rows.append(
                    {
                        "work": work,
                        "pair": pair,
                        "arm": arm,
                        "effective": arm,
                        "tokens": 500000,
                        "prefill": 499999,
                        "reuse": 0,
                        "ns": t * 10**9,
                        "valid": True,
                        "budget_ok": True,
                        "build": "fixture",
                        "fixed_config": "example",
                        "input": work,
                        "output": work + "-out",
                        "prefill_ns": t * 10**9 - 5000,
                    }
                )
    return rows


class TestPairing(unittest.TestCase):
    def test_strict_goal(self):
        rows = fixture()
        stats, success = assess(rows)
        self.assertTrue(success)
        rf = stats["rf"]
        self.assertEqual(
            (rf["under"], rf["wins"], rf["delta"], rf["b"] - rf["a"]),
            (3, 5, -4 * 10**9, -6 * 10**9),
        )
        for t in (GOAL, GOAL - 1):
            for row in rows:
                if row["work"] == "code" and row["arm"] == 440:
                    row["ns"] = t
            self.assertEqual(assess(rows)[1], t < GOAL)

    def test_reject(self):
        rows = fixture()
        for bad in (rows[:-1], rows + rows[:1]):
            with self.assertRaises(ValueError):
                assess(bad)
        for field, value in (
            ("reuse", 1),
            ("budget_ok", False),
            ("valid", False),
            ("effective", 280),
            ("tokens", 499999),
            ("prefill", 500000),
            ("ns", 0),
            ("ns", 1.5),
            ("output", "wrong"),
            ("build", "different"),
        ):
            altered = [r.copy() for r in rows]
            altered[1][field] = value
            with self.assertRaises(ValueError):
                assess(altered)

    def test_sequence(self):
        rows = fixture()
        with self.assertRaises(ValueError):
            assess(rows, ordered=True)
        rows.sort(
            key=lambda r: (
                r["pair"],
                r["work"] == "code",
                order(r["pair"], r["work"]).index(r["arm"]),
            )
        )
        self.assertTrue(assess(rows, ordered=True)[1])

    def test_partial_and_reversed_block(self):
        rows = fixture()
        rows.sort(
            key=lambda r: (
                r["pair"],
                r["work"] == "code",
                order(r["pair"], r["work"]).index(r["arm"]),
            )
        )
        for length in (2, 6, 10, 18):
            result, passed = assess(rows[:length], ordered=True, partial=True)
            self.assertIsNone(passed)
            self.assertIsNone(result["rf"]["favors_440"])
            with self.assertRaises(ValueError):
                assess(rows[: length - 1], ordered=True, partial=True)
            with self.assertRaises(ValueError):
                assess(rows[:length], ordered=True)
        other = []
        for i in range(0, len(rows), 2):
            for r in rows[i : i + 2][::-1]:
                other.append({**r, "pair": r["pair"] + 5})
        result, passed = assess(rows + other, count=10, ordered=True)
        self.assertTrue(passed)
        self.assertEqual(result["code"]["wins"], 10)
        other[:2] = other[:2][::-1]
        with self.assertRaises(ValueError):
            assess(rows + other, count=10, ordered=True)

    def test_baseline_requires_review_and_combined_evidence(self):
        def choose(n, passes, review, partial=False):
            m = {
                "run_ids": [
                    f"{i}-pinned{arm}" for i in range(n // 2) for arm in (280, 440)
                ]
            }
            screen = {
                "partial": partial,
                "workloads": {w: {"favors_440": passes} for w in ("rf", "code")},
            }
            return selection(m, [{}] * n, screen, operational=review)["effective_pages"]

        self.assertIsNone(choose(12, True, "PASS", True))
        self.assertIsNone(choose(20, True, None))
        self.assertIsNone(choose(20, False, "PASS"))
        self.assertEqual(choose(20, True, "REJECTED"), 280)
        self.assertEqual(choose(20, True, "PASS"), 440)
        self.assertEqual(choose(40, False, "PASS"), 280)
        self.assertEqual(choose(40, True, "PASS"), 440)

    def test_preflight_is_independent_of_sampled_peak(self):
        from kv_pairs import check_budget

        mib = 2**20
        info = {
            "total": 24576 * mib,
            "reserve": 3072 * mib,
            "uncertainty": 64 * mib,
            "room": 22000 * mib,
            "growth": 18000 * mib,
            "head": 864 * mib,
        }
        need = {
            "device": 18200 * mib,
            "bar": 56 * mib,
            "host": 500 * mib,
            "ram": 800 * mib,
        }
        plan = {
            "snapshot": {
                "device": {"index": 0, "free": 22000 * mib},
                "bar": {"index": 2, "free": 600 * mib},
                "host": {"index": 1, "free": 1000 * mib},
                "ram": 2048 * mib,
            },
            "buffers": {"device_keep": 256 * mib},
            "need": need,
        }
        line = f"sweep budget total={24576 * mib} used={2048 * mib} free={22000 * mib} reserve={3072 * mib} uncertainty={64 * mib} growth={18000 * mib} short=0"
        self.assertEqual(check_budget(info, plan, plan, line), 864 * mib)
        for key in ("total", "reserve", "uncertainty", "head", "growth", "room"):
            with self.assertRaises(ValueError):
                check_budget({**info, key: info[key] - 1}, plan, plan, line)
        for key in ("device", "bar", "host", "ram"):
            wrong = {**plan, "need": {**need, key: 60000 * mib}}
            with self.assertRaises(ValueError):
                check_budget(info, plan, wrong, line)
        for bad in ("", line + "\n" + line, line.replace("short=0", "short=1")):
            with self.assertRaises(ValueError):
                check_budget(info, plan, plan, bad)
