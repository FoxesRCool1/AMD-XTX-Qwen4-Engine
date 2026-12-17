"""The GPU release log can reach EOF between any two fields."""

import unittest
from unittest.mock import Mock, patch

from h20_stress import released


class ReleaseLog(unittest.TestCase):
    def test_fragmented_record(self):
        log = Mock()
        log.readline.side_effect = [
            "unrelated\n",
            "h20: fork=4095 ",
            "",
            "released_pages=3 cancelled=tr",
            "ue\n",
            "h20: fork=4096 released_pages=2 cancelled=false\n",
        ]
        with patch("h20_stress.time.sleep"):
            self.assertEqual(
                released(log), {"fork": 4095, "released_pages": 3, "cancelled": True}
            )
            self.assertEqual(
                released(log), {"fork": 4096, "released_pages": 2, "cancelled": False}
            )

    def test_invalid_flag_cannot_pass_as_completion(self):
        log = Mock()
        log.readline.return_value = "h20: cancelled=tru\n"
        with self.assertRaises(ValueError):
            released(log)
