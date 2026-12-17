"""Model changes, untrusted calibration and deterministic fallback on loopback."""

import json
import os
import unittest
from pathlib import Path

import base
import common
import fake


class Profiles(base.Case):
    def test_m27_damaged_bundle_keeps_explicit_commands_and_bm25(self):
        bad = self.root / "bad"
        bad.mkdir()
        (bad / "bundle.json").write_text("{}")
        (bad / "bundle.sha256").write_text("0" * 64)
        assets = (
            ["--tool-assets", str(common.assets())] if os.getenv("MA09_BUNDLE") else []
        )
        server = self.endpoint(lambda _: {"content": "ok"})
        rows = self.chat(
            ["/status", "Find open issues about login.", "/status"],
            *self.routed("adaptive", "--tool-bundle", str(bad), *assets),
            "--diagnostics",
            port=server.port,
        )
        self.assertTrue(all("data" in row for row in rows), rows)
        self.assertEqual(len(server.requests), 1)
        self.assertIn("tickets__find_tickets", fake.names(server.requests[0]))
        self.assertNotIn("controller", server.requests[0]["metadata"])
        (route,) = self.events("tool_route")
        self.assertEqual(route["used"], "bm25")
        self.assertTrue(route["fallback"])
        self.assertTrue(route["candidate"]["fallback"])
        if assets:
            self.assertEqual(route["candidate"]["used"], "hybrid")
            self.assertIn("bundle checksum", route["candidate"]["fallback"])
        else:
            self.assertEqual(route["candidate"]["used"], "bm25")
        self.assertFalse(route["candidate"]["applied"])
        self.assertFalse(route["quality"]["calibrated"])
        self.assertIsNone(route["quality"]["bundle"])
        (request,) = self.events("request")
        signals = request["controller"]
        self.assertEqual(signals["version"], 2)
        self.assertEqual(signals["binding"], route["quality"]["binding"])
        self.assertEqual(signals["input_limit"] - signals["input"], signals["free"])
        self.assertEqual(signals["schemas"]["count"], len(server.requests[0]["tools"]))
        self.assertGreater(signals["schemas"]["token_delta"], 0)
        self.assertIsNone(signals["cost"]["failure_rate"])
        self.assertIsNone(signals["cost"]["prefill_tps"])
        self.assertFalse(signals["effective"]["streaming"])
        self.assertFalse(self.events("tool_start"))

    @unittest.skipUnless(
        os.getenv("MA09_BUNDLE"), "requires local trained relevance head and Blink"
    )
    def test_m25_unverified_candidate_never_controls_the_prompt(self):
        directory = Path(os.environ["MA09_BUNDLE"])
        # A local label and matching checksum do not attest downstream quality.
        head = json.loads((directory / "bundle.json").read_text())
        head["purpose"] = "candidate"
        changed = self.root / "candidate"
        changed.mkdir()
        data = changed / "bundle.json"
        data.write_text(json.dumps(head))
        (changed / "bundle.sha256").write_text(common.sha(data))
        query = "Find open issues about login."
        reference = self.endpoint(lambda _: {"content": "ok"})
        self.run_agent("run", *self.routed(), query, port=reference.port)
        self.env["AMD_AGENT_HOME"] = str(self.root / "another")
        engine = {"worker_epoch": 1}

        def reply(_):
            if len(server.requests) == 2:
                engine["worker_epoch"] = 2
            return {"content": "ok"}

        server = self.endpoint(reply, engine=engine)
        rows = self.chat(
            [query] * 3,
            *self.routed(
                "adaptive",
                "--tool-bundle",
                str(changed),
                "--tool-assets",
                str(common.assets()),
            ),
            port=server.port,
        )
        self.assertTrue(all("data" in row for row in rows), rows)
        self.assertEqual(len(server.requests), 3)
        for request in server.requests:
            self.assertEqual(request["tools"], reference.requests[0]["tools"])
        a, again, b = self.events("tool_route")
        for route in (a, again, b):
            self.assertEqual(route["used"], "bm25")
            self.assertEqual(route["candidate"]["used"], "adaptive")
            self.assertFalse(route["candidate"]["applied"])
            self.assertFalse(route["quality"]["calibrated"])
            self.assertEqual(route["quality"]["bundle"], common.sha(data))
        self.assertEqual(a["quality"]["key"], again["quality"]["key"])
        self.assertNotEqual(a["quality"]["key"], b["quality"]["key"])
        self.assertEqual(a["quality"]["encoder_space"], b["quality"]["encoder_space"])
        self.assertEqual([x["embeddings"] for x in (a, again, b)], [1, 0, 0])
        x, y, z = [r["controller"] for r in self.events("request")]
        self.assertIsNone(x["cost"]["failure_rate"])
        self.assertEqual(y["cost"]["failure_rate"], 0.0)
        self.assertNotEqual(y["cost"]["profile"], z["cost"]["profile"])
        self.assertIsNone(z["cost"]["failure_rate"])
        self.assertIsNone(z["quality"]["tool_selection"])
        self.assertFalse(self.events("tool_start"))


if __name__ == "__main__":
    unittest.main()
