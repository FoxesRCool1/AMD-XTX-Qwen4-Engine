import json
import os
import unittest

from probe import delta, parse_sse, sample, stat, summary


class Counters(unittest.TestCase):
    def test_accounting(self):
        a = {"pid": 42, "start": 10, "ticks": 2**64, "time": 10, "minor": 0, "major": 0}
        b = dict(a, time=10 + 10**9, ticks=a["ticks"] + 150)
        self.assertEqual(delta(a, b, 500, 100)["cpu_per_1k"], 3)
        self.assertEqual(delta(a, b, 0, 100)["cores"], 1.5)
        self.assertIsNone(delta(a, b, 0)["cpu_per_1k"])
        self.assertIsNone(delta(a, b, 0)["engine_s"])
        for bad in (
            None,
            dict(b, pid=43),
            dict(b, start=11),
            dict(b, ticks=0),
            dict(b, time=0),
        ):
            with self.assertRaises(ValueError):
                delta(a, bad, 3)
        self.assertIsNone(stat(None))
        self.assertEqual(
            stat("1 (a ) b) " + " ".join(map(str, range(20))))["ticks"], 23
        )

    def test_stream(self):
        lines = [
            b": keep-alive",
            b'data: {"choices":[{"delta":{"role":"assistant"}}]}',
            b'data: {"choices":[{"delta":{"tool_calls":[{"index":0}]}}]}',
            (
                b'data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}],'
                b'"timings":{"predicted_n":2}}'
            ),
            b"data: [DONE]",
        ]
        r = parse_sse(lines, 0, iter(range(10**6, 8 * 10**6, 10**6)).__next__)
        self.assertEqual((r["first_event_ms"], r["first_tool_ms"]), (1, 2))
        self.assertIsNone(r["ttft_content_ms"])
        self.assertEqual(r["status"], "ok")
        self.assertEqual(parse_sse(lines[:-1], 0)["status"], "truncated")

    def test_summary(self):
        self.assertIsNone(summary([], "cpu_s")["p95"])
        self.assertEqual(summary([{"status": "timeout"}], "cpu_s")["errors"], 1)

    def test_self(self):
        before = sample(os.getpid())
        row = delta(before, sample(os.getpid()), None)
        self.assertGreater(row["wall_s"], 0)
        self.assertGreaterEqual(row["cpu_s"], 0)
        self.assertIsNone(row["cpu_per_1k"])

    def test_fragmented_stream(self):
        def replay(parts):
            lines = []
            for part in parts:
                event = {"choices": [{"delta": part}]}
                lines.append(b"data: " + json.dumps(event).encode())
            lines.extend(
                [
                    b'data: {"choices":[{"delta":{},"finish_reason":"stop"}],"timings":{"predicted_n":3}}',
                    b'data: {"choices":[],"usage":{}}',
                    b"data: [DONE]",
                ]
            )
            return parse_sse(lines, 0, iter(range(1000000, 10000000, 1000000)).__next__)

        whole = replay([{"reasoning_content": "think"}, {"content": "ü文"}])
        split = replay(
            [{}, {"reasoning_content": "think"}, {"content": "ü"}, {"content": "文"}]
        )
        self.assertEqual(whole["text_hash"], split["text_hash"])
        self.assertEqual(split["output_tokens"], 3)
        self.assertEqual(split["first_reasoning_ms"], 2)
        self.assertEqual(split["ttft_content_ms"], 3)
        self.assertNotIn("think", json.dumps(split))
        self.assertEqual(
            parse_sse([b'data: {"error":{}}'], 0)["status"], "server-error"
        )
