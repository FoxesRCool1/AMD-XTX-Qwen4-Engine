"""Offline geometry, route and masking checks for the bounded XTX profile."""

import unittest
from argparse import Namespace
from pathlib import Path

from kv_capacity import verify_batches
from xtx_budget import U32, add, budget, mul
from xtx_guard import MIB
from xtx_profile import DEPTHS, layout, profile


def reference(selected, query, hot, end, cap):
    """Simulate one layer and chunk. Only transports may be deduplicated."""
    host = list(range(end))
    ring = [None] * hot
    for i in host:
        ring[i % hot] = i
    slots = {}
    for b in selected:
        if b * 4 + 3 + hot < end and b not in slots and len(slots) < cap:
            slots[b] = host[b * 4 : b * 4 + 4]
    result = []
    for b in selected:
        for i in range(4 * b, 4 * b + 4):
            if i > query:
                continue
            if i + hot >= end:
                result.append(ring[i % hot])
            elif b in slots:
                result.append(slots[b][i % 4])
            else:
                result.append(host[i])
    return result, list(slots)


class BoundedTests(unittest.TestCase):
    def test_reference(self):
        for end in [16, 17, 63, 64, 65, 123]:
            for n in [0, 1, 2, 8, 32]:
                for seq in [
                    [],
                    [0],
                    [1, 1, 0],
                    [0, 2, 1, 3],
                    [2, 1, 2, 0],
                    [0, 3, 1, 2] * 3,
                    [0, (end - 1) // 4],
                    [(end - 1) // 4],
                    list(range((end + 3) // 4)),
                ]:
                    rows, slots = reference(seq, end - 1, 8, end, n)
                    self.assertEqual(
                        rows,
                        [i for b in seq for i in range(b * 4, min(end, b * 4 + 4))],
                    )
                    self.assertEqual(
                        slots,
                        list(dict.fromkeys(b for b in seq if b * 4 + 3 < end - 8))[:n],
                    )
        self.assertEqual(
            reference([0, 2, 4, 1], 9, 8, 20, 1)[0], [0, 1, 2, 3, 8, 9, 4, 5, 6, 7]
        )
        # Every selected cold block in a different page. Host reads take
        # over when the tiny stage fills. No missing or reordered key.
        blocks = list(range(0, 512 * 512, 512))
        rows, slots = reference(blocks, 1048575, 65536, 1048576, 2)
        self.assertEqual(rows, [b * 4 + i for b in blocks for i in range(4)])
        self.assertEqual(slots, [0, 512])

    def test_checked_plan(self):
        with self.assertRaises(RuntimeError):
            mul(1 << 63, 2)
        with self.assertRaises(RuntimeError):
            add((1 << 64) - 1, 1)
        plan = {
            "ctx": 1048576,
            "hot": 65536,
            "fits": True,
            "seqs": 1,
            "kv": "q8",
            "spec": 2,
            "chunk": 2048,
            "batch": 8192,
            "snapshot": {
                "device": {"index": 0, "free": 24 << 30},
                "bar": {"index": 2},
                "host": {"free": 30 << 30},
                "ram": 48 << 30,
            },
            "weights": {"device": 16 << 30, "bar": 0, "host": 3 << 30},
            "buffers": {
                "host_kv": 11968 * MIB,
                "kv": 1522554880,
                "slot_bytes": 109669120,
                "prefill": 744559616,
                "decoder_including_kv": 2 << 30,
                "bar": 64 * MIB,
                "driver_slack": 8 * MIB,
                "device_keep": 256 * MIB,
                "checkpoints": 1589133312,
                "park_limit": 4 << 30,
                "park_target": 4 << 30,
                "system_keep": 4 << 30,
                "staging": 128 * MIB,
                "gather_ram": 128 * MIB,
                "ple_mapping": 11520258240,
            },
            "need": {
                "device": 18 * 1024 * MIB + 264 * MIB + 744559616,
                "bar": 64 * MIB,
            },
        }
        result = budget(plan, 1000000, 280, U32, U32 - 3)
        self.assertEqual(result["room"], 48576)
        self.assertEqual(result["pool_minus_layer"], -493 * MIB)
        self.assertFalse(result["park_fits_payload"])
        self.assertEqual(result["batch_tail"], (122, 575))
        for count, storage, alloc in [
            (1048576, U32, U32),
            (1, 500, U32),
            (1, U32, 500),
        ]:
            with self.assertRaises(RuntimeError):
                budget(plan, count, 280, storage, alloc)

    def test_route(self):
        for n in DEPTHS:
            args = Namespace(
                ctx=524288,
                action="capacity",
                tokens=n,
                pages=280,
                model=Path("gguf"),
                build=Path("server"),
            )
            layout(args)
            _, settings, cmd = profile(args)
            self.assertIn("--confirm-context", cmd)
            self.assertGreater(args.ctx, n)
            self.assertEqual(settings["KV_SLOTS"], "2048")
            self.assertEqual(settings["PF_KV_SWEEP"], "bounded")
            limit = min(n - 1, args.pages * 2048)
            batches = [
                f"bounded batch start={pos} n={min(8192, n - 1 - pos)} total={n - 1}"
                for pos in range(0, n - 1, 8192)
            ]
            head = f"stage_slots=10\nsweep begin pinned=true\nsweep handoff positions={limit} ns=10\n"
            if limit < n - 1:
                head += f"sweep tiered start={limit} total={n - 1} pages={args.pages}\n"
            verify_batches(head + "\n".join(batches), n, args.pages)
            with self.assertRaises(RuntimeError):
                verify_batches(head + "\n".join(batches[:-1]), n, args.pages)


if __name__ == "__main__":
    unittest.main()
