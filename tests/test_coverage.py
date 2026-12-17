"""Regression tests for the cross-platform CI gate."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import check_coverage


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
            for suite, hits in (
                ("duplicates", [1, 1, 0, 0]),
                ("local_media", [1, 0, 1, 0]),
                ("harvest", [0, 0, 1, 1]),
            ):
                data = {
                    "statementMap": {i: {"start": {"line": i + 1}} for i in range(4)},
                    "s": dict(enumerate(hits)),
                }
                (root / f"{suite}.json").write_text(json.dumps([{"src/catalog.ts": data}]))
            with patch.multiple(check_coverage, ROOT=root, REPORTS=root):
                harvest = root / "harvest.json"
                report_with_hits = harvest.read_text()
                harvest.write_text("[]")
                self.assertEqual(check_coverage.web(), "3/4")
                harvest.write_text(report_with_hits)
                self.assertEqual(check_coverage.web(), "4/4")
                for suite in ("duplicates", "harvest"):
                    report = root / f"{suite}.json"
                    data = report.read_text()
                    report.unlink()
                    with self.assertRaises(FileNotFoundError):
                        check_coverage.web()
                    report.write_text(data)

    def test_exact_threshold_passes(self):
        check_coverage.check("9/10", "90/100", "900/1000")

    def test_other_platforms_cannot_compensate_for_a_shortfall(self):
        for i, platform in enumerate(("server", "web", "apple")):
            with self.subTest(platform=platform):
                counts = ["1000/1000"] * 3
                counts[i] = "8/10"
                with self.assertRaisesRegex(SystemExit, platform):
                    check_coverage.check(*counts)

    def test_reports_all_failing_platforms(self):
        with self.assertRaisesRegex(SystemExit, "web .*apple "):
            check_coverage.check("10/10", "5/10", "6/10")

    def test_platform_below_threshold_fails_even_when_rounded_to_90(self):
        with self.assertRaisesRegex(SystemExit, "below 90%"):
            check_coverage.check("89999/100000", "1/1", "1/1")

    def test_missing_report_cannot_pass(self):
        with self.assertRaisesRegex(SystemExit, "Missing"):
            check_coverage.check("100/100", "100/100", "")


if __name__ == "__main__":
    unittest.main()
