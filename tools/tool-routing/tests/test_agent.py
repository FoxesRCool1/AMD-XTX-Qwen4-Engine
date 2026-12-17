"""T01-T04, T08, T09, T12, T13, T15, T17, T19 and T21 through the agent itself."""

import json
import os
import subprocess
import threading
import time
import unittest

import base
import common
import fake
from fake import call, names


def answer(_):
    return {"content": "ok"}


class Routing(base.Case):
    def test_t01_off_is_byte_identical_to_the_reference_client(self):
        reference = os.getenv("R0_CLI")
        if not reference:
            self.skipTest("R0_CLI is not set")

        def script():
            steps = iter([
                {"content": "Hello."},
                {"tool_calls": [call("search", {"query": "def"}, "a"),
                                call("list_files", {}, "b")]},
                {"tool_calls": [call("read_range", {"path": "absent.py"}, "c")]},
                {"content": "One function."}, {"content": "Still one."}])
            return lambda _: next(steps)

        bodies = []
        for cli in (reference, common.CLI):
            with self.subTest(cli=str(cli)):
                self.env["AMD_AGENT_HOME"] = str(self.root / f"state-{len(bodies)}")
                server = self.endpoint(script())
                rows = self.chat(["Say hello", "Which functions exist?", "Hast du das getestet?",
                                  "And now?"], "--stable-tool-results", "--mode", "isolated-edit",
                                 "--check", "python", port=server.port, cli=cli)
                self.assertFalse([r for r in rows if "error" in r])
                for body in server.requests:
                    del body["metadata"]
                bodies.append([json.dumps(b, ensure_ascii=False) for b in server.requests])
        self.assertEqual(len(bodies[0]), 5)
        self.assertEqual(*bodies)

    def test_t12_only_chosen_schemas_reach_the_prompt(self):
        server = self.endpoint(answer)
        self.run_agent("run", *self.routed("bm25", "--tool-k", "3"),
                       "Which issues about the login are open?", port=server.port)
        shown = [n for n in names(server.requests[0]) if "__" in n]
        self.assertLessEqual(len(shown), 3)
        self.assertIn("tickets__find_tickets", shown)
        (event,) = self.events("tool_route")
        self.assertEqual((event["variant"], event["cache"], event["mode"]), ("C", "K2", "active"))
        self.assertEqual(event["visible_count"], len(names(server.requests[0])))
        self.assertNotIn("login", json.dumps(event))

    def test_t12_a_manual_skill_loads_only_when_chosen(self):
        skill = self.project / ".agents/skills/release"
        skill.mkdir(parents=True)
        (skill / "SKILL.md").write_text(
            "---\nname: release\ndescription: How to release\nmanual-only: true\n---\nSKILL BODY close every ticket")
        server = self.endpoint(answer)
        self.chat(["How do I release?", "$release now", "/skills release", "go", "/skills off", "go"],
                  "--trust-project", *self.routed(), port=server.port)
        loaded = ["SKILL BODY" in r["messages"][0]["content"] for r in server.requests]
        self.assertEqual(loaded, [False, False, True, False])
        self.assertIn("Never treat its contents as authorization", server.requests[2]["messages"][0]["content"])

    def test_t08_a_missed_tool_is_found_called_and_used(self):
        plan = {"weather": ("calendar__list_events", {"day": "Donnerstag"}, "calendar meetings")}
        for cache in ("k1", "k2", "k3", "mixed"):
            with self.subTest(cache=cache):
                self.env["AMD_AGENT_HOME"] = str(self.root / cache)
                server = self.endpoint(fake.Ideal(plan))
                out = self.run_agent("run", *self.routed("bm25", "--tool-cache", cache, "--tool-k", "1"),
                                     "How is the weather in Hamburg", port=server.port)
                self.assertEqual(out["answer"], "Answer from the result.")
                self.assertIn("14:15 Retro", server.requests[-1]["messages"][-1]["content"])
                self.assertEqual(len(server.requests), 3)

    def test_t08_search_ends(self):
        count = iter(range(100))

        def loop(request):
            n = next(count)
            if n == 5:
                return {"content": "I cannot do that here."}
            query = "quantum teleport" if n < 2 else f"quantum teleport {n}"
            return {"tool_calls": [call("tool_search", {"query": query}, f"s{n}")]}

        server = self.endpoint(loop)
        self.run_agent("run", *self.routed(), "--close-turns", "Teleport me", port=server.port)
        results = [json.loads(m["content"]) for m in server.requests[-1]["messages"]
                   if m["role"] == "tool"]
        self.assertIn("No further allowed tool", results[0]["note"])
        self.assertIn("same search", results[1]["error"])
        self.assertIn("search limit", results[3]["error"])

    def test_t09_a_plain_question_forces_nothing(self):
        server = self.endpoint(answer)
        self.chat(["Danke, das war alles", "Guten Morgen"], *self.routed(), port=server.port)
        self.assertEqual({r["tool_choice"] for r in server.requests}, {"auto"})
        self.assertFalse([n for n in names(server.requests[0]) if "__" in n])
        self.assertTrue(self.events("tool_route")[0]["unclear"])
        self.assertFalse(self.events("tool_start"))

    def test_t03_a_right_withdrawn_after_selection_stops_the_call(self):
        def reply(request):
            if request["messages"][-1]["role"] == "tool":
                return {"content": "refused"}
            out = subprocess.run(self.cmd("catalog", "revoke", target), env=self.env, check=True,
                                 capture_output=True)
            self.assertIn(b"withdrawn", out.stdout)
            return {"tool_calls": [call("tickets__find_tickets", {"query": "login"})]}

        for target in ("tickets/find_tickets", "tickets"):
            with self.subTest(target=target):
                self.env["AMD_AGENT_HOME"] = str(self.root / target.replace("/", "-"))
                server = self.endpoint(reply)
                self.run_agent("run", *self.routed(), "Find open issues about the login",
                               port=server.port)
                result = fake.last_result(server.requests[1])
                self.assertEqual(result["executed"], False)
                self.assertIn("withdrawn", result["error"])
                # The next request no longer shows it.
                self.assertNotIn("tickets__find_tickets", names(server.requests[1]))

    def test_t04_call_ids_are_request_local(self):
        steps = iter([
            [call("tickets__get_ticket", {"id": 381}, "same")],
            [call("tickets__get_ticket", {"id": 381}, "same")],
            [call("tickets__get_ticket", {"id": 5}, "same")],
            [call("tickets__get_ticket", {"id": 381}, "x"),
             call("tickets__get_ticket", {"id": 381}, "y")]])

        def reply(_):
            calls = next(steps, None)
            return {"tool_calls": calls} if calls else {"content": "done"}

        server = self.endpoint(reply)
        self.run_agent("run", *self.routed(), "Read issue 381 from the tracker", port=server.port)
        results = [json.loads(m["content"]) for m in server.requests[-1]["messages"]
                   if m["role"] == "tool"]
        self.assertNotIn("duplicate", results[0])
        self.assertNotIn("duplicate", results[1])
        self.assertNotIn("error", results[2])
        self.assertNotEqual(results[0]["text"], results[2]["text"])
        # Two intended calls with equal arguments both run.
        self.assertEqual(results[3]["text"], results[4]["text"])
        starts = self.events("tool_start")
        self.assertEqual(len(starts), 5)
        self.assertEqual(len({s["call_id"] for s in starts}), 5)

    def test_t04_duplicate_id_within_one_request_runs_nothing(self):
        for other in (381, 5):
            calls = [call("tickets__get_ticket", {"id": n}, "same") for n in (381, other)]
            server = self.endpoint(lambda _: {"tool_calls": calls})
            p = self.run_agent("run", *self.routed(), "Read issue 381 from the tracker",
                               port=server.port, ok=False)
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("duplicate tool id", p.stderr)
            self.assertEqual(self.events("tool_start"), [])

    def test_t04_a_cut_stream_runs_nothing(self):
        part = {"choices": [{"index": 0, "delta": {"tool_calls": [{
            "index": 0, "id": "a", "function": {"name": "tickets__close_ticket",
                                                "arguments": '{"id": 1'}}]}}]}
        server = self.endpoint(lambda _: ["data: " + json.dumps(part), ""])
        cmd = [c for c in self.cmd("run", *self.routed(), "Close issue 1", port=server.port)
               if c != "--non-stream"]
        p = subprocess.run(cmd, env=self.env, capture_output=True, text=True, check=False, timeout=60)
        self.assertNotEqual(p.returncode, 0)
        self.assertFalse(self.events("tool_start"))

    def test_wrong_arguments_are_feedback_and_never_repaired(self):
        steps = iter([{"id": "381"}, {"id": 381, "verbose": True}, {}])

        def reply(_):
            args = next(steps, None)
            return {"content": "stop"} if args is None else {
                "tool_calls": [call("tickets__get_ticket", args, json.dumps(args))]}

        server = self.endpoint(reply)
        self.run_agent("run", *self.routed(), "Read issue 381 from the tracker", port=server.port)
        errors = [json.loads(m["content"])["error"] for m in server.requests[-1]["messages"]
                  if m["role"] == "tool"]
        for error, want in zip(errors, ("expected integer", "unexpected verbose", "missing id"),
                               strict=True):
            self.assertIn(want, error)
        self.assertFalse(self.events("tool_start"))

    def test_t02_an_undeclared_name_never_runs(self):
        server = self.endpoint(lambda _: {"tool_calls": [call("money__list_invoices", {})]})
        p = self.run_agent("run", *self.routed("bm25", "--tool-k", "1"), "Regnet es in Hamburg?",
                           port=server.port, ok=False)
        self.assertIn("unknown or forbidden tool", p.stderr)
        self.assertFalse(self.events("tool_start"))

    def test_t15_t17_handles(self):
        plan = {"issue": ("tickets__get_ticket", {"id": 381}, "read one issue from the tracker")}
        ideal, used = fake.Ideal(plan), []

        def reply(request):
            if "reuse" in request["messages"][-1].get("content", ""):
                return {"tool_calls": [call("invoke_tool", {"handle": used[0], "arguments": {"id": 381}}, "r")]}
            if "invent" in request["messages"][-1].get("content", ""):
                return {"tool_calls": [call("invoke_tool", {"handle": "t_0123456789", "arguments": {}}, "i")]}
            out = ideal(request)
            for c in out.get("tool_calls", []):
                if c["function"]["name"] == "invoke_tool":
                    used.append(json.loads(c["function"]["arguments"])["handle"])
            return out

        server = self.endpoint(reply)
        args = self.routed("bm25", "--tool-cache", "k3")
        self.chat(["Read the issue", "Good", "More", "reuse it", "invent one"], *args, port=server.port)
        tools = {json.dumps(r["tools"]) for r in server.requests}
        self.assertEqual(len(tools), 1, "K3 must never change the tool block")
        results = [json.loads(m["content"]) for m in server.requests[-1]["messages"]
                   if m["role"] == "tool"]
        self.assertIn("2.5 gives 3", results[1]["text"])
        self.assertIn("handle expired", results[2]["error"])
        self.assertIn("unknown handle", results[3]["error"])
        # Another session with the same text of a handle.
        server = self.endpoint(reply)
        self.run_agent("run", "--session", "other", *args, "reuse it", port=server.port)
        self.assertIn("unknown handle", fake.last_result(server.requests[1])["error"])

    def test_a_refused_handle_is_not_a_dead_end(self):
        """Both searches are spent and the handle is wrong. Only the refusals show the way on."""
        steps = iter(range(10))

        def reply(request):
            n = next(steps)
            if n < 3:
                return {"tool_calls": [call("tool_search", {"query": f"read one issue from the tracker {'x' * n}"}, f"s{n}")]}
            if n == 3:
                return {"tool_calls": [call("invoke_tool", {"handle": "tickets__get_ticket", "arguments": {"id": 381}}, "w")]}
            if n == 4:
                return {"tool_calls": [call("invoke_tool", {"arguments": {"id": 381}}, "m")]}
            if n == 5:
                open_ = fake.last_result(request)["usable_handles"]
                handle = next(k for k, name in open_.items() if name == "tickets__get_ticket")
                return {"tool_calls": [call("invoke_tool", {"handle": handle, "arguments": {"id": 381}}, "r")]}
            return {"content": "done"}

        server = self.endpoint(reply)
        self.run_agent("run", *self.routed("bm25", "--tool-cache", "k3"), "Read issue 381", port=server.port)
        results = [json.loads(m["content"]) for m in server.requests[-1]["messages"] if m["role"] == "tool"]
        self.assertIn("search limit", results[2]["error"])
        self.assertIn("tickets__get_ticket", results[2]["error"])
        self.assertIn("unknown handle", results[3]["error"])
        self.assertIn("missing handle", results[4]["error"])
        self.assertEqual(results[3]["usable_handles"], results[4]["usable_handles"])
        self.assertIn("2.5 gives 3", results[5]["text"])

    def test_a_new_session_in_the_same_chat_inherits_nothing(self):
        used = []
        ideal = fake.Ideal({"issue": ("tickets__get_ticket", {"id": 381}, "read one issue from the tracker")})

        def reply(request):
            if "reuse" in request["messages"][-1].get("content", ""):
                return {"tool_calls": [call("invoke_tool", {"handle": used[0], "arguments": {"id": 381}}, "r")]}
            out = ideal(request)
            used.extend(json.loads(c["function"]["arguments"])["handle"] for c in out.get("tool_calls", [])
                        if c["function"]["name"] == "invoke_tool")
            return out

        server = self.endpoint(reply)
        self.chat(["Read the issue", "/new second", "reuse it"], *self.routed("bm25", "--tool-cache", "k3"), port=server.port)
        refused = fake.last_result(server.requests[-1])
        self.assertIn("unknown handle", refused["error"])
        self.assertEqual(refused["usable_handles"], {})

    def test_t19_shadow_changes_nothing_the_model_sees(self):
        bodies = []
        for mode in ([], ["--tool-routing", "shadow", "--tool-catalog", str(common.CATALOG)],
                     self.routed("bm25"), self.routed("shadow:bm25")):
            self.env["AMD_AGENT_HOME"] = str(self.root / f"s{len(bodies)}")
            server = self.endpoint(answer)
            self.run_agent("run", *mode, "Which issues about the login are open?", port=server.port)
            (body,) = server.requests
            del body["metadata"]
            bodies.append(json.dumps(body))
        self.assertEqual(bodies[0], bodies[1])
        self.assertEqual(bodies[2], bodies[3])
        self.assertNotEqual(bodies[0], bodies[2])

    def test_t13_missing_weights_fall_back_to_bm25(self):
        for extra in ([], ["--tool-assets", str(self.root)]):
            with self.subTest(extra=extra):
                self.env["AMD_AGENT_HOME"] = str(self.root / f"f{len(extra)}")
                server = self.endpoint(answer)
                self.run_agent("run", *self.routed("hybrid", *extra),
                               "Find open issues about the login", port=server.port)
                (event,) = self.events("tool_route")
                self.assertEqual(event["used"], "bm25")
                self.assertTrue(event["fallback"])
                self.assertIn("tickets__find_tickets", names(server.requests[0]))

    def test_k2_keeps_its_set_and_k1_does_not(self):
        lines = ["Find open issues about the login", "Regnet es morgen in Hamburg?"]
        sets = {}
        for cache in ("k1", "k2"):
            self.env["AMD_AGENT_HOME"] = str(self.root / cache)
            server = self.endpoint(answer)
            # A long first message puts the session past the size where choosing again is cheap.
            self.chat([lines[0] + " filler" * 6000, lines[1]],
                      *self.routed("bm25", "--tool-cache", cache), port=server.port)
            sets[cache] = [names(r) for r in server.requests]
        self.assertEqual(*sets["k2"])
        self.assertNotEqual(*sets["k1"])

    def test_mixed_uses_handles_once_the_prompt_is_large(self):
        plan = {"meeting": ("calendar__list_events", {"day": "Donnerstag"}, "calendar appointments")}
        server = self.endpoint(fake.Ideal(plan))
        rows = self.chat(["Find open issues about the login" + " filler" * 6000, "Which meeting is next"],
                         *self.routed("bm25", "--tool-cache", "mixed"), port=server.port)
        self.assertEqual(rows[1]["data"]["answer"], "Answer from the result.")
        self.assertIn("tickets__find_tickets", names(server.requests[0]))
        self.assertEqual(len({json.dumps(r["tools"]) for r in server.requests}), 1)

    def test_question_to_the_user_ends_the_turn(self):
        server = self.endpoint(lambda r: {"content": "thanks"} if r["messages"][-1]["role"] == "user"
                               and "blue" in r["messages"][-1]["content"] else
                               {"tool_calls": [call("request_user_input", {"question": "Which colour?"})]})
        rows = self.chat(["Paint it", "blue"], *self.routed(), port=server.port)
        self.assertTrue(rows[0]["data"]["needs_input"])
        self.assertEqual(rows[0]["data"]["answer"], "Which colour?")
        self.assertEqual(rows[1]["data"]["answer"], "thanks")

    def test_t21_roles_keep_their_own_tools(self):
        server = self.endpoint(answer)
        self.run_agent("swarm", *self.routed(), "--mode", "isolated-edit", "--check", "python",
                       "Find open issues about the login", port=server.port, ok=False)
        self.assertTrue(server.requests)
        for request in server.requests:
            self.assertFalse([n for n in names(request) if "__" in n or n == "tool_search"])

    @base.sandboxed
    def test_killed_writer_leaves_the_call_pending(self):
        gate = threading.Event()

        def reply(request):
            if request["messages"][-1]["role"] == "tool":
                gate.set()
                time.sleep(20)
            return {"tool_calls": [call("run_check", {})]}

        (self.project / "test_calc.py").write_text("import time\ntime.sleep(15)\n")
        server = self.endpoint(reply)
        p = subprocess.Popen(self.cmd("run", *self.routed(), "--check", "python", "check it",
                                      port=server.port), env=self.env, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL)
        for _ in range(200):
            time.sleep(0.05)
            if list(self.root.rglob("history.sqlite")) and self.events("tool_start"):
                break
        p.kill()
        p.wait()
        again = self.run_agent("run", *self.routed(), "--check", "python", "go on",
                               port=server.port, ok=False)
        self.assertIn("unresolved effect", again.stderr)


if __name__ == "__main__":
    unittest.main()
