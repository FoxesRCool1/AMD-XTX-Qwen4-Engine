"""Context history process tests mixed into the harness CLI suite."""

import fcntl
import hashlib
import json
import os
import sqlite3
import subprocess
import time
from contextlib import closing


class HistoryCases:
    def db(self):
        return closing(sqlite3.connect(next(self.root.rglob("history.sqlite"))))

    def revision(self, *args):
        return json.loads(subprocess.check_output(self.cmd(*args), env=self.env))["commit"]

    def rejected(self, *args):
        p = subprocess.run(self.cmd(*args), check=False, env=self.env, capture_output=True)
        self.assertNotEqual(p.returncode, 0)
        return p.stderr

    def test_auto_compaction_and_restore(self):
        def reply(_):
            return {
                "choices": [{"message": {"content": "A" * 800}, "finish_reason": "stop"}],
                "usage": {"completion_tokens": 10},
            }

        flags = self.endpoint(reply, 3900)
        lines = [
            "/pin use Vulkan",
            "Fix add",
            "Keep all types",
            "Keep negatives",
            "Leave tests unchanged",
            "Update the docs",
            "/context",
            "/recall",
        ]
        rows = [
            json.loads(s)
            for s in subprocess.check_output(
                self.cmd("chat", "--per-call", "40", *flags),
                input="\n".join(lines) + "\n",
                env=self.env,
                text=True,
                timeout=10,
            ).splitlines()
        ]
        ctx, history = [row["data"] for row in rows[-2:]]
        self.assertLess(ctx["last"]["after"], ctx["last"]["before"])
        self.assertLessEqual(ctx["input"] + ctx["reserve"], ctx["window"])
        self.assertEqual(
            [m["content"] for m in history["messages"] if m["role"] == "user"],
            lines[1:6],
        )
        self.assertEqual(history["sources"]["use Vulkan"], rows[0]["commit"])
        self.call("restore", str(rows[1]["commit"]))
        self.assertEqual(self.call("recall")["messages"][1]["content"], "A" * 800)
        self.assertEqual(self.call("recall")["pins"], ["use Vulkan"])

    def test_retention_across_automatic_compactions(self):
        (self.project / "data.py").write_text("x" * 5000)
        seen = []
        fact = "I selected MAPLE-472."

        def reply(req):
            i = len(seen)
            seen.append(req["messages"])
            if i % 2:
                call = {"id": str(i), "function": {
                    "name": "read_range", "arguments": '{"path":"data.py"}'}}
                choice = {"message": {"tool_calls": [call]}, "finish_reason": "tool_calls"}
            else:
                choice = {"message": {"content": fact if i == 0 else "Inspected."},
                          "finish_reason": "stop"}
            return {"choices": [choice], "usage": {"completion_tokens": 10}}

        # A truncated active preview can now fit beside the next full read.
        # Run enough turns to force at least five reductions even then.
        turns = ["Choose a codename."] + [f"Inspect data.py again, iteration {i}." for i in range(13)]
        commands = ["/pin Keep the project isolated.", *turns, "/context", "/recall", "/recall compact"]
        output = subprocess.check_output(
            self.cmd("chat", "--per-call", "64", *self.endpoint(reply, 11200)),
            input="\n".join(commands) + "\n", text=True, env=self.env, timeout=15,
        )
        ctx, history, archived = [json.loads(s)["data"] for s in output.splitlines()[-3:]]
        self.assertEqual(len(seen), 1 + 2 * (len(turns) - 1))
        for messages in seen[1:]:
            self.assertIn(fact, [m.get("content") for m in messages])
            self.assertIn("Keep the project isolated.", messages[0]["content"])
            self.assertLessEqual(len(json.dumps(messages).encode()) + 64 + 1536, 11200)
            for i, message in enumerate(messages):
                if message["role"] == "tool":
                    self.assertEqual(messages[i-1]["tool_calls"][0]["id"], message["tool_call_id"])
        self.assertEqual([m["content"] for m in history["messages"] if m["role"] == "user"], turns)
        self.assertEqual(ctx["last"], archived["compaction"])
        self.assertGreater(ctx["last"]["before"], ctx["last"]["after"])
        self.assertTrue(ctx["last"]["groups_removed"] or ctx["last"]["excerpts"])
        restored = self.call("recall", "compact")
        # JSON parsing can round the duration by one floating-point step.
        duration = restored["compaction"]["planning_ms"]
        self.assertAlmostEqual(duration, archived["compaction"]["planning_ms"], places=9)
        archived["compaction"]["planning_ms"] = duration
        self.assertEqual(restored, archived)
        with self.db() as db:
            events = db.execute("select data from events where kind='compact'").fetchall()
        self.assertGreaterEqual(len(events), 5)
        self.assertTrue(all(1 <= json.loads(data)["probes"] <= 3 for data, in events))
        before = str(ctx["last"]["source"])
        self.assertEqual(self.call("recall", before)["messages"], archived["messages"])
        self.call("gc", "--keep", "1", "--apply")
        self.assertEqual(self.call("recall", "compact"), archived)
        # Content hashes must be checked on recall, including after a restart.
        archive = next(self.root.rglob(ctx["last"]["archive"]))
        archive.write_text("[]")
        self.assertIn(b"damaged object", self.rejected("recall", "compact"))

    def test_no_tests_and_v1_migration(self):
        self.assertFalse(self.call("check", "--check", "python")["valid"])
        self.assertFalse(self.call("status")["current"])
        with self.db() as db:
            db.executescript(
                "drop table reports; drop table retired; drop table round_timings; pragma user_version=1;"
            )
        self.call("pin", "keep current files")
        with self.db() as db:
            self.assertEqual(db.execute("pragma user_version").fetchone()[0], 4)
            self.assertEqual(db.execute("select count(*) from reports").fetchone()[0], 1)
        self.assertEqual(self.call("recall")["pins"], ["keep current files"])
        self.assertFalse(self.call("status")["current"])

    def test_killed_writer(self):
        (self.project / "test_wait.py").write_text("import time\ntime.sleep(25)")
        with subprocess.Popen(
            self.cmd("check", "--check", "python"), env=self.env
        ) as p:
            for _ in range(100):
                paths = list(self.root.rglob("history.sqlite"))
                if paths:
                    with closing(sqlite3.connect(paths[0])) as db:
                        if db.execute("pragma user_version").fetchone()[0] and db.execute(
                            "select 1 from events where kind='check_start'"
                        ).fetchone():
                            break
                time.sleep(0.02)
            else:
                p.kill()
                self.fail("check never started")
            p.kill()
        status = self.call("status")
        self.assertFalse(status["current"])
        self.assertTrue(status["pending"])
        self.assertEqual(self.call("tree")[-1]["kind"], "snapshot")
        self.assertEqual(status["last_completed"], 1)
        self.assertEqual(self.call("tree")[0]["unfinished"][0]["branch"], "main")
        self.rejected("fork", "mid_check")
        self.call("gc", "--keep", "1", "--apply")
        self.assertEqual(self.call("status"), status)
        self.call("restore", "last")
        self.assertFalse(self.call("status")["pending"])

    def test_v2_read_and_upgrade(self):
        self.call("pin", "frozen")
        with self.db() as db:
            db.executescript("drop table retired; drop table round_timings; pragma user_version=2;")
        self.assertEqual(self.call("tree")[-1]["kind"], "/pin")
        self.assertEqual(self.call("recall")["pins"], ["frozen"])
        self.assertFalse(self.call("gc")["applied"])
        with self.db() as db:
            self.assertEqual(db.execute("pragma user_version").fetchone()[0], 2)
            self.assertIsNone(db.execute("select 1 from sqlite_schema where name='round_timings'").fetchone())
        self.call("fork", "new")
        with self.db() as db:
            self.assertEqual(db.execute("pragma user_version").fetchone()[0], 4)
            self.assertEqual(db.execute("select count(*) from round_timings").fetchone()[0], 0)
        self.assertEqual(self.call("tree")[-1]["heads"], ["main", "new"])

    def test_retention_and_stale_merge(self):
        first = self.revision("pin", "original")
        base = self.revision("unpin", "original")
        self.call("fork", "vulkan")
        source = self.revision("pin", "use Vulkan")
        self.call("switch", "main")
        preview = self.call("merge", "vulkan")
        self.assertEqual(preview["source"], source)
        self.call("switch", "vulkan")
        next_id = self.revision("pin", "no external dependencies")
        self.call("switch", "main")
        self.rejected("merge", "vulkan", f"0@{source}")
        self.assertEqual(self.call("recall")["pins"], [])
        self.call("merge", "vulkan", f"0@{next_id}")
        self.assertEqual(self.call("tree")[-1]["parents"], [base, next_id])
        self.assertEqual(self.call("recall")["sources"], {"use Vulkan": source})
        self.call("switch", "vulkan")
        self.call("unpin", "use Vulkan")
        self.call("unpin", "no external dependencies")
        self.call("switch", "main")
        with self.db() as db:
            log = db.execute("select * from events order by seq").fetchall()
        self.rejected("gc", "--keep", "0")
        self.assertEqual(self.call("gc")["expired_commits"], [])
        args = ["gc", "--keep", "1"]
        preview = self.call(*args)
        self.assertFalse(preview["applied"])
        self.assertIn(first, preview["expired_commits"])
        self.assertGreater(preview["shared_objects"], 0)
        self.assertEqual(self.call("recall", str(first))["pins"], ["original"])
        self.assertEqual(self.call(*args, "--apply"), dict(preview, applied=True))
        self.assertIn(b"expired", self.rejected("restore", str(first)))
        # Retired state IDs cannot be revived by content deduplication.
        self.rejected("recall", str(first))
        self.assertEqual(self.call(*args, "--apply")["expired_projections"], 0)
        for key in [source, base, next_id]:
            self.call("recall", str(key))
        with self.db() as db:
            self.assertEqual(db.execute("select * from events order by seq").fetchall(), log)
        self.assertEqual(self.call("recall")["pins"], ["use Vulkan"])

    def test_recover_from_corrupt_head_and_refuse_bad_dependency(self):
        good = self.revision("pin", "no network")
        self.call("fork", "other")
        note = self.root / "note.md"
        note.write_text("protected document")
        attached = self.call("attach", note)
        broken = self.call("tree")[-1]
        self.call("switch", "main")
        next(self.root.rglob(attached["id"])).write_text("bad attachment")
        self.rejected("restore", str(broken["id"]))
        self.rejected("switch", "other")
        self.assertEqual(self.revision("status"), good)
        self.rejected("gc", "--apply")
        with self.db() as db:
            self.assertEqual(db.execute("select count(*) from retired").fetchone()[0], 0)
        self.call("pin", "discard this")
        head = self.call("tree")[-1]
        next(self.root.rglob(head["state"])).write_text("broken")
        self.rejected("recall")
        self.assertEqual(self.call("tree")[-1], head)
        self.assertEqual(self.call("recall", str(good))["pins"], ["no network"])
        self.call("restore", str(good))
        self.assertEqual(self.call("recall")["pins"], ["no network"])

    def test_collection_interlocks_and_shared_blobs(self):
        file = self.project / "a.py"
        file.write_text("unchanged")
        note = self.root / "note.md"
        note.write_text("preserve")
        shared = self.call("attach", note)["id"]
        self.call("fork", "keep")
        fork = self.revision("pin", "stay")
        self.call("switch", "main")
        note.write_text("discard")
        dropped = self.call("attach", note)["id"]
        self.call("restore", "1")
        objects = next(self.root.rglob("objects"))
        untouched = objects / ("a" * 64)
        untouched.write_text("leave alone")
        args = ["gc", "--keep", "1", "--apply"]
        with (objects.parent / "writer").open() as writer:
            fcntl.flock(writer, fcntl.LOCK_EX)
            self.rejected(*args)
        fd = os.open(objects, os.O_RDONLY)
        try:
            fcntl.flock(fd, fcntl.LOCK_SH)
            self.rejected(*args)
        finally:
            os.close(fd)
        self.assertTrue((objects / dropped).exists())
        self.assertGreater(self.call(*args)["unused_bytes"], 0)
        self.assertFalse((objects / dropped).exists())
        self.assertEqual((objects / shared).read_text(), "preserve")
        self.assertEqual(untouched.read_text(), "leave alone")
        self.call("switch", "keep")
        self.call("restore", str(fork))
        self.assertEqual(self.call("recall")["attachments"][0]["id"], shared)
        self.assertEqual(file.read_text(), "unchanged")

    def replay_tools(self, *tools):
        calls = [{"id": str(i), "function": {"name": name, "arguments": json.dumps(a)}}
                 for i, (name, a) in enumerate(tools)]
        path = self.root / "responses.json"
        path.write_text(json.dumps([
            {"choices": [{"message": {"tool_calls": calls}, "finish_reason": "tool_calls"}],
             "usage": {"completion_tokens": 5}},
            {"choices": [{"message": {"content": "done"}, "finish_reason": "stop"}],
             "usage": {"completion_tokens": 1}},
        ]))
        return self.revision("run", "--replay", path, "--mode", "isolated-edit", "fix it")

    def test_fill_empty_file_once_with_current_version(self):
        path = self.project / "solution.py"
        path.touch()
        empty = hashlib.sha256(b"").hexdigest()

        def patch(version):
            return "apply_patch", {"path": path.name, "version": version, "old": "", "new": "x = 1"}

        self.replay_tools(("read_range", {"path": path.name}), patch("new"), patch(empty),
                          patch(empty), patch(hashlib.sha256(b"x = 1").hexdigest()))
        data = [json.loads(m["content"]) for m in self.call("recall")["messages"] if m["role"] == "tool"]
        self.assertEqual(data[0]["version"], empty)
        self.assertTrue(all("error" in data[i] for i in (1, 3, 4)))
        self.assertIn("version", data[2])
        self.assertIn("+x = 1", self.call("diff")["diff"])
        self.assertEqual(path.read_bytes(), b"")

    def test_incoming_diff_and_recheck(self):
        (self.project / "test_value.py").write_text(
            "import unittest\nclass Test(unittest.TestCase):\n"
            "    def test_value(self):\n        import value\n        self.assertEqual(value.n, 2)\n"
        )

        def add(name, text):
            return "apply_patch", {"path": name, "version": "new", "old": "", "new": text}

        self.call("pin", "do not change tests")
        self.call("fork", "bad")
        bad = self.replay_tools(add("value.py", "n = 1"))
        self.call("switch", "main")
        self.call("fork", "good")
        self.call("pin", "source only")
        good = self.replay_tools(add("value.py", "n = 2"))
        self.call("switch", "main")
        self.replay_tools(add("target.md", "separate change"))
        flags = ["--mode", "isolated-edit", "--check", "python"]
        preview = self.call("diff", str(good))
        self.assertIn("+n = 2", preview["diff"])
        self.assertNotIn("target.md", preview["diff"])
        self.rejected("pick", preview["pick"].split()[1])
        refused = self.call("pick", self.call("diff", str(bad))["pick"].split()[1], *flags)
        self.assertFalse(refused["accepted"])
        self.assertFalse(refused["check"]["passed"])
        self.assertNotIn("value.py", self.call("diff")["diff"])
        self.rejected("pick", preview["pick"].split()[1], *flags)
        picked = self.call("pick", self.call("diff", str(good))["pick"].split()[1], *flags)
        self.assertTrue(picked["accepted"], picked)
        self.assertEqual(picked["check"]["branch"], "main")
        self.assertTrue(self.call("status")["current"])
        self.assertEqual(self.call("recall")["pins"], ["do not change tests"])
        self.assertIn("target.md", self.call("diff")["diff"])
        self.assertIn("+n = 2", self.call("diff")["diff"])
        self.assertFalse((self.project / "value.py").exists())
        self.assertIn(b"conflicting", self.rejected("diff", str(bad)))
        self.call("gc", "--keep", "1", "--apply")
        self.call("gc", "--keep", "1", "--apply")
        self.assertIn(b"conflicting", self.rejected("diff", str(bad)))

    def test_cache_loss_and_atomic_tool_groups(self):
        path = self.project / "source.py"
        path.write_text("answer = 42")
        read = "read_range", {"path": path.name}
        self.call("pin", "do not edit the source")
        origin = self.replay_tools(read, ("apply_patch", {
            "path": "notes.md", "version": "new", "old": "", "new": "answer",
        }))
        history = self.call("recall")
        tree = self.call("tree")
        before = next(item for item in tree if item["kind"] == "before_tools")
        self.assertEqual(self.call("recall", str(before["id"]))["messages"],
                         [{"role": "user", "content": "fix it"}])
        self.assertEqual([m["tool_call_id"] for m in history["messages"] if m["role"] == "tool"],
                         ["0", "1"])
        with self.db() as db:
            mid = db.execute("select seq from events where kind='tool_end' order by seq").fetchone()[0]
        self.rejected("restore", str(mid))
        self.assertEqual(self.revision("status"), origin)
        # Rebuild a missing memo from the immutable workspace on the next read.
        read_id = self.replay_tools(read)
        state, previous = (self.saved(t[-1]["state"]) for t in (self.call("tree"), tree))
        key, = set(state["cache"].values()) - set(previous["cache"].values())
        memo = next(self.root.rglob(key))
        memo.unlink()
        self.call("restore", str(read_id))
        self.assertEqual(self.call("recall", str(origin)), history)
        self.replay_tools(read)
        self.assertTrue(memo.exists())
        memo.write_text("not a memo")
        self.replay_tools(read)
        self.assertIn("answer = 42", json.loads(memo.read_text())["preview"])
        self.assertEqual(self.call("recall")["pins"], ["do not edit the source"])
        self.call("gc", "--apply")
        self.call("restore", str(origin))
        self.assertEqual(self.call("recall"), history)

    def test_explicit_decision_union_preserves_both_sources(self):
        target = self.revision("pin", "keep the tests")
        self.call("fork", "other")
        other = self.revision("pin", "add docs")
        self.call("switch", "main")
        self.assertTrue(self.call("merge", "other")["requires_resolution"])
        self.rejected("merge", "other", "1")
        self.rejected("merge", "other", "1 keep-both")
        self.call("merge", "other", f"1@{other}", "keep-both")
        self.call("gc", "--keep", "1", "--apply")
        self.assertEqual(self.call("recall")["sources"],
                         {"keep the tests": target, "add docs": other})
