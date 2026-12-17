"""Admission, rollback and excerpt provenance with a deterministic backend."""

import json
import subprocess


def response(content):
    return {"choices": [{"message": {"content": content}, "finish_reason": "stop"}],
            "usage": {"completion_tokens": 1}}


class CompactionCases:
    def test_retention_revocation_survives_failed_replacement(self):
        replay = self.root / "replay"
        self.call("pin", "Use Q8 for KV.")
        replay.write_text(json.dumps([response("detail " * 400)]))
        self.call("run", "--replay", replay, "review first")
        self.call("unpin", "Use Q8 for KV.")
        replay.write_text(json.dumps([response("ok")]))
        self.call("run", "--replay", replay, "then reconsider")
        original = self.call("recall")
        head = self.revision("status")
        self.assertEqual(original["pins"], [])
        with self.db() as db:
            db.execute("""CREATE TRIGGER lose_compaction BEFORE INSERT ON events
                        WHEN NEW.kind = 'compact'
                        BEGIN SELECT RAISE(ABORT, 'fixture interruption'); END""")
        self.assertIn(b"fixture interruption", self.rejected("compact", "--replay", replay))
        self.assertEqual(self.revision("status"), head)
        self.assertEqual(self.call("recall"), original)
        with self.db() as db:
            self.assertEqual(db.execute("SELECT COUNT(*) FROM events WHERE kind='before_compact'").fetchone()[0], 0)
            db.execute("DROP TRIGGER lose_compaction")
        self.call("compact", "--replay", replay)
        self.assertEqual(self.call("recall")["pins"], [])

    def test_decision_archive_survives_later_rewrites_and_gc(self):
        decision = "Decision: retain the existing cursor."
        text = f"{'one ' * 500}\n{decision}\n{'two ' * 500}"
        replay = self.root / "replay"
        replay.write_text(json.dumps([response(text), response("Ready.")]))
        self.call("run", "--replay", replay, "Review.")
        replay.write_text(json.dumps([response("Ready.")]))
        self.call("run", "--replay", replay, "Use Vulkan instead.")
        self.call("fork", "work")
        original = self.call("recall")
        first = self.call("compact", "--replay", replay)["last"]
        self.assertEqual(first["excerpts"], 1)
        for i in range(4):
            self.call("run", "--replay", replay, f"Keep correction {i}.")
            self.call("compact", "--replay", replay)
        ctx = self.call("context")
        link = ctx["origins"][0]
        self.assertEqual(link["source"], first["source"])
        self.assertNotEqual(ctx["last"]["source"], first["source"])
        self.call("gc", "--keep", "1", "--apply")
        current = self.call("recall")["messages"]
        self.assertIn(decision, current[link["index"]]["content"])
        self.assertEqual(current[-2]["content"], "Keep correction 3.")
        archive = self.call("recall", "compact", str(link["source"]))
        self.assertEqual(archive["messages"][link["original_index"]]["content"], text)
        self.call("switch", "main")
        self.assertEqual(self.call("recall"), original)
        self.rejected("recall", "compact", str(link["source"]))

    def test_oversized_active_read(self):
        (self.project / "read.py").write_text("x" * 8000)
        seen = []

        def reply(req):
            seen.append(req["messages"])
            if len(seen) == 1:
                call = {"id": "a", "function": {"name": "read_range",
                                               "arguments": '{"path":"read.py"}'}}
                return {"choices": [{"message": {"tool_calls": [call]}, "finish_reason": "tool_calls"}],
                        "usage": {"completion_tokens": 1}}
            return response("done")

        flags = self.endpoint(reply, 3900)
        self.call("run", "--per-call", "64", *flags, "inspect")
        self.assertEqual(len(seen), 2)
        out = json.loads(seen[1][-1]["content"])
        self.assertEqual(seen[1][-1]["tool_call_id"], seen[1][-2]["tool_calls"][0]["id"])
        self.assertTrue(out["truncated"])
        self.assertLessEqual(len(json.dumps(seen[1]).encode()), 3900 - 1600)
        archived = self.call("recall", "compact")
        before = json.loads(archived["messages"][-1]["content"])
        self.assertEqual(before["artifact"], out["artifact"])
        self.assertGreater(len(before["preview"]), len(out["preview"]))

    def test_probe_rejection_leaves_history_and_pins_intact(self):
        replay = self.root / "replay"
        replay.write_text(json.dumps([response("detail " * 500)]))
        self.call("pin", "no changes")
        self.call("run", "--replay", replay, "task")
        replay.write_text(json.dumps([response("ok")]))
        self.call("run", "--replay", replay, "corrected")
        before = self.call("recall")
        head = self.revision("status")
        attempts = []

        def reject(req):
            attempts.append(req["messages"])
            return len(attempts) > 1

        flags = self.endpoint(lambda _: response("unused"), reject=reject)
        self.assertIn(b"cannot validate compaction", self.rejected("compact", *flags))
        self.assertLessEqual(len(attempts), 4)
        self.assertEqual(self.revision("status"), head)
        self.assertEqual(self.call("recall"), before)

    def test_failed_automatic_probes_only_block_an_oversized_prompt(self):
        replay = self.root / "replay"
        answer = "detail " * 820
        replay.write_text(json.dumps([response(answer)]))
        self.call("run", "--replay", replay, "task")
        seen, attempts = [], []

        def reject(req):
            attempts.append(req["messages"])
            return len(attempts) > 1

        def reply(req):
            seen.append(req["messages"])
            return response("ok")

        flags = self.endpoint(reply, 8192, reject=reject)
        self.call("run", "--per-call", "64", *flags, "continue")
        self.assertGreater(len(attempts), 1)
        self.assertEqual(seen, [attempts[0]])
        self.assertEqual(seen[0][-2]["content"], answer)
        self.assertIsNone(self.call("context")["last"])
        attempts.clear()
        flags = self.endpoint(reply, 4096, reject=reject)
        self.assertIn(b"cannot validate compaction",
                      self.rejected("run", "--per-call", "64", *flags, "continue"))
        self.assertGreater(len(attempts), 1)
        self.assertEqual(len(seen), 1)

    def test_protected_overflow_never_calls_model(self):
        calls = []
        self.call("pin", "keep " * 800)
        flags = self.endpoint(lambda req: calls.append(req) or response("no"), 3000)
        self.assertIn(b"protected context too large",
                      self.rejected("run", "--per-call", "64", *flags, "retain this"))
        self.assertEqual(calls, [])
        self.assertEqual(self.call("recall")["messages"][-1]["content"], "retain this")
        self.assertEqual(self.call("recall")["pins"], ["keep " * 800])

    def test_warm_followup_defers_then_rewrites_only_recent_history(self):
        seen = []
        answers = iter(["a" * 4000, "b" * 2400, "latest", "ok", "done"])

        def reply(req):
            messages = req["messages"]
            n = len(json.dumps(messages).encode())
            cached = 100 if seen else 0
            seen.append(messages)
            out = response(next(answers))
            out["usage"].update(prompt_tokens=n, prompt_tokens_details={"cached_tokens": cached})
            return out

        self.call("pin", "Keep Q8.")
        flags = ["--per-call", "64", *self.endpoint(reply, 10000)]
        for question in ["first", "second", "third"]:
            self.call("run", *flags, question)
        # 8400 usable positions. Keep the warm input just under capacity.
        self.call("run", *flags, "z" * (8200 - len(json.dumps(seen[-1]).encode())))
        context = self.call("context")
        self.assertEqual(context["deferred"]["reason"], "warm_prefix")
        self.assertIsNone(context["last"])
        self.assertEqual(seen[-1][:len(seen[-2])], seen[-2])
        self.call("run", *flags, "z" * 300)
        info = self.call("context")["last"]
        self.assertEqual(info["probes"], 1)
        self.assertGreater(info["before"], 8400)
        self.assertLessEqual(info["after"], 8400)
        self.assertGreater(info["common_prefix"], 4000)
        self.assertEqual(seen[-1][:4], seen[-2][:4])
        self.assertEqual(seen[-1][2]["content"], "a" * 4000)
        self.assertLess(len(seen[-1][4]["content"]), 384)

    def test_media_stays_with_its_original_turn(self):
        note = self.root / "note.md"
        note.write_text("do not relocate")
        seen = []
        flags = self.endpoint(lambda req: seen.append(req["messages"]) or response("ok"))
        subprocess.check_output(self.cmd("chat", "--attach", note, *flags),
                                input="first\nsecond\n/compact\nthird\n", text=True, env=self.env)
        self.assertEqual(len(seen), 3)
        for messages in seen:
            self.assertEqual(messages[1], seen[0][1])
            self.assertIn("do not relocate", messages[1]["content"][0]["text"])
        self.assertEqual(seen[-1][-1]["content"], "third")

    def test_explicit_recall_quotes_only_the_matching_assistant_line(self):
        replay = self.root / "replay"
        decision = "Decision: choose the amber queue."
        replay.write_text(json.dumps([response(f"{'x' * 1000}\n{decision}\n{'q' * 800}")]))
        self.call("run", "--replay", replay, "choose a queue")
        replay.write_text(json.dumps([response("done")]))
        self.call("run", "--replay", replay, "prefer green if available")
        first = self.call("compact", "--replay", replay)["last"]
        seen = []
        flags = self.endpoint(lambda req: seen.append(req["messages"]) or response("answer"))
        self.call("run", *flags, "What queue did you choose earlier?")
        self.assertEqual(self.call("context")["recall"]["source"], first["source"])
        self.assertEqual(seen[-1][-2]["role"], "assistant")
        self.assertIn(decision, seen[-1][-2]["content"])
        self.assertEqual(seen[-1][-1]["content"], "What queue did you choose earlier?")
        self.assertNotIn("Historical excerpt", json.dumps(self.call("recall")))
        self.call("run", *flags, "Which parser did you choose earlier?")
        self.assertNotIn("Historical excerpt", json.dumps(seen[-1]))
        self.call("run", *flags, "Inspect the queue")
        self.assertNotIn("Historical excerpt", json.dumps(seen[-1]))

    def test_candidate_cannot_overwrite_a_newer_head(self):
        replay = self.root / "replay"
        first = self.revision("pin", "keep this correction")
        replay.write_text(json.dumps([response("detail " * 400)]))
        self.call("run", "--replay", replay, "review first")
        replay.write_text(json.dumps([response("ok")]))
        self.call("run", "--replay", replay, "then reconsider")
        attempts = []

        def advance(_):
            attempts.append(1)
            if len(attempts) == 2:
                # Model a competing transaction even though the CLI normally
                # enforces a single writer. The candidate must be discarded.
                with self.db() as db:
                    db.execute("update heads set head=? where branch='main'", [first])
                    db.commit()
            return False

        flags = self.endpoint(lambda _: response("unused"), reject=advance)
        self.assertIn(b"stale compaction", self.rejected("compact", *flags))
        self.assertEqual(self.revision("status"), first)
        self.assertEqual(self.call("recall")["pins"], ["keep this correction"])
        self.assertFalse(any(c["kind"] == "compact" for c in self.call("tree")))

    def test_first_probe_failure_falls_back_to_smaller_candidate(self):
        replay = self.root / "replay"
        replay.write_text(json.dumps([response("details " * 400)]))
        self.call("run", "--replay", replay, "review")
        replay.write_text(json.dumps([response("ok")]))
        self.call("run", "--replay", replay, "keep corrections")
        attempts = []

        def fail_once(req):
            attempts.append(req["messages"])
            return len(attempts) == 2

        flags = self.endpoint(lambda _: response("unused"), reject=fail_once)
        info = self.call("compact", *flags)["last"]
        self.assertEqual(info["probes"], 2)
        self.assertGreater(info["before"], info["after"])
        self.assertEqual(self.call("recall", "compact")["messages"], attempts[0][1:])
