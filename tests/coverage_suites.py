"""Schedule isolated Testcontainers groups. Keep dependent tests in the same group."""

import argparse
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from time import monotonic

GROUPS = {
    "catalog": ("m2", "harvest", "search", "search_quality", "overview_browser"),
    "media": ("file_actions", "segments", "subtitles", "m3"),
    "library": ("catalog_paging", "local_media", "versions", "movie_sets", "discs", "optical"),
    "storage": ("redis_benchmark", "operations", "outbox", "m1", "browser"),
}
BROWSER_ONLY = {"catalog_paging", "browser", "overview_browser"}


def suites(group, browser, optical):
    groups = [GROUPS[group]] if group else GROUPS.values()
    return [
        name for names in groups for name in names
        if (browser or name not in BROWSER_ONLY) and (optical or name != "optical")
    ]


def run_group(group):
    start = monotonic()
    print(f"Starting {group}", flush=True)
    command = [sys.executable, str(Path(__file__).with_name("containers.py")), "--browser", "--group", group]
    result = subprocess.run(command, check=False)
    elapsed = round(monotonic() - start)
    print(f"Finished {group} in {elapsed}s (exit {result.returncode})", flush=True)
    return group, elapsed, result.returncode


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--workers", type=int, choices=range(1, len(GROUPS) + 1), default=len(GROUPS))
    args = parser.parse_args()
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        results = list(pool.map(run_group, GROUPS))
    if summary := os.getenv("GITHUB_STEP_SUMMARY"):
        with open(summary, "a") as report:
            report.write("### Integration tests\n\n| Group | Seconds | Exit code |\n|---|---:|---:|\n")
            for group, elapsed, code in results:
                report.write(f"| {group} | {elapsed} | {code} |\n")
    failed = [group for group, _, code in results if code]
    if failed:
        raise SystemExit("Failed groups: " + ", ".join(failed))


if __name__ == "__main__":
    main()
