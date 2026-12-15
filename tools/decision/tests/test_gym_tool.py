"""Offline checks for the task output cap. No container or model required."""

import unittest
from subprocess import CompletedProcess
from unittest.mock import Mock

from adapters import gym


class OutputLimit(unittest.TestCase):
    def test_only_capped_read_only_sigpipe_is_partial_success(self):
        for name, field in (("read", "path"), ("search", "pattern"),
                            ("terminal", "command"), ("patch", "diff")):
            for status, data in ((141, b"abcde"), (141, b"abc"), (124, b"abcde"), (1, b"abcde")):
                with self.subTest(name=name, status=status, data=data):
                    execute = Mock(return_value=CompletedProcess([], status, stdout=data))
                    code, text = gym.tool(execute, name, {field: "sample"}, 30, 4)
                    partial = status == 141 and len(data) > 4 and name in ("read", "search")
                    self.assertEqual(code, 0 if partial else status)
                    self.assertEqual(text, "abcd\n[truncated]" if len(data) > 4 else "abc")
