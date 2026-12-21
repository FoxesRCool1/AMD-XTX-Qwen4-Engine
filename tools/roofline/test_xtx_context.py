"""Offline long-context guard tests. No Vulkan access."""

import io
import json
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import patch

import kv_continue
import kv_tools
import xtx_series
from test_context_probe import Fake, options
from xtx_context import extra_layer, profile, select_profile, uploaded_bytes
from xtx_guard import MIB, RESERVE, SwapWindow, validate
from xtx_profile import active_prefill


class ClientTests(unittest.TestCase):
    def exercise(self, corrupt):
        class Worker(Fake):
            def send(self, path, body=None):
                result = super().send(path, body)
                if path == "/v1/models":
                    result["data"][0]["meta"]["engine"]["capabilities"] = {
                        "internal_positions": 0
                    }
                return result

            def answer(self, body, *, nanoseconds):
                response = self.complete(body)
                t = response["timings"]
                if t["prompt_n"] == 0:
                    t["cache_n"] -= 1
                    response["usage"]["prompt_tokens_details"]["cached_tokens"] -= 1
                    t["prompt_n"] += 1
                t["prefix_n"] = t["cache_n"]
                response["visible_ttft_ns"] = int(nanoseconds)
                if corrupt and not body["cache_prompt"]:
                    response["answer"] = "[]"
                return response

        out = io.StringIO()
        with (
            patch.object(kv_continue, "reject_overflow", return_value={"code": 400}),
            patch.object(kv_continue.probe, "chat", Worker.answer),
        ):
            kv_continue.run(Worker(), options(), out)
        return [json.loads(line) for line in out.getvalue().splitlines()]

    def test_native_tool_ids(self):
        body = {
            "messages": [{"role": "user", "content": "<tool_call>"}],
            "tools": [kv_tools.schema("read_file", "Read a file")],
        }

        class Native:
            def send(self, path, request):
                if request != body:
                    raise AssertionError("lost chat boundaries")
                if path == "/apply-template":
                    return {"prompt": "tool <tool_call>", "segments": [[16, False]]}
                if path == "/tokenize":
                    return {"tokens": [10, 11, 12]}
                raise AssertionError(path)

        self.assertEqual(
            kv_tools.encode_chat(Native(), body), (b"tool <tool_call>", [10, 11, 12])
        )

    def test_edit_lineage(self):
        rows = self.exercise(False)
        self.assertEqual(len(rows), 10)
        for live, cold in zip(rows[4:7], rows[7:], strict=True):
            self.assertTrue(live["exact"] and cold["exact"])
            self.assertEqual(live["ids"], cold["ids"])
            self.assertEqual(live["tokens"], 4097)
        self.assertLess(rows[4]["common"], rows[5]["common"])
        self.assertLess(rows[5]["common"], rows[6]["common"])

    def test_parity_failure(self):
        with self.assertRaisesRegex(ValueError, "differs from cold"):
            self.exercise(True)


class SeriesTests(unittest.TestCase):
    def test_pair_resumes_only_incomplete_worker(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            model = root / "test-UD-IQ4_XS-00001-of-00002.gguf"
            model.touch()
            build = root / "server"
            build.touch()
            out = root / "series"
            argv = [
                "test",
                "--model",
                str(model),
                "--build",
                str(build),
                "--out",
                str(out),
            ]
            frozen = {"runs": ["01-rf", "01-code"], "build": "build"}

            def run(args, dev):
                if args.action == "code" and not list(
                    out.glob("*-code-*/failure.json")
                ):
                    raise RuntimeError("guard")
                (args.out / "success.json").touch()

            def read(path):
                return {
                    "workload": path.name.split("-")[1],
                    "build": "build",
                    "ttft_s": 1,
                    "min_free_mib": 4000,
                }

            with (
                patch("sys.argv", argv),
                patch("signal.signal"),
                patch("os.umask"),
                patch("builtins.print"),
                patch.object(xtx_series, "plan", return_value=frozen),
                patch.object(xtx_series.guard, "reserve") as reserve,
                patch.object(xtx_series.guard, "preflight") as preflight,
                patch.object(xtx_series, "run", run),
                patch.object(xtx_series.xtx_review, "read", read),
                patch.object(xtx_series.xtx_review, "report", return_value={}),
            ):
                with self.assertRaisesRegex(RuntimeError, "guard"):
                    xtx_series.main()
                self.assertEqual(preflight.call_count, 2)
                self.assertEqual(reserve.call_count, 1)
                xtx_series.main()
                self.assertEqual(preflight.call_count, 3)
                self.assertEqual(reserve.call_count, 2)
                self.assertEqual(len(list(out.glob("*/success.json"))), 2)
                self.assertEqual(len(list(out.glob("*/failure.json"))), 1)
                frozen["build"] = "changed"
                with self.assertRaisesRegex(RuntimeError, "configuration changed"):
                    xtx_series.main()


class GuardTests(unittest.TestCase):
    def test_concurrent_prefetch_is_not_upload_progress(self):
        ple = 11520258240
        for read in (0, ple, ple + (2 << 30), ple + (256 << 20) + (2 << 30)):
            self.assertEqual(uploaded_bytes(read, ple), 0)
        self.assertEqual(uploaded_bytes(ple + (4 << 30), ple), 2 << 30)
        self.assertEqual(uploaded_bytes(ple + (20 << 30), ple), 16 << 30)

    def test_exact_budget(self):
        plan = {
            "fits": True,
            "ctx": 524288,
            "hot": 90112,
            "seqs": 1,
            "spec": 2,
            "kv": "q8",
            "chunk": 2048,
            "batch": 8192,
            "layers": list(range(8)),
            "snapshot": {
                "name": "RX 7900 XTX",
                "device": {"free": 24 << 30},
                "bar": {"free": 512 * MIB},
                "host": {"free": 32 << 30},
                "ram": 48 << 30,
            },
            "need": {
                "device": 18 << 30,
                "bar": 400 * MIB,
                "host": 20 << 30,
                "ram": 30 << 30,
            },
            "buffers": {"host_kv": 5984 * MIB, "device_keep": 256 * MIB},
        }
        total = 24 << 30
        used = total - RESERVE - (18 << 30) - (400 - 256) * MIB

        def head(p, occupied=used):
            return validate(p, total, occupied, 524288, 90112, 8)

        self.assertEqual(head(plan), 0)
        wide = {
            **plan,
            "batch": 16384,
            "buffers": {**plan["buffers"], "slots_per_cache": 4096},
        }
        with self.assertRaisesRegex(RuntimeError, "wrong batch"):
            head(wide)
        self.assertEqual(validate(wide, total, used, 524288, 90112, 8, compact=True), 0)
        with self.assertRaisesRegex(RuntimeError, "VRAM short"):
            validate(wide, total, used + 1, 524288, 90112, 8, compact=True)
        with self.assertRaisesRegex(RuntimeError, "wrong batch"):
            validate(
                {**wide, "batch": 8192}, total, used, 524288, 90112, 8, compact=True
            )
        with self.assertRaises(RuntimeError):
            head(plan, used + 1)
        for key, value in [
            ("fits", False),
            ("ctx", 262144),
            ("hot", 59392),
            ("batch", 4096),
            ("seqs", 2),
            ("kv", "f16"),
            ("spec", 0),
            ("layers", list(range(7))),
        ]:
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                head({**plan, key: value})
        for heap in ("device", "bar", "host", "ram"):
            with self.subTest(heap=heap), self.assertRaises(RuntimeError):
                head({**plan, "need": {**plan["need"], heap: 60 << 30}})

    def test_swap(self):
        w = SwapWindow()
        w.observe(0)
        w.observe(128 * MIB)
        with self.assertRaises(RuntimeError):
            w.observe(128 * MIB + 1)
        w = SwapWindow()
        for value in range(6):
            w.observe(value)
        with self.assertRaises(RuntimeError):
            w.observe(6)
        w = SwapWindow()
        for value in [0] + [128 * MIB] * 10 + [256 * MIB]:
            w.observe(value)

    def test_tight_vram_requires_explicit_placement(self):
        with tempfile.TemporaryDirectory() as out:
            args = Namespace(
                build=Path("server"),
                model=Path("gguf"),
                ctx=524288,
                hot=90112,
                action="rf",
                out=Path(out),
                xtx_prefill=True,
            )
            _, _, cmd = profile(args)
            self.assertEqual(cmd[cmd.index("--host-expert-layers") + 1], "8")
            with (
                patch("xtx_context.subprocess.check_output", return_value=b"{}") as run,
                patch("xtx_guard.validate") as check,
            ):
                self.assertIn(
                    "--host-layers 9", extra_layer(args, {"snapshot": {}}, 120, 10)
                )
                alt = run.call_args.args[0]
                self.assertIn("--print-plan", alt)
                self.assertIn("--heap-snapshot", alt)
                self.assertEqual(alt[alt.index("--host-expert-layers") + 1], "9")
                check.assert_called_once_with({}, 120, 10, 524288, 90112, 9)
            self.assertEqual(profile(args)[2], cmd)

    def test_no_suggestion_if_additional_host_memory_would_not_fit(self):
        with tempfile.TemporaryDirectory() as out:
            args = Namespace(
                build=Path("server"),
                model=Path("gguf"),
                ctx=524288,
                hot=90112,
                action="rf",
                out=Path(out),
            )
            with (
                patch("xtx_context.subprocess.check_output", return_value=b"{}"),
                patch("xtx_guard.validate", side_effect=RuntimeError("heap shortage")),
            ):
                self.assertIsNone(extra_layer(args, {"snapshot": {}}, 120, 10))

    def test_report_active_prefill(self):
        self.assertTrue(active_prefill({"xtx_prefill": True}, {}))
        self.assertFalse(active_prefill({}, {}))
        self.assertTrue(active_prefill({}, {"PF_XTX_PREFILL": "1"}))
        with self.assertRaises(RuntimeError):
            active_prefill({"xtx_prefill": True}, {"PF_XTX_PREFILL": "0"})

    def test_serve_tries_engine_default_and_rechecks_full_profile(self):
        for choice in (None, True, False):
            with tempfile.TemporaryDirectory() as out:
                args = Namespace(
                    build=Path("server"),
                    model=Path("gguf"),
                    out=Path(out),
                    ctx=1048576,
                    hot=65536,
                    pages=280,
                    action="serve",
                    xtx_prefill=choice,
                    host_layers=9,
                )
                with (
                    patch(
                        "xtx_context.subprocess.check_output", return_value=b"{}"
                    ) as run,
                    patch("xtx_guard.read", return_value="1"),
                    patch(
                        "xtx_guard.validate",
                        side_effect=[RuntimeError("VRAM short by 1"), 42],
                    ) as check,
                ):
                    if choice is not None:
                        with self.assertRaisesRegex(RuntimeError, "VRAM short"):
                            select_profile(args, Path("gpu"))
                        self.assertEqual(run.call_count, 1)
                        continue
                    _, settings, _, _, head = select_profile(args, Path("gpu"))
                    for key in ("PF_XTX_PREFILL", "PF_BATCH_TOK", "PF_MAX_TOK"):
                        self.assertNotIn(key, run.call_args_list[0].kwargs["env"])
                    self.assertEqual(
                        run.call_args_list[0].args, run.call_args_list[1].args
                    )
                    self.assertEqual(check.call_count, 2)
                    self.assertEqual(check.call_args.args[-3:], (1048576, 65536, 9))
                    self.assertEqual(settings["PF_XTX_PREFILL"], "0")
                    self.assertEqual(head, 42)
                    self.assertTrue((args.out / "v7-plan.json").is_file())

    def test_expert_rollback_preserves_placement(self):
        args = Namespace(
            build=Path("server"),
            model=Path("model"),
            ctx=1048576,
            hot=65536,
            pages=280,
            host_layers=9,
            action="serve",
        )
        with patch.dict("os.environ", {"CRIMSON_EK": "fixed"}):
            env, settings, cmd = profile(args)
            self.assertNotIn("CRIMSON_EK", env)
            args.fixed_experts = True
            fixed_env, fixed, fixed_cmd = profile(args)
        self.assertEqual(fixed_env["CRIMSON_EK"], "fixed")
        self.assertEqual(fixed, settings | {"CRIMSON_EK": "fixed"})
        self.assertEqual(cmd, fixed_cmd)

    def test_clear_overrides(self):
        args = Namespace(
            build=Path("server"),
            model=Path("model"),
            ctx=524288,
            hot=90112,
            action="rf",
        )
        with patch.dict(
            "os.environ",
            {
                "PF_RF": "span",
                "PF_XTX_PREFILL": "1",
                "KV_HOT": "4096",
                "PF_KV_SWEEP_PAGES": "440",
                "PF_LAYERS": "1",
                "CRIMSON_W12": "1",
                "LOAD_MMAP": "1",
            },
        ):
            env, _, cmd = profile(args)
        self.assertEqual(env["PF_XTX_PREFILL"], "0")
        args.xtx_prefill = True
        fast_env, fast_settings, fast_cmd = profile(args)
        self.assertEqual(fast_env["PF_XTX_PREFILL"], "1")
        self.assertEqual(fast_settings["PF_XTX_PREFILL"], "1")
        self.assertEqual(fast_cmd, cmd)
        self.assertEqual(env["PF_KV_SWEEP_PAGES"], "280")
        self.assertFalse(
            {"PF_RF", "KV_HOT", "PF_LAYERS", "CRIMSON_W12", "LOAD_MMAP"} & env.keys()
        )
        self.assertIn("--offline", cmd)
        self.assertIn("--experimental-context", cmd)


if __name__ == "__main__":
    unittest.main()
