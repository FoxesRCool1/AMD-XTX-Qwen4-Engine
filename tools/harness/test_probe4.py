"""Offline gate tests. No generated row is admissible as GPU evidence."""

import copy
import itertools
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from probe4 import ARMS, SHARDS, digest, plan
from probe4_cases import ORDER, oracle, questions, verdict
from probe4_measure import NA
from probe4_report import TEXT, evaluate, rank, render


def fixture(p):
    meta = {
        "source": "synthetic",
        "shards": SHARDS,
        "plan": digest(p),
        "builds": {
            build: {
                k: digest([build, k]) for k in ("probe4", "crimson", "crimson-server")
            }
            for build in ("base", "candidate")
        },
    }
    yield {"kind": "manifest", "data": meta}
    key = digest(meta)
    memory = {"bytes": 1000, "buffers": 1, "driver": 5000}
    follow = {"steps": 8, "hash": "fixture", "cache": 131072, "rounds": [[1, 1]] * 4}

    tickets = itertools.count()

    def group(arm, order, case):
        shared = arm in ("shared", "during", "after", "shared_text")
        start = 600000000 if arm == "after" else 10
        answers = {"R": "A", "F": "B", "P": "A", "S": "B"}
        pairs = {
            k: ([2.0, 1.0] if v == "A" else [1.0, 2.0]) for k, v in answers.items()
        }
        lease = {
            "fork": 131072,
            "main": 131072,
            "split": 131150,
            "bytes": 145403904,
            "pages": 2,
            "copied": 502425600 if shared else 211617792,
            "rewinds": 3 if shared else 0,
            **{
                k + "_ns": 1
                for k in ("reserve", "enter", "common", "rewind", "freeze", "release")
            },
        }
        receipts = []
        for batch in order if arm == "serial" else [order]:
            rows = []
            for k in batch:
                answer = (
                    {"generated": 2, "finish": "stop", "answer": answers[k]}
                    if arm in TEXT
                    else {"generated": 0, "finish": "score", "scores": pairs[k]}
                )
                rows.append(dict(answer, head_ns=1, prefill_ns=1))
            receipts.append(
                {
                    "epoch": 42,
                    "ticket": next(tickets),
                    "labels": [32, 33],
                    "suffix": [128] * len(batch),
                    "render_ns": 10,
                    "worker_ns": 500,
                    "leases": [lease] * (1 if shared else len(batch)),
                    "rows": rows,
                    "peak": memory["bytes"] + 145403904,
                    "before": memory,
                    "after": memory,
                }
            )
        return {
            "elapsed_ns": 299999999,
            "start_ns": start,
            "release_ns": start + 299999998,
            "build_ns": 2,
            "hashes": p["cases"][case],
            "answers": answers,
            "scores": {} if arm in TEXT else pairs,
            "verdict": verdict(answers),
            "receipts": receipts,
        }

    for b, mode in itertools.product((1, 2), ARMS):
        common = {"block": b, "mode": mode, "manifest": key}
        enabled = mode == "shadow"
        yield dict(
            common,
            kind="worker",
            data={
                "depth": 131072,
                "ctx": 262144,
                "device": "7900 XTX",
                "epoch": 42,
                "shared": enabled,
                "raw_pair": enabled,
                "reference": follow,
                "anchor_ns": 1,
                "warm": memory,
                "environment": {
                    "clock": "high",
                    "pci": "0000:03:00.0",
                    "mem_info_vram_total": 25753026560,
                    "kernel": "fixture",
                },
                "driver": 1,
                **{k: p[k] for k in ("hot", "chunk", "mtp", "seqs", "format", "kv")},
            },
        )
        if enabled:
            for c, i in itertools.product(range(12), range(2)):
                yield dict(
                    common,
                    kind="reference",
                    data={
                        "case": c,
                        "repeat": i,
                        "group": group("reference", ORDER[i], c),
                        "follow": follow,
                    },
                )
        for row in p["rows"]:
            if (row["block"], row["mode"]) != (b, mode):
                continue
            tool = {
                "receipts": 1,
                "start_ns": 5,
                "continued_ns": 500000005,
                "end_ns": 510000000,
                "duration_ms": 510,
                "delay_ms": 500,
                "passed": True,
                "valid": True,
                "exit": 0,
                "snapshot": "ok",
                "artifact": "a",
            }
            yield dict(
                common,
                kind="group",
                data=dict(
                    row,
                    clock="high",
                    turn_start_ns=1,
                    next_main_ns=990000000,
                    end_ns=1000000000,
                    follow=follow,
                    rss_kib=1,
                    tool=tool if row["load"] == "check" else NA,
                    driver={
                        "samples": 100,
                        "gap_ns": 10,
                        "before": 5000,
                        "peak": 5000 + 209715199,
                        "after": 5000,
                    },
                    group=group(row["arm"], row["order"], row["case"])
                    if enabled
                    else NA,
                    peak_extra_bytes=209715199 if enabled else NA,
                    delta=0 if enabled and row["arm"] not in TEXT else NA,
                ),
            )
        yield dict(common, kind="release", data={"mem_info_vram_used": 1})


class Contract(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.p = plan()
        cls.events = list(fixture(cls.p))
        cls.i = next(
            i for i, e in enumerate(cls.events) if e["data"].get("id") == "1/during/0"
        )

    def assess(self, change=None, remove=False, add=False):
        rows = self.events.copy()
        if change:
            rows[self.i] = copy.deepcopy(rows[self.i])
            change(rows[self.i]["data"])
        if remove:
            rows.pop(self.i)
        if add:
            rows.append(rows[self.i])
        with patch("probe4_stats.paired", return_value=None):
            return evaluate(self.p, rows)

    def test_complete_plan_and_no_hardware_claim(self):
        report = self.assess()
        self.assertEqual(report["errors"], {})
        self.assertEqual(report["status"], "passed")
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "report"
            render(report, out)
            self.assertIn("Synthetic validation only", (out / "index.html").read_text())
            self.assertNotIn("7900 XTX", (out / "summary.md").read_text())
            with self.assertRaises(FileExistsError):
                render(report, out)

    def test_forged_hardware_and_duplicate(self):
        rows = self.events.copy()
        rows[0] = copy.deepcopy(rows[0])
        rows[0]["data"]["source"] = "local-xtx"
        report = evaluate(self.p, rows)
        self.assertEqual(report["source"], "synthetic")
        self.assertIn("file", report["errors"])
        self.assertEqual(self.assess(add=True)["cells"]["1/during"]["status"], "open")

    def test_strict_limits(self):
        def memory(r):
            r["driver"]["peak"] += 1
            r["peak_extra_bytes"] += 1

        for change in (memory, lambda r: r["group"].update(elapsed_ns=300000000)):
            self.assertEqual(self.assess(change)["status"], "missed")
        self.assertEqual(rank(list(range(1, 101)), 99), 99)
        rows = copy.deepcopy(self.events)
        for event in rows:
            if (
                event["kind"] == "worker"
                and event["mode"] == "shadow"
                and event["block"] == 1
            ):
                event["data"]["warm"] = dict(event["data"]["warm"], driver=5001)
        self.assertIn("1/during/0", evaluate(self.p, rows)["errors"])

    def test_assignment(self):
        for r in (self.assess(remove=True), self.assess(add=True)):
            self.assertTrue(r["errors"])
        for change in (
            lambda r: r.update(warmup=True),
            lambda r: r.update(seed=0),
            lambda r: r["group"].update(release_ns=500000000),
            lambda r: r["group"]["receipts"][0]["rows"].pop(),
            lambda r: r["group"]["receipts"][0]["rows"].reverse(),
            lambda r: r["group"]["receipts"][0].update(labels=[32, 32]),
            lambda r: r["group"]["receipts"][0]["rows"][0].update(
                scores=[float("nan"), 1]
            ),
            lambda r: r["group"]["receipts"][0]["leases"][0].update(main=131071),
            lambda r: r.update(follow={}),
            lambda r: r["tool"].update(receipts=2),
            lambda r: r["driver"].update(peak=300000000),
        ):
            self.assertIn("1/during/0", self.assess(change)["errors"])

    def test_profile(self):
        for field, value in (
            ("ctx", 131072),
            ("device", "other"),
            ("hot", 100),
            ("raw_pair", True),
        ):
            rows = self.events.copy()
            rows[1] = copy.deepcopy(rows[1])
            rows[1]["data"][field] = value
            self.assertIn("1/base", evaluate(self.p, rows)["errors"])

    def test_semantics(self):
        self.assertEqual(len(set(ORDER)), 24)
        for i in range(12):
            q = questions(i, 29)
            self.assertEqual(len(set(q.values())), 4)
            outcomes = {k: oracle(v) for k, v in q.items()}
            self.assertTrue(all(verdict(outcomes).values()))
            self.assertIsNone(verdict(dict(outcomes, S="X")))
            self.assertFalse(verdict(dict(outcomes, S=outcomes["R"]))["order"])


if __name__ == "__main__":
    unittest.main()
