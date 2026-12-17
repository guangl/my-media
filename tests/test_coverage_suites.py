import unittest
from pathlib import Path
from threading import Barrier
from unittest.mock import Mock, patch

from coverage_suites import GROUPS, main, run_migrations, suites


class CoverageSuites(unittest.TestCase):
    def test_partition_preserves_every_suite_and_orders_database_migrations(self):
        expected = """
            redis_benchmark discs optical operations file_actions segments subtitles versions
            movie_sets m2 harvest m3 local_media search search_quality outbox m1 catalog_paging browser
            overview_browser
        """.split()
        for browser in (True, False):
            for optical in (True, False):
                names = [name for group in GROUPS for name in suites(group, browser, optical)]
                wanted = expected.copy()
                if not browser:
                    wanted = wanted[:-3]
                if not optical:
                    wanted.remove("optical")
                self.assertCountEqual(names, wanted)
                self.assertEqual(names, suites(None, browser, optical))
        self.assertEqual(len(GROUPS), 4)
        self.assertNotIn("catalog_paging", GROUPS["catalog"])
        self.assertNotIn("local_media", GROUPS["media"])
        storage = GROUPS["storage"]
        self.assertEqual(storage[storage.index("outbox") + 1], "m1")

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
    @patch("sys.argv", ["coverage_suites.py", "--workers", "4", "--with-migrations"])
    def test_migrations_overlap_all_groups_and_block_coverage_on_failure(self):
        ready = Barrier(5, timeout=5)

        def run(name="migrations"):
            ready.wait()
            return name, 1, int(name == "migrations")

        with patch("coverage_suites.run_group", side_effect=run), patch(
            "coverage_suites.run_migrations", side_effect=run
        ), self.assertRaisesRegex(SystemExit, "migrations"):
            main()

    @patch.dict("os.environ", {"GITHUB_STEP_SUMMARY": ""})
    @patch("sys.argv", ["coverage_suites.py", "--workers", "4"])
    def test_all_four_groups_can_start_before_any_group_finishes(self):
        ready = Barrier(4, timeout=5)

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
