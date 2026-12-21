"""CPU regression fixtures for the resident sequence clients."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from rotation import parity, snapshot


def slots():
    return [
        {
            "capacity": 5,
            "active": 5,
            "queued": 2,
            "pending": 7,
            "decode_width": 2,
            "id": i,
            "is_processing": True,
            "id_task": 10 + i,
            "is_decoding": i in {1, 4},
            "n_prompt_tokens_cache": 7,
            "n_prompt_tokens_processed": 29,
            "n_prompt_tokens": 32,
            "next_token": [{"n_decoded": 0}],
        }
        for i in range(5)
    ]


class Rotation(unittest.TestCase):
    def test_capacity_is_independent_of_width(self):
        self.assertEqual(snapshot(slots(), 5), (5, 2, 2))
        for key, bad in [
            ("id", 2),
            ("capacity", 2),
            ("pending", 5),
            ("active", 4),
            ("queued", 1),
            ("is_decoding", True),
            ("id_task", 11),
            ("n_prompt_tokens_cache", 30),
            ("n_prompt_tokens_processed", 33),
            ("decode_width", 5),
        ]:
            rows = slots()
            rows[0][key] = bad
            with self.subTest(field=key), self.assertRaises(AssertionError):
                snapshot(rows, 5)

    def test_trace_detects_different_outputs_and_extra_commits(self):
        with TemporaryDirectory() as folder:
            path = Path(folder) / "tokens"

            def write(token=3, logit="abc", count=2):
                def row(tok, h, n):
                    return {
                        "seed": 100,
                        "ids": [1, tok],
                        "schedule": {
                            "first_logits_sha256": h,
                            "steps": [
                                {"seq": 2, "paired": True, "width": 2, "committed": n}
                            ],
                        },
                    }

                rows = [{"seed": 1}, row(3, "abc", 2), row(token, logit, count)]
                path.write_text("".join(json.dumps(r) + "\n" for r in rows))

            write()
            parity(path, 1)
            for change in ({"token": 4}, {"logit": "xyz"}, {"count": 3}):
                write(**change)
                with self.subTest(change=change), self.assertRaises(AssertionError):
                    parity(path, 1)
