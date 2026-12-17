import unittest
from h20_matrix import score, schedule, percentiles
from h20_cost_report import report


class Matrix(unittest.TestCase):
    def setUp(self):
        self.spec = next(x for x in schedule() if x["arm"] == "candidate" and x["size"] == 131072
                         and x["op"] == "btw" and x["index"] == 0)
        self.row = dict(self.spec, revision="test", model="fixture", cli_sha256="hash",
                        backend="device", scheduler="four", N=131072, U=129024, old_replayed=2048,
                        new_tokens=27, copied_bytes=42, main_progress=2, vram_peak=10,
                        isolated=True, ttft_ms=999.999, prefill_verified=True)

    def test_prefill_needs_worker_evidence(self):
        trial = next(x for x in schedule() if x["load"] == "prefill"
                     and x["arm"] == "candidate" and x["op"] == "btw" and x["size"] == 131072)
        row = self.row | trial
        self.assertTrue(score([row], [trial])["passed"])
        for value in (False, None, "true"):
            self.assertFalse(score([row | dict(prefill_verified=value)], [trial])["passed"])

    def test_strict_limits(self):
        self.assertTrue(score([self.row], [self.spec])["passed"])
        for bad in (dict(ttft_ms=1000), dict(ttft_ms=None), dict(error="timeout"),
                    dict(ttft_ms=float("nan")), dict(old_replayed=2049), dict(U=129023),
                    dict(N=4096), dict(seed=13), dict(isolated=False), dict(main_progress=None)):
            self.assertFalse(score([self.row | bad], [self.spec])["passed"], bad)

    def test_complete(self):
        self.assertFalse(score([], [self.spec])["passed"])
        self.assertFalse(score([self.row] * 2, [self.spec])["passed"])
        self.assertEqual(len(set(x["run"] for x in schedule())), 3710)
        self.assertEqual(percentiles(range(1, 101)), dict(p50=50, p95=95, p99=99, max=100))
        self.assertTrue(score(self.row | x | {"N": x["size"], "U": x["size"]} for x in schedule())["passed"])

    def test_cost_requires_complete_matching_pairs(self):
        a = dict(arm="dynamic", revision="test", seed=11, pair=0, target=0, elapsed_ms=40000,
                 content_sha256="main", count=10000, prompt=131072, vram_peak=30000,
                 max_pause_ms=4, side={}, valid_output=True, errors=[])
        b = a | dict(target=512, elapsed_ms=40700, side=dict(count=200, content_sha256="side",
                       observed=513, elapsed_ms=900, visible_ms=30))
        self.assertEqual(len(report([b, a])["issues"]), 2)
        for rows in ([], [a], [a, b, b], [a, b | dict(content_sha256="different")]):
            self.assertTrue(report(rows)["issues"])
            self.assertFalse(report(rows)["pairs"])
        clean = b | dict(elapsed_ms=40699, side=b["side"] | dict(observed=512))
        self.assertFalse(report([clean, a])["issues"])

    def test_interleaving_and_failures(self):
        manifest = [x for x in schedule() if x["arm"] == "candidate" and x["size"] == 131072
                    and x["op"] == "btw" and x["load"] == "decode"]
        rows = [self.row | x for x in manifest]
        self.assertEqual(len(rows), 105)
        rows[0]["error"] = "timeout"
        rows[6]["main_progress"] = 0
        rows[7].update(error="side_failed_tool_call", ttft_ms=None)
        report = score(rows, manifest)
        self.assertFalse(report["passed"])
        self.assertEqual(len(report["issues"]), 3)
        cell = report["cells"]["candidate/131072/decode/btw"]
        self.assertEqual((cell["attempts"], cell["visible"], cell["errors"]), (100, 99, 1))


if __name__ == "__main__":
    unittest.main()
