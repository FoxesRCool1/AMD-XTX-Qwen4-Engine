"""The expert-batch comparison must retain output, model and placement checks."""
from copy import deepcopy
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("xtx", Path(__file__).with_name("compare-xtx.py"))
xtx = importlib.util.module_from_spec(spec)
spec.loader.exec_module(xtx)


def signature(n):
    return {"engine": {
        "prefill_chunk_tokens": 2048, "prefill_batch_tokens": n,
        "prefill_scratch_bytes": 4*n, "kv_hot": 106496,
        "identity": {"tokenizer": "original"},
        "resources": {
            "device": {"bytes": 100 + 4*n, "peak": 120 + 4*n},
            "bar": {"bytes": 20 + n, "peak": 20 + n},
            "pools": {
                "device": {"prefill scratch": 4*n, "weights": 100},
                "bar": {"prefill step + PLE": n, "weights": 20},
            },
        },
    }}


class BatchComparison(unittest.TestCase):
    def test_only_scratch_is_variable(self):
        a, b = signature(2048), signature(8192)
        self.assertEqual(xtx.batch_signature(a), 2048)
        self.assertEqual(xtx.batch_signature(b), 8192)
        xtx.matched(a, [], b, [])
        for field in ("kv_hot", "prefill_chunk_tokens", "identity", "resources"):
            changed = deepcopy(b)
            changed["engine"][field] = None
            with self.assertRaises(ValueError):
                xtx.matched(a, [], changed, [])
        before = dict(prompt="copy", seed=1, text_hash="abc", prompt_n=1307,
                      predicted_n=512, finish_reason="length")
        with self.assertRaisesRegex(ValueError, "text_hash"):
            xtx.matched(a, [before], b, [dict(before, text_hash="def")])

    def test_fallback_is_not_a_batch_comparison(self):
        with patch.object(xtx, "read", side_effect=[(signature(2048), []), (signature(2048), [])]):
            with self.assertRaisesRegex(ValueError, "same effective"):
                xtx.compare(None, None, expert_batch=True)

    def test_bad_accounting_and_unknown_width(self):
        bad = signature(8192)
        bad["engine"]["prefill_scratch_bytes"] += 1
        for sig in [bad, signature(4095), signature(0)]:
            with self.assertRaises(ValueError):
                xtx.batch_signature(sig)


if __name__ == "__main__":
    unittest.main()
