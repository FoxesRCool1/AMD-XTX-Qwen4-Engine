import json
import re
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from swarm_edges import budget, isolation, lengths


class TestProbes(unittest.TestCase):
    def setUp(self):
        self.client = SimpleNamespace(
            model="m", meta={"seqs": 1, "seq_ctx": 262144}, drained=dict
        )
        self.requests = []

    def serve(self, c, b, ids):
        self.requests.append(b)
        timings = {
            "swarm": {"generation": len(self.requests)},
            "cache_n": 0,
            "predicted_n": 4,
        }
        text = b["messages"][0]["content"]
        ticket = re.search(r'"ticket":(\d+)', text)
        if ticket:
            return {"content": ticket.group(1)}, {"timings": timings}
        if text.startswith("Count"):
            timings["cache_events"] = [
                {"kind": "park", "reason": "handover", "tokens": b["swarm"]["workflow"]}
            ]
        if "previous" in b["swarm"]:
            timings["cache_n"] = len(ids) - 1
        return {"content": "x"}, {"timings": timings}

    def test_positions(self):
        def tokens(c, b):
            return range(len(b["messages"][0]["content"].split()) + 22)

        with (
            patch("swarm_edges.render", tokens),
            patch("swarm_edges.stream", self.serve),
            patch("swarm_edges.report"),
        ):
            lengths(self.client, True)
            self.assertEqual(len(self.requests), 9)
            self.assertEqual(
                self.requests[-1]["swarm"]["finished"],
                [{"branch": "C", "generation": 8}],
            )
            self.client.meta["seq_ctx"] = 131072
            budget(self.client, True)
            self.assertEqual(len(self.requests[-1]["swarm"]["finished"]), 4)

    def test_isolation(self):
        self.client.meta["seqs"] = 2

        def tokens(c, b):
            return [0] * 5000 + list(b["messages"][0]["content"][-95:])

        with (
            patch("swarm_edges.render", tokens),
            patch("swarm_edges.stream", self.serve),
            patch("swarm_edges.report") as log,
        ):
            isolation(self.client, True)
            self.assertTrue(
                all(b.get("cache_prompt") is False for b in self.requests[:4])
            )
            self.assertEqual(len(self.requests), 11)
            self.assertEqual(self.requests[4]["swarm"]["branch"], "P")
            self.assertEqual(len(self.requests[7]["swarm"]["finished"]), 2)
            self.assertNotIn(
                "71493", json.dumps([r.kwargs for r in log.call_args_list])
            )
