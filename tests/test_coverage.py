"""Regression tests for the cross-platform CI gate."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import check_coverage

from check_coverage import check


class CoverageTests(unittest.TestCase):
    def test_browser_suites_merge_distinct_lines_without_double_counting(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "web/src/catalog.ts"
            source.parent.mkdir(parents=True)
            source.touch()
            for suite in (
                "browser", "overview-browser", "captions", "subtitles", "segments",
                "versions", "movie-sets", "m2", "catalog-10000", "catalog-100000",
            ):
                (root / f"{suite}.json").write_text("[]")
            for suite, hits in (("duplicates", [1, 1, 0, 0]), ("local_media", [1, 0, 1, 0])):
                data = {
                    "statementMap": {i: {"start": {"line": i + 1}} for i in range(4)},
                    "s": dict(enumerate(hits)),
                }
                (root / f"{suite}.json").write_text(json.dumps([{"src/catalog.ts": data}]))
            with patch.multiple(check_coverage, ROOT=root, REPORTS=root):
                self.assertEqual(check_coverage.web(), "3/4")
                (root / "duplicates.json").unlink()
                with self.assertRaises(FileNotFoundError):
                    check_coverage.web()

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
