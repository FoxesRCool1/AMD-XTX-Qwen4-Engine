"""A short synthetic command stream, including the final partial chunk."""

import unittest

from kv_analysis import breakdown, category
from kv_trace import read_trace


def tail():
    lines = [
        "sweep begin pinned=true pages=280 hot=90112 total=287",
        "kv_window 0 287 2048 280 256 311951616 980418816",
    ]
    lines.extend(f"kv_region 0 {i} append_d2h 312256 2" for i in range(10))
    lines.extend(
        [
            "kv_submit 0 0 groups 220 3 1 64 10 0.0001 0.00001 0.0005 0.00001",
            "kv_phase 0 0 independent 120 1 1 1",
            "kv_phase 0 0 append_d2h 100 0 2 1",
            "pf_trace chunk t=12.0 end=12.3 pos=0 n=287 mtp=1",
            "kv_finish 287 index 302008320 200",
            "kv_finish 287 ring 3122560 500",
            "sweep handoff positions=287 ns=800",
        ]
    )
    return "\n".join(lines)


class TraceTest(unittest.TestCase):
    def test_partial(self):
        batches, copies, finish, _ = read_trace(tail(), 287, 280, "groups")
        self.assertEqual(len(batches), 1)
        self.assertEqual(copies[0]["append_d2h_regions"], 20)
        self.assertEqual(finish["ring"], (3122560, 500))
        self.assertEqual(batches[0]["phase"]["independent"], 120)

    def test_incomplete(self):
        for old, new in (
            ("312256 2", "312256 4"),
            ("312256 2", "312257 2"),
            ("980418816", "980418560"),
            ("220 3", "210 3"),
            ("220 3", "220 8193"),
            ("0.0005", "nan"),
            ("sweep handoff", "missing"),
            ("kv_submit", "missing"),
            ("kv_phase 0 0 independent", "kv_phase 0 0 append_d2h"),
            ("ring 3122560", "ring 3122000"),
        ):
            with self.subTest(old=old, new=new), self.assertRaises(ValueError):
                read_trace(tail().replace(old, new), 287, 280, "groups")

    def test_groups(self):
        rows = [
            {"category": category(k), "gpu_ns": 100}
            for k in ("moe_down", "moe_gate_up", "score", "history_h2d", "mixer")
        ]
        self.assertEqual(
            breakdown(rows, 520),
            {"MoE": 200, "index": 100, "KV": 100, "other": 100, "unattributed": 20},
        )
        with self.assertRaises(ValueError):
            breakdown(rows, 490)
