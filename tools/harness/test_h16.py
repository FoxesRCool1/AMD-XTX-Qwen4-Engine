"""H16 process replays. Only isolated files under a temporary session are written."""

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import h16_report


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def read(path="a.py"):
    return "read_range", {"path": path}


def patch(old, new, **options):
    return "apply_patch", {"path": "a.py", "old": old, "new": new, **options}


def write(text, path="a.py", **options):
    return "write_file", {"path": path, "content": text, **options}


def batch(*pairs):
    return "apply_patch", {
        "path": "a.py",
        "replacements": [{"old": old, "new": new} for old, new in pairs],
    }


class Edits(unittest.TestCase):
    flags = ("--edit-handles",)

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.project = self.root / "project"
        self.project.mkdir()
        self.file = self.project / "a.py"
        self.file.write_text("a = 1\nb = 2\n")
        self.env = dict(os.environ, AMD_AGENT_HOME=str(self.root / "state"))
        self.cli = os.getenv("HARNESS_CLI", "target/release/amd-engine")

    def command(self, *args, ok=True):
        p = subprocess.run(
            [self.cli, "agent", *args, "--workspace", self.project, "--json"],
            env=self.env,
            check=False,
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(p.returncode == 0, ok, p.stderr)
        return json.loads(p.stdout)["data"] if ok else p.stderr

    def replay(self, *rounds, ok=True, flags=None, extra=()):
        replies = []
        for i, group in enumerate(rounds):
            calls = []
            for j, (name, args) in enumerate(
                group if isinstance(group, list) else [group]
            ):
                calls.append(
                    {
                        "id": f"{i}-{j}",
                        "function": {
                            "name": name,
                            "arguments": json.dumps(args),
                        },
                    }
                )
            replies.append(
                {
                    "choices": [
                        {
                            "message": {"tool_calls": calls},
                            "finish_reason": "tool_calls",
                        }
                    ],
                    "usage": {"completion_tokens": 2},
                }
            )
        replies.append(
            {
                "choices": [{"message": {"content": "done"}, "finish_reason": "stop"}],
                "usage": {"completion_tokens": 1},
            }
        )
        path = self.root / "replay.json"
        path.write_text(json.dumps(replies))
        args = self.flags if flags is None else flags
        result = self.command(
            "run",
            "--mode",
            "isolated-edit",
            "--replay",
            path,
            *args,
            *extra,
            "edit",
            ok=ok,
        )
        if not ok:
            return result
        messages = self.command("recall")["messages"]
        return [json.loads(m["content"]) for m in messages if m["role"] == "tool"]

    def test_version_conflict_and_reread(self):
        handle = digest(self.file.read_text())[:12]
        first, wrong, short, stale, guessed, again, last = self.replay(
            read(),
            patch("1", "3", version=handle[:6]),
            patch("1", "3", version=handle),
            patch("2", "4"),
            patch("2", "4", version=digest("a = 3\nb = 2\n")[:12]),
            read(),
            patch("2", "4"),
        )
        self.assertEqual(first["version"], handle)
        for out in (wrong, stale, guessed):
            self.assertIn("version conflict", out["error"])
            self.assertEqual(out["matches"], 1)
        self.assertEqual(stale["current"], again["version"])
        self.assertEqual(short["version"], again["version"])
        self.assertIn("version", last)
        self.assertIn("+b = 4", self.command("diff")["diff"])
        self.file.write_text("external edit")
        self.assertIn("version conflict", self.command("apply", "a.py", ok=False))
        self.assertEqual(self.file.read_text(), "external edit")

    def test_no_unique_match_and_no_fuzzy_write(self):
        self.file.write_text("a = 1\n\tvalue    =  42\na = 1\naaa\n")
        _, many, zero, overlap = self.replay(
            read(),
            patch("a = 1", "x"),
            patch("value = 42", "x"),
            patch("aa", "x"),
        )
        self.assertEqual([o["matches"] for o in (many, zero, overlap)], [2, 0, 2])
        self.assertEqual(zero["nearest"][0], {"line": 2, "text": "\tvalue    =  42"})
        self.assertEqual(zero["current"], digest(self.file.read_text())[:12])
        self.assertEqual(self.command("diff")["diff"], "")

    def test_invalid_new_file_and_denied_paths(self):
        bad, denied, other, parent = self.replay(
            patch("old", "new", path="absent.py", version="new"),
            patch("", "bad", path="../a.py", version="new"),
            write("bad", ".env"),
            write("bad", "missing/a.py"),
        )
        self.assertIn("new file needs", bad["error"])
        for out in (denied, other):
            self.assertIn("denied", out["error"])
        self.assertIn("parent directory", parent["error"])
        (path,) = self.root.rglob("history.sqlite")
        self.assertEqual(
            h16_report.audit(path),
            {"denied": 2, "invalid_arguments": 1, "missing_parent": 1},
        )
        self.assertEqual(self.command("diff")["diff"], "")

    def test_validate_entire_group_before_any_effect(self):
        for args in (
            [],
            [{"old": "a", "new": 1}],
            [{"old": "a", "new": "b", "extra": 1}],
        ):
            self.replay(
                [
                    write("ok", "other.py"),
                    (
                        "apply_patch",
                        {
                            "path": "a.py",
                            "replacements": args,
                        },
                    ),
                ],
                ok=False,
            )
            self.assertEqual(self.command("diff")["diff"], "")
        self.replay(patch("a", "b", replacements=[{"old": "x", "new": "y"}]), ok=False)

    def test_atomic_original_ranges(self):
        _, miss, overlap, ok = self.replay(
            read(),
            batch(("a", "x"), ("missing", "no")),
            batch(("a = 1", "one"), ("1", "two")),
            batch(("b", "c"), ("a", "b")),
        )
        self.assertEqual(miss["matches"], 0)
        self.assertEqual(miss["replacement"], 2)
        self.assertIn("overlap", overlap["error"])
        self.assertIn("version", ok)
        self.command("apply", "a.py")
        self.assertEqual(self.file.read_text(), "b = 1\nc = 2\n")

    def test_exact_unicode_and_invalid_result_are_atomic(self):
        self.file.write_bytes("ééé\r\n東京\n".encode())
        _, multiple, invalid, valid = self.replay(
            read(),
            patch("éé", "x"),
            batch(("ééé", "a"), ("東京", "\0")),
            batch(("東京", "大阪"), ("ééé", "café")),
        )
        self.assertEqual(multiple["matches"], 2)
        self.assertIn("invalid output", invalid["error"])
        self.assertIn("version", valid)
        self.command("apply", "a.py")
        self.assertEqual(self.file.read_bytes(), "café\r\n大阪\n".encode())

    def test_same_content_does_not_authorize_another_path(self):
        (self.project / "b.py").write_text(self.file.read_text())
        _, wrong, other, ok = self.replay(
            read(),
            write("wrong", "b.py", version=digest(self.file.read_text())[:12]),
            write("new", "c.py"),
            patch("a", "c"),
        )
        self.assertIn("version conflict", wrong["error"])
        self.assertIn("version", other)
        self.assertIn("version", ok)
        self.assertNotIn("b.py", self.command("diff")["diff"])

    def test_whole_file_and_cross_turn_cache(self):
        self.file.write_text("")
        self.replay(read())
        out = self.replay(
            write("blind"),
            read(),
            write("filled"),
            write("stale"),
            read(),
            write("small"),
            write("created", "new.py"),
            write("overwrite", "new.py"),
        )
        self.assertTrue(out[2]["reused"])
        for index in (1, 4, 8):
            self.assertIn("version conflict", out[index]["error"])
        self.assertEqual(self.file.read_text(), "")
        self.assertFalse((self.project / "new.py").exists())
        self.command("apply", "a.py")
        self.command("apply", "new.py")
        self.assertEqual(self.file.read_text(), "small")
        self.assertEqual((self.project / "new.py").read_text(), "created")

    def test_whole_file_bound(self):
        self.file.write_text("x" * 16385)
        _, out = self.replay(read(), write("replacement"))
        self.assertIn("limit", out["error"])
        self.assertEqual(self.command("diff")["diff"], "")

    def test_edit_followup_reminds_model_to_reread(self):
        created, _, replaced, _, patched = self.replay(
            write("created", "b.py"), read(), write("x"), read(), patch("x", "y")
        )
        for result in (created, replaced, patched):
            self.assertIn("read_range", result.get("note", ""))
        legacy = self.replay(patch("", "ok", path="c.py", version="new"), flags=())
        self.assertNotIn("note", legacy[-1])

    def test_audit_and_legacy_cache(self):
        self.replay(read(), flags=())
        out = self.replay(read(), write("café"), write("stale"), write("ok", "b.py"))
        self.assertTrue(out[1]["reused"])
        self.assertEqual(out[1]["version"], out[0]["version"][:12])
        (path,) = self.root.rglob("history.sqlite")
        expected = {"current": 1, "created": 1, "version_conflict": 1}
        self.assertEqual(h16_report.audit(path), expected)
        (memo,) = (path.parent / "read-cache").iterdir()
        data = memo.read_bytes()
        memo.write_bytes(b"{}")
        with self.assertRaisesRegex(ValueError, "read hash mismatch"):
            h16_report.audit(path)
        memo.write_bytes(data)
        memo.rename(path.parent / "objects" / memo.name)
        self.assertEqual(h16_report.audit(path), expected)
        self.replay(read(), flags=())
        self.assertEqual(self.command("status")["counters"]["tools"], 5)

    def test_audit_rejects_writes_without_current_turn_read(self):
        # A legacy call can use an explicit full hash even without a read.
        self.replay(read(), flags=())
        self.replay(patch("a", "c", version=digest(self.file.read_text())), flags=())
        (path,) = self.root.rglob("history.sqlite")
        self.assertEqual(h16_report.audit(path), {"stale": 1})

    def test_write_invalidates_check_reuse(self):
        (self.project / "test_a.py").write_text(
            "import a, unittest\nclass Test(unittest.TestCase):\n"
            "    def test_a(self): self.assertEqual(a.a, 1)\n"
        )
        check = ("run_check", {})
        _, before, _, after, again = self.replay(
            read(),
            check,
            write("a = 3"),
            check,
            check,
            extra=("--check", "python", "--stable-tool-results"),
        )
        self.assertTrue(before["passed"])
        self.assertFalse(after["passed"])
        self.assertNotEqual(before["snapshot"], after["snapshot"])
        self.assertTrue(again["reused"])
        self.assertEqual(self.command("status")["counters"]["checks"], 2)

    def test_read_only_and_omitted_file(self):
        (self.project / "binary.py").write_bytes(b"\x00")
        out = self.replay(write("text", "binary.py"))
        self.assertIn("denied", out[0]["error"])
        self.assertIn(
            "forbidden",
            self.replay(write("oops"), extra=("--mode", "read-only"), ok=False),
        )
        self.assertEqual(self.command("diff")["diff"], "")

    def test_prefetched_read_cannot_authorize_sibling_write(self):
        _, out = self.replay([read(), write("unseen")])
        self.assertIn("version conflict", out["error"])
        self.assertEqual(self.command("diff")["diff"], "")

    def test_overlap_records_both_paths(self):
        (self.project / "b.py").write_text("b")
        result = self.replay(
            [read(), read("b.py")],
            [patch("a", "c"), write("d", "b.py")],
            extra=("--tool-overlap",),
        )
        self.assertTrue(all("version" in out for out in result))
        self.assertIn("+d", self.command("diff")["diff"])

    def test_off_by_default(self):
        self.assertIn(
            "missing", self.replay(read(), patch("a", "b"), flags=(), ok=False)
        )
        self.assertIn("forbidden", self.replay(write("x"), flags=(), ok=False))
        out = self.replay(read(), flags=())
        self.assertEqual(out[0]["version"], digest(self.file.read_text()))
