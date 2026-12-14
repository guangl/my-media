"""Regression tests for the cross-platform CI gate."""

import unittest

from check_coverage import check


class CoverageTests(unittest.TestCase):
    def test_exact_threshold_passes(self):
        check("8/10", "9/10", "10/10")

    def test_weighted_total_below_threshold_fails_even_when_rounded_to_90(self):
        with self.assertRaisesRegex(SystemExit, "below 90%"):
            check("89999/100000", "1/1", "1/1")

    def test_missing_report_cannot_pass(self):
        with self.assertRaisesRegex(SystemExit, "Missing"):
            check("100/100", "100/100", "")


if __name__ == "__main__":
    unittest.main()
