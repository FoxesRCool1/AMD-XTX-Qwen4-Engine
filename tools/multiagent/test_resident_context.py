"""CPU tests for context sizes and per-sequence trace checks."""

import copy
import unittest

from resident_context import OUTPUT, targets, validate_trace


class ResidentContext(unittest.TestCase):
    def test_positions_before_on_and_after_ring(self):
        for size in (32768, 65536):
            for n in (3, 4, 5):
                meta = {
                    "seq_ctx": size,
                    "total_ctx": size * n,
                    "kv_hot": 4096,
                    "seqs": n,
                    "experimental_seqs": True,
                }
                self.assertEqual(targets(meta, False), [[size - OUTPUT] * n])
                for turn, lengths in enumerate(targets(meta, True), 1):
                    self.assertEqual(len(lengths), n)
                    self.assertEqual(
                        {k - 1 for k in lengths}, {4096 * turn + d for d in (-1, 0, 1)}
                    )
                with self.assertRaises(AssertionError):
                    targets(dict(meta, total_ctx=size), False)
                with self.assertRaises(AssertionError):
                    targets(dict(meta, kv_hot=8192), True)

    def test_local_position_and_token_count(self):
        length = 32768 - OUTPUT
        steps = [{"seq": 3, "width": 0, "pos": length - 1, "committed": 0}]
        steps.extend(
            {"seq": 3, "width": 2, "pos": length - 1 + i, "committed": 2}
            for i in range(2, OUTPUT + 1, 2)
        )
        trace = {"first_logits_sha256": "digest", "steps": steps}
        row = {"prompt_n": length, "schedule": trace, "ids": list(range(OUTPUT))}
        self.assertEqual(validate_trace(row, 3, length), ("digest", row["ids"]))
        for index, key, bad in [
            (0, "committed", 1),
            (4, "seq", 1),
            (5, "width", 3),
            (8, "pos", length),
            (10, "committed", 1),
        ]:
            changed = copy.deepcopy(row)
            changed["schedule"]["steps"][index][key] = bad
            with self.assertRaises(AssertionError):
                validate_trace(changed, 3, length)
        with self.assertRaises(AssertionError):
            validate_trace(dict(row, ids=row["ids"][:-1]), 3, length)
        with self.assertRaises(AssertionError):
            validate_trace(
                dict(row, schedule=dict(trace, first_logits_sha256=None)), 3, length
            )
