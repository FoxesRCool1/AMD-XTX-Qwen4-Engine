"""Offline checks for matrix tooling. No device or model required."""
from pathlib import Path
import io
import tempfile
import urllib.error
import json
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import hardware
import order
import device_tests
import supervise
import subprocess
from unittest.mock import Mock


class Runner(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_idle_limit(self):
        counter = self.root / "mem_info_vram_used"
        counter.write_text(str(2400 << 20))
        self.assertEqual(hardware.idle(self.root), 2400 << 20)
        counter.write_text(str((2400 << 20) + 1))
        with self.assertRaises(RuntimeError):
            hardware.idle(self.root)
        counter.write_text(str(59916288))
        (self.root / "mem_info_gtt_used").write_text("21095944192")
        with self.assertRaisesRegex(RuntimeError, "GTT"):
            hardware.idle(self.root)

    def test_pci_match_and_xt_suffix(self):
        d = self.root / "0000:05:00.0"
        d.mkdir()
        (d / "vendor").write_text("0x1002")
        a = SimpleNamespace(server="unused", device=1, family="XT")
        devs = "0: AMD Radeon RX 7900 XTX (RADV NAVI31)\n1: AMD Radeon RX 7900 XT (RADV NAVI31)"
        vk = "GPU0:\npciBus = 2\nGPU1:\npciDomain = 0\npciBus = 5\npciDevice = 0\npciFunction = 0\n"
        with patch("hardware.subprocess.check_output", side_effect=[devs, vk]):
            self.assertEqual(hardware.check_card(a, {}, d)[1], d.name)
        with patch("hardware.subprocess.check_output", side_effect=[devs, vk.replace("= 5", "= 0x05")]):
            self.assertEqual(hardware.check_card(a, {}, d)[1], d.name)
        with patch("hardware.subprocess.check_output", side_effect=[devs, vk.replace("= 5", "= 6")]):
            with self.assertRaises(RuntimeError):
                hardware.check_card(a, {}, d)
        a.device = 0
        with patch("hardware.subprocess.check_output", return_value=devs):
            with self.assertRaises(RuntimeError):
                hardware.check_card(a, {}, d)

    def test_record_first_token_difference(self):
        ctrl = self.root / "base"
        ctrl.mkdir()
        engine = dict(kv="q8_0", prefill_chunk_tokens=1024, prefill_format="f16",
                      seqs=1, spec_depth=0, kv_hot=65536)
        meta = dict(gpu="fixture", pci="a", kernel="x", ngram={}, ctx=65536,
                    client_sha256="b", engine=engine, outcome="completed", fault=False, driver="d", workloads=[])
        (ctrl / "matrix.jsonl").write_text(json.dumps(meta))
        rows = [dict(seed=1, prompt_n=n, ids=list(range(64))) for n in (407, 1307)]
        for d in [ctrl, self.root]:
            (d / "tokens.jsonl").write_text("\n".join(map(json.dumps, rows)))
        hardware.token_comparison(self.root, ctrl, meta)
        self.assertTrue(meta["comparison"]["equal"])
        rows[-1]["ids"][3] = 4
        (self.root / "tokens.jsonl").write_text("\n".join(map(json.dumps, rows)))
        with self.assertRaises(ValueError):
            hardware.token_comparison(self.root, ctrl, meta)
        self.assertEqual(meta["comparison"], dict(equal=False, index=3, a=3, b=4, prompt_n=1307))

    def test_profile_order(self):
        path = self.root / "profile.jsonl"
        rows = [dict(run=dict(runner="examples/round_profile")),
                dict(kind="width", depth=64000, cols=3, distinct_per_layer=[12]*39+[8]),
                dict(type="end")]
        path.write_text("\n".join(map(json.dumps, rows)))
        self.assertEqual(order.measure(path, 3, 64000)["order"], [39] + list(range(39)))
        with self.assertRaises(ValueError):
            order.measure(path, 2, None)
        rows[1]["distinct_per_layer"] = [12]*39
        path.write_text("\n".join(map(json.dumps, rows)))
        with self.assertRaises(ValueError):
            order.measure(path, 3, 64000)

    def test_uninstrumented_control(self):
        rows = [dict(type="row", seed=1, prompt=prompt, prompt_n=n, cache_n=0, predicted_n=64,
                     text_hash="a"*16) for prompt, n in (("reason", 407), ("copy", 1307))]
        meta = dict(outcome="completed", fault=False, text_hashes=hardware.text_hashes(rows),
                    engine=dict(kv="q8_0", prefill_chunk_tokens=1024, prefill_format="f16",
                                seqs=1, spec_depth=0, kv_hot=65536), gpu="fixture", pci="a",
                    kernel="x", ngram={}, ctx=65536, client_sha256="b", driver="d", workloads=[])
        (self.root / "matrix.jsonl").write_text(json.dumps(meta))
        hardware.token_comparison(self.root, self.root, meta, text_only=True)
        self.assertEqual(meta["comparison"], dict(equal=True, method="text_hash"))
        (self.root / "matrix.jsonl").write_text(json.dumps(dict(meta, fault=None)))
        with self.assertRaisesRegex(ValueError, "control was incomplete"):
            hardware.token_comparison(self.root, self.root, meta, text_only=True)
        (self.root / "matrix.jsonl").write_text(json.dumps(meta))
        with self.assertRaises(FileNotFoundError):
            hardware.token_comparison(self.root, self.root, meta)
        meta["text_hashes"][0] = "b"*16
        with self.assertRaises(ValueError):
            hardware.token_comparison(self.root, self.root, meta, text_only=True)
        for field, value in (("predicted_n", 63), ("cache_n", 1), ("text_hash", None)):
            with self.assertRaises(ValueError):
                hardware.text_hashes([rows[0], dict(rows[1], **{field: value})])

    def test_lazy_refusal_needs_two_recoverable_budget_failures(self):
        def error():
            return urllib.error.HTTPError("http://127.0.0.1/", 503, "", {},
                                           io.BytesIO(b'{"error":{"message":"device: need 2048 bytes"}}'))

        def health(loaded):
            return io.BytesIO(json.dumps(dict(status="ok", pending=0, loaded=loaded)).encode())

        meta = {}
        with patch("hardware.urllib.request.urlopen",
                   side_effect=[error(), health(False), error(), health(False)]):
            hardware.refusal("http://127.0.0.1", meta)
        self.assertEqual(len(meta["attempts"]), 2)
        with patch("hardware.urllib.request.urlopen", side_effect=[error(), health(True)]):
            with self.assertRaises(RuntimeError):
                hardware.refusal("http://127.0.0.1", {})

    def test_runner_requires_explicit_opt_in_and_matching_profile(self):
        args = ["hardware.py", "--case", "R9700-04", "--phase", "refuse", "--profile", "auto",
                "--card", "card7", "--device", "1", "--model", "a", "--out", "b"]
        with patch("sys.argv", args), patch("sys.stderr", io.StringIO()):
            with self.assertRaises(SystemExit):
                hardware.arguments()
        with patch("sys.argv", args + ["--run"]):
            self.assertEqual(hardware.arguments().cap_mib, 1)
        for extra in (["--cap-mib", "20480"], ["--layers", "0"], ["--plan-spec", "2"]):
            with patch("sys.argv", args + ["--run"] + extra), patch("sys.stderr", io.StringIO()):
                with self.assertRaises(SystemExit):
                    hardware.arguments()

    def test_fault_patterns(self):
        for message in ["VK_ERROR_DEVICE_LOST", "amdgpu: GPU reset", "ring gfx_0 timeout",
                        "amdgpu: GPU fault", "device lost"]:
            self.assertRegex(message, hardware.FAULT)
        for message in ["model loaded in 1.4 s", "amdgpu: clocks changed", "amdgpu: default state"]:
            self.assertNotRegex(message, hardware.FAULT)
        for message in ["amdgpu: GPU hang", "amdgpu: VM_L2_PROTECTION_FAULT_STATUS",
                        "amdgpu: pagefault", "amdgpu: ring gfx_0 timed out"]:
            self.assertRegex(message, hardware.FAULT)

    def test_kernel_log_unknown_is_distinct_from_no_fault(self):
        for entries, status, fault in [([None], "unknown", None), (["", ""], "unknown", None),
                                       (["", "boot"], "readable", False),
                                       (["amdgpu: changed"], "readable", False),
                                       (["amdgpu: GPU fault"], "readable", True)]:
            meta = {}
            with patch("supervise.command", side_effect=entries):
                supervise.record_fault(self.root, Mock(timestamp=lambda: 1), "", meta)
            self.assertEqual((meta["kernel_log"], meta["fault"]), (status, fault))
        with patch("supervise.command", return_value=None):
            supervise.record_fault(self.root, Mock(timestamp=lambda: 1), "device lost", meta)
        self.assertTrue(meta["fault"])

    def test_reservation_wait_channels(self):
        wchan = self.root / "1/task/2/wchan"
        info = self.root / "1/fdinfo/3"
        for path in [wchan, info]:
            path.parent.mkdir(parents=True)
        with patch("supervise.Path", return_value=self.root):
            for name in ["ttm_bo_vm_reserve", "drm_exec_lock_obj",
                         "amdttm_bo_vm_reserve", "amddrm_exec_lock_obj"]:
                wchan.write_text(name)
                info.write_text("drm-engine-compute:\t42 ns\n")
                self.assertEqual(supervise.wait_state(1)["waits"], {"2": name})
                info.write_text("")
                self.assertIsNone(supervise.wait_state(1))

    def test_prolonged_driver_wait_and_fault_stop_the_worker(self):
        log = self.root / "worker.log"
        log.write_text("model loaded")
        worker = Mock(pid=321)
        worker.poll.return_value = None
        expired = subprocess.TimeoutExpired("worker", timeout=2)
        worker.wait.side_effect = expired
        state = dict(waits={"12": "amdttm_bo_vm_reserve"}, engines=["drm-engine-compute: 12345 ns"])
        meta = {}
        with patch("supervise.time.monotonic", side_effect=[0, 40, 135]), patch(
                "supervise.wait_state", return_value=state):
            with self.assertRaisesRegex(TimeoutError, "unchanged driver"):
                supervise.wait(worker, worker, log, meta, 180)
        self.assertEqual(meta["suspected_stall"]["seconds"], 95)
        worker.wait.side_effect = [expired, expired, 0]
        with patch("supervise.time.monotonic", side_effect=[0, 40, 135]), patch(
                "supervise.wait_state", side_effect=[state, None]):
            self.assertEqual(supervise.wait(worker, worker, log, {}, 180), 0)
        worker.wait.side_effect = expired
        log.write_text("VK_ERROR_DEVICE_LOST")
        with self.assertRaisesRegex(RuntimeError, "device fault"):
            supervise.wait(worker, worker, log, {}, 180)
        worker.wait.side_effect = [expired, -9]
        supervise.stop(worker)
        worker.terminate.assert_called_once()
        worker.kill.assert_called_once()

    def test_device_phase_requires_active_placement_and_real_rejections(self):
        a = SimpleNamespace(phase="window", load_test="window-test", ctx=65536, chunk=1024,
                            profile="auto", order=None, cap_mib=16384)
        env, meta = dict(WIN_ONES="1"), {}
        self.assertIn("window_vs_steps", device_tests.command(a, env, meta))
        self.assertNotIn("WIN_ONES", env)
        self.assertEqual(env["WIN_N"], "2400")
        log = """placement auto=true mtp=true layers=[0, 1] cap=Some(17179869184) ctx=65536 q8=true chunk=1024 snapshot=fixture peak=[7, 0, 3]
actual device=2 bar=1 host=1
2400 tokens: 10 windows, 42 rejected (3 windows rejected whole), 2 plain steps in between (flush); positions differing from plain decoding: 0
test window_vs_steps ... ok
test result: ok. 1 passed"""
        device_tests.validate(a, log, meta)
        self.assertEqual(meta["layers"], [0, 1])
        for field in ("auto=true", "42 rejected", "2400 tokens", "[0, 1]", "1 passed", "q8=true"):
            with self.assertRaises(ValueError):
                device_tests.validate(a, log.replace(field, "0"), meta)


if __name__ == "__main__":
    unittest.main()
