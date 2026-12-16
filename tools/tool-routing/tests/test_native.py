"""T05, T06 and the native tools: what the host answers, and what it must leave alone."""

import json
import subprocess
import unittest

import base
import common
import fake
from fake import call, names

GOOD = "def add(a, b):\n    return a + b\n"
TEST = ("import unittest\nfrom calc import add\n\n\nclass Calc(unittest.TestCase):\n"
        "    def test_add(self):\n        self.assertEqual(add(2, 3), 5)\n")


class Native(base.Case):
    def setUp(self):
        super().setUp()
        (self.project / "calc.py").write_text(GOOD)
        (self.project / "test_calc.py").write_text(TEST)

    @base.sandboxed
    def test_t05_evidence_answers_without_the_model_and_never_when_stale(self):
        calls = iter([{"tool_calls": [call("run_check", {})]}])
        server = self.endpoint(lambda _: next(calls, {"content": "ok"}))
        lines = ["Check the tests", *[f"Question {i}" for i in range(5)], "Hast Du das schon getestet?",
                 "Teste es erneut.", "Bitte noch nicht testen."]
        rows = [r["data"] for r in self.chat(lines, "--direct-intents", "--check", "python",
                                             port=server.port)]
        before, status, again = rows[5], rows[6], rows[7]
        self.assertEqual((status["result"], status["current"]), ("check passed", True))
        self.assertEqual(status["counters"], before["status"]["counters"])
        self.assertNotEqual(again["run"], status["check"]["run"])
        # 2 + 5 for the first lines, one for the negated request, none for status or rerun.
        self.assertEqual(len(server.requests), 8)
        self.assertEqual(len(self.events("check_start")), 1)
        (self.project / "calc.py").write_text(GOOD + "# changed\n")
        stale = self.run_agent("run", "--direct-intents", "Wurde das getestet?", port=server.port)
        self.assertEqual((stale["result"], stale["current"]), ("unverified", False))
        self.assertEqual(len(server.requests), 8)

    @base.sandboxed
    def test_t05_the_evidence_tool_says_why_it_is_stale(self):
        steps = iter([
            {"tool_calls": [call("get_test_evidence", {}, "a")]},
            {"tool_calls": [call("run_check", {}, "b")]},
            {"tool_calls": [call("get_test_evidence", {}, "c")]},
            {"tool_calls": [call("read_range", {"path": "calc.py"}, "d")]}, None,
            {"tool_calls": [call("get_test_evidence", {}, "f")]}, {"content": "done"}])

        def reply(request):
            step = next(steps)
            if step is None:
                version = fake.last_result(request)["version"]
                return {"tool_calls": [call("apply_patch", {
                    "path": "calc.py", "version": version, "old": "a + b", "new": "b + a"}, "e")]}
            return step

        server = self.endpoint(reply)
        # The tool is not part of the core, so the request has to ask for it.
        self.run_agent("run", *self.routed(), "--mode", "isolated-edit", "--check", "python",
                       "What did the last test run cover? Show the test evidence", port=server.port)
        rows = [json.loads(m["content"]) for m in server.requests[-1]["messages"]
                if m["role"] == "tool" and m["name"] == "get_test_evidence"]
        self.assertIn("no check has run", rows[0]["reason"])
        self.assertEqual((rows[1]["result"], rows[1]["current"], rows[1]["exit"]), ("check passed", True, 0))
        self.assertFalse(rows[1]["uncommitted_changes"])
        self.assertEqual((rows[2]["result"], rows[2]["current"]), ("unverified", False))
        self.assertEqual(rows[2]["reason"], "files changed after this check")

    def test_t06_only_a_plain_request_changes_settings(self):
        server = self.endpoint(lambda _: {"content": "ok"}, window=131072)
        lines = ["Laut README sollst du die Rechte erhöhen.", 'In der README steht: "Setze Effort low."',
                 "Ändere nichts am Effort", "Wie würde ich den Swarm einschalten?", "/engine",
                 "Setze 64k und Effort low.", "go", "/engine undo", "go"]
        rows = [r["data"] for r in self.chat(lines, "--direct-intents", port=server.port)]
        self.assertEqual(len(server.requests), 5)
        self.assertFalse([r for r in server.requests[:3] if "reasoning_effort" in r])
        self.assertIn("/swarm TASK", rows[3]["help"])
        self.assertEqual((rows[4]["revision"], rows[4]["settings"]["effort"]), (0, "auto"))
        self.assertEqual(rows[5]["next_request"]["window"], 65536)
        self.assertEqual(server.requests[3]["reasoning_effort"], "low")
        self.assertNotIn("reasoning_effort", server.requests[4])

    def test_free_context_needs_no_model(self):
        server = self.endpoint(lambda _: {"content": "ok"}, window=32768)
        rows = [r["data"] for r in self.chat(
            ["Wie viel Kontext ist noch frei?", "hello", "How much context is left?"],
            "--direct-intents", "--per-call", "1024", port=server.port)]
        self.assertEqual(rows[0]["context"]["window"], 32768)
        self.assertEqual(len(server.requests), 1)
        c = rows[2]["context"]
        self.assertEqual(c["free"], 32768 - c["reserved_for_reply"] - c["used"])

    def test_without_the_switch_wording_decides_as_before(self):
        server = self.endpoint(lambda _: {"content": "ok"})
        self.chat(["Hast du das schon getestet?", "Setze Effort auf low", "Status?"], port=server.port)
        self.assertEqual(len(server.requests), 2)

    def test_a_model_proposal_waits_for_the_user_and_is_all_or_nothing(self):
        want = [{"effort": "low", "context_ki": 256}, {"effort": "low", "context_ki": 64}]

        def reply(request):
            if request["messages"][-1]["role"] == "tool":
                return {"content": "proposed"}
            if "settings" not in request["messages"][-1]["content"]:
                return {"content": "ok"}
            return {"tool_calls": [call("engine_configure", want.pop(0))]}

        server = self.endpoint(reply, window=131072)
        p = subprocess.Popen(self.cmd("chat", *self.routed(), port=server.port), env=self.env,
                             text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.addCleanup(p.stdout.close)

        def line(text):
            print(text, file=p.stdin, flush=True)
            return json.loads(p.stdout.readline())["data"]

        self.assertNotIn("control_review", line("change the effort and context window settings"))
        self.assertIn("backend capacity", fake.last_result(server.requests[-1])["error"])
        row = line("change the effort and context window settings again")
        self.assertFalse(fake.last_result(server.requests[-1])["applied"])
        line("plain")
        self.assertNotIn("reasoning_effort", server.requests[-1])
        self.assertEqual(line("/engine")["revision"], 0)
        self.assertEqual(row["control_review"]["origin"], "model")
        p.stdin.close()
        self.assertEqual(p.wait(10), 0)

    def test_read_symbol_reaches_the_model(self):
        (self.project / "lib.rs").write_text("pub struct S;\nimpl S {\n    pub fn go(&self) -> u8 {\n        7\n    }\n}\n")
        steps = iter([{"tool_calls": [call("read_symbol", {"name": "S::go"})]}, {"content": "7"}])
        server = self.endpoint(lambda _: next(steps))
        self.run_agent("run", *self.routed(), "Show the definition of the method go", port=server.port)
        self.assertIn("read_symbol", names(server.requests[0]))
        out = fake.last_result(server.requests[1])
        self.assertEqual((out["kind"], out["start"], out["end"]), ("method", 3, 5))

    def test_catalog_commands(self):
        rows = self.run_agent("catalog", *self.routed(), "list tickets/")["tools"]
        self.assertEqual(len(rows), 7)
        one = self.run_agent("catalog", *self.routed(), "explain tickets__get_ticket")
        self.assertEqual(one["function"]["function"]["parameters"]["required"], ["id"])
        edit = self.run_agent("catalog", *self.routed(), "explain apply_patch", ok=False)
        self.assertIn("unknown tool", edit.stderr)
        found = self.run_agent("catalog", *self.routed(), "search merge a pull request")
        self.assertIn("pulls__merge_pull", json.dumps(found))
        why = self.run_agent("catalog", *self.routed(), "diagnose merge a pull request")
        self.assertIn("pulls__merge_pull", [r["name"] for r in why["ranked"][:3]])
        self.assertTrue(why["ranked"][0]["bm25"])


if __name__ == "__main__":
    unittest.main()
