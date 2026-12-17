"""Pins must survive real compactions, save/load and branch changes."""
import json
import subprocess


class PinCases:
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
        rules = ["Keep the project isolated."] + [f"Use library L{i:02}." for i in range(19)]
        commands = [*("/pin " + rule for rule in rules), *turns, "/context", "/recall", "/recall compact"]
        output = subprocess.check_output(
            self.cmd("chat", "--per-call", "64", *self.endpoint(reply, 11200)),
            input="\n".join(commands) + "\n", text=True, env=self.env, timeout=15,
        )
        ctx, history, archived = [json.loads(s)["data"] for s in output.splitlines()[-3:]]
        self.assertEqual(len(seen), 1 + 2 * (len(turns) - 1))
        for messages in seen[1:]:
            self.assertIn(fact, [m.get("content") for m in messages])
            self.assertEqual(messages[0], seen[0][0])
            self.assertNotIn(rules[0], messages[0]["content"])
            frames = [m["content"].rsplit("[User pins v", 1)[1]
                      for m in messages if m["role"] == "user"
                      and "[User pins v" in m["content"]]
            self.assertEqual(len(frames), 1)
            active = json.loads(frames[0].split("\n", 1)[1].split("\n[End user pins]")[0])["active"]
            self.assertEqual([entry["text"] for entry in active], rules)
            self.assertLessEqual(len(json.dumps(messages).encode()) + 64 + 1536, 11200)
            for i, message in enumerate(messages):
                if message["role"] == "tool":
                    self.assertEqual(messages[i-1]["tool_calls"][0]["id"], message["tool_call_id"])
        self.assertEqual([m["content"] for m in history["messages"] if m["role"] == "user"], turns)
        self.assertEqual(self.call("recall")["pins"], rules)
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
            root = db.execute("select state from events where kind='compact' order by seq desc limit 1").fetchone()[0]
        book = self.saved(root)["book"]
        self.assertEqual([r["text"] for r in book["entries"] if r["active"]], rules)
        self.assertEqual(len(book["frames"]), 1)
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
