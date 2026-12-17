import unittest
from unittest.mock import patch

from coverage_suites import GROUPS, main, suites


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
        storage = GROUPS["storage"]
        self.assertEqual(storage[storage.index("outbox") + 1], "m1")

    @patch.dict("os.environ", {"GITHUB_STEP_SUMMARY": ""})
    @patch("sys.argv", ["coverage_suites.py", "--workers", "2"])
    def test_waits_for_every_group_and_propagates_failures(self):
        with patch("coverage_suites.run_group", side_effect=lambda group: (group, 1, int(group == "media"))) as run:
            with self.assertRaisesRegex(SystemExit, "media"):
                main()
            self.assertEqual(run.call_count, len(GROUPS))


if __name__ == "__main__":
    unittest.main()
