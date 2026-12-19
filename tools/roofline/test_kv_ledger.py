"""Byte and layout fixtures for a single cold input."""

import unittest

from kv_ledger import KINDS, POSITIONS, ledger


def total(rows):
    return sum(r[k + "_planned"] for k in KINDS for r in rows)


class CopyPlan(unittest.TestCase):
    def test_tail_and_shrinks(self):
        for pages, first, private, read, last_full, all_bytes, full_ctx, merged in (
            (
                280,
                57344,
                6144,
                148154613760,
                525860864,
                154575021440,
                165868994560,
                149227283840,
            ),
            (
                440,
                90112,
                43008,
                127276154880,
                487981056,
                133696562560,
                144210657280,
                128727623040,
            ),
        ):
            r = ledger(pages)
            self.assertEqual(len(r), 62)
            self.assertEqual(sum(x["chunks"] for x in r), 245)
            self.assertEqual(max(x["shared_end_exclusive"] for x in r), pages)
            self.assertEqual(next(x["start"] for x in r if x["shrink"]), first)
            self.assertEqual(r[-1]["positions"], 287)
            self.assertEqual(r[-1]["private_pages_per_layer"] * 2048, private)
            self.assertEqual(r[-2]["history_h2d_planned"], last_full * 10)
            self.assertEqual(sum(x["history_h2d_planned"] for x in r), read)
            self.assertEqual(sum(x["append_d2h_planned"] for x in r), 5439989120)
            self.assertEqual(r[-1]["ring_h2d_planned"], 980418560)
            self.assertEqual(total(r), all_bytes)
            self.assertEqual(total(ledger(pages, 524288)), full_ctx)
            self.assertEqual(total(ledger(pages, merge_tail=True)), merged)

    def test_boundaries(self):
        for pages in (280, 440):
            for k in (2048, 8192, 57344, 65536, 90112, 98304, 499712):
                for n in (k - 1, k, k + 1):
                    rows = ledger(pages, n)
                    self.assertEqual(
                        sum(r["append_d2h_planned"] for r in rows), n * 10880
                    )
                    self.assertLessEqual(
                        max(r["shared_end_exclusive"] for r in rows), pages
                    )
        for args in ((244, POSITIONS), (440, 0), (440, 524289)):
            with self.assertRaises(ValueError):
                ledger(*args)

    def test_recorded(self):
        self.assertIsNone(ledger(440)[0]["history_h2d_recorded"])
        commands = [
            {
                "pages": 440,
                "start": 0,
                "end": 1,
                "h": 1,
                "history_h2d": 0,
                "append_d2h": 10880,
                "ring_h2d": 10880,
            }
        ]
        self.assertEqual(
            ledger(440, 1, recorded=commands)[0]["append_d2h_difference"], 0
        )
        commands[0]["append_d2h"] += 1
        self.assertEqual(
            ledger(440, 1, recorded=commands)[0]["append_d2h_difference"], 1
        )
        for bad in (
            [],
            commands * 2,
            [dict(commands[0], end=2048)],
            [dict(commands[0], ring_h2d=None)],
        ):
            with self.assertRaises(ValueError):
                ledger(440, 1, recorded=bad)
