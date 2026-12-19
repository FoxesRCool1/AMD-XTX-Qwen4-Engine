"""Small CPU-only RF fixtures. No binaries, network, GPU access or user data."""

import csv
import json
import sys
import tempfile
import unittest
from collections import Counter
from hashlib import sha256
from pathlib import Path
from xml.etree import ElementTree

sys.path.insert(0, str(Path(__file__).resolve().parent))
import analyze
from reports import ceilings, summary
from trace_input import (
    ROUND_INCLUDES_QUERIES,
    parse,
    round_metadata,
    validate,
    verify_manifest,
)
from trace_rows import broad_family, derive
from work import (
    FMA,
    WMMA,
    byte_count,
    count,
    dense,
    elapsed_ticks,
    expert,
    gdn,
    groups,
    histogram,
    pad,
    roof,
    score,
    seconds,
    sparse,
    topk,
    unpack,
)


class Arithmetic(unittest.TestCase):
    def test_brief_fixture_only(self):
        v = roof(120e9, 2e9, 0.004, 123e12, 960e9)
        self.assertEqual(v["flop_per_byte"], 60)
        self.assertEqual(v["tflops"], 30)
        self.assertEqual(v["gb_s"], 500)
        self.assertEqual(v["roof_tflops"], 57.6)
        self.assertEqual(v["knee"], 128.125)
        self.assertAlmostEqual(v["fraction"], 0.520833333)
        self.assertAlmostEqual(v["ideal_s"], 0.002083333)

    def test_no_point_and_above_roof(self):
        for f, b, t in ((0, 20, 0.1), (12, None, 0.1), (12, 0, 0.1), (12, 1, 0)):
            self.assertFalse(roof(f, b, t, 3, 10))
        self.assertGreater(roof(12, 3, 1, 3, 10)["fraction"], 1)

    def test_units_and_timestamps(self):
        for value, unit in ((4000000, "ns"), (4000, "us"), (4, "ms")):
            self.assertEqual(seconds(value, unit), 0.004)
        self.assertEqual(byte_count(2, "GB"), 2_000_000_000)
        self.assertEqual(byte_count(2, "GiB"), 2_147_483_648)
        self.assertEqual(elapsed_ticks(2**36 - 3, 4, 36), 7)
        self.assertEqual(elapsed_ticks(2**64 - 2, 1, 64), 3)
        with self.assertRaises(ValueError):
            seconds(-1, "ms")
        with self.assertRaises(ValueError):
            elapsed_ticks(0, 3, 0)

    def test_dense_padding_and_corrections(self):
        self.assertEqual(FMA, 2)
        self.assertEqual(WMMA, 8192)
        self.assertEqual(pad(287), 320)
        for split, factor in enumerate((1, 3, 2, 2)):
            v = dense(260, 2048, 8192, 2047, [256, 2, 4, split], 4)
            self.assertEqual(v["useful_flops"], 2 * 260 * 2047 * 8192)
            self.assertEqual(v["executed_flops"], 2 * 320 * 2048 * 8192 * factor)
            self.assertEqual(v["logical_write_bytes"], 4 * 320 * 2048 * 4)
        v = dense(64, 64, 512, 64, [256, 4, 4], 1, integer=True)
        self.assertEqual(v["executed_flops"], 2 * 64 * 64 * (2 * 512 + 32))
        self.assertEqual(v["logical_write_bytes"], 2 * 4 * 64 * 64)

    def test_mtp_second_tile(self):
        chunk = {"n": 2047, "pad": 2048}
        op = {
            "phase": "mtp",
            "role": "gemm_f16:mtp_eh",
            "mnk": "2048,4096,4096",
            "spec": "256,4,4,1",
            "name": "gemm_f16",
            "grid": "64,64,1",
        }
        offsets = Counter()
        for real in (1024, 1023):
            v = derive(op, chunk, None, None, offsets)
            self.assertEqual(v["useful_flops"], 2 * 2048 * 4096 * 4 * real)

    def test_routing(self):
        uniform = [64] * 256
        skew = [0] * 248 + [2048] * 8
        padded = [1, 127] * 128
        a, b, c = [histogram(v, v) for v in (uniform, skew, padded)]
        self.assertEqual(a["real_pairs"], b["real_pairs"])
        self.assertEqual(a["items"], 256)
        self.assertEqual(b["items"], 128)
        self.assertLess(c["occupancy"], 1)
        self.assertEqual(c["padded_pairs"], 128 * (16 + 128))
        self.assertEqual(histogram(padded, [0, 127] * 128)["real_pairs"], 127 * 128)
        with self.assertRaises(ValueError):
            histogram(padded, uniform)
        for h in (a, b, c):
            d = expert("gemm_expgu_iq4_xs", False, [], h)
            self.assertEqual(d["useful_flops"], 4 * 512 * 2048 * h["real_pairs"])
            self.assertEqual(d["executed_flops"], 4 * 512 * 2048 * h["padded_pairs"])
            self.assertEqual(d["weight_bytes"], h["experts"] * 2 * 512 * 8 * 136)
            d = expert("gemm_exp_q4_k", True, [1], h)
            self.assertEqual(d["executed_flops"], 6 * 2048 * 512 * h["padded_pairs"])

    def test_indexer_and_million(self):
        self.assertEqual(groups(1_048_576), 137_438_691_328)
        self.assertGreater(1024 * groups(1_048_576) * 10, 2**32)
        for end in range(260):
            self.assertEqual(groups(end), sum(i // 4 for i in range(1, end + 1)))
        self.assertEqual(score(0, 1, 0)["executed_flops"], 0)
        v = score(499712, 31, 1)
        self.assertEqual(
            v["useful_flops"], 1024 * sum(i // 4 for i in range(499713, 499744))
        )
        self.assertEqual(v["executed_flops"], 2048 * 64 * pad(499743 // 4, 32))
        self.assertEqual(v["logical_write_bytes"], v["useful_flops"] // 256)

    def test_attention(self):
        v = sparse(4096, 4, 17)
        self.assertEqual(v["elements"], 4 * 2048 + 6)
        self.assertEqual(v["active_partials"], 3 * 17 + 16)
        self.assertEqual(v["executed_flops"], (3 * 17 + 16) * 2 * 8 * 32 * 8192)
        self.assertEqual(sparse(0, 3, 17, True)["active_partials"], 2)
        self.assertEqual(topk("attn_topk", 0, 64, 4)["elements"], 0)
        v = topk("attn_topk_wide1", 131072, 1, 4)
        self.assertEqual(v["elements"], 32768)
        self.assertEqual(v["logical_write_bytes"], 4 * 1024 * 4)
        self.assertEqual(topk("attn_topk_wide2", 131072, 1, 4)["elements"], 2048)

    def test_pack_and_scan(self):
        v = unpack("dq_iq4_xs", 260, 8192, 2)
        self.assertEqual(v["logical_read_bytes"], 260 * 32 * 136)
        self.assertEqual(v["logical_write_bytes"], 320 * 8192 * 4)
        self.assertIsNone(v["executed_flops"])
        self.assertEqual(
            gdn("pf_gdn_conv", 287, 320)["executed_flops"], 2 * 4 * 8192 * 320
        )
        self.assertEqual(
            gdn("pf_gdn_delta", 287, 320)["executed_flops"], 7 * 32 * 128**2 * 287
        )

    def test_aggregate_and_unknowns(self):
        rows = [
            dict(
                count("fp16", "fixture", f, f, b, 0, b),
                gpu_ns=t,
                dispatches=1,
                barriers=0,
                memory="device",
                device="RX 7900 XTX",
            )
            for f, b, t in ((1000, 10, 100), (500, 140, 400))
        ]
        v = summary(rows, 500, {})
        self.assertEqual(v["logical_flop_per_byte"], 10)
        self.assertAlmostEqual(v["tflops"], 0.003)
        self.assertIsNone(v["vram_read_bytes"])
        self.assertEqual(v["pcie_write_bytes_source"], "unknown")


def fake_capture(root):
    """The temporary manifest exercises normal validation. All data stay in this directory."""
    rid, device = "unit-test", "RX 7900 XTX"
    run = {
        "run_id": rid,
        "sha": "test",
        "device": device,
        "mode": "detail",
        "ctx": 524288,
        "chunk": 2048,
        "batch": 2048,
        "hot": 90112,
        "prompt_tokens": 65,
        "stage": "family",
        "server_log": "server.log",
        "client": "client.jsonl",
        "format": "f16",
        "spec": 2,
    }
    manifest = {
        "schema": 1,
        "runs": [run],
        "sha": "test",
        "device": device,
        "shader_keys": "fnv.json",
        "shader_manifest": "shaders.json",
    }
    capture = {
        "run_id": rid,
        "kind": "cold",
        "tokens": 65,
        "ids": "test",
        "answer_sha256": "test",
        "usage": {"prompt_tokens": 65, "completion_tokens": 1},
        "visible_ttft_ms": 10,
        "elapsed_ms": 11,
        "timings": {"prompt_n": 65, "cache_n": 0, "prompt_ms": 9},
    }
    lines = [
        "pf_trace rf_gather pos=0 n=64 t=11.999 end=12 cpu_us=1000 bytes=524288",
        "pf_trace chunk t=12 end=12.01 wall=10 n=64 pos=0 pad=64 form=shallow",
        (
            "pf_trace rf pos=0 n=64 pad=64 mode=detail gpu_ns=4000000 dispatches=2 "
            "barriers=1 queries=3 queue=0 bits=64 period_ns=10 mask=ALL_COMMANDS stamp_us=0.1 "
            "available=1 ctx=524288 hot=90112 chunk=2048 format=f16 bar_write_us=0.2"
        ),
    ]
    for i, (name, spec, mnk, ns) in enumerate(
        (
            ("gemm_f16", "256,4,4,1", "2048,64,2048", 3500000),
            ("pf_gdn_conv", "-", "0,0,0", 500000),
        )
    ):
        lines.append(
            f"pf_trace rf_phase pos=0 phase={name} gpu_ns={ns} dispatches=1 "
            f"barriers={i} ranges=1"
        )
        lines.append(
            f"pf_trace rf_op pos=0 i={i} layer=0 phase={name} name={name} role={name} "
            f"grid=64,64,1 wave=32 spec={spec} shader={i + 1:016x} gpu_ns={ns} "
            f"barriers={i} local=256,1,1 mnk={mnk} bytes=0 dispatches=1"
        )
    names = {"gemm_f16": "a", "pf_gdn_conv": "b"}
    raw = json.dumps(names)
    (root / "shaders.json").write_text(raw)
    manifest["shader_manifest_sha256"] = sha256(raw.encode()).hexdigest()
    keys = {
        f"{i + 1:016x}": {"name": k, "sha256": v}
        for i, (k, v) in enumerate(names.items())
    }
    (root / "fnv.json").write_text(json.dumps(keys))
    hist = ",".join(["2"] * 256)
    for i in range(40):
        lines.append(
            f"pf_trace rf_moe pos=0 layer={i} n=64 routed=64 counts={hist} real_counts={hist}"
        )
        if i % 4 == 3:
            lines.append(
                f"pf_trace stage pos=0 layer={i} validated=1 unique=0 staged=0 slots=1 "
                "overflow=0 requests=0 fallback=0 fallback_cells=0 mixed_cells=0 "
                "logical_h2d_bytes=0 stage_bytes=0 fallback_bytes=0"
            )
    (root / "manifest.json").write_text(json.dumps(manifest))
    (root / "client.jsonl").write_text(json.dumps(capture))
    (root / "server.log").write_text("\n".join(lines))
    return manifest


class Offline(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=Path(__file__).parent)
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.meta = fake_capture(self.root)
        self.run = self.meta["runs"][0]
        self.path = self.root / "server.log"

    def test_deterministic_reports(self):
        out = self.root / "outputs"
        first = None
        for attempt in range(2):
            rows = analyze.build(self.root / "manifest.json", out)
            self.assertEqual(rows[0]["tokens"], 64)
            self.assertEqual(rows[0]["gather_us"], 1000)
            self.assertAlmostEqual(rows[0]["interval_s"], 0.01)
            self.assertEqual(rows[0]["gpu_unassigned_s"], 0)
            files = {f.name: f.read_bytes() for f in out.iterdir()}
            if attempt:
                self.assertEqual(files, first)
            first = files
        samples = [json.loads(s) for s in files["samples.jsonl"].splitlines()]
        self.assertEqual(json.loads(json.dumps(samples)), samples)
        self.assertEqual(sum(r["scope"] == "dispatch" for r in samples), 2)
        self.assertTrue(all(r["vram_read_bytes"] is None for r in samples))
        for path in out.glob("*.svg"):
            ElementTree.parse(path)
        with (out / "groups.csv").open() as f:
            self.assertEqual(
                [r["family"] for r in csv.DictReader(f)], ["gemm_f16", "pf_gdn_conv"]
            )

    def test_duplicate_and_negative(self):
        text = self.path.read_text()
        self.path.write_text(text + "\n" + text)
        with self.assertRaisesRegex(ValueError, "duplicate"):
            parse(self.path)
        self.path.write_text(text.replace("gpu_ns=4000000", "gpu_ns=-1"))
        with self.assertRaisesRegex(ValueError, "negative"):
            parse(self.path)

    def test_disjoint_and_wrap(self):
        rows = parse(self.path)
        rows[0]["rf"][()]["gpu_ns"] += 1
        with self.assertRaisesRegex(ValueError, "inconsistent phase sum"):
            validate(rows, self.run, self.meta)
        rows[0]["rf"][()]["bits"] = 4
        with self.assertRaisesRegex(ValueError, "wrap"):
            validate(rows, self.run, self.meta)

    def test_round_metadata(self):
        for ctx, expected in ((524288, 34873344), (1048576, 67108864)):
            raw = expected + 2048 * 4608 * 4
            span = {"ctx": ctx, "chunk": 2048, "round_bytes": raw}
            actual = round_metadata(ROUND_INCLUDES_QUERIES, span)
            self.assertEqual(actual["round_bytes"], expected)
            self.assertEqual(actual["raw_round_bytes"], raw)
            self.assertEqual(actual["round_bytes_source"], "derived")
            self.assertEqual(round_metadata("different", span)["round_bytes"], raw)
            with self.assertRaisesRegex(ValueError, "scratch"):
                round_metadata(ROUND_INCLUDES_QUERIES, dict(span, round_bytes=expected))

    def test_disjoint_families(self):
        self.assertEqual(broad_family("moe_shared"), "moe")
        self.assertEqual(broad_family("gdn_scan"), "gdn")
        for key in ("attn_prep", "stage_clear", "pair", "score", "topk", "independent"):
            self.assertEqual(broad_family(key), "attention")
        self.assertEqual(broad_family("diagnostic"), "diagnostic")
        self.assertEqual(broad_family("mtp"), "mtp")
        self.assertEqual(broad_family("embed"), "other")
        analyze.build(self.root / "manifest.json", self.root)
        with (self.root / "families.csv").open() as f:
            families = list(csv.DictReader(f))
        self.assertAlmostEqual(sum(float(r["gpu_share"]) for r in families), 1)
        self.assertEqual(sum(int(r["dispatches"]) for r in families), 2)

    def test_nominal_warning_without_clipping(self):
        text = (
            self.path.read_text().replace("3500000", "100").replace("4000000", "500100")
        )
        self.path.write_text(text)
        analyze.build(self.root / "manifest.json", self.root)
        with (self.root / "kernel-summary.csv").open() as f:
            row = next(csv.DictReader(f))
        self.assertEqual(row["above_nominal_compute"], "True")
        self.assertGreater(float(row["tflops"]), 123)
        self.assertIn("above nominal", row["timing_warning"].lower())
        self.assertIn(
            "exceed peak compute", (self.root / "roofline-fp16.svg").read_text()
        )

    def test_bad_manifest(self):
        for overrides in (
            {"device": "other"},
            {"run_id": "fixture-only"},
            {"fixture": True},
        ):
            with self.assertRaises(ValueError):
                verify_manifest(dict(self.meta, runs=[dict(self.run, **overrides)]))
        with self.assertRaisesRegex(ValueError, "duplicate"):
            verify_manifest(dict(self.meta, runs=[self.run, self.run]))

    def test_invalid_calibration_excluded(self):
        path = self.root / "calibration.jsonl"
        rows = [
            {
                "device": self.run["device"],
                "resource": k,
                "unit": unit,
                "value": 10,
                "valid": ok,
            }
            for k, unit, ok in (
                ("fp16_matrix", "TFLOP/s", False),
                ("fp32_independent", "TFLOP/s", True),
                ("vram_copy", "GB/s", True),
            )
        ]
        path.write_text("\n".join(map(json.dumps, rows)))
        _, local = ceilings(path, self.run["device"])
        self.assertEqual(local, {"fp32": (10e12, 10e9)})


if __name__ == "__main__":
    unittest.main()
