"""Regression tests for volatile metadata in disposable coding tasks."""

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent))
import cohort_trial


class Bytecode(unittest.TestCase):
    def test_equal_size_edit_within_one_clock_tick(self):
        def read_after_edit(env):
            with tempfile.TemporaryDirectory() as tmp:
                path = Path(tmp) / "implementation.py"
                seen = []
                for n in (42, 43):
                    path.write_text(f"answer = {n}\n")
                    os.utime(path, (1777000000, 1777000000))
                    seen.append(
                        subprocess.check_output(
                            [
                                sys.executable,
                                "-S",
                                "-c",
                                "import implementation as m; print(m.answer)",
                            ],
                            cwd=tmp,
                            env=env,
                        ).strip()
                    )
                return seen

        self.assertEqual(read_after_edit({}), [b"42", b"42"])
        self.assertEqual(read_after_edit(cohort_trial.PIPE_ENV), [b"42", b"43"])


class TrainingFixture(unittest.TestCase):
    def test_synthetic_base_commit(self):
        def fixture(year, text):
            with tempfile.TemporaryDirectory() as tmp:
                date = f"{year}-01-01T00:00:00Z"
                env = {
                    "HOME": tmp,
                    "GIT_CONFIG_NOSYSTEM": "1",
                    "PATH": "/usr/bin",
                    "GIT_AUTHOR_DATE": date,
                    "GIT_COMMITTER_DATE": date,
                }

                def run(cmd):
                    return subprocess.check_output(
                        ["bash", "-ec", cmd], cwd=tmp, env=env
                    )

                run("git init -q")
                (Path(tmp) / "task").write_text(text)
                run(
                    "git add task && git -c user.email=agent@localhost -c user.name=agent commit -qm base"
                )
                original = run("git rev-parse HEAD")
                tree = run("git rev-parse HEAD^{tree}")
                run(cohort_trial.STABLE_BASE)
                self.assertEqual(tree, run("git rev-parse HEAD^{tree}"))
                self.assertEqual(run("git rev-list --all --count"), b"1\n")
                self.assertEqual(run("git fsck --no-reflogs --unreachable"), b"")
                return original, run("git rev-parse HEAD")

        a, b = fixture(2010, "one"), fixture(2011, "one")
        self.assertNotEqual(a[0], b[0])
        self.assertEqual(a[1], b[1])
        self.assertNotEqual(a[1], fixture(2011, "two")[1])

    def test_terminal_timing(self):
        def show(text, command="python -m pytest"):
            return cohort_trial.visible("terminal", {"command": command}, text)

        self.assertEqual(show("no tests ran in 0.63s\n"), "no tests ran\n")
        self.assertEqual(
            show("\x1b[31m==== 4 failed\x1b[0m, 2 passed in 1.21s\x1b[0m ====\n"),
            "4 failed, 2 passed\n",
        )
        self.assertEqual(show("4 failed, 2 passed in 18.20s"), "4 failed, 2 passed")
        self.assertEqual(
            show("[2026-01-02 04:05:06,555][root][INFO] - hello"),
            "[time][root][INFO] - hello",
        )
        text = "[2019-01-02 04:05:06,555][root] - hello\nno tests ran in 0.70s"
        self.assertEqual(show(text, "cat example.py"), text)
        debug = "<function fn at 0x7f1234567890> <X object at 0x7fa023456780> 0x7f1234567890"
        self.assertEqual(show(debug), "<function fn> <X object> 0x7f1234567890")
        timing = "0.02s call    tests.py::test_case\n(9 durations < 0.005s hidden.  Use -vv to show these durations.)\n"
        self.assertEqual(show(timing + "2 passed in 0.20s"), "2 passed")

    def test_parallel_pytest(self):
        def display(text):
            return cohort_trial.visible(
                "terminal", {"command": "python -m pytest -q"}, text
            )

        # A parallel run can report the same expected failure in different batches.
        summary = "339 passed, 1 skipped, 1 xfailed in 17.15s\n"
        a = ".....x... [ 62%]\n......... [ 84%]\n"
        b = "......... [ 63%]\n..x...... [ 84%]\n"
        self.assertEqual(display(a + summary), display(b + summary))
        self.assertIn("1 xfailed", display(a + summary))
        self.assertIn("1 failed", display(a + "1 failed in 0.1s"))
        self.assertEqual(display(a), a)
        self.assertEqual(
            display("widget [ 62%]\n" + summary).splitlines()[0], "widget [ 62%]"
        )

    def test_stash_identity(self):
        def stash(year, changes):
            with tempfile.TemporaryDirectory() as tmp:
                date = f"{year}-01-01T00:00:00Z"
                env = {
                    "HOME": tmp,
                    "PATH": "/usr/bin",
                    "GIT_AUTHOR_DATE": date,
                    "GIT_COMMITTER_DATE": date,
                    "GIT_CONFIG_NOSYSTEM": "1",
                }

                def run(cmd, check=False, **kwargs):
                    return subprocess.run(
                        ["bash", "-ec", cmd],
                        cwd=tmp,
                        env=env,
                        check=check,
                        capture_output=True,
                        input=kwargs.pop("data", None),
                        **kwargs,
                    )

                run(
                    "git init -q && touch task && git add task && "
                    "git -c user.email=agent@localhost -c user.name=agent commit -qm base",
                    check=True,
                )
                run(cohort_trial.STABLE_BASE, check=True)
                (Path(tmp) / "task").write_text(changes)
                request = {
                    "tool": "terminal",
                    "args": {
                        "command": "git stash -q && git stash pop -q && git stash -q && git rev-parse refs/stash"
                    },
                }
                with patch.object(cohort_trial.q.gym, "ACTIVATE", ""):
                    code, text = cohort_trial.tool(run, request, 6000, 1, False)
                self.assertEqual(code, 0, text)
                self.assertRegex(text, r"^[a-f0-9]{40}\n?$")
                return text

        self.assertEqual(stash(2010, "edit"), stash(2011, "edit"))
        self.assertNotEqual(stash(2010, "edit"), stash(2010, "other"))
