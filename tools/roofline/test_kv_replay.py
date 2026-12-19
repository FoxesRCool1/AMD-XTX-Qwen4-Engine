"""Reject partial, duplicated and mismatched replay streams."""

import unittest

from kv_replay import WINDOWS, reduce


def fixture():
    lines = []
    for pos in WINDOWS:
        for layer in (6, 36):
            lines.append(f"layer_fixture pos={pos} layer={layer} bytes=406978560")
        for kt in (2, 4):
            n = 1048576 if pos else 523776
            lines.append(f"verified pos={pos} kt={kt} score_bytes=33554432 ids={n}")
        for kind, layers, settings in (
            ("gate", (6, 36), (64, 128)),
            ("delta", (6, 36), (64, 256)),
            ("score", (39,), (2, 4)),
        ):
            for layer in layers:
                for wg in settings:
                    for rep in range(2, 9):
                        b = 90 if rep < 8 else 120
                        lines.append(
                            f"layer_time pos={pos} layer={layer} kind={kind} "
                            f"wg={wg} rep={rep} a=100 b={b}"
                        )
    return "\n".join(lines)


class ReplayTest(unittest.TestCase):
    def test_paired(self):
        log = fixture()
        rows = reduce(log)
        self.assertEqual(len(rows), 30)
        self.assertTrue(all(r["wins"] == 6 and r["beats_noise"] for r in rows))
        self.assertTrue(all(r["delta_us"] == -10 for r in rows))
        tied = reduce(log.replace("b=90", "b=100"))
        self.assertFalse(any(r["beats_noise"] for r in tied))

    def test_integrity(self):
        log = fixture()
        for change in (
            log.rsplit("\n", 1)[0],
            log.replace("b=90", "b=nan", 1),
            log.replace("406978560", "0"),
            log.replace("523776", "1048576", 1),
            log + "\nrejected pos=0",
            *(log + "\n" + line for line in log.splitlines()[:5]),
        ):
            with self.assertRaises(ValueError):
                reduce(change)
