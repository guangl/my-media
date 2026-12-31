import os
import re
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Barrier
from time import sleep
from unittest.mock import Mock, patch

from coverage_suites import (
    GROUPS, MAC_ACCEPTANCE, database, main, require_swift_cases, run_mac_probe,
    run_mac_suite, run_migrations, run_swift_tests, suites,
)


class CoverageSuites(unittest.TestCase):
    @patch.dict("os.environ", {"GITHUB_STEP_SUMMARY": ""})
    @patch("sys.argv", ["coverage_suites.py", "--mac-acceptance", "--workers", "3"])
    def test_mac_workers_overlap_and_keep_all_failures(self):
        ready = Barrier(3, timeout=5)

        def run(name):
            if name in MAC_ACCEPTANCE[:3]:
                ready.wait()
            return name, 1, int(name in {"m7", "offline"})

        with patch("coverage_suites.run_mac_suite", side_effect=run) as launch:
            with self.assertRaisesRegex(SystemExit, "m7, offline"):
                main()
            self.assertCountEqual([c.args[0] for c in launch.call_args_list], MAC_ACCEPTANCE)

    @patch.dict("os.environ", {"MYMEDIA_TEST_DATABASE_URL": "postgresql://localhost/mymedia_test"})
    def test_mac_acceptance_isolates_all_databases(self):
        suites = "scan_load posters offline m7 segments subtitles mount_recovery".split()
        self.assertCountEqual(MAC_ACCEPTANCE, suites)
        with patch("coverage_suites.subprocess.run", return_value=Mock(returncode=0)) as run:
            for name in suites:
                run_mac_suite(name)
                call = run.call_args
                self.assertEqual(Path(call.args[0][1]).stem, name)
                env = call.kwargs["env"]
                self.assertEqual(env["MYMEDIA_TEST_DATABASE_URL"], "postgresql://localhost/mymedia_test_" + name)
                self.assertEqual(env["MYMEDIA_MAC_PREBUILT"], "1")
            with patch.dict("os.environ", {"MYMEDIA_TEST_DATABASE_URL": "postgresql://localhost/live"}):
                with self.assertRaises(ValueError):
                    run_mac_suite("m7")

    def test_mac_probes_use_existing_instrumented_products_only_in_ci(self):
        command = ["swift", "test", "--filter", "savedConnection"]
        with TemporaryDirectory() as folder, patch("coverage_suites.COVERAGE", Path(folder)), \
                patch("coverage_suites.subprocess.run") as run:
            with patch.dict("os.environ", {"MYMEDIA_MAC_PREBUILT": "0"}):
                run_mac_probe(command, check=True)
                run.assert_called_once_with(command, check=True)
            with patch.dict("os.environ", {"MYMEDIA_MAC_PREBUILT": "1"}):
                for args in (command, command + ["--skip-build"]):
                    run_mac_probe(args, check=True)
                    for flag in ("--skip-build", "--enable-code-coverage"):
                        self.assertEqual(run.call_args.args[0].count(flag), 1)
                    self.assertTrue(run.call_args.kwargs["check"])

    def test_partition_preserves_every_suite_and_orders_database_migrations(self):
        expected = """
            valkey_benchmark discs optical operations host_regressions file_actions segments subtitles versions
            movie_sets m2 deepseek metadata_fallback harvest m3 local_media search search_quality
            outbox m1 maintenance subscriptions_readiness subscription_timing quality_switch novel_subscriptions subtitle_fallback
        """.split()
        browser_only = """
            journeys catalog_works catalog_paging browser overview_browser
        """.split()
        for browser in (True, False):
            for optical in (True, False):
                names = [name for group in GROUPS for name in suites(group, browser, optical)]
                wanted = expected + (browser_only if browser else [])
                if not optical:
                    wanted.remove("optical")
                self.assertCountEqual(names, wanted)
                self.assertEqual(names, suites(None, browser, optical))
        self.assertEqual(len(GROUPS), 6)
        self.assertNotIn("catalog_paging", GROUPS["catalog"])
        self.assertNotIn("local_media", GROUPS["media"])
        storage = GROUPS["storage"]
        self.assertEqual(storage[storage.index("outbox") + 1], "m1")

    def test_v1_scenarios_cover_each_in_scope_decision_once(self):
        docs = Path(__file__).resolve().parents[1] / "docs"

        def rows(filename):
            for line in (docs / filename).read_text().splitlines():
                if re.match(r"^\|\s*\d{3}\s*\|", line):
                    yield [cell.strip() for cell in line.strip("|").split("|")]

        required = [row[0] for row in rows("V1逐项核对.md") if row[-1] != "排除"]
        cases = list(rows("V1端到端测试.md"))
        self.assertTrue(required)
        self.assertCountEqual([row[0] for row in cases], required)
        for number, steps, result, entry in cases:
            with self.subTest(number=number):
                self.assertTrue(steps and result and entry)
                scripts = re.findall(r"\b[a-z][a-z0-9_]*\b", entry)
                self.assertTrue(scripts or "实机" in entry)
                for script in scripts:
                    self.assertTrue(Path(__file__).with_name(script + ".py").is_file(), script)

    def test_single_suite_keeps_prerequisites_and_never_silently_skips(self):
        for name in suites(None, True, True):
            wanted = ["outbox", "m1"] if name == "m1" else [name]
            self.assertEqual(suites(None, True, True, name), wanted)
        with self.assertRaisesRegex(ValueError, "--browser"):
            suites(None, False, True, "journeys")
        with self.assertRaisesRegex(ValueError, "MYMEDIA_DISC_HELPER"):
            suites(None, True, False, "optical")

    def test_only_migration_suites_share_a_database(self):
        names = suites(None, True, True)
        self.assertEqual([n for n in names if database(n) == "mymedia_test"], ["outbox", "m1"])
        self.assertEqual(len({database(n) for n in names}), len(names) - 1)
        self.assertEqual(GROUPS["paging"], ("catalog_paging",))

    def test_swift_playback_requires_completed_cases_even_after_successful_exit(self):
        with TemporaryDirectory() as folder:
            report = Path(folder) / "playback.xml"
            with self.assertRaisesRegex(RuntimeError, "seek"):
                require_swift_cases(report, ["seek"])
            swift = report.with_name("playback-swift-testing.xml")
            for result in ("<skipped/>", "<error/>", "<failure/>", ""):
                swift.write_text(
                    f'<testsuites><testsuite><testcase name="seek()">{result}</testcase>'
                    '<testcase name="other()"/></testsuite></testsuites>'
                )
                if result:
                    with self.assertRaisesRegex(RuntimeError, "seek"):
                        require_swift_cases(report, ["seek"])
                else:
                    require_swift_cases(report, ["seek", "other"])
            with self.assertRaisesRegex(RuntimeError, "rotation"):
                require_swift_cases(report, ["seek", "rotation"])

    @unittest.skipUnless(os.name == "posix", "SwiftPM coverage runs on macOS")
    def test_swift_profiles_are_saved_before_the_next_batch_and_must_be_fresh(self):
        with TemporaryDirectory() as tmp:
            output = Path(tmp)
            profile = output / "default.profdata"
            batches = ("live", "offline", "people", "order")
            ready = Barrier(len(batches), timeout=5)

            def produce(batch):
                profile.write_text(batch)
                sleep(0.02)

            def run(batch):
                ready.wait()
                run_swift_tests(batch, batch)

            with patch("coverage_suites.COVERAGE", output), patch.dict(
                os.environ, MYMEDIA_SWIFT_PROFILE=str(profile)
            ), patch("coverage_suites.subprocess.run", side_effect=produce) as swift:
                with ThreadPoolExecutor(len(batches)) as pool:
                    list(pool.map(run, batches))
                for batch in batches:
                    self.assertEqual((output / f"{batch}.profdata").read_text(), batch)
                swift.side_effect = None
                with self.assertRaises(FileNotFoundError):
                    run_swift_tests("live", "missing")

    @patch.dict("os.environ", {"MYMEDIA_TEST_DATABASE_URL": "standalone", "MYMEDIA_DISC_HELPER": "disc"})
    def test_migrations_share_the_standalone_database_in_order(self):
        with patch("coverage_suites.subprocess.run", return_value=Mock(returncode=0)) as run:
            self.assertEqual(run_migrations()[2], 0)
            self.assertEqual([Path(c.args[0][1]).stem for c in run.call_args_list], ["outbox", "m1"])
            for call in run.call_args_list:
                self.assertEqual(call.kwargs["env"]["MYMEDIA_TEST_DATABASE_URL"], "standalone")
                self.assertNotIn("MYMEDIA_DISC_HELPER", call.kwargs["env"])
        with patch("coverage_suites.subprocess.run", return_value=Mock(returncode=1)) as run:
            self.assertEqual(run_migrations()[2], 1)
            run.assert_called_once()

    @patch.dict("os.environ", {"GITHUB_STEP_SUMMARY": ""})
    @patch("sys.argv", ["coverage_suites.py", "--workers", "6", "--with-migrations"])
    def test_migrations_overlap_all_groups_and_block_coverage_on_failure(self):
        ready = Barrier(7, timeout=5)

        def run(name="migrations"):
            ready.wait()
            return name, 1, int(name == "migrations")

        with patch("coverage_suites.run_group", side_effect=run), patch(
            "coverage_suites.run_migrations", side_effect=run
        ), self.assertRaisesRegex(SystemExit, "migrations"):
            main()

    @patch.dict("os.environ", {"GITHUB_STEP_SUMMARY": ""})
    @patch("sys.argv", ["coverage_suites.py", "--workers", "6"])
    def test_all_six_groups_can_start_before_any_group_finishes(self):
        ready = Barrier(6, timeout=5)

        def run(group):
            ready.wait()
            return group, 1, 0

        with patch("coverage_suites.run_group", side_effect=run) as launch:
            main()
            self.assertCountEqual([call.args[0] for call in launch.call_args_list], GROUPS)

    @patch.dict("os.environ", {"GITHUB_STEP_SUMMARY": ""})
    @patch("sys.argv", ["coverage_suites.py", "--workers", "2"])
    def test_waits_for_every_group_and_propagates_failures(self):
        with patch("coverage_suites.run_group", side_effect=lambda group: (group, 1, int(group == "media"))) as run:
            with self.assertRaisesRegex(SystemExit, "media"):
                main()
            self.assertEqual(run.call_count, len(GROUPS))


if __name__ == "__main__":
    unittest.main()
