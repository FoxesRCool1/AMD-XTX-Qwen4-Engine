"""Work and transfer controls, independent of GPU or prompt data."""

import unittest
from collections import Counter

import work
from calibration import rates
from calibration_work import payload
from kv_kernels import joined_gemm, operation, project


class Controls(unittest.TestCase):
    def test_planes(self):
        for direction, n in (("h2d", 493568), ("d2h", 287)):
            b = n * 544
            probe = {
                "key": f"kv_{direction}_{n}",
                "phases": 1,
                "marker": "span",
                "shader": "vkCmdCopyBuffer",
                "read": b,
                "write": b,
                "flops": 0,
            }
            sample = {"runs": 7, "gpu_ns": b, "wall_ns": b + 200}
            self.assertEqual(rates(probe, sample), (7, "GB/s"))
            info = payload(probe)
            self.assertEqual(info["host_read_bytes"] + info["host_write_bytes"], b)
            self.assertEqual(info["device_read_bytes"] + info["device_write_bytes"], b)
            with self.assertRaises(ValueError):
                payload({**probe, "read": b - 1})

    def test_half_width(self):
        h = work.histogram([16] * 256, [15] * 256)
        raw = {
            "phase": "moe_down",
            "name": "gemm_exp_q4_k",
            "grid": "16,768,1",
            "layer": "12",
            "spec": "0,1,0,1",
            "planes": "0",
            "bytes": "0",
        }
        r = operation(raw, {"start": 0, "end": 8192}, {12: h}, Counter())
        full = work.expert(raw["name"], True, [0, 1, 0, 1], h)
        for k in (
            "useful_flops",
            "executed_flops",
            "logical_write_bytes",
            "modeled_read_bytes",
        ):
            self.assertEqual(2 * r[k], full[k])
        self.assertEqual(
            2 * r["logical_read_bytes"],
            full["logical_read_bytes"] + full["activation_bytes"],
        )

    def test_group_between_barriers(self):
        def event(i, barrier, ns):
            return (
                {
                    "name": "gemm_f16",
                    "role": "test",
                    "layer": "1",
                    "i": i,
                    "barriers": barrier,
                    "gpu_ns": ns,
                },
                {"executed_flops": 10**8},
            )

        groups = list(
            joined_gemm(
                [
                    event(0, 1, 2000),
                    event(1, 0, 100),
                    event(2, 1, 1500),
                    event(0, 0, 1000),
                ]
            )
        )
        self.assertEqual(len(groups), 1)
        self.assertEqual(groups[0]["above_before"], 1)
        self.assertFalse(groups[0]["over_nominal"])
        self.assertEqual(groups[0]["gpu_ns"], 2100)

    def test_no_physical_traffic_inference(self):
        row = {
            "format": "fp16",
            "logical_read_bytes": 10**9,
            "logical_write_bytes": 10**9,
            "executed_flops": 120 * 10**9,
            "gpu_ns": 4000000,
            "memory": "device",
        }
        refs = {"fp16": 123e12, "copy": 960e9}
        result = project(row, refs)
        self.assertAlmostEqual(result["logical_roof_tflops"], 57.6)
        self.assertAlmostEqual(result["tflops"], 30)
        self.assertEqual(result["logical_flop_per_byte"], 60)
        self.assertIsNone(project({**row, "memory": "mapped_weights"}, refs)["ideal_s"])
