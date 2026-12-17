"""Mechanical handoff tests only. No benchmark tasks, outcomes or gold files."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from adapters import private as op
from adapters.overlap import collisions


class Handoff(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for key in op.FILES:
            (self.root / key).write_bytes(key.encode())
        self.allow = {
            "suite": "development",
            "count": 12,
            "isolated": True,
            "overlap": 0,
            "verifier": "separate",
            "resources_checked": True,
        }
        self.save()
        # Separate development-only checksum/transport harness. No evaluation claim.
        runner = self.root / "runner"
        runner.write_text("""#!/usr/bin/env python3
import sys,json
from pathlib import Path
d=Path("private")
if "--resume" not in sys.argv:
    (d/"interrupted").touch()
    sys.exit(2)
arm=dict(score=0,seconds=1,tokens=1,failed=0)
pairs=[dict(key=str(i),group=str(i//2),baseline=arm,candidate=arm,release=sys.argv[2]) for i in range(12)]
(d/"pairs.json").write_text(json.dumps(pairs))
""")
        runner.chmod(0o700)

    def save(self):
        (self.root / "allowlist").write_text(json.dumps(self.allow))

    def test_roundtrip(self):
        h = op.freeze(self.root)
        with self.assertRaises(subprocess.CalledProcessError):
            op.evaluate(self.root, h)
        with self.assertRaises(FileNotFoundError):
            op.publish(self.root, h)
        op.evaluate(self.root, h, resume=True)
        op.publish(self.root, h)
        result = op.read(self.root / "aggregate.json")
        self.assertEqual(result["count"], 12)
        self.assertNotIn("key", result)
        with self.assertRaises(FileExistsError):
            op.publish(self.root, h)

    def test_pair_mutation(self):
        h = op.freeze(self.root)
        op.evaluate(self.root, h, resume=True)
        path = self.root / "private/pairs.json"
        path.write_text(path.read_text() + " ")
        with self.assertRaises(ValueError):
            op.publish(self.root, h)

    def test_pair_bridge(self):
        from adapters.paired import paired

        self.allow["count"] = 10
        self.save()
        (self.root / "pool").write_text(
            json.dumps(
                [
                    {"key": str(i), "group": "g", "seed": 11, "candidate_first": bool(i % 2)}
                    for i in range(10)
                ]
            )
        )
        (self.root / "policy").write_text("{}")
        path = self.root / "grader"
        path.write_text("""#!/usr/bin/env python3
import sys,json
from pathlib import Path
a=sys.argv
record=dict(release=a[2],index=int(a[4]),system=a[6],seed=11,isolated=True,verified=True,
            metrics=dict(score=0,seconds=1,tokens=1,failed=0))
(Path(a[8])/"verified.json").write_text(json.dumps(record))
""")
        path.chmod(0o700)
        h = op.freeze(self.root)
        (self.root / "private").mkdir()
        paired(self.root, h)
        self.assertEqual(len(op.check_rows(self.root, self.allow, h)), 10)
        with self.assertRaises(FileExistsError):
            paired(self.root, h)
        with self.assertRaises(FileNotFoundError):
            op.publish(self.root, h)

    def test_bad_hash(self):
        h = op.freeze(self.root)
        (self.root / "binary").write_bytes(b"other")
        with self.assertRaises(ValueError):
            op.verify(self.root, h)

    def test_separation_required(self):
        self.allow["verifier"] = "shared"
        self.save()
        h = op.freeze(self.root)
        with self.assertRaises(ValueError):
            op.evaluate(self.root, h)

    def private_fixture(self):
        self.allow["suite"] = "live-rust"
        self.save()
        (self.root / "pool").write_text(
            json.dumps(
                [
                    {"key": str(i), "group": str(i // 2), "seed": 11, "candidate_first": bool(i % 2)}
                    for i in range(self.allow["count"])
                ]
            )
        )
        (self.root / "policy").write_text(
            json.dumps(
                {
                    "approved": True,
                    "baseline": "high",
                    "candidate_sha256": op.sha(self.root / "controller"),
                    "deployment_sha256": op.sha(self.root / "binary"),
                    "selection_sha256": op.sha(self.root / "pool"),
                }
            )
        )

    def test_private_resume(self):
        self.private_fixture()
        h = op.freeze(self.root)
        with self.assertRaisesRegex(ValueError, "no blind resume"):
            op.evaluate(self.root, h, True)

    def test_unapproved_candidate_blocked_before_custom_runner(self):
        self.private_fixture()
        (self.root / "controller").write_bytes(b"other")
        h = op.freeze(self.root)
        with self.assertRaisesRegex(ValueError, "approval"):
            op.evaluate(self.root, h)
        self.assertFalse((self.root / "private").exists())

    def test_frozen_group_assignment(self):
        self.private_fixture()
        h = op.freeze(self.root)
        work = self.root / "private"
        work.mkdir()
        arm = {"score": 0, "seconds": 1, "tokens": 1, "failed": 0}
        rows = [
            {"key": str(i), "group": str(i // 2), "release": h, "baseline": arm, "candidate": arm}
            for i in range(self.allow["count"])
        ]
        for field in ("key", "group"):
            changed = [*rows[:-1], {**rows[-1], field: "unselected"}]
            (work / "pairs.json").write_text(json.dumps(changed))
            with self.assertRaisesRegex(ValueError, "allocation"):
                op.check_rows(self.root, self.allow, h)

    def test_partial_rewards_and_malformed_metrics(self):
        x = {"score": 0.75, "seconds": 0.5, "tokens": 1, "failed": 0}
        op.check_arm(x, "harbor-5")
        with self.assertRaises(ValueError):
            op.check_arm(x, "live-rust")
        for fields in ({"seconds": float("nan")}, {"failed": 0.0}, {"tokens": True}, {"extra": "id"}):
            with self.assertRaises(ValueError):
                op.check_arm(dict(x, **fields), "harbor-5")

    def test_grouped_comparisons(self):
        pairs = [(str(i), 0, 1) for i in range(5)] + [("4", 1, 0), ("1", 0, 0), ("1", 1, 1)]
        stats = op.paired_stats(pairs)
        self.assertEqual(stats, op.paired_stats(pairs[::-1]))
        self.assertEqual([stats[k] for k in ("wins", "losses", "both", "neither")], [5, 1, 1, 1])
        self.assertEqual(stats["difference"], 0.5)
        self.assertIsNotNone(stats["interval"])
        self.assertIsNone(op.paired_stats(pairs[:4])["interval"])
        self.assertIsNone(op.paired_stats([(str(i), 1, 1) for i in range(6)])["interval"])
        decimal = op.paired_stats([("one", 0.625, 0.75)])
        self.assertNotIn("both", decimal)
        self.assertEqual(decimal["difference"], 0.125)

    def test_followup_gate_and_expiry(self):
        from unittest.mock import patch

        self.private_fixture()
        self.allow["suite"] = "followup-en"
        self.save()
        pool = [
            dict(
                t,
                consent=True,
                language="en",
                session=t["key"],
                reviewer="r",
                expires=100,
                reference_sha256="f" * 64,
            )
            for t in op.read(self.root / "pool")
        ]
        (self.root / "pool").write_text(json.dumps(pool))
        policy = op.read(self.root / "policy")
        policy["selection_sha256"] = op.sha(self.root / "pool")
        (self.root / "policy").write_text(json.dumps(policy))
        digest = op.freeze(self.root)
        with patch("time.time", return_value=100), self.assertRaisesRegex(ValueError, "consent"):
            op.verify(self.root, digest)
        arm = {
            "score": 1,
            "failed": 0,
            "seconds": 1,
            "tokens": 0,
            "visible_ms": 3,
            "correct_abstention": 0,
            "false_yes": 0,
            "skipped": 0,
            "unnecessary_tools": 0,
        }
        with self.assertRaises(ValueError):
            op.check_arm(dict(arm, skipped=1), self.allow["suite"])
        rows = [
            {"key": t["key"], "group": t["group"], "release": digest, "baseline": arm, "candidate": arm}
            for t in pool
        ]
        rows[0]["candidate"] = dict(arm, score=0, false_yes=1, visible_ms=20)
        work = self.root / "private"
        work.mkdir()
        op.create(work / "pairs.json", rows)
        op.create(work / "verified.json", {"release": digest, "pairs": op.sha(work / "pairs.json")})
        with patch("time.time", return_value=1):
            op.publish(self.root, digest)
        result = op.read(self.root / "aggregate.json")
        self.assertTrue(result["candidate"]["block_direct"])
        self.assertFalse(result["baseline"]["block_direct"])
        self.assertEqual(result["candidate"]["visible_ms"], {"p50": 3, "p95": 20})
        self.assertNotIn("session", json.dumps(result))

    def test_followup_consent_and_project_required(self):
        pair = {
            "key": "a",
            "group": "group",
            "seed": 11,
            "candidate_first": True,
            "session": "s",
            "language": "de",
            "consent": True,
            "expires": 9999999999,
            "reviewer": "r",
            "reference_sha256": "a" * 64,
        }
        for change in ({"language": "en"}, {"consent": False}, {"group": "other"}, {"reviewer": ""}):
            (self.root / "pool").write_text(json.dumps([pair, dict(pair, key="b", **change)]))
            with self.assertRaisesRegex(ValueError, "consent"):
                op.allocation(self.root, 2, "followup-de")

    def test_overlap(self):
        row = {"repo": "A/B", "commit_family": "abc", "statement": "One two three", "patch": "f G h"}
        result = collisions([row], [dict(row, repo="c/d")], {"c/d": "a/b"})
        self.assertEqual(result["repo"], 1)
        self.assertEqual(result["overlap"], 1)
