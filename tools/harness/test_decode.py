"""Offline checks for paired XTX decode diagnostics."""

import json
import runpy
import tempfile
import unittest
from pathlib import Path

decode = runpy.run_path(str(Path(__file__).with_name("decode.py")))


def sweep(warm):
    prompts = ["copy", "long", "reason"]
    seeds = [1, 2, 3, 4, 5]
    run = dict(
        runner="bench-endpoint", warmup=True, two_turn=False, n=512,
        sampling=dict(cache_prompt=warm), prompts=prompts, seeds=seeds,
        expected_prompt_tokens=[10, 20, 30],
        workloads=[dict(name=p, sha256=p) for p in prompts],
        server=dict(entry=dict(meta=dict(engine={}, n_ctx=131072))),
    )
    shards = [dict(sha256=h) for h in decode["gate"]["SHARDS"]]
    yield dict(type="env", run=run, system={}, model=dict(shards=shards))
    for prompt, total in zip(prompts, run["expected_prompt_tokens"], strict=True):
        for seed in seeds:
            cached = total - 1 if warm and seed != seeds[0] else 0
            yield dict(
                type="row", prompt=prompt, seed=seed, text_hash="same",
                prompt_n=total - cached, cache_n=cached, predicted_n=512,
                finish_reason="length", gpu=dict(power_level="high"),
                draft_n=360, draft_n_accepted=312, draft_n_short_miss=1,
                tok_s=100, prompt_tps=1000, ttft_ms=10,
                timings=dict(rounds=200, host_us=dict(round=25600, draft_wait=1000, trunk_wait=24000)),
            )
    yield dict(type="end", summary=True, rows=15)


class DecodeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.ref = self.root / "ref"
        self.cand = self.root / "cand"
        for path in (self.ref, self.cand):
            path.mkdir()
            (path / "build").write_text("a server\nb client\n")
            (path / "probe.json").write_text("[]")
            (path / "diagnostic.log").touch()
            for mode in ("cold", "warm"):
                self.save(path, mode, sweep(mode == "warm"))

    def save(self, path, mode, rows):
        (path / (mode + ".jsonl")).write_text("".join(json.dumps(r) + "\n" for r in rows))

    def test_seed_pairing_and_cache_fill(self):
        rows = list(sweep(False))
        rows[6]["tok_s"] = 80
        rows[6]["timings"]["host_us"].update(round=32000, trunk_wait=30000)
        self.save(self.cand, "cold", rows)
        report = decode["diagnose"](self.ref, self.cand)
        self.assertEqual([r["seed"] for r in report["cached"]["long"]["seeds"]], [2, 3, 4, 5])
        group = report["cold"]["long"]
        self.assertEqual(group["paired_median_pct"], 0)
        self.assertAlmostEqual(group["seeds"][0]["change_pct"], -20)
        self.assertEqual(group["seeds"][0]["delta_us"]["remaining"], 400)

    def test_cold_gate_rejects_warm(self):
        with self.assertRaisesRegex(ValueError, "cache mode"):
            decode["gate"]["read"](self.ref / "warm.jsonl")

    def test_incomparable_work(self):
        for key in ("draft_n", "rounds", "cache_n", "text_hash"):
            with self.subTest(key=key):
                rows = list(sweep(True))
                row = rows[7]
                (row["timings"] if key == "rounds" else row)[key] = 0
                self.save(self.cand, "warm", rows)
                with self.assertRaises(ValueError):
                    decode["diagnose"](self.ref, self.cand)


if __name__ == "__main__":
    unittest.main()
