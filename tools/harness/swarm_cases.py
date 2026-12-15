"""Real CLI, isolated trees, a scripted model and real approved Python checks."""

import json
import subprocess
import threading
import time

FLAGS = ["--mode", "isolated-edit", "--check", "python", "--per-call", "256"]
ORIGINAL = "def add(a, b):\n    return a - b\n"
TEST = """import unittest
from calc import add

class TestCounterexample(unittest.TestCase):
    def test_negative(self):
        self.assertEqual(add(2, -3), -1)
"""
CONTRACT = "Preserve integer addition, including negative numbers."
ENGINE = {
    "seqs": 2,
    "kv_hot": 32768,
    "park": 3,
    "park_budget_bytes": 1 << 20,
    "checkpoint_capacity_bytes": 1 << 20,
    "resident_host_kv_bytes": 0,
    "host_cache_budget_bytes": None,
}


def response(content="", tool=None, **timings):
    message = {"content": content}
    if tool:
        name, args = tool
        message["tool_calls"] = [
            {
                "id": "local-" + name,
                "function": {"name": name, "arguments": json.dumps(args)},
            }
        ]
    return {
        "choices": [
            {"message": message, "finish_reason": "tool_calls" if tool else "stop"}
        ],
        "usage": {
            "completion_tokens": 8,
            "prompt_tokens_details": {"cached_tokens": 0},
        },
        "timings": {
            "cache_memory": {"peak_bytes": 0, "total_bytes": 0},
            "park_refused": False,
            **timings,
        },
    }


class Roles:
    def __init__(self, test=TEST, verdict="APPROVE", paired=False):
        self.test = test
        self.verdict = verdict
        self.calls = {r: [] for r in "PABC"}
        self.read = {}
        self.barrier = threading.Barrier(2, timeout=5) if paired else None

    def __call__(self, req):
        role = req["metadata"]["branch_id"].rsplit("_", 1)[-1]
        calls = self.calls[role]
        calls.append(req)
        if role == "P":
            if len(calls) == 1:
                return response(CONTRACT)
            # P has been fully evicted. The rerendered P history must suffice.
            return response("APPROVE", resume="reset", prompt_n=5555, prefix_n=0)
        if role == "C":
            return response(self.verdict, evicted_n=1)
        if len(calls) == 1:
            if self.barrier and req.get("swarm_pair"):
                self.barrier.wait()
            return response(tool=("read_range", {"path": "calc.py"}))
        if len(calls) == 2:
            read = json.loads(req["messages"][-1]["content"])
            self.read[role] = read
            if role == "A":
                patch = {
                    "path": "calc.py",
                    "version": read["version"],
                    "old": "a - b",
                    "new": "a + b",
                }
            else:
                patch = {
                    "path": "test_calc.py",
                    "version": "new",
                    "old": "",
                    "new": self.test,
                }
            return response(tool=("apply_patch", patch))
        return response("Ready")


class SwarmCases:
    def swarm_command(self, roles, paired=False):
        (self.project / "calc.py").write_text(ORIGINAL)
        flags = self.endpoint(roles, engine=ENGINE if paired else None)
        return ["swarm2" if paired else "swarm", *FLAGS, *flags, "Fix add"]

    def test_swarm_independent_read_and_parent_replay(self):
        roles = Roles(paired=True)
        args = self.swarm_command(roles, paired=True)
        data = self.call(*args)
        report = data["report"]
        self.assertEqual(roles.read["A"], roles.read["B"])
        self.assertIn("return a - b", roles.read["B"]["preview"])
        self.assertEqual(roles.read["B"]["snapshot"], report["base"])
        for role in "ABC":
            self.assertIn(CONTRACT, roles.calls[role][0]["messages"][-1]["content"])
        self.assertIn(CONTRACT, str(roles.calls["P"][-1]["messages"]))
        self.assertNotIn("return a + b", str(roles.calls["B"]))
        self.assertEqual(report["parent_return"]["fresh"], 5555)
        self.assertEqual(report["parent_return"]["resume"], "reset")
        self.assertEqual(report["shared_windows"], 0)
        if report["width"] == 2:
            pair = [roles.calls[r][0]["swarm_pair"] for r in "AB"]
            self.assertEqual(pair[0]["group"], pair[1]["group"])
            self.assertEqual([p["role"] for p in pair], ["A", "B"])
        else:
            # Hosts with fewer than four CPUs or insufficient RAM stay serial.
            self.assertNotIn("swarm_pair", roles.calls["A"][0])
        self.assertEqual(
            report["candidate"]["reproduced"],
            ["test_calc.TestCounterexample.test_negative"],
        )
        for key in ("green", "final", "candidate"):
            self.assertEqual(report[key]["snapshot"], data["status"]["snapshot"])
        self.assertFalse(report["red"]["passed"])
        self.assertTrue(data["status"]["current"])
        self.assertIn(
            b"no running workflow",
            self.rejected("correct", str(report["workflow"]), "late"),
        )
        self.assertEqual((self.project / "calc.py").read_text(), ORIGINAL)

    def test_swarm_reviewer_veto_discards_candidate(self):
        roles = Roles(verdict="The public interface changed. REJECT")
        self.assertIn(b"reviewer withheld", self.rejected(*self.swarm_command(roles)))
        self.assertEqual(len(roles.calls["P"]), 1)
        self.assertEqual(self.call("diff")["diff"], "")
        self.assertFalse(self.call("status")["current"])
        self.assertEqual(self.call("tree")[-1]["kind"], "rejected")

    def test_swarm_counterexample_still_fails_after_patch(self):
        roles = Roles(test=TEST.replace("add(2, -3), -1", "add(2, -3), 9"))
        self.assertIn(
            b"candidate check failed", self.rejected(*self.swarm_command(roles))
        )
        self.assertEqual(roles.calls["C"], [])
        self.assertEqual(self.call("diff")["diff"], "")

    def test_swarm_unrelated_red_is_not_a_reproducer(self):
        (self.project / "test_old.py").write_text(TEST)
        roles = Roles(test=TEST.replace("add(2, -3), -1", "add(2, 0), 2"))
        self.assertIn(
            b"no failing case in B", self.rejected(*self.swarm_command(roles))
        )
        self.assertEqual(roles.calls["C"], [])

    def test_swarm_feature_accepts_green_baseline_and_checks_new_case(self):
        # Preserving an existing boundary is an independent acceptance criterion.
        roles = Roles(test=TEST.replace("add(2, -3), -1", "add(2, 0), 2"))
        args = self.swarm_command(roles)
        self.assertIn(b"test did not reproduce", self.rejected(*args))
        fresh = Roles(test=roles.test)
        report = self.call(*self.swarm_command(fresh), "--feature")["report"]
        self.assertTrue(report["feature"])
        self.assertTrue(report["red"]["passed"])
        self.assertTrue(report["final"]["passed"])
        self.assertIn("acceptance", fresh.calls["B"][0]["messages"][-1]["content"])

    def test_swarm_feature_requires_an_executed_case(self):
        (self.project / "test_old.py").write_text(
            TEST.replace("add(2, -3), -1", "add(2, 0), 2")
        )
        roles = Roles(
            test=TEST.replace(
                "    def test", "    @unittest.skip('later')\n    def test"
            )
        )
        args = self.swarm_command(roles)
        self.assertIn(b"missing, skipped", self.rejected(*args, "--feature"))
        self.assertEqual(self.call("diff")["diff"], "")

    def test_swarm_correction_blocks_final_publication(self):
        # Wait until C and P have approved and the final check is in flight.
        roles = Roles(test="import time\ntime.sleep(0.45)\n" + TEST)
        args = self.swarm_command(roles)
        with subprocess.Popen(
            self.cmd(*args),
            env=self.env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        ) as p:
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                if len(roles.calls["P"]) == 2:
                    status = self.call("status")
                    if status["pending"]:
                        break
                time.sleep(0.01)
            else:
                self.fail("no final check")
            workflow = status["workflow"]
            self.assertIn(
                b"stale workflow", self.rejected("correct", str(workflow + 1), "wrong")
            )
            row = self.call("correct", str(workflow), "Keep subtraction")
            self.assertEqual(row["corrected"], workflow)
            _, err = p.communicate(timeout=4)
            self.assertNotEqual(p.returncode, 0)
            self.assertIn(b"correction retained", err)
        self.assertEqual(self.call("diff")["diff"], "")
        self.assertEqual(self.call("tree")[-1]["kind"], "correction")
        state = self.call("recall")
        self.assertEqual(state["pins"], ["Keep subtraction"])
        self.assertFalse(state["tests"])
        self.assertIsNone(self.call("status")["pending"])

    def test_swarm_concurrent_checkout_edit_blocks_join(self):
        roles = Roles()

        def external_edit(req):
            if req["metadata"]["branch_id"].endswith("_C"):
                (self.project / "calc.py").write_text("value = 7\n")
            return roles(req)

        args = self.swarm_command(external_edit)
        self.assertIn(b"checkout changed", self.rejected(*args))
        self.assertEqual(self.call("diff")["diff"], "")
        self.assertEqual((self.project / "calc.py").read_text(), "value = 7\n")
        self.assertIn(b"checkout conflict at calc.py", self.rejected(*args))
        self.assertEqual(len(roles.calls["C"]), 1)

    def test_swarm_later_patch_invalidates_verified_snapshot(self):
        roles = Roles()
        initial = self.call(*self.swarm_command(roles))
        proof = initial["report"]["candidate"]["snapshot"]
        self.assertEqual(self.call("status")["snapshot"], proof)

        def edit(req):
            last = req["messages"][-1]
            if last["role"] == "user":
                return response(tool=("read_range", {"path": "calc.py"}))
            if last["name"] == "read_range":
                return response(
                    tool=(
                        "apply_patch",
                        {
                            "path": "calc.py",
                            "version": json.loads(last["content"])["version"],
                            "old": "a + b",
                            "new": "0",
                        },
                    )
                )
            return response("Edited")

        self.call("run", "--mode", "isolated-edit", *self.endpoint(edit), "Change add")
        status = self.call("status")
        self.assertNotEqual(proof, status["snapshot"])
        self.assertEqual(proof, status["check"]["snapshot"])
        self.assertFalse(status["current"])
