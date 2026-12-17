"""Mechanical checks for train-only seed expansion. No benchmark inputs."""

import copy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from audit import expected_grid
from common import digest, write
from plan import read, replication_blocks
from replicate import freeze, merge
from train import matrix


class Replication(unittest.TestCase):
    def setUp(self):
        tasks = [
            {"id": str(i), "group": g, "split": s}
            for i, (g, s) in enumerate(
                [
                    ("a", "train"),
                    ("a", "train"),
                    ("b", "train"),
                    ("c", "calibration"),
                    ("d", "validation"),
                ]
            )
        ]
        self.base = {
            "suite": "swe-gym-lite",
            "tasks": tasks,
            "seeds": [11, 29],
            "arms": ["off", "low", "high"],
            "cfg": {"limits": {"seconds": 180}},
        }
        self.base["jobs"] = [{"id": i, "arm": a, "seed": s} for i, a, s in sorted(expected_grid(self.base))]
        self.extra = replication_blocks(self.base, 47)
        self.merged = dict(
            self.base,
            replication=digest(self.extra),
            seeds=[11, 29, 47],
            jobs=self.base["jobs"] + self.extra["jobs"],
        )

    def test_selection(self):
        self.assertEqual(self.extra, replication_blocks(self.base, 47))
        self.assertEqual([t["id"] for t in self.extra["tasks"]], ["0", "2"])
        grid = expected_grid(self.merged)
        self.assertEqual(
            grid - expected_grid(self.base),
            {(i, a, 47) for i in ("0", "2") for a in self.base["arms"]},
        )
        self.assertEqual(len({j["run"] for j in self.extra["jobs"]}), 6)

    def test_reject_duplicate_and_nested(self):
        for seed in (11, 29, -1, 2**32, False):
            with self.assertRaises(ValueError):
                replication_blocks(self.base, seed)
        for plan in (self.extra, self.merged):
            with self.assertRaises(ValueError):
                replication_blocks(plan, 53)

    def test_reject_modified_blocks(self):
        for key, value in (("id", "4"), ("arm", "xhigh"), ("seed", 11)):
            bad = copy.deepcopy(self.merged)
            bad["jobs"][-1][key] = value
            with self.assertRaises(ValueError):
                expected_grid(bad)
        for jobs in (self.merged["jobs"][:-1], list(reversed(self.merged["jobs"]))):
            with self.assertRaises(ValueError):
                expected_grid(dict(self.merged, jobs=jobs))

    def test_only_selected_tasks_get_third_observation(self):
        labels = {
            (i, a, s): {"success": s == 47 or s == 11, "seconds": s} for i, a, s in expected_grid(self.merged)
        }
        quality, seconds = matrix(self.merged, labels)
        self.assertEqual(quality[:, 0].tolist(), [2 / 3, 0.5, 2 / 3, 0.5, 0.5])
        self.assertEqual(seconds[:, 0].tolist(), [29, 20, 29, 20, 20])

    def test_reject_standalone_holdout(self):
        for split in ("validation", "calibration"):
            changed = copy.deepcopy(self.extra)
            changed["tasks"][0]["split"] = split
            with self.assertRaises(ValueError):
                expected_grid(changed)

    def test_merge_requires_complete_matching_replication(self):
        with tempfile.TemporaryDirectory() as root, patch("replicate.audit") as audit:
            pilot, source, out = (Path(root) / name for name in ("pilot", "extra", "joined"))
            write(pilot / "plan.json", self.base)
            write(pilot / "lock.json", digest(self.base))
            write(pilot / "images.json", {t["id"]: {"image": "test"} for t in self.base["tasks"]})
            controls = [{"valid": True, "resolved": False}, {"valid": True, "resolved": True}]
            for task in self.extra["tasks"]:
                write(pilot / "controls" / (task["id"] + ".json"), controls)
            freeze(pilot, source, 47)
            self.assertEqual(read(source), self.extra)
            for job in self.extra["jobs"]:
                write(source / "jobs" / job["run"] / "after.json", {})
            write(source / "controls/0.json", controls[::-1])
            with self.assertRaisesRegex(ValueError, "controls changed"):
                merge(pilot, source, out)
            self.assertFalse(out.exists())
            write(source / "controls/0.json", controls)
            merge(pilot, source, out)
            audit.assert_any_call(source, require_all=True)
            self.assertEqual(read(out), self.merged)
            self.assertEqual(read(pilot), self.base)
            self.assertEqual(len(list((out / "jobs").iterdir())), 6)
            with self.assertRaises(FileExistsError):
                merge(pilot, source, out)
