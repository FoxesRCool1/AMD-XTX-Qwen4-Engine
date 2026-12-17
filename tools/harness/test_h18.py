"""H18 CLI replays over the isolated snapshot, including cache and range boundaries."""

import os
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import h18_report as report
import test_h16 as fixture


def search(query="hit", **args):
    return "search", {"query": query, **args}


def read(path="a.py", **args):
    return "read_range", {"path": path, **args}


def listing(**args):
    return "list_files", args


def artifact(key, **args):
    return read(f"artifact:{key}", **args)


class Repository(unittest.TestCase):
    flags = () if os.getenv("H18_BASELINE") else ("--repo-tools",)
    setUp = fixture.Edits.setUp
    command = fixture.Edits.command
    replay = fixture.Edits.replay

    def test_prefix_glob_case_and_context(self):
        src = self.project / "src"
        (src / "more").mkdir(parents=True)
        for path in ["a.rs", "more/a.rs", "a.py"]:
            (src / path).write_text("before\nHIT\nhit\nafter\n")
        self.file.write_text("hit\n")
        a, b, c = self.replay(
            search(prefix="src/more/"),
            search(glob="src/**/*.rs", ignore_case=True, context=1),
            search(glob="src/*.rs"),
        )
        self.assertEqual(a["preview"], "src/more/a.rs\n3: hit")
        self.assertEqual(b["preview"].count("1- before"), 2)
        self.assertEqual(b["preview"].count("2: HIT\n3: hit\n4- after"), 2)
        self.assertEqual(b["preview"].count("src/"), 2)
        self.assertEqual(c["preview"], "src/a.rs\n3: hit")

    def test_regex_and_literal(self):
        self.file.write_text("a.b\naxb\n" + "a" * 80000 + "!\n")
        literal, pattern, hard, invalid = self.replay(
            search("a.b"),
            search("^a.b$", regex=True),
            search("^(a+)+$", regex=True),
            search("[", regex=True),
        )
        self.assertNotIn("axb", literal["preview"])
        self.assertIn("2: axb", pattern["preview"])
        self.assertEqual(hard["preview"], "")
        self.assertIn("error", invalid)

    def test_search_pages(self):
        self.file.write_text("hit\nhit\n")
        (self.project / "b.py").write_text("hit\n")
        first, last = self.replay(search(limit=2), search(start=3, limit=2))
        self.assertEqual(first["preview"], "a.py\n1: hit\n2: hit")
        self.assertEqual(first["next_start"], 3)
        self.assertEqual(last["preview"], "b.py\n1: hit")
        self.assertNotIn("next_start", last)

    def test_list_summary_and_pages(self):
        src = self.project / "src"
        src.mkdir()
        for i in range(201):
            (src / f"p{i:03}.py").touch()
        summary, page, last, subset = self.replay(
            listing(),
            listing(prefix="src/", start=1),
            listing(prefix="src/", start=201),
            listing(prefix="src/p20"),
        )
        self.assertIn("src/ (201)", summary["preview"])
        self.assertIn("a.py", summary["preview"])
        self.assertEqual(len(page["preview"].splitlines()), 200)
        self.assertEqual(page["next_start"], 201)
        self.assertEqual(last["preview"], "src/p200.py")
        self.assertEqual(subset["preview"], last["preview"])

    def test_range_and_cache(self):
        self.file.write_text("x\n" * 2000)
        old = self.replay(read(end=2000), flags=())[0]
        self.assertEqual(len(old["preview"].splitlines()), 200)
        a, b, c = self.replay(read(end=2000), read(end=201), read(end=201))[-3:]
        self.assertEqual(len(a["preview"].splitlines()), 2000)
        self.assertEqual(len(b["preview"].splitlines()), 201)
        self.assertEqual(a["version"], fixture.digest(self.file.read_text()))
        self.assertTrue(c["reused"])

    def test_explicit_partial_range_cannot_authorize_replacement(self):
        self.file.write_text("row\n" * 800)
        # A cached page produced without edit handles has different truncation semantics.
        self.replay(read(end=100))
        for repeat in range(2):
            page, denied = self.replay(
                read(end=100), fixture.write("lost"), extra=("--edit-handles",)
            )[-2:]
            self.assertTrue(page["truncated"])
            self.assertEqual(len(page["preview"].splitlines()), 100)
            self.assertIn("untruncated", denied["error"])
            if repeat:
                self.assertTrue(page["reused"])
            self.assertFalse(self.command("diff")["diff"])
        full, replaced = self.replay(
            read(end=800), fixture.write("safe"), extra=("--edit-handles",)
        )[-2:]
        self.assertFalse(full["truncated"])
        self.assertIn("version", replaced)

    def test_artifact_and_bytes(self):
        self.file.write_text("é" * 10000 + "\n")
        page = self.replay(read())[0]
        self.assertTrue(page["truncated"])
        self.assertLessEqual(len(page["preview"].encode()), 16384)
        key = page["artifact"]
        part, denied = self.replay(
            artifact(key, start=len(page["preview"].encode()) + 1),
            artifact(page["version"]),
        )[-2:]
        self.assertEqual(page["preview"] + part["preview"], "1: " + "é" * 10000)
        self.assertIn("error", denied)

    def test_invalid_args(self):
        for bad in [search(regex="yes"), search(context=-1), search(start=0)]:
            self.replay(bad, ok=False)

    def test_limit_is_bytes_and_next_start_is_a_line(self):
        lines = [f"{i} " + ("愛" * 100) for i in range(120)]
        self.file.write_text("\n".join(lines))
        page = self.replay(read())[0]
        self.assertLessEqual(len(page["preview"].encode()), 16384)
        n = page["next_start"]
        self.assertGreater(n, 2)
        self.assertLess(n, 100)
        self.assertEqual(page["preview"].splitlines()[-1], f"{n - 1}: {lines[n - 2]}")
        rest = self.replay(read(start=n, end=n))[-1]
        self.assertEqual(rest["preview"], f"{n}: {lines[n - 1]}")
        self.assertFalse(rest["truncated"])

    def test_artifact_recovers_legacy_preview(self):
        self.file.write_text(("hello" * 90 + "\n") * 21)
        page = self.replay(read(), flags=())[0]
        key = page["artifact"]
        self.assertTrue(page["truncated"])
        part, full = self.replay(artifact(key, start=4097, end=4120), artifact(key))[
            -2:
        ]
        self.assertEqual(full["preview"][4096:4120], part["preview"])
        self.assertEqual(fixture.digest(full["preview"]), key)
        self.assertNotIn("version", part)

    def test_default_preview_keeps_complete_lines_and_exposes_late_hits(self):
        lines = ["hit " + "愛" * 100 for _ in range(25)]
        self.file.write_text("\n".join(lines))
        (self.project / "z.py").write_text("前" * 500 + "hit final\n")
        page, matches = self.replay(read(), search(), flags=())
        for result in [page, matches]:
            self.assertTrue(result["truncated"])
            self.assertLessEqual(len(result["preview"].encode()), 4096)
        n = page["next_start"]
        self.assertEqual(page["preview"].splitlines()[-1], f"{n-1}: {lines[n-2]}")
        rest = self.replay(read(start=n), flags=())[-1]
        self.assertTrue(rest["preview"].startswith(f"{n}: {lines[n-1]}"))
        self.assertIn("a.py:1: hit", matches["preview"])
        self.assertIn("[…]", matches["preview"])
        self.assertIn("z.py:1: …", matches["preview"])
        self.assertIn("hit final", matches["preview"])

    def test_reject_sibling_artifact_and_damaged_object(self):
        self.replay(listing())
        self.command("fork", "sibling")
        self.command("switch", "sibling")
        key = self.replay(read())[-1]["artifact"]
        self.command("switch", "main")
        self.assertIn("error", self.replay(artifact(key))[-1])
        self.command("switch", "sibling")
        objects = next(self.root.rglob("objects"))
        (objects / key).write_text("different")
        self.assertIn("error", self.replay(artifact(key))[-1])

    def test_search_caps_and_continuation(self):
        line = "x" * 620 + "hit" + "y" * 480
        self.file.write_text("\n".join([line] * 60))
        page = self.replay(search())[0]
        self.assertLessEqual(len(page["preview"].encode()), 16384)
        start = page["next_start"]
        self.assertGreater(start, 1)
        self.assertEqual(page["preview"].count("hit"), start - 1)
        second = self.replay(search(start=start))[-1]
        self.assertTrue(second["preview"].startswith(f"a.py\n{start}: "))
        self.assertNotIn("next_start", second)
        self.assertEqual(second["preview"].count("hit"), 61 - start)

    def test_parallel_files_preserve_path_order(self):
        for i in range(145):
            (self.project / f"z{i:03}.rs").write_text(f"fn hit_{i}() {{}}\n")
        page, subset = self.replay(search(), search(prefix="z1", glob="z1?3.rs"))
        self.assertEqual(
            page["preview"].splitlines()[::2], [f"z{i:03}.rs" for i in range(145)]
        )
        self.assertEqual(
            subset["preview"].splitlines()[::2],
            [f"z{i:03}.rs" for i in range(103, 145, 10)],
        )

    def test_changed_snapshot_has_distinct_cache(self):
        self.file.write_text("hit\n")
        change = (
            "apply_patch",
            {
                "version": fixture.digest("hit\n"),
                "path": "a.py",
                "old": "hit",
                "new": "miss",
            },
        )
        first, _, last = self.replay(search(), change, search())
        self.assertIn("hit", first["preview"])
        self.assertEqual(last["preview"], "")
        self.assertNotEqual(first["snapshot"], last["snapshot"])

    def test_legacy_and_task_pipe_schemas_do_not_enable_new_fields(self):
        for args in [(), ("--task-pipe", "--repo-tools")]:
            if args:
                self.project = self.root / "empty"
                self.project.mkdir()
            call = (
                search(prefix="src/")
                if not args
                else ("search", {"pattern": "a", "prefix": "src/"})
            )
            self.assertIn(
                "unexpected argument prefix", self.replay(call, flags=args, ok=False)
            )

    def test_bounds_and_empty_queries(self):
        for bad in [search(context=11), search(limit=0), search(limit=201)]:
            self.replay(bad, ok=False)
        results = self.replay(
            read(start=2, end=1),
            search(""),
            search("a" * 4097),
            search(glob=""),
        )
        self.assertTrue(all("error" in r for r in results))


class Thresholds(unittest.TestCase):
    def test_rounds_threshold_and_missing_usage(self):
        a = report.score(100, 10, [2] * 98 + [6])
        self.assertEqual(a["missing_usage"], 1)
        self.assertEqual(a["median_prompt_tokens"], 2)
        b = report.score(85, 10, [2] * 85)
        self.assertTrue(all(report.criteria(a, b).values()))
        b = report.score(86, 10, [2] * 86)
        self.assertFalse(report.criteria(a, b)["rounds"])
        b = report.score(84, 9, [3] * 84)
        self.assertFalse(any(report.criteria(a, b).values()))

    def test_no_resolutions(self):
        baseline = report.score(10, 0, [1] * 10)
        self.assertIsNone(baseline["rounds_per_resolved"])
        self.assertFalse(report.criteria(baseline, baseline)["rounds"])
        with self.assertRaises(ValueError):
            report.score(2, 1, [])

    def test_switch_isolated_from_other_candidates(self):
        for other in ("edit_handles", "close_turns", "test"):
            kwargs = {"test": False, other: True}
            with self.assertRaisesRegex(ValueError, "compare repository tools alone"):
                report.cohort.plan(
                    self, ["local"], exact=False, repo_tools=True, **kwargs
                )
