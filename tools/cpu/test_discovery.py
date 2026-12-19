import tempfile
import unittest
from pathlib import Path

from discovery import hierarchy, snapshot


class Discovery(unittest.TestCase):
    def test_limits(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            leaf = root / "child"
            leaf.mkdir()
            for p in (leaf, root):
                (p / "cpu.max").write_text("max 100000")
                (p / "memory.max").write_text("max")
            paths = hierarchy(
                "0::/slice/child", f"1 0 0:2 /slice {root} ro - cgroup2 cgroup rw"
            )
            self.assertEqual(paths, (leaf, root))
            self.assertEqual(snapshot(root, range(8), paths).cores, ())
            for n in (4, 6, 16):
                for i in range(2 * n):
                    path = root / f"cpu{i}/topology"
                    path.mkdir(parents=True, exist_ok=True)
                    (path / "thread_siblings_list").write_text(f"{i % n},{i % n + n}")
                s = snapshot(root, range(2 * n), paths)
                self.assertEqual(len(s.cores), n)
                self.assertEqual(s.quota, "max")
            (root / "cpu.max").write_text("150000 100000")
            (root / "memory.max").write_text("1024")
            s = snapshot(root, range(8), paths)
            self.assertEqual((s.quota, s.memory), (1.5, 1024))
            (leaf / "cpu.max").write_text("50000 100000")
            self.assertEqual(snapshot(root, range(8), paths).quota, 0.5)
            (leaf / "cpu.max").write_text("bad")
            self.assertIsNone(snapshot(root, range(8), paths).quota)
            self.assertIsNone(snapshot(root, range(8), ()).memory)
            self.assertEqual(hierarchy("0::/../bad", ""), ())
