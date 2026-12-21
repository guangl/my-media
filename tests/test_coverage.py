"""Regression tests for the cross-platform CI gate."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import check_coverage
import ci_scope


class ScopeTests(unittest.TestCase):
    def test_only_isolated_client_changes_are_eligible(self):
        self.assertEqual(ci_scope.scope(["web/src/app.ts", "web/public/icon.svg"]), "web")
        self.assertEqual(ci_scope.scope(["apple/Sources/App.swift", "apple/Phone/a"]), "apple")
        for path in ("contracts/system.bin", "server/app/src/a.rs", "tests/m3.py", "deploy/Dockerfile",
                     ".github/workflows/ci.yml", "web/package.json", "apple/Phone/App.xcconfig", "new/file"):
            self.assertEqual(ci_scope.scope(["web/src/x", path]), "full")
        self.assertEqual(ci_scope.scope(["apple/old", "web/new"]), "full")
        self.assertEqual(ci_scope.scope([]), "full")

    def test_requires_exact_passing_baseline_and_never_skips_manual_checks(self):
        sha = "a" * 40
        with (
            TemporaryDirectory() as directory,
            patch("ci_scope.subprocess.check_output") as diff,
            patch("ci_scope.subprocess.run") as git,
        ):
            git.return_value.returncode = 0
            diff.return_value = b"web/src/a.ts\0"
            record = Path(directory) / "counts.json"
            counts = dict(server="9/10", web="10/10", apple="91/100")
            record.write_text(json.dumps(dict(sha=sha, **counts)))
            for event in ("push", "pull_request"):
                self.assertEqual(ci_scope.plan(event, sha, True, record), ("web", counts))
            self.assertEqual(ci_scope.plan("workflow_dispatch", sha, True, record), ("full", {}))
            self.assertEqual(ci_scope.plan("push", sha, False, record), ("full", {}))
            self.assertEqual(ci_scope.plan("push", "b" * 40, True, record), ("full", {}))
            for invalid in ("{}", "bad json", json.dumps(dict(counts, sha=sha, apple="89/100"))):
                record.write_text(invalid)
                self.assertEqual(ci_scope.plan("push", sha, True, record), ("full", {}))

    def test_partial_runs_cannot_mask_failed_jobs_or_missing_fresh_counts(self):
        for selected, active in (("web", ci_scope.WEB_JOBS), ("apple", ci_scope.APPLE_JOBS),
                                 ("full", ci_scope.ALL_JOBS)):
            jobs = {name: dict(result="success" if name in active else "skipped", outputs={})
                    for name in ci_scope.ALL_JOBS}
            jobs["acceptance"] = dict(result="skipped")
            jobs["changes"] = dict(result="success", outputs=dict(scope=selected))
            for platform in ci_scope.PLATFORMS:
                owner = "apple" if platform == "apple" else "server-web"
                jobs[owner if owner in active else "changes"]["outputs"][platform] = "9/10"
            self.assertEqual(ci_scope.verify(jobs, "push"), dict.fromkeys(ci_scope.PLATFORMS, "9/10"))
            for result in ("skipped", "failure", "cancelled", "success"):
                with patch.dict(jobs["acceptance"], result=result):
                    if selected == "full" and result == "success":
                        ci_scope.verify(jobs, "workflow_dispatch")
                    else:
                        with self.assertRaises(SystemExit):
                            ci_scope.verify(jobs, "workflow_dispatch")
            for job in ci_scope.ALL_JOBS:
                with patch.dict(jobs[job], result="failure"), self.assertRaises(SystemExit):
                    ci_scope.verify(jobs, "push")
            for platform in ci_scope.PLATFORMS:
                owner = "apple" if platform == "apple" else "server-web"
                source = owner if owner in active else "changes"
                for value in ("", "899/1000"):
                    with patch.dict(jobs[source]["outputs"], {platform: value}), self.assertRaises(SystemExit):
                        ci_scope.verify(jobs, "push")


class CoverageTests(unittest.TestCase):
    def test_browser_suites_merge_distinct_lines_without_double_counting(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "web/src/catalog.ts"
            source.parent.mkdir(parents=True)
            source.touch()
            for suite in (
                "browser", "overview-browser", "captions", "subtitles", "segments",
                "versions", "movie-sets", "m2", "catalog-works", "catalog-10000", "catalog-100000",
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
