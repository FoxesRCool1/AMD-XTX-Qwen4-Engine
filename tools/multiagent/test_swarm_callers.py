import unittest

from swarm_callers import FILES, fixture, score


class CallerList(unittest.TestCase):
    def test_snapshot(self):
        self.assertEqual(tuple(fixture()), FILES)

    def test_score(self):
        want = {"one", "two"}
        self.assertTrue(score('["two", "one"]', want)["exact"])
        for text in (
            '["one"]',
            '["one","one","two"]',
            '["one","two","x"]',
            "1",
            "[]",
            "[[]]",
            "plain text",
        ):
            self.assertFalse(score(text, want)["exact"])
