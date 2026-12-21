"""Run with python3 -B tools/test_crimson_edit.py."""
import unittest
from contextlib import redirect_stderr
from io import StringIO
from unittest.mock import Mock
from crimson_edit import lf_lines, propose
from crimson_edit import END, extract, request, review


def answer(content, finish="stop", **extra):
    return {"choices": [{"finish_reason": finish,
                         "message": dict(role="assistant", content=content, **extra)}]}


class EditTests(unittest.TestCase):
    def test_roundtrip(self):
        for s in ["a\n", "\t# café 👋\n\n", "a  \n\n\n"]:
            self.assertEqual(extract(answer(s + END)).encode(), s.encode())
            b = request(s, "edit")
            self.assertNotIn("stop", b)
            self.assertTrue(b["messages"][0]["content"].endswith("\n\n" + s))

    def test_bad_output(self):
        for raw in ["a", "a\n", "a" + END, END, "a\n"+END+"\n",
                    "a\n"+END+"\n"+END, "a\r\n"+END, "a\0\n"+END,
                    "~~~text\nfile\n~~~\n"+END, "a\n"+END+" text"]:
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                extract(answer(raw))
        for msg in [answer("a\n"+END, "length"), answer("a\n"+END, tool_calls=[{}]),
                    {"choices": []}]:
            with self.assertRaises(ValueError):
                extract(msg)

    def test_bad_input(self):
        for src in ["", "a", "a\r\n", "a\rz\n", "\ufeffa\n", END+"\n"]:
            with self.assertRaises(ValueError):
                request(src, "edit")
        with self.assertRaises(ValueError):
            request("a\n", END)

    def test_original_offsets(self):
        source = "a\nb\nc\n"
        target = "b\nz\nc\n"
        self.assertEqual(review(source, target, replacements=[("b","z"), ("a","b")]), target)
        for changes in [[("a","b")], [("a","b"), ("a\nb","b\nz")], [("d","z")]]:
            with self.assertRaises(ValueError):
                review(source, target, replacements=changes)
        with self.assertRaises(ValueError):
            review("aaa\n", "ba\n", replacements=[("aa","b")])

    def test_scope_and_guards(self):
        source = "open\nold\nclose\n"
        self.assertTrue(review(source, "open\nnew\nmore\nclose\n", lines=(2,2),
                               protect=["close"], require=["new"]))
        for text in [source, "change\nnew\nclose\n", "open\nnewclose\n",
                     "open\nnew\nclose\nclose\n", "open\nno\nclose\n"]:
            with self.assertRaises(ValueError):
                review(source, text, lines=(2,2), protect=["close"], require=["new"])


    def test_scope_and_diff_use_lf_only(self):
        for sep in ("\u0085", "\u2028", "\u2029"):
            with self.subTest(separator=repr(sep)):
                first = "x = 'hello" + sep + "world'\n"
                original = first + "flag = 1\n"
                self.assertEqual(lf_lines(original), [first, "flag = 1\n"])
                with self.assertRaises(ValueError):
                    review(original, original.replace("world", "earth"), lines=(2, 2))
                changed = first + "flag = 2\n"
                self.assertEqual(review(original, changed, lines=(2, 2)), changed)

    def test_exact_retry(self):
        old = "let count = 0;\n"
        new = "let count = -2;\n"
        send = Mock(side_effect=[answer(old + END), answer(new + END)])
        with redirect_stderr(StringIO()):
            result = propose(old, "set initial count", retry="edit initializer",
                             replacements=[(old, new)], send=send)
        self.assertEqual(result, new)
        self.assertEqual(send.call_count, 2)
        for args, _ in send.call_args_list:
            self.assertNotIn("-2", str(args))
        send = Mock(return_value=answer(new + END))
        self.assertEqual(propose(old, "first", retry="second", replacements=[(old,new)],
                                 send=send), new)
        self.assertEqual(send.call_count, 1)

    def test_retry_cannot_bypass_guards(self):
        old, new = "a\n", "b\n"
        for msg, calls in [(answer("x\n" + END), 2), (answer(new + END, "length"), 1),
                           (answer("truncated"), 1)]:
            send = Mock(return_value=msg)
            with self.assertRaises(ValueError), redirect_stderr(StringIO()):
                propose(old, "first", retry="second", replacements=[(old,new)], send=send)
            self.assertEqual(send.call_count, calls)

    def test_reject_invalid_contract_before_network(self):
        for changes in [[], [("aa","a")], [("x","y")], [("aaa","aaa")]]:
            send = Mock()
            with self.assertRaises(ValueError):
                propose("aaa\n", "first", retry="second", replacements=changes, send=send)
            send.assert_not_called()


if __name__ == "__main__":
    unittest.main()
