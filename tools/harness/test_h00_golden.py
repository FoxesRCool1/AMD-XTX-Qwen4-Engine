"""Regression for a check crossing a digit boundary under the observer."""

import unittest

from h00_golden import fixture_prompt
from h00_server import prompt, usage


class Golden(unittest.TestCase):
    def test_check_duration_does_not_change_admission_or_usage(self):
        def request(ms):
            return {
                "messages": [
                    {
                        "role": "tool",
                        "name": "run_check",
                        "content": f'{{"duration_ms":{ms},"passed":false}}',
                    }
                ]
            }

        short, long = request(99), request(100)
        # Align the one extra digit with the four-byte fixture token boundary.
        padding = " " * (-len(prompt(short).encode()) % 4)
        for row in (short, long):
            row["messages"][0]["content"] += padding
        self.assertEqual(
            usage(long)["prompt_tokens"], usage(short)["prompt_tokens"] + 1
        )
        original = prompt(long)
        self.assertEqual(fixture_prompt(short), fixture_prompt(long))
        self.assertEqual(usage(long, fixture_prompt), usage(short))
        self.assertEqual(prompt(long), original)
        long["messages"][0]["content"] = long["messages"][0]["content"].replace(
            "false", "true"
        )
        self.assertNotEqual(fixture_prompt(short), fixture_prompt(long))
        for role, name in (("user", "run_check"), ("tool", "read_range")):
            long["messages"][0].update(role=role, name=name)
            self.assertEqual(fixture_prompt(long), prompt(long))


if __name__ == "__main__":
    unittest.main()
