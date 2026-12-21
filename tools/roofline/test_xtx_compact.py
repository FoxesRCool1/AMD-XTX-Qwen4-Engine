"""Check the compact profile and its CLI without starting a GPU worker."""

import io
import unittest
from argparse import Namespace
from contextlib import redirect_stderr
from pathlib import Path
from unittest.mock import patch

from xtx_profile import parse_args, profile


class CompactTests(unittest.TestCase):
    def test_compact_prefill_is_explicit(self):
        args = Namespace(
            build=Path("server"),
            model=Path("model"),
            action="serve",
            ctx=524288,
            hot=90112,
            pages=280,
            host_layers=8,
            xtx_prefill=True,
            compact_prefill=True,
        )
        _, settings, _ = profile(args)
        self.assertEqual(settings["PF_XTX_COMPACT"], "1")
        self.assertNotIn("PF_BATCH_TOK", settings)
        for k, v in (("ctx", 1048576), ("host_layers", 9), ("xtx_prefill", False)):
            with self.assertRaises(RuntimeError):
                profile(Namespace(**(vars(args) | {k: v})))
        args.compact_prefill = False
        _, settings, _ = profile(args)
        self.assertEqual(settings["PF_BATCH_TOK"], "8192")
        self.assertNotIn("PF_XTX_COMPACT", settings)

    def test_serve_only(self):
        argv = [
            "xtx_context.py",
            "--build",
            "server",
            "--model",
            "model",
            "--out",
            "work",
            "--compact-prefill",
            "--action",
        ]
        with patch("sys.argv", argv + ["serve"]):
            args = parse_args("test")
            self.assertTrue(args.xtx_prefill)
            self.assertEqual((args.hot, args.pages), (90112, 280))
        with patch("sys.argv", argv + ["serve", "--compact-hot", "61440"]):
            args = parse_args("test")
            _, settings, cmd = profile(args)
            self.assertEqual(args.hot, 61440)
            self.assertEqual(cmd[cmd.index("--kv-hot") + 1], "61440")
            self.assertEqual(settings["PF_XTX_COMPACT"], "1")
        plain = [a for a in argv if a != "--compact-prefill"]
        with (
            patch("sys.argv", plain + ["serve", "--compact-hot", "61440"]),
            redirect_stderr(io.StringIO()),
            self.assertRaises(SystemExit),
        ):
            parse_args("test")
        for extra in (
            ["rf"],
            ["serve", "--no-xtx-prefill"],
            ["serve", "--host-layers", "9"],
            ["serve", "--ctx", "1048576"],
        ):
            with self.subTest(extra=extra), patch("sys.argv", argv + extra):
                with (
                    redirect_stderr(io.StringIO()),
                    self.assertRaises(SystemExit) as exc,
                ):
                    parse_args("test")
                self.assertEqual(exc.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
