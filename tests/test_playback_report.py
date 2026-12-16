"""Regression tests for playback evidence and budget checks."""

import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest.mock import patch

from playback_report import TIMINGS, evaluate, main


def record(name):
    duration = 180 if name == "baseline" else 1800
    row = {
        "phase": name,
        "samples": 120 if name == "baseline" else 1200,
        "elapsed": duration,
        "total_s": duration + 10,
        "cleanup_s": 0.1,
        "frames": 1000,
        "worst_ms": 12,
        "rss_mib": 55.1,
        "late250ms": 0,
    }
    for key in TIMINGS:
        row[key] = {"p50": 1, "p95": 100, "p99": 1500, "max": 1800}
    for key in ("slowest_start", "slowest_seek"):
        row[key] = dict(sample=1, target_s=2.5, **dict.fromkeys(TIMINGS, 1800))
    if name == "mixed":
        row.update(
            scans=3, hashes=4, download_bytes=5000, yield_s=1, resume_s=1, finish_s=2
        )
    return row


class ReportTests(unittest.TestCase):
    def setUp(self):
        self.idle = record("baseline")
        self.busy = record("mixed")
        self.rows = [self.idle, self.busy]

    def test_budget_inclusive_and_decimal_boundary(self):
        self.idle["seek_ms"]["p95"] = 32.95
        self.busy["seek_ms"]["p95"] = 39.54
        self.busy["start_ms"]["p95"] = 120
        self.assertEqual(evaluate(self.rows), [])
        self.busy["seek_ms"]["p95"] = 39.55
        self.assertIn("seek_ms", evaluate(self.rows)[0])

    def test_absolute_limits_apply_to_both_groups(self):
        for metric, limit in (("start_ms", 1500), ("seek_ms", 800)):
            for row in self.rows:
                with self.subTest(metric=metric, phase=row["phase"]):
                    for other in self.rows:
                        other[metric].update(p95=limit, p99=limit + 5)
                    self.assertEqual(evaluate(self.rows), [])
                    row[metric]["p95"] += 1
                    self.assertTrue(evaluate(self.rows))
                    row[metric]["p95"] = limit

    def test_short_or_late_is_not_a_full_pass(self):
        for key, value in (
            ("elapsed", 1799.999),
            ("samples", 1199),
            ("late250ms", 1),
            ("worst_ms", 251),
        ):
            rows = [self.idle, dict(self.busy, **{key: value})]
            self.assertTrue(evaluate(rows))
            self.assertFalse(evaluate(rows, smoke=True))
        self.idle["elapsed"] = 179.999
        self.assertTrue(evaluate(self.rows))

    def test_integrity_required_even_for_smoke(self):
        for key in ("hashes", "scans", "download_bytes", "frames"):
            self.assertTrue(
                evaluate([self.idle, dict(self.busy, **{key: 0})], smoke=True)
            )
        for key in self.busy:
            with self.subTest(key=key):
                row = self.busy.copy()
                del row[key]
                self.assertTrue(evaluate([self.idle, row], smoke=True))

    def test_reject_invalid_or_inconsistent_values(self):
        for value in (None, False, [], "12", -1, float("inf"), float("nan"), 10**500):
            self.busy["seek_ms"]["p95"] = value
            self.assertTrue(evaluate(self.rows))
        self.busy["seek_ms"]["p95"] = 1600
        self.assertTrue(evaluate(self.rows, smoke=True))
        self.busy["seek_ms"]["p95"] = 100
        self.busy["slowest_seek"]["seek_ms"] -= 1
        self.assertTrue(evaluate(self.rows, smoke=True))

    def test_missing_unknown_duplicate(self):
        for rows in (
            [],
            [self.idle],
            [self.busy],
            self.rows + [self.idle],
            self.rows + [{"phase": []}],
        ):
            self.assertTrue(evaluate(rows))

    def run_cli(self, args, *logs):
        output = io.StringIO()
        with (
            patch("pathlib.Path.open", side_effect=[io.StringIO(log) for log in logs]),
            redirect_stdout(output),
            redirect_stderr(output),
        ):
            result = main(args)
        self.assertNotIn("PRIVATE", output.getvalue())
        return result

    def test_cli_single_and_split(self):
        idle, busy = map(json.dumps, self.rows)
        self.assertEqual(
            self.run_cli(
                ["report"], "PRIVATE\nraw " + busy + "\n{}\n" + idle + "\n" + busy
            ),
            0,
        )
        args = ["--baseline", "A", "--mixed", "B"]
        self.assertEqual(self.run_cli(args, idle, idle + "\n" + busy), 0)
        self.assertEqual(self.run_cli(args, busy, idle), 1)
        self.assertEqual(self.run_cli(args, idle + "\n" + idle, busy), 1)

    def test_no_leaks_or_silent_selection(self):
        good = "\n".join(map(json.dumps, self.rows))
        for bad in (
            '{"phase":"PRIVATE"',
            '{"phase":"PRIVATE","phase":"baseline"}',
            json.dumps(self.busy),
        ):
            self.assertEqual(self.run_cli(["report"], good + "\n" + bad), 1)
        self.assertEqual(
            self.run_cli(["--smoke", "report"], "raw " + json.dumps(self.idle)), 1
        )


if __name__ == "__main__":
    unittest.main()
