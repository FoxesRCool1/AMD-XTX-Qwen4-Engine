import json
import unittest
from contextlib import contextmanager
from types import SimpleNamespace
from unittest.mock import patch

from swarm import append, message, replay
from swarm_http import fits, lcp, stream
from swarm_report import fingerprint, paired, summarize


class TestReport(unittest.TestCase):
    def test_hash_comparison(self):
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "trace.jsonl"
            request = {
                "kind": "request",
                "agent": "P",
                "wave": 0,
                "input_sha256": "i",
                "response_sha256": "r",
                "timings": {"predicted_n": 5},
            }
            rows = [
                {"kind": "plan", "waves": ["P"]},
                request,
                {"kind": "summary", "passed": True},
            ]

            def read():
                path.write_text("\n".join(map(json.dumps, rows)))
                return fingerprint(path)

            first = read()
            request["response_sha256"] = "changed"
            self.assertNotEqual(first, read())
            request["agent"] = "B"
            with self.assertRaises(ValueError):
                read()

    def test_paired_screen(self):
        trial = paired([1] * 5, [0.98] * 5)
        self.assertEqual(trial["bootstrap_95_ms"], [-20, -20])
        self.assertEqual(trial["median_ms"], -20)
        with self.assertRaises(ValueError):
            paired([1] * 4, [1] * 5)

    def test_unverified_trace_counts_work(self):
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "incomplete.jsonl"
            t = {
                "cache_events": [],
                "prompt_n": 14,
                "predicted_n": 3,
                "queue_ms": 0.1,
                "ttft_ms": 21,
                "cache_memory": {"peak_bytes": 64},
            }
            path.write_text(json.dumps({"timings": t}) + "\n")
            row = summarize(path)
            self.assertFalse(row["complete"])
            self.assertFalse(row["passed"])
            self.assertEqual(row["predicted_n"], 3)
            self.assertIsNone(row["p95_first_visible_ms"])


class TestReplay(unittest.TestCase):
    def test_limit_and_forks(self):
        for n in (1023, 1024, 1025, 41983, 41984, 41985, 131071, 131072, 131073):
            shared = [4] * n
            self.assertEqual(lcp(shared + [5], shared + [9], shared + [9, 4]), n)
            self.assertEqual(lcp(shared, shared + [9]), n)
        self.assertEqual(fits([1] * 249978, 4096, 262144, 3 * 768 + 1024), 4742)
        with self.assertRaises(ValueError):
            fits([1] * 100, 4, 103)
        old = message("a")
        new = append(old, {"role": "assistant", "content": ""}, "check")
        self.assertEqual(new[:1], old)
        self.assertEqual(new[-1]["role"], "tool")
        self.assertEqual(len(old), 1)

    def test_workflows(self):
        client = SimpleNamespace(
            model="m",
            meta={"seqs": 2, "seq_ctx": 1024, "swarm": "shadow"},
            drained=dict,
        )
        events = []

        def send(c, b, ids):
            events.append(b["swarm"])
            return {"role": "assistant", "content": "x"}, {
                "wall_ms": 2,
                "input_sha256": str(ids),
                "timings": {
                    "cache_n": 0,
                    "prefix_n": 0,
                    "prompt_n": len(ids),
                    "predicted_n": 4,
                    "park_refused": False,
                    "cache_events": [],
                    "pair_rounds": 0,
                    "swarm": {"generation": len(events)},
                },
            }

        args = SimpleNamespace(
            mode="shared",
            parent=100,
            child=20,
            width=1,
            output=4,
            hints=True,
            append=True,
            order="CBA",
            strict_parent=False,
        )
        with (
            patch("swarm.report") as log,
            patch("swarm.stream", send),
            patch(
                "swarm.render",
                lambda c, b: (
                    list(b["messages"][0]["content"]) + ["!"] * len(b["messages"])
                ),
            ),
        ):
            self.assertEqual(replay(client, args), 0)
            self.assertEqual(events[1]["parent"], {"branch": "P", "generation": 1})
            self.assertEqual(len(events[-1]["finished"]), 3)
            self.assertEqual(log.call_args_list[-2].kwargs["new_suffix"], 2)
            args.strict_parent = True
            self.assertEqual(replay(client, args), 1)
            args.width = 2
            client.meta["seqs"] = 1
            with self.assertRaises(AssertionError):
                replay(client, args)

    def test_stream(self):
        class Response(list):
            status = 200

        chunks = [
            {"choices": [{"delta": {"role": "assistant", "content": None}}]},
            {"choices": [{"delta": {"reasoning_content": "abc"}}]},
            {"choices": [{"delta": {"content": "xyz"}}]},
            {"timings": {"predicted_n": 2, "prompt_n": 1, "cache_n": 0}},
            {"usage": {"prompt_tokens": 1, "completion_tokens": 2}},
        ]
        lines = Response(
            [b"data: " + json.dumps(d).encode() for d in chunks] + [b"data: [DONE]"]
        )

        @contextmanager
        def connection(*args):
            yield lines

        c = SimpleNamespace(open=connection, meta={"seq_ctx": 20})
        with (
            patch("swarm_http.validate"),
            patch("swarm_http.time.monotonic", side_effect=range(30)),
        ):
            answer, row = stream(c, {"max_tokens": 2}, [1])
            self.assertEqual(answer["content"], "xyz")
            self.assertLess(row["first_payload_ms"], row["first_visible_ms"])
            self.assertNotIn("xyz", str(row))
            lines.pop()
            with self.assertRaises(AssertionError):
                stream(c, {"max_tokens": 2}, [1])


class TestIsolation(unittest.TestCase):
    def test_patch(self):
        import tempfile
        from pathlib import Path

        from swarm_task import BASE, Integration, candidate, read

        with tempfile.TemporaryDirectory() as tmp:
            work = Integration(Path(tmp))
            a = candidate("A", "<=", work.base)
            b = candidate("B", [2, 2, True], work.base)
            with self.assertRaises(AssertionError):
                work.stage(candidate("A", "<=", "expired"), "A")
            with self.assertRaises(AssertionError):
                candidate("A", "print(0)", work.base)
            with self.assertRaises(AssertionError):
                candidate("B", [1, 1, False], work.base)
            diff = work.verify(a, b)
            self.assertEqual(len(work.calls), 4)
            self.assertEqual(diff, work.verify(a, b))
            self.assertEqual(len(work.calls), 4)
            self.assertEqual(read(Path(tmp) / "source"), BASE)
            # A matching call ID and diff must not hide a changed base or artifact.
            with self.assertRaises(AssertionError):
                work.stage(candidate("A", "<=", "expired"), "A")
            with self.assertRaises(AssertionError):
                work.stage(a, "source")
            (Path(tmp) / "A/quota.py").write_text(BASE["quota.py"])
            with self.assertRaises(AssertionError):
                work.stage(a, "A")
            (Path(tmp) / "source/quota.py").write_text("stale")
            with self.assertRaises(AssertionError):
                work.stage(b, "B")

    def test_graph_retry(self):
        from swarm_task import run

        calls = []

        def send(client, body, ids):
            node = body["swarm"]["branch"]
            calls.append(node)
            value = {
                "P": (
                    {"symbol": "admissible", "equal_allowed": True}
                    if calls.count("P") == 1
                    else {"accept": True, "op": "<="}
                ),
                "A": {"op": "<" if calls.count("A") == 1 else "<="},
                "B": {"case": [2, 2, True]},
                "C": {"approve": True},
            }
            return {"content": json.dumps(value[node])}, {
                "timings": {
                    "predicted_n": 5,
                    "prompt_n": 1,
                    "swarm": {"generation": len(calls)},
                }
            }

        with (
            patch("swarm_task.render", return_value=[42]),
            patch("swarm_task.stream", send),
            patch("swarm_task.report") as log,
        ):
            run(SimpleNamespace(model="m", drained=dict), 1, True, 0)
            self.assertEqual(calls, list("PAABCP"))
            self.assertTrue(log.call_args_list[-1].kwargs["verified"])
            self.assertEqual(log.call_args_list[2].kwargs["attempt"], 2)
