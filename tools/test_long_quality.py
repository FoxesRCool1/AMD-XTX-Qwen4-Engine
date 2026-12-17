"""CPU-only LQ1 tests. No running server or GGUF required."""

import json
import re
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import long_quality as bench
import lq_cases as suite
import lq_report as report
import lq_verify as screening


class SourceTests(unittest.TestCase):
    def test_splits(self):
        questions = []
        lines = suite.source_lines()
        for split in ("dev", "holdout", "tiered"):
            keys = set()
            for _, _, seed in suite.documents(split):
                tasks = suite.cases(seed)
                self.assertEqual(tasks, suite.cases(seed))
                self.assertEqual(len(tasks), 50)
                dense = suite.layout(seed, lines, 1900, tasks)
                compact = suite.layout(seed, lines, 0, tasks)
                for q in tasks:
                    keys.add(
                        suite.sha(
                            suite.canonical([q.question, q.answers, q.distractors])
                        )
                    )
                    for mark in q.evidence + q.distractors:
                        self.assertEqual(dense.count(mark), 1)
                        self.assertEqual(compact.count(mark), 1)
                    self.assertEqual(q.tag == "absent", not q.answers)
                    self.assertEqual(len(q.answers), len(set(q.answers)))
                    if q.tag == "absent":
                        identifier = re.search(r"cfg_\d+", q.question)[0]
                        self.assertNotRegex(dense, rf"\b{identifier}\b")
                    if q.lookup is not None:
                        self.assertRegex(q.question, rf"\b{re.escape(q.lookup[1])}\b")
                    if q.tag == "caller":
                        callee = re.search(r"emit_\d+", q.question)[0]
                        actual = re.findall(
                            rf"(?m)^void (job_\d+)\(\) \{{ {callee}\(\); \}}", dense
                        )
                        self.assertCountEqual(actual, q.answers)
                    if q.tag == "version":
                        builds = [
                            re.search(
                                r"revision (\d+) sets release ID (\d+)", s
                            ).groups()
                            for s in q.evidence
                        ]
                        self.assertEqual(max(builds)[1], q.answers[0])
                marks = [s for q in tasks for s in q.evidence + q.distractors]
                self.assertEqual(
                    sorted(marks, key=dense.index), sorted(marks, key=compact.index)
                )
            self.assertEqual(len(keys), 50 if split == "tiered" else 200)
            questions.append(keys)
        self.assertFalse(questions[0] & questions[1])

    def test_utf8_token_offsets(self):
        raw = "éΩxyz".encode()
        self.assertEqual(suite.span(raw, [0, 3, 4, 6], "Ω"), [0, 2])
        self.assertEqual(suite.span(raw, [0, 3, 4, 6], "xy"), [2, 3])
        with self.assertRaises(ValueError):
            suite.span(raw * 2, [0, 3, 4, 6], "xyz")

    def test_fixed_token_order(self):
        self.assertEqual(
            suite.ids_hash([1, 258]), suite.sha(bytes.fromhex("0100000002010000"))
        )


class GradeTests(unittest.TestCase):
    def test_sets(self):
        score = suite.grade('["x","z"]', "stop", ["x", "y"])
        self.assertEqual((score["hits"], score["extra"], score["exact"]), (1, 1, False))
        self.assertTrue(suite.grade('["y","x"]', "stop", ["x", "y"])["exact"])
        self.assertFalse(suite.grade('["001"]', "stop", ["1"])["exact"])

    def test_negative_requires_explicit_empty(self):
        for text in ("", "null", "{}", "[0]", '["x","x"]', "[] and more", "[true]"):
            self.assertFalse(suite.grade(text, "stop", [])["valid"])
        self.assertFalse(suite.grade("[]", "length", [])["exact"])
        self.assertFalse(suite.grade("[]", "stop", [], True)["exact"])
        self.assertFalse(suite.grade("[]", "stop", ["x"])["exact"])
        self.assertTrue(suite.grade("[]", "stop", [])["exact"])


class ScreeningTests(unittest.TestCase):
    def test_exact_lookup(self):
        index = screening.index_archive(
            'const char* setting_old = "a";\n'
            'const char* setting2 = "b";\n'
            '// const char* setting = "ignored";\n'
            "// version revision 10 sets release ID 123\n"
            "// version revision 9 sets release ID 456\n"
        )
        self.assertEqual(screening.resolve(index, ("constant", "setting")), ())
        self.assertEqual(screening.resolve(index, ("constant", "setting2")), ("b",))
        self.assertEqual(screening.resolve(index, ("latest", "version")), ("123",))
        self.assertIsNone(screening.resolve(index, None))
        self.assertIsNone(screening.latest([(2, "a"), (2, "b")]))

    def test_shape_and_absence(self):
        check = screening.verify
        self.assertIsNone(check('["x"]', "stop", False))
        self.assertIsNone(check("[]", "stop", False, matches=()))
        self.assertEqual(check('["x"]', "stop", False, matches=()), "absent key")
        self.assertEqual(
            check("[]", "stop", False, matches=("x",)), "empty despite match"
        )
        for text in ('{"answer": "x"}', '["x", "x"]', "[1]", '["x"] extra'):
            self.assertTrue(check(text, "stop", False))
        self.assertTrue(check("[]", "length", False))
        self.assertTrue(check("[]", "stop", True))

    def test_ordered_integers(self):
        def verify(text):
            return screening.verify(
                text, "stop", False, item_type=int, unique=False, matches=(1, 2)
            )

        self.assertIsNone(verify("[1, 2]"))
        self.assertEqual(verify("[1, 3]"), "source mismatch at item 2")
        self.assertTrue(verify("[true, 2]"))
        self.assertTrue(verify("[1]"))

    def test_latest_date_in_request_order(self):
        lines = [
            "Deployment record 2025-11-02 | service west | release ID 14",
            "Deployment record 2025-11-02 | service east | release ID 11",
            "Deployment record 2025-11-01 | service west | release ID 99",
            "Deployment record 2025-11-03 | service east | release ID 10",
        ]
        keys = ["east", "west", "unknown"]
        for records in [lines, reversed(lines)]:
            self.assertEqual(screening.deployments(keys, records), (10, 14, None))
        lines.append("Deployment record 2025-11-03 | service east | release ID 13")
        self.assertEqual(screening.deployments(keys, lines), (None, 14, None))
        with self.assertRaises(ValueError):
            screening.deployments(keys, ["bad input"])


class ByteTokenizer:
    """One byte per token, to exercise preflight deterministically on CPU."""

    def encode(self, body, pieces=False):
        raw = body["messages"][0]["content"].encode()
        return raw, list(raw), list(range(len(raw))) if pieces else None


class IntegrityTests(unittest.TestCase):
    def test_preflight(self):
        api = ByteTokenizer()
        args = next(iter(suite.documents("compact")))
        archive = bench.freeze_document(api, [], *args, compact=True)
        plan = {"archives": [archive], "split": "compact"}
        with patch.object(suite, "documents", return_value=[args]):
            self.assertEqual(len(bench.checked_tasks(api, plan, 131072)), 51)
            with self.assertRaises(ValueError):
                bench.checked_tasks(api, plan, 128)
            archive["cases"][-1]["ids"] = "bad"
            with self.assertRaisesRegex(ValueError, "changed"):
                bench.checked_tasks(api, plan, 131072)

    def test_holdout_and_digest(self):
        with tempfile.TemporaryDirectory() as work:
            f = Path(work) / "locked.json"
            f.write_bytes(
                suite.canonical(
                    {
                        "version": bench.VERSION,
                        "source": suite.sha(suite.SOURCE.read_bytes()),
                        "split": "holdout",
                    }
                )
            )
            with self.assertRaisesRegex(ValueError, "hash mismatch"):
                bench.read_plan(f, "wrong")
            with self.assertRaises(FileExistsError):
                bench.freeze(None, "dev", f)
            opts = SimpleNamespace(
                manifest=f, sha256=suite.sha(f.read_bytes()), final_evaluation=False
            )
            with self.assertRaisesRegex(ValueError, "reserved"):
                bench.run(None, opts)

    def test_reject_broken_results(self):
        case = {
            "case": "a",
            "kind": "single",
            "ids": "hash",
            "tokens": 100,
            "answers": ["x"],
        }
        plan = {"archives": [{"cases": [case]}]}
        a = {
            **case,
            "text": '["x"]',
            "calls": False,
            "stop": "stop",
            "cache_n": 0,
            "prompt_n": 100,
            "replay": False,
            **suite.grade('["x"]', "stop", ["x"]),
        }
        b = dict(a, cache_n=99, prompt_n=1, replay=True)
        with tempfile.TemporaryDirectory() as work:
            f = Path(work) / "result"

            def check(*rows):
                f.write_text("\n".join(map(json.dumps, [{"manifest": "m"}, *rows])))
                return report.check_run(f, plan, "m")

            check(a, b)
            for pair in (
                (a,),
                (b, a),
                (a, b, b),
                (dict(a, ids="changed"), b),
                (dict(a, exact=False), b),
                (a, dict(b, cache_n=0, prompt_n=100)),
            ):
                with self.assertRaises(ValueError):
                    check(*pair)


if __name__ == "__main__":
    unittest.main()
