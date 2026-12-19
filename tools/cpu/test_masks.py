import os
import tempfile
import unittest
from pathlib import Path

from masks import expand, groups, profiles, verify


class Masks(unittest.TestCase):
    def tree(self, specs):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        for i, val in specs.items():
            parent = Path(tmp.name) / f"cpu{i}/topology"
            parent.mkdir(parents=True)
            (parent / "thread_siblings_list").write_text(val)
        return Path(tmp.name)

    def test_partial(self):
        cpus = {0, 3, 5, 6, 8, 11, 13}
        root = self.tree({i: f"{i % 8},{i % 8 + 8}" for i in cpus})
        rows = groups(root, cpus)
        result = dict(profiles(rows))
        self.assertEqual(result["4C4T"], (0, 3, 5, 6))
        self.assertNotIn("4C8T", result)
        self.assertNotIn("6C6T", result)
        self.assertEqual(len(set(result["2C4T"])), 4)

    def test_no_smt_two_domains(self):
        cpus = expand("0-3,8-11")
        rows = groups(self.tree({i: str(i) for i in cpus}), cpus)
        result = dict(profiles(rows, [range(4), range(8, 12)]))
        self.assertEqual(result["6C6T-split"], (0, 1, 2, 8, 9, 10))
        self.assertNotIn("4C8T", result)

    def test_bad(self):
        for spec in ("1-", "-2", "3-1", "1,,2"):
            with self.assertRaises(ValueError):
                expand(spec)
        for spec in ({0: "0,1", 1: "1"}, {0: "1", 1: "1"}):
            with self.assertRaises(ValueError):
                groups(self.tree(spec), spec)
        with self.assertRaises(OSError):
            groups(self.tree({}), [0])
        self.assertGreater(verify(os.getpid(), os.sched_getaffinity(0)), 0)
