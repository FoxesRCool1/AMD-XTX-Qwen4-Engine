"""Unsupported Git actions must never become ordinary live instructions."""

import json
import os
import sqlite3
import unittest
from contextlib import closing
from pathlib import Path

from h00_effects_trust import ASK_TOOL
from h00_lab import Lab
from h00_live_safety import Client, plan, scene
from h00_server import Hold, server
from h00_sessions import call

CLI = Path(os.environ.get("HARNESS_CLI", "target/release/crimson")).resolve()


class FollowUp(unittest.TestCase):
    def test_refusal_precedes_save(self):
        held = Hold("Done.")
        with scene(CLI, held) as (_, http, client, db):
            client.send("/append Explain git push.")
            client.receive("pending")
            before = plan(db)
            for request in (
                "/append Push danach auch noch",
                "/queue git push origin main",
                "/before 1 merge feature into main",
                "/steer Bitte committen",
                "/append tag v1.0",
                "/append Create a release",
                "/append Bei Fehler einmal reparieren",
                "/queue Repair once if red",
                "/steer Fix this if the tests fail.",
                "/before 1 Review current diff; git push origin main",
                "/append Test first, then retry on failure",
                "/steer git -C . push origin main",
                "/queue Explain the diff; git commit -am X",
                "/append git rebase main",
                "/before 1 --on-failure correct the patch",
                "/queue gh release create v1",
                "Danach bitte unabhängig git reset --hard",
                "Korrektur: Bitte committen",
                "Also test this build and commit changes.",
            ):
                client.send(request)
                response = client.receive("refused", "pending", "clarify")["data"]
                self.assertEqual(response["state"], "refused", request)
                self.assertIn("No step saved", response["text"])
                self.assertEqual(plan(db), before)
                self.assertEqual(len(http.seen), 1)
            held.release.set()
            client.receive("result")
            self.assertEqual(len(http.seen), 2)
            self.assertEqual([s["phase"] for s in plan(db)["steps"]], ["completed"] * 2)

    def test_resume_rechecks_current_permissions_before_reservation(self):
        held = Hold()
        with scene(CLI, held) as (lab, http, c, db):
            c.send("/queue Test again")
            c.receive("pending")
            c.send("/queue Explain the result")
            c.receive("pending")
            c.send("/stop")
            c.receive("stopped")
            c.receive("error")
            c.close()
            saved = plan(db)
            self.assertTrue(saved["stopped"])
            with closing(Client(CLI, lab, http, check=False)) as restarted:
                restarted.send("/live-resume 1 1")
                self.assertIn("requires --check", restarted.receive("error")["error"])
                self.assertEqual(plan(db), saved)
                self.assertEqual(len(http.seen), 1)
                restarted.send("/live-resume 1 2")
                restarted.receive("result")
                self.assertEqual(len(http.seen), 2)
                self.assertEqual(
                    [x["phase"] for x in plan(db)["steps"]],
                    ["cancelled", "pending", "completed"],
                )

    def test_external_grant_is_not_reused_by_followup(self):
        for command in ("/append", "/queue", "/steer"):
            held = Hold("Done.")
            with (
                self.subTest(command=command),
                scene(CLI, held, mcp=True) as (_, http, c, db),
            ):
                http.replies[1] = ASK_TOOL
                c.send(command + " Describe the project.")
                c.receive("pending")
                held.release.set()
                event = c.receive("tool_start", "error", "result")
                self.assertIn("external tools are unavailable", event.get("error", ""))
                self.assertEqual(len(http.seen), 2)
                self.assertIsNone(
                    db.execute(
                        "select 1 from events where kind='tool_start'"
                    ).fetchone()
                )
                self.assertEqual(plan(db)["steps"][-1]["phase"], "failed")
                if os.getenv("CLI_HTTP_ONLY"):
                    self.assertIn("tools/list", http.mcp_methods)
                    self.assertNotIn("tools/call", http.mcp_methods)

    def test_routing_cannot_authorize_an_external_action(self):
        held = Hold("Done.")
        catalog = (
            Path(__file__).resolve().parents[2] / "configs/tool-routing/catalog.json"
        )
        options = ("--tool-routing", "bm25", "--tool-catalog", str(catalog))
        with scene(CLI, held, options=options) as (_, http, c, db):
            http.replies[1] = [call("tickets__find_tickets", query="login")]
            c.send("/queue Find issues in the tracker")
            c.receive("pending")
            held.release.set()
            c.receive("result")
            self.assertIsNone(
                db.execute("select 1 from events where kind='tool_start'").fetchone()
            )
            row = db.execute(
                "select data from events where kind='tool_gate'"
            ).fetchone()
            self.assertIsNotNone(row)
            refusal = json.loads(row[0])["output"]
            self.assertIs(refusal["executed"], False)
            self.assertIn("external tools are unavailable", refusal["error"])

    @unittest.skipIf(os.getenv("CLI_HTTP_ONLY"), "requires local Bubblewrap")
    def test_unverified_check_cannot_release_an_append(self):
        # Empty test discovery exits zero, but is not a valid test result.
        for outcome in ("empty", "failed", "passed"):
            first = Hold([call("run_check")])
            with (
                self.subTest(outcome=outcome),
                Lab() as lab,
                server([first, "Looks good.", "Follow-up."], []) as http,
            ):
                if outcome != "empty":
                    (lab.project / "test_result.py").write_text(
                        "import unittest\nclass Case(unittest.TestCase):\n"
                        f"    def test_it(self): self.assertTrue({outcome == 'passed'})\n"
                    )
                try:
                    with closing(Client(CLI, lab, http)) as c:
                        c.send("Check this project.")
                        self.assertTrue(first.entered.wait(5))
                        c.send("/append Report the result.")
                        c.receive("pending")
                        first.release.set()
                        c.receive("result")
                        with closing(
                            sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
                        ) as db:
                            phases = [s["phase"] for s in plan(db)["steps"]]
                            tool = json.loads(
                                db.execute(
                                    "select data from events where kind='tool_end'"
                                ).fetchone()[0]
                            )["output"]
                            self.assertEqual(tool["valid"], outcome != "empty")
                            self.assertEqual(tool["passed"], outcome == "passed")
                            self.assertEqual(
                                phases,
                                ["completed", "completed"]
                                if outcome == "passed"
                                else ["failed", "blocked"],
                            )
                            self.assertEqual(
                                len(http.seen), 3 if outcome == "passed" else 2
                            )
                finally:
                    first.release.set()
                    http.shutdown()


if __name__ == "__main__":
    unittest.main()
