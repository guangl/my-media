"""Regression tests for the cross-platform CI gate."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import check_coverage
import ci_scope


class ScopeTests(unittest.TestCase):
    def test_only_linux_inputs_require_an_image(self):
        local = ["apple/Sources/App.swift", "web/src/app.ts", "docs/style.html", "README.md",
                 "server/tests/app/test.rs", "deploy/package-macos.sh",
                 "tests/browser.py", "site/index.html", ".github/workflows/community.yml"]
        self.assertEqual(ci_scope.scope(local), "local")
        self.assertEqual(ci_scope.scope([]), "local")
        for path in ("contracts/system.bin", "server/app/src/a.rs", "server/subscriptions", ".gitmodules",
                     "tests/fixtures/schema_v1.sql", "deploy/monitoring/dashboard.json", "deploy/whisper-reuse.patch",
                     "deploy/whisper/avx2.patch", "deploy/whisper/whisper-attention.h",
                     "deploy/whisper/whisper-q5.h", "tests/whisper.cpp",
                     "tests/release.py", "tests/monitoring.py", "deploy/Dockerfile", "deploy/compose.yaml",
                     ".github/workflows/ci.yml", ".dockerignore", "new/file"):
            self.assertEqual(ci_scope.scope([path, *local]), "linux", path)

    def test_forks_and_manual_runs_always_use_full_verification(self):
        with patch("ci_scope.subprocess.run") as git:
            for head in ("external/fork", "", None):
                self.assertEqual(ci_scope.plan("pull_request", "a" * 40, "org/repo", head), "full")
            self.assertEqual(ci_scope.plan("workflow_dispatch", "", "org/repo", None), "full")
            git.assert_not_called()

    def test_push_and_internal_pr_use_diff_without_coverage_cache(self):
        with patch("ci_scope.subprocess.run") as git, patch("ci_scope.subprocess.check_output") as diff:
            git.return_value.returncode = 0
            for event in ("push", "pull_request"):
                for size in (40, 64):
                    args = (event, "a" * size, "org/repo", "org/repo")
                    diff.return_value = b"web/src/a.ts\0apple/a\0"
                    self.assertEqual(ci_scope.plan(*args), "local")
                    diff.return_value += b"server/app/src/a.rs\0"
                    self.assertEqual(ci_scope.plan(*args), "linux")
            self.assertIn("--no-renames", diff.call_args.args[0])
            git.return_value.returncode = 1
            diff.side_effect = OSError
            self.assertEqual(ci_scope.plan(*args), "linux")
            git.assert_called_with(["git", "fetch", "--no-tags", "--depth=1", "origin", args[1]], check=True)
            for base in ("", "0" * 40, "invalid"):
                self.assertEqual(ci_scope.plan("push", base, "org/repo", None), "linux")

    def test_full_gate_requires_every_job_and_fresh_platform_counts(self):
        jobs = {name: dict(result="success", outputs={}) for name in ci_scope.FULL_JOBS}
        jobs["changes"] = dict(result="success", outputs=dict(scope="full"))
        jobs["server-web"]["outputs"].update(server="9/10", web="10/10")
        jobs["apple"]["outputs"]["apple"] = "91/100"
        ci_scope.verify(jobs)
        for selected in ("local", "linux"):
            with patch.dict(jobs["changes"]["outputs"], scope=selected), self.assertRaises(SystemExit):
                ci_scope.verify(jobs)
        for name in jobs:
            for result in ("skipped", "failure", "cancelled"):
                with patch.dict(jobs[name], result=result), self.assertRaises(SystemExit):
                    ci_scope.verify(jobs)
        for platform in ("server", "web", "apple"):
            owner = "apple" if platform == "apple" else "server-web"
            for value in ("", "899/1000"):
                with patch.dict(jobs[owner]["outputs"], {platform: value}), self.assertRaises(SystemExit):
                    ci_scope.verify(jobs)


class CoverageTests(unittest.TestCase):
    def test_rust_declarations_do_not_hide_executable_lines(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "mod.rs"
            path.write_text("//! Formats\npub(crate) use video::Container;\nmod video;\n")
            self.assertTrue(check_coverage.declaration_only(path))
            path = path.with_name("lib.rs")
            path.write_text("pub use video::Container;\npub mod audio;\n#[cfg(test)]\n#[path = \"../../tests/app/audio/tests.rs\"]\nmod tests;\n")
            self.assertTrue(check_coverage.declaration_only(path))
            self.assertEqual(list(check_coverage.test_lines(path)), [3, 4, 5])
            path.write_text("#[cfg(test)]\npub(super) use text::{first, second};\nfn play() {}\n")
            self.assertFalse(check_coverage.declaration_only(path))
            self.assertEqual(list(check_coverage.test_lines(path)), [1, 2])
            path.write_text('#[cfg(test)]\n#[path = "../../tests/core/discovery/job.rs"]\npub(crate) mod job;\nfn run() {}\n')
            self.assertFalse(check_coverage.declaration_only(path))
            self.assertEqual(list(check_coverage.test_lines(path)), [1, 2, 3])
            path.write_text("struct Provider {\n    #[cfg(test)]\n    fixture: Option<tests::Fixture>,\n    live: bool,\n}\n")
            self.assertEqual(list(check_coverage.test_lines(path)), [2, 3])
            path.write_text("    #[cfg(test)]\n    fixture: tests::fixture(),\n    live: true,\n")
            self.assertEqual(list(check_coverage.test_lines(path)), [1, 2])

    def test_browser_suites_merge_distinct_lines_without_double_counting(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "web/src/catalog.ts"
            source.parent.mkdir(parents=True)
            source.touch()
            for suite, hits in (
                ("duplicates", [1, 1, 0, 0]),
                ("local_media", [1, 0, 1, 0]),
                ("harvest", [0, 0, 1, 1]),
            ):
                data = {
                    "statementMap": {i: {"start": {"line": i + 1}} for i in range(4)},
                    "s": dict(enumerate(hits)),
                    "b": {"0": hits[:2], "1": hits[2:]},
                }
                (root / f"{suite}.json").write_text(json.dumps([{"src/catalog.ts": data}]))
            partial = json.loads((root / "duplicates.json").read_text())
            for suite in (
                "browser", "overview-browser", "captions", "subtitles", "segments",
                "journeys-edit", "journeys-library", "journeys-settings", "journeys-viewing",
                "versions", "movie-sets", "m2", "catalog-works", "catalog-10000", "catalog-100000",
            ):
                (root / f"{suite}.json").write_text(json.dumps(partial))
            (root / "units.jsonl").write_text(json.dumps(partial[0]))
            (root / "scenarios.json").write_text(json.dumps(partial))
            with patch.multiple(check_coverage, ROOT=root, REPORTS=root):
                harvest = root / "harvest.json"
                report_with_hits = harvest.read_text()
                incomplete = json.loads(report_with_hits)
                del incomplete[0]["src/catalog.ts"]["b"]
                harvest.write_text(json.dumps(incomplete))
                with self.assertRaisesRegex(ValueError, "Missing branch counts in harvest"):
                    check_coverage.web()
                stale = json.loads(report_with_hits)
                stale[0]["src/catalog.ts"]["statementMap"]["1"]["start"]["line"] = 20
                harvest.write_text(json.dumps(stale))
                with self.assertRaisesRegex(ValueError, "Inconsistent instrumentation in harvest"):
                    check_coverage.web()
                harvest.write_text(json.dumps(partial))
                with patch("check_coverage.report_ratio") as report:
                    with self.assertRaisesRegex(SystemExit, "Web branches below 90%"):
                        check_coverage.web()
                    report.assert_called_once_with("Web branches", 3, 4)
                harvest.write_text(report_with_hits)
                with patch("check_coverage.report_ratio") as report:
                    self.assertEqual(check_coverage.web(), "4/4")
                    report.assert_called_once_with("Web branches", 4, 4)
                for filename in ("units.jsonl", "scenarios.json", "browser.json"):
                    report = root / filename
                    data = report.read_text()
                    report.write_text("[]" if filename.endswith(".json") else "")
                    with self.assertRaisesRegex(ValueError, "Empty coverage report"):
                        check_coverage.web()
                    report.write_text(data)
                for suite in ("duplicates", "harvest"):
                    report = root / f"{suite}.json"
                    data = report.read_text()
                    report.unlink()
                    with self.assertRaises(FileNotFoundError):
                        check_coverage.web()
                    report.write_text(data)

    def test_server_leaves_submodule_coverage_to_service_suites(self):
        with TemporaryDirectory() as directory, patch.object(check_coverage, "ROOT", Path(directory)):
            server = Path(directory) / "server"
            owned = {server / path for path in (
                "app/src/infrastructure/translation_client/mod.rs", "crates/core/src/request.rs",
                "another/src/main.rs", "disc/read.c", "inspector/core/src/tracks.rs",
                "translation/core/src/lib.rs", "subscriptions/core/src/lib.rs",
            )}
            excluded = {server / "tests/app/audio/tests.rs", server / "tests/crates/core/tests.rs"}
            excluded.update(server / name / "src/main.rs" for name in ("acquisition", "metadata", "translation", "subscriptions", "inspector", "organizer", "subtitles"))
            for path in owned | excluded:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("fn send() {}" if path.name in {"mod.rs", "lib.rs"} else "")
            with patch("check_coverage.lcov") as lcov:
                check_coverage.server()
                lcov.assert_called_once_with("server", owned)

    def test_other_modules_do_not_inflate_playback_coverage(self):
        for platform, folder in (("server", "server/app/src/playback"),
                                 ("apple", "apple/Sources/MyMediaKit/Playback")):
            root = check_coverage.ROOT / folder
            lines = {root / "one": dict.fromkeys(range(9), True), root / "nested/two": {1: False},
                     root.parent / "other": dict.fromkeys(range(90), True)}
            with patch("check_coverage.report_ratio") as report:
                self.assertEqual(check_coverage.summarize(platform, set(lines), lines), "99/100")
                report.assert_called_once_with(f"{platform} playback lines", 9, 10)
            lines[root / "one"][0] = False
            with self.assertRaisesRegex(SystemExit, f"{platform} playback lines below 90%"):
                check_coverage.summarize(platform, set(lines), lines)

    def test_shared_file_streaming_still_counts_toward_playback(self):
        src = check_coverage.ROOT / "server/app/src"
        lines = {
            src / "playback/mod.rs": dict.fromkeys(range(8), True),
            src / "media/range.rs": {1: False},
            src / "media/sidecars.rs": {1: False},
            src / "media/files.rs": dict.fromkeys(range(90), True),
        }
        with self.assertRaisesRegex(SystemExit, "server playback lines below 90%: 8/10"):
            check_coverage.summarize("server", set(lines), lines)

    def test_extracted_format_and_player_modules_are_measured(self):
        for platform, path in [
            ("server", "server/crates/media-format-core/src/video.rs"),
            ("server", "server/app/src/media/hls/parse.rs"),
            ("apple", "apple/Sources/MediaPlayerCore/MediaSource.swift"),
        ]:
            with self.subTest(path=path):
                lines = {check_coverage.ROOT / path: {1: False}}
                with self.assertRaisesRegex(SystemExit, f"{platform} playback lines below 90%: 0/1"):
                    check_coverage.summarize(platform, set(lines), lines)

    def test_each_independent_core_must_pass_even_when_total_is_high(self):
        with TemporaryDirectory() as directory, patch.object(check_coverage, "ROOT", Path(directory)):
            for platform, folder in [("server", "server/crates/example-core/src"),
                                     ("apple", "apple/Sources/MediaExampleCore")]:
                core = Path(directory) / folder
                core.mkdir(parents=True)
                lines = {core / "a": {1: False}, core.parent / "other": dict.fromkeys(range(100), True)}
                with self.assertRaisesRegex(SystemExit, "below 90%"):
                    check_coverage.core_coverage(platform, lines)
                with self.assertRaisesRegex(ValueError, "No coverage"):
                    check_coverage.core_coverage(platform, {})

    def test_branch_threshold_uses_exact_counts_and_requires_data(self):
        check_coverage.require_coverage("Web branches", 9, 10)
        with self.assertRaises(SystemExit):
            check_coverage.require_coverage("Web branches", 89999, 100000)
        with self.assertRaises(ValueError):
            check_coverage.require_coverage("Web branches", 0, 0)

    def test_exact_threshold_passes(self):
        check_coverage.check("9/10", "90/100", "900/1000")

    def test_individual_measurement_jobs_reject_low_coverage(self):
        check_coverage.check_counts(server="9/10", web="9/10")
        with self.assertRaisesRegex(SystemExit, "web"):
            check_coverage.check_counts(server="100/100", web="8/10")
        with self.assertRaisesRegex(SystemExit, "apple"):
            check_coverage.check_counts(apple="89/100")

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
