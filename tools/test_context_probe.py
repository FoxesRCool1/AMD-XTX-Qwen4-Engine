"""Small CPU-only contract checks. The encoder, worker and SSE stream are fakes."""
import io
import json
import re
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import context_probe as probe


def options(**kw):
    return SimpleNamespace(**{
        "seed": 17, "model": "synthetic", "tokens": 4097, "max_tokens": 128,
        "edit": True, "warm": True, "dry": False, **kw,
    })


class Fake(probe.Local):
    def __init__(self):
        super().__init__(18247)
        self.calls = []
        self.live = []
        self.busy = False

    def send(self, path, body=None):
        if path == "/slots":
            return [{"id_task": int(self.busy), "is_processing": self.busy}]
        if path == "/v1/models":
            engine = {"kv": "q8_0", "seqs": 1, "seq_ctx": 8192}
            return {"data": [{"id": "test", "meta": {"n_ctx": 8192, "engine": engine}}]}
        if path == "/apply-template":
            return {"prompt": "".join(m["role"] + ":" + m["content"] for m in body["messages"])}
        if path == "/tokenize":
            pieces = re.findall(r"[a-zA-Z]+|[0-9]|.", body["content"], re.S)
            ids = [int.from_bytes(p.encode()[:3], "little") for p in pieces]
            if body["with_pieces"]:
                return {"tokens": [{"id": n, "piece": p} for n, p in zip(ids, pieces)]}
            return {"tokens": ids}
        raise AssertionError(path)

    def complete(self, body):
        _, ids, _ = self.encode(body)
        self.calls.append(body)
        cached = 0
        if body["cache_prompt"]:
            cached = probe.prefix(self.live, ids)
            self.live = ids
        values = re.findall(
            r"2026-09-13 .*?release ID (\d+)", body["messages"][0]["content"])
        if len(body["messages"]) > 1:
            values.reverse()
        return {
            "timings": {"prompt_n": len(ids) - cached, "cache_n": cached, "predicted_n": 32},
            "usage": {"prompt_tokens": len(ids), "completion_tokens": 32,
                      "prompt_tokens_details": {"cached_tokens": cached}},
            "answer": json.dumps(list(map(int, values))), "stop": "stop",
        }


class ContextTests(unittest.TestCase):
    def test_exact_fitting_and_version_locations(self):
        for size in (2048, 4095, 4096, 4097, 7951):
            api, args = Fake(), options(tokens=size)
            shape = probe.fit(api, args)
            _, ids, truth, fields = probe.prepare(api, args, shape)
            _, changed, new, _ = probe.prepare(api, args, shape, True)
            self.assertEqual(len(ids), size)
            self.assertEqual(len(changed), size)
            self.assertEqual(len(fields["old_records"]), 5)
            self.assertEqual(truth[:2] + truth[3:], new[:2] + new[3:])
            self.assertNotEqual(truth[2], new[2])
            self.assertEqual(fields, probe.prepare(api, args, shape)[3])
            self.assertLess(abs(50 - fields["depth_pct"][2]), 5)

    def test_warm_edit_and_control(self):
        api, out = Fake(), io.StringIO()
        with patch.object(probe, "chat", Fake.complete):
            self.assertTrue(probe.run(api, options(), out))
        rows = [json.loads(row) for row in out.getvalue().splitlines()]
        self.assertEqual([r["kind"] for r in rows], ["cold", "warm", "edit", "edit-cold"])
        self.assertEqual([r["correct"] for r in rows], [5] * 4)
        self.assertEqual(rows[0]["timings"]["cache_n"], 0)
        self.assertEqual(rows[1]["timings"]["cache_n"], 4097)
        self.assertGreater(rows[2]["timings"]["cache_n"], 0)
        self.assertEqual(rows[3]["timings"]["cache_n"], 0)
        self.assertTrue(rows[3]["same_ids"] and rows[3]["same_answer"])
        self.assertNotEqual(rows[0]["ids"], rows[2]["ids"])
        self.assertNotEqual(rows[2]["request"], rows[3]["request"])

    def test_cold_budget_busy_and_render_only(self):
        api = Fake()
        with patch.object(probe, "chat", Fake.complete):
            self.assertTrue(probe.run(api, options(dry=True), io.StringIO()))
            self.assertFalse(api.calls)
            with self.assertRaisesRegex(ValueError, "reserve"):
                probe.run(api, options(tokens=8192), io.StringIO())
            api.busy = True
            with self.assertRaisesRegex(ValueError, "fresh"):
                probe.run(api, options(), io.StringIO())
            self.assertTrue(probe.run(api, options(warm=False, edit=False), io.StringIO()))
            self.assertFalse(api.calls[-1]["cache_prompt"])

    def test_visible_completion_can_be_cached_before_followup(self):
        api = Fake()
        first = {"answer": "123", "usage": {"completion_tokens": 4}}
        warm = [10, 11, 49, 50, 51, 12, 13]
        self.assertEqual(probe.cached_prefix(api, warm[:2], first, warm), 5)
        first["answer"] = "143"
        self.assertEqual(probe.cached_prefix(api, warm[:2], first, warm), 3)
        first["usage"]["completion_tokens"] = 0
        self.assertEqual(probe.cached_prefix(api, warm[:2], first, warm), 2)

    def test_invalid_cache_and_worker_counts(self):
        result = Fake().complete(probe.request(options(), "code", False))
        n = result["usage"]["prompt_tokens"]
        with self.assertRaisesRegex(ValueError, "invalid reuse"):
            probe.check_counts(result, n, True, 1)
        result["timings"].update(prompt_n=n - 1, cache_n=1)
        with self.assertRaisesRegex(ValueError, "mismatch"):
            probe.check_counts(result, n, False, 0)
        result["usage"]["prompt_tokens_details"]["cached_tokens"] = 1
        with self.assertRaisesRegex(ValueError, "cold"):
            probe.check_counts(result, n, False, 0)
        with self.assertRaisesRegex(ValueError, "mismatch"):
            probe.check_counts(result, n + 1, True, 1)

    def test_stream_and_strict_scoring(self):
        data = [
            b": keepalive\n",
            b'data: {"choices":[{"delta":{"content":null}}]}\n',
            b'data: {"choices":[{"delta":{"content":"[1,2,"}}]}\n',
            b'data: {"choices":[{"delta":{"content":"3,4,5]"}}]}\n',
            b'data: {"choices":[{"finish_reason":"stop"}],"timings":{"ttft_ms":7}}\n',
            b'data: {"choices":[],"usage":{"prompt_tokens":10}}\n',
            b"data: [DONE]\n",
        ]
        with patch.object(probe.time, "perf_counter", side_effect=[2, 4]):
            result = probe.read_stream(data, 1)
        self.assertEqual(result["visible_ttft_ms"], 1000)
        self.assertEqual(result["timings"]["ttft_ms"], 7)
        expected, old = [1, 2, 3, 4, 5], [6, 7, 8, 9, 10]
        self.assertTrue(probe.grade(result["answer"], "stop", expected, old)["exact"])
        self.assertFalse(probe.grade(result["answer"], "length", expected, old)["exact"])
        for bad in ["[true,2,3,4,5]", "[1,2,3,4,5,6]", "not JSON", "[1,2,3,4,4]"]:
            self.assertFalse(probe.grade(bad, "stop", expected, old)["exact"])
        self.assertEqual(probe.grade("[6,1]", "stop", expected, old)["scores"],
                         ["obsolete", "wrong", "missing", "missing", "missing"])
        with self.assertRaisesRegex(ValueError, "disconnected"):
            probe.read_stream(data[:-1], 0)


if __name__ == "__main__":
    unittest.main()
