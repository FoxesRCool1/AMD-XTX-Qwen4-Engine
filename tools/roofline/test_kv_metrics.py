import unittest

from kv_metrics import coverage, query_ns, target


class Measurements(unittest.TestCase):
    def test_query(self):
        self.assertEqual(query_ns(250, 5, 8, 2, 100, available=True), 22)
        self.assertIsNone(query_ns(250, 5, 8, 2, 100, available=False))
        self.assertIsNone(query_ns(None, 5, 8, 2, 100, available=True))
        for bound in (20, 534, 1100):
            with self.assertRaises(ValueError):
                query_ns(250, 5, 8, 2, bound, available=True)

    def test_coverage(self):
        a, b = ("full", "gpu", 0, 10), ("tail", "gpu", 6, 14)
        ids = ("full", "tail")
        self.assertEqual(coverage([a, b], ids, 4, "gpu"), 14)
        self.assertEqual(coverage([("tail", "gpu", 12, 14), a], ids, 4, "gpu"), 12)
        for events, cap in (
            ([a, a], 4),
            ([a], 4),
            ([a, b], 3),
            ([a, ("tail", "host", 8, 15)], 4),
            ([a, ("tail", "gpu", None, 15)], 4),
            ([a, ("tail", "gpu", 8, 1)], 4),
        ):
            with self.assertRaises(ValueError):
                coverage(events, ids, cap, "gpu")

    def test_limits(self):
        r = target(102420000000, 102220000000, 60000000000)
        self.assertAlmostEqual(r["rate_gt"], 499999 / 59.8)
        self.assertAlmostEqual(r["speedup_gt"], 60 / 17.58)
        self.assertIsNone(target(102420000000, 102220000000, 30000000000)["speedup_gt"])
        self.assertIsNone(target(61000000000, 1000000000)["rate_gt"])
        self.assertEqual(target(60000000000, 59000000000, 5000)["speedup_gt"], 1)
        with self.assertRaises(ValueError):
            target(999, 1000)
