"""Optional controller, private drafts and independent read groups."""

import json
import os
import subprocess
from pathlib import Path


def response(*calls):
    choice = {"message": {"content": "done"}, "finish_reason": "stop"}
    if calls:
        choice = {
            "message": {
                "tool_calls": [
                    {
                        "id": f"tool-{i}",
                        "function": {"name": name, "arguments": json.dumps(args)},
                    }
                    for i, (name, args) in enumerate(calls)
                ]
            },
            "finish_reason": "tool_calls",
        }
    return {"choices": [choice], "usage": {"completion_tokens": 2}}


class ExperimentCases:
    def test_numeric_diagnostics_and_live_git_branch(self):
        def diagnostic(*args):
            p = subprocess.run(self.cmd("run", "--diagnostics", *args), check=True,
                               env=self.env, capture_output=True, text=True)
            self.assertNotIn("sensitive question", p.stderr)
            return json.loads(p.stdout)["data"], [json.loads(line) for line in
                    p.stderr.splitlines() if line.startswith("{")]

        args = self.endpoint(lambda _: response())
        _, rows = diagnostic(*args, "sensitive question")
        reply = next(row for row in rows if row["route"] == "agent_completion")
        self.assertEqual(reply["generated_tokens"], 2)
        self.assertIsNone(reply["reused_tokens"])

        def git(*args):
            subprocess.run(["git", "-c", "user.name=Fixture", "-c", "user.email=test@example.org",
                            "-c", "core.hooksPath=/dev/null", *args], cwd=self.project,
                           check=True, env={"PATH": os.environ["PATH"], "HOME": str(self.root),
                                          "GIT_CONFIG_NOSYSTEM": "1"})

        git("init", "-q", "-b", "fixture")
        (self.project / "test_ok.py").write_text(
            "import unittest\nclass Test(unittest.TestCase):\n def test_ok(self): pass\n")
        # Use a fresh session after the source fixture has been installed.
        self.assertTrue(self.call("check", "--session", "proof", "--check", "python")["passed"])
        request = ["--backend", "native", "--session", "proof", "--model", "absent", "Did you test it?"]
        # No resolvable commit yet. Creating it cannot validate an earlier check.
        self.assertFalse(diagnostic(*request)[0]["current"])
        git("commit", "-qm", "base", "--allow-empty")
        self.assertFalse(diagnostic(*request)[0]["current"])
        self.assertTrue(self.call("check", "--session", "proof", "--check", "python")["passed"])
        answer, rows = diagnostic(*request)
        self.assertTrue(answer["current"])
        self.assertEqual(len(rows), 1)
        for key in ["agent_count", "generated_tokens", "prompt_tokens", "reused_tokens"]:
            self.assertEqual(rows[0][key], 0)
        # Same commit and files, different branch.
        git("branch", "changed")
        git("symbolic-ref", "HEAD", "refs/heads/changed")
        self.assertFalse(diagnostic(*request)[0]["current"])

    def test_direct_evidence_checks_live_files_and_artifact(self):
        path = self.project / "test_unit.py"
        code = "import unittest\nclass Test(unittest.TestCase):\n def test_ok(self): pass\n"
        path.write_text(code)
        check = self.call("check", "--check", "python")
        self.assertTrue(check["passed"])
        def direct():
            return self.call("run", "--backend", "native", "--model", "absent", "Did you test it?")
        self.assertTrue(direct()["current"])
        path.write_text(code+"# changed")
        self.assertFalse(direct()["current"])
        path.write_text(code)
        self.assertTrue(direct()["current"])
        next(self.root.rglob(check["artifact"])).unlink()
        self.assertFalse(direct()["current"])

    def dialogue(self, lines, *args):
        p = subprocess.run(
            self.cmd("chat", *args),
            input=lines,
            text=True,
            env=self.env,
            check=True,
            capture_output=True,
            timeout=15,
        )
        return [json.loads(row) for row in p.stdout.splitlines()]

    def events(self, kind):
        with self.db() as db:
            return [
                json.loads(v)
                for (v,) in db.execute(
                    "select data from events where kind=? order by seq", (kind,)
                )
            ]

    def test_draft_context_private_until_submit_and_replaced(self):
        seen = []

        def observe(req):
            seen.append(req)
            return False

        args = self.endpoint(lambda _: response(), reject=observe)
        rows = self.dialogue(
            "/draft private-canary\n/draft accepted\n/submit\n/draft private-canary\n/status\n/submit\n",
            *args,
            "--draft-context",
        )
        self.assertEqual(len(seen), 1)
        self.assertEqual(seen[0]["messages"][-1]["content"], "accepted")
        self.assertEqual(rows[0]["data"]["prefill_tokens"], 0)
        self.assertEqual(rows[2]["data"]["answer"], "done")
        self.assertIn("no draft", rows[-1]["error"])
        edited = self.dialogue(
            "/draft private-canary\n/submit changed\n/submit\n",
            *args,
            "--draft-context",
        )
        self.assertIn("use /draft", edited[1]["error"])
        self.assertIn("no draft", edited[2]["error"])
        self.assertEqual([v["instruction"] for v in self.events("user")], ["accepted"])
        for path in (self.root / "state").rglob("*"):
            if path.is_file():
                self.assertNotIn(b"private-canary", path.read_bytes())

    def test_draft_limits_and_explicit_retest(self):
        (self.project / "test_simple.py").write_text(
            "import unittest\nclass Test(unittest.TestCase):\n def test_ok(self): pass\n"
        )
        self.assertIn("disabled", self.dialogue("/draft first\n")[0]["error"])
        rows = self.dialogue(
            "/draft secret\n/submit\n", "--draft-prefill", "--port", "1"
        )
        self.assertIn("requires native", rows[0]["error"])
        self.assertIn("no draft", rows[1]["error"])
        # An unreachable engine would fail any attempted model call.
        rows = self.dialogue(
            "/draft test again\n/submit\n/draft status\n/submit\n/draft test again\n/submit\n",
            "--draft-context",
            "--port",
            "1",
            "--check",
            "python",
        )
        self.assertTrue(rows[1]["data"]["passed"])
        self.assertTrue(rows[3]["data"]["current"])
        self.assertTrue(rows[5]["data"]["passed"])
        self.assertEqual(len(self.events("check_end")), 2)
        self.assertFalse(self.events("request"))

    def test_overlap_only_for_independent_uncached_reads(self):
        a = ("read_range", {"path": "a.py"})
        b = ("read_range", {"path": "b.py"})
        for name in ("a.py", "b.py"):
            (self.project / name).write_text("value = 1")
        patch = (
            "apply_patch",
            {"path": "new.py", "version": "new", "old": "", "new": "x=1"},
        )
        replies = iter([response(a, a), response(a, b), response(b, patch), response()])
        args = self.endpoint(lambda _: next(replies))
        status = self.call(
            "run", *args, "--tool-overlap", "--mode", "isolated-edit", "read and edit"
        )["status"]
        self.assertEqual(status["counters"]["reused"], 3)
        self.assertTrue(status["changed"])
        self.assertFalse(self.events("reads_overlap"))

    def test_shadow_controls_and_explicit_fallback(self):
        requests = []

        def reply(req):
            requests.append(req)
            return response()

        config = {"decision_mode": "shadow"}
        args = self.endpoint(reply, engine=config)
        doctor = json.loads(
            subprocess.check_output(self.cmd("doctor", *args), env=self.env)
        )
        if not doctor["blink_build"]:
            self.skipTest("build with cli/blink")
        shadow = [*args, "--shadow", self.root / "missing"]
        self.call("run", *shadow, "--effort", "off", "first")
        self.call("run", *shadow, "--reference", "second")
        self.call("resume", *shadow)
        config["reasoning_budget"] = 0
        self.call("run", *shadow, "explicit server budget")
        del config["reasoning_budget"]
        self.assertFalse(self.events("decision"))
        self.call("run", *shadow, "needs a model")
        self.assertEqual(
            [d["reason"] for d in self.events("decision")], ["model_mismatch"]
        )
        self.assertFalse(requests[0]["chat_template_kwargs"]["enable_thinking"])
        self.assertEqual(len(requests), 5)
        for req in requests:
            self.assertEqual(req["amd_decision"]["mode"], "disabled")
        self.call("run", *args, "disabled again")
        self.assertNotIn("amd_decision", requests[-1])
        self.assertEqual(len(self.events("decision")), 1)

    def test_real_shadow_one_per_turn_and_damaged_bundle(self):
        if not os.getenv("HARNESS_DIAGNOSTIC"):
            self.skipTest("set HARNESS_DIAGNOSTIC to a local Blink diagnostic")
        bundle = Path(os.environ["HARNESS_DIAGNOSTIC"])
        manifest = json.loads((bundle / "manifest.json").read_text())
        self.env.setdefault("AMD_DECISION_ASSETS", "runs/decision/assets")
        config = {
            "ngram": {
                "primary_sha256": manifest["engine"],
                "file_sha256": manifest["ple"],
                "template_sha256": manifest["template"],
            }
        }
        requests = []

        def reply(req):
            requests.append(req)
            return response(("list_files", {})) if len(requests) == 1 else response()

        args = self.endpoint(reply, engine=config)
        self.dialogue("first\nstatus\nsecond\n", *args, "--shadow", bundle)
        events = self.events("decision")
        self.assertEqual(len(events), 2)
        for d in events:
            self.assertIn(d["proposal"], manifest["actions"])
            self.assertFalse(d["eligible"] or d["applied"])
        self.assertEqual(len(requests), 3)
        self.assertEqual(requests[1]["messages"][-1]["role"], "tool")
        bad = self.root / "bad"
        bad.mkdir()
        (bad / "manifest.json").write_text(json.dumps(manifest))
        (bad / "weights.bin").write_bytes(b"bad")
        self.call("run", *args, "--shadow", bad, "third")
        self.assertEqual(self.events("decision")[-1]["reason"], "bundle_unavailable")
        config["ngram"]["template_sha256"] = "0" * 64
        self.call("run", *args, "--shadow", bundle, "fourth")
        self.assertEqual(self.events("decision")[-1]["reason"], "model_mismatch")
        self.assertEqual(len(requests), 5)
        for req in requests:
            self.assertFalse(
                {"reasoning_effort", "chat_template_kwargs", "amd_decision"}
                & req.keys()
            )
