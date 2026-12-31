"""Schedule isolated integration suites and protect shared coverage outputs."""

import argparse
import os
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from time import monotonic
from urllib.parse import urlsplit

if os.name == "posix":
    import fcntl

COVERAGE = Path(__file__).resolve().parents[1] / "coverage"
GROUPS = {
    "paging": ("catalog_paging",),
    "catalog": ("m2", "deepseek", "metadata_fallback", "overview_browser"),
    "media": ("file_actions", "segments", "subtitle_fallback", "journeys"),
    "library": ("m3", "local_media", "versions", "movie_sets", "discs", "optical", "catalog_works"),
    "storage": ("outbox", "m1", "maintenance", "harvest", "search", "search_quality", "subscriptions_readiness", "subscription_timing", "quality_switch", "novel_subscriptions"),
    "cache": ("valkey_benchmark", "operations", "browser", "subtitles", "host_regressions"),
}

# Start longer fixtures first. Each owns a database and a disposable media root.
MAC_ACCEPTANCE = ("m7", "subtitles", "scan_load", "mount_recovery", "segments", "offline", "posters")

BROWSER_ONLY = {"journeys", "catalog_paging", "catalog_works", "browser", "overview_browser"}


# Only the migration pair shares the default database.
def database(name):
    if name in ("outbox", "m1"):
        return "mymedia_test"
    suffix = {
        "file_actions": "files", "operations": "ops", "m2": "catalog",
        "movie_sets": "sets", "m3": "playback", "catalog_paging": "paging",
        "overview_browser": "overview", "browser": "web",
    }.get(name, name)
    return f"mymedia_test_{suffix}"


def suites(group, browser, optical, selected=None):
    if selected:
        if selected in BROWSER_ONLY and not browser:
            raise ValueError(f"{selected} requires --browser")
        if selected == "optical" and not optical:
            raise ValueError("optical requires MYMEDIA_DISC_HELPER")
        if selected == "m1":
            return ["outbox", "m1"]
        return [selected]
    groups = [GROUPS[group]] if group else GROUPS.values()
    return [
        name for names in groups for name in names
        if (browser or name not in BROWSER_ONLY) and (optical or name != "optical")
    ]


def require_swift_cases(report, required):
    # SwiftPM can exit successfully if AppKit ends the process mid-suite.
    # Only a completed, non-skipped Swift Testing case counts.
    passed = set()
    for path in (report, report.with_name(report.stem + "-swift-testing.xml")):
        if path.exists():
            for case in ET.parse(path).iter("testcase"):
                if all(case.find(tag) is None for tag in ("skipped", "failure", "error")):
                    passed.add(case.attrib["name"].split("(")[0])
    missing = sorted(set(required) - passed)
    if missing:
        raise RuntimeError("Playback tests did not pass: " + ", ".join(missing))


def run_swift_tests(batch, command, **kwargs):
    profile = os.getenv("MYMEDIA_SWIFT_PROFILE")
    if not profile:
        return subprocess.run(command, **kwargs)
    # SwiftPM replaces default.profdata on every run. Keep the copy inside
    # the same lock, while each fixture runs its Python checks independently.
    with (COVERAGE / "swift.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if Path(profile).name != "default.profdata":
            raise ValueError("Expected the SwiftPM default profile")
        Path(profile).unlink(missing_ok=True)
        result = subprocess.run(command, **kwargs)
        shutil.copyfile(profile, COVERAGE / f"{batch}.profdata")
        return result


def run_mac_probe(command, **kwargs):
    if os.getenv("MYMEDIA_MAC_PREBUILT") != "1":
        return subprocess.run(command, **kwargs)
    # The coverage report has already been exported. Reuse that build, and
    # serialize only SwiftPM since it writes to the same profile directory.
    flags = ["--enable-code-coverage"]
    if "--skip-build" not in command:
        flags.append("--skip-build")
    with (COVERAGE / "swift.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return subprocess.run([*command, *flags], **kwargs)


def run_mac_suite(name):
    base = urlsplit(os.environ["MYMEDIA_TEST_DATABASE_URL"])
    if not base.path.startswith("/mymedia_test") or name not in MAC_ACCEPTANCE:
        raise ValueError("Expected an isolated test database and macOS acceptance suite")
    url = base._replace(path=base.path + "_" + name).geturl()
    env = dict(os.environ, MYMEDIA_TEST_DATABASE_URL=url, MYMEDIA_MAC_PREBUILT="1")
    start = monotonic()
    print(f"Starting {name}", flush=True)
    result = subprocess.run([sys.executable, str(Path(__file__).with_name(name + ".py"))], env=env)
    elapsed = round(monotonic() - start)
    print(f"Finished {name} in {elapsed}s (exit {result.returncode})", flush=True)
    return name, elapsed, result.returncode


def run_migrations():
    # Use the workflow's PostgreSQL service, never a container group's database.
    start = monotonic()
    env = os.environ.copy()
    env.pop("MYMEDIA_DISC_HELPER", None)
    for suite in ("outbox", "m1"):
        print(f"Starting {suite} on the standalone database", flush=True)
        result = subprocess.run(
            [sys.executable, str(Path(__file__).with_name(f"{suite}.py"))],
            env=env, check=False,
        )
        if result.returncode:
            break
    return "migrations", round(monotonic() - start), result.returncode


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
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--mac-acceptance", action="store_true")
    mode.add_argument("--with-migrations", action="store_true",
                        help="Also test MYMEDIA_TEST_DATABASE_URL on a separate worker")
    args = parser.parse_args()
    with ThreadPoolExecutor(max_workers=args.workers + int(args.with_migrations)) as pool:
        migrations = pool.submit(run_migrations) if args.with_migrations else None
        if args.mac_acceptance:
            results = list(pool.map(run_mac_suite, MAC_ACCEPTANCE))
        else:
            results = list(pool.map(run_group, GROUPS))
        if migrations is not None:
            results.append(migrations.result())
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
