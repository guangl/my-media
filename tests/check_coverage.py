"""Enforce per-platform and playback line coverage and Web branch coverage."""

import json
import os
import re
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPORTS = ROOT / "coverage"
MEDIA_APPS = ("metadata", "inspector", "organizer", "subtitles", "subscriptions", "translation")


def declaration_only(path):
    # LLVM emits no line records for modules containing only declarations.
    return path.name in {"mod.rs", "lib.rs"} and all(
        not line or line.startswith("//") or line == "#[cfg(test)]"
        or re.fullmatch(r'#\[path = "[^"]*/tests/[^"]+\.rs"\]', line)
        or re.fullmatch(r"(?:pub(?:\(crate\))? )?(?:mod \w+|use [\w:]+);", line)
        for line in map(str.strip, path.read_text().splitlines())
    )


def test_lines(path):
    # rustfmt closes test blocks at the attribute's indent. Fields and
    # initializers can also be gated individually inside production structs.
    indent = None
    for number, line in enumerate(path.read_text().splitlines(), 1):
        if line.strip() == "#[cfg(test)]" and indent is None:
            indent = line.split("#")[0]
        if indent is not None:
            yield number
            if line == indent + "}" or re.fullmatch(
                re.escape(indent) + r"(?:pub(?:\(\w+\))? )?(?:(?:use [\w:{}, ]+|mod \w+);|\w+: [^{}]+,)", line
            ):
                indent = None
    if indent is not None:
        raise ValueError(f"Cannot determine end of test code in {path}")


def core_coverage(name, lines):
    if name == "server":
        roots = list((ROOT / "server/crates").glob("*-core/src"))
        roots.extend(ROOT / "server" / app / "core/src" for app in MEDIA_APPS
                     if (ROOT / "server" / app / "core/src").is_dir())
    else:
        roots = (ROOT / "apple/Sources").glob("Media*Core")
    for root in sorted(roots):
        label = root.parent.name if name == "server" else root.name
        if label == "core":
            label = root.parent.parent.name + "-core"
        entries = [rows for path, rows in lines.items() if path.is_relative_to(root)]
        require_coverage(f"{label} lines", sum(sum(row.values()) for row in entries),
                         sum(map(len, entries)))


def lcov(name, sources):
    lines = defaultdict(dict)
    for row in (REPORTS / f"{name}.info").read_text().splitlines():
        if row.startswith("SF:"):
            path = Path(row[3:]).resolve()
        elif row.startswith("DA:") and path in sources:
            number, count, *_ = row[3:].split(",")
            lines[path][int(number)] = int(count) > 0
    if name == "server":
        for path, entries in lines.items():
            for number in test_lines(path):
                entries.pop(number, None)
    core_coverage(name, lines)
    return summarize(name, sources, lines)


def web():
    sources = {
        path
        for path in (ROOT / "web/src").rglob("*.ts*")
        if path.suffix in (".ts", ".tsx")
        and "gen" not in path.parts
        and not path.name.endswith((".test.ts", ".test.tsx", ".gen.ts", ".d.ts"))
    }
    lines = defaultdict(dict)
    branches = {}
    layouts = {}
    for suite in (
        "units", "scenarios", "browser", "overview-browser", "captions", "subtitles", "segments",
        "journeys-edit", "journeys-library", "journeys-settings", "journeys-viewing",
        "versions", "movie-sets", "m2", "harvest", "duplicates", "local_media",
        "catalog-works", "catalog-10000", "catalog-100000",
    ):
        if suite == "units":
            runs = [json.loads(line) for line in (REPORTS / "units.jsonl").read_text().splitlines()]
        else:
            runs = json.loads((REPORTS / f"{suite}.json").read_text())
        if not any(runs):
            raise ValueError(f"Empty coverage report for {suite}")
        for run in runs:
            for name, data in run.items():
                path = ROOT / "web" / name
                if path not in sources:
                    continue
                if "b" not in data:
                    raise ValueError(f"Missing branch counts in {suite} for {name}. Rerun browser coverage.")
                # Istanbul IDs are local to a transform. Never combine different
                # revisions of the same file when a suite has not been rerun.
                layout = (data["statementMap"], {key: len(arms) for key, arms in data["b"].items()})
                if layouts.setdefault(path, layout) != layout:
                    raise ValueError(f"Inconsistent instrumentation in {suite} for {name}. Rebuild all reports.")
                entries = lines[path]
                for key, arms in data["b"].items():
                    for index, hits in enumerate(arms):
                        arm = (path, key, index)
                        branches[arm] = branches.get(arm, False) or hits > 0
                for key, loc in data["statementMap"].items():
                    number = loc["start"]["line"]
                    entries[number] = entries.get(number, False) or data["s"][key] > 0
    require_coverage("Web branches", sum(branches.values()), len(branches))
    return summarize("web", sources, lines)


def report_ratio(label, hits, total):
    message = f"{label}: {hits}/{total} ({hits / total:.2%})"
    print(message)
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
            print(f"- {message}", file=summary)


def require_coverage(label, hits, size):
    if not size:
        raise ValueError(f"No coverage data for {label}")
    report_ratio(label, hits, size)
    if 10 * hits < 9 * size:
        raise SystemExit(f"{label} below 90%: {hits}/{size}")


def summarize(name, sources, lines):
    covered = total = 0
    for path in sorted(sources):
        entries = lines.get(path)
        if not entries:
            raise ValueError(f"No coverage data for {path}")
        hits = sum(entries.values())
        covered += hits
        total += len(entries)
        print(
            f"{hits:4}/{len(entries):4}  {hits / len(entries):7.2%}  {path.relative_to(ROOT)}"
        )
    if not total:
        raise ValueError(f"No sources for {name}")
    module = {"server": "server/app/src/playback", "apple": "apple/Sources/MyMediaKit/Playback"}.get(name)
    if module:
        # Streaming and companion discovery are shared with background tasks.
        playback = [
            lines[path] for path in sources
            if path.is_relative_to(ROOT / module)
            or (name == "apple" and path.is_relative_to(ROOT / "apple/Sources/MediaPlayerCore"))
            or (name == "server" and any(path.is_relative_to(ROOT / "server" / sub)
                                        for sub in ("crates/media-format-core/src",
                                                    "inspector/core/src", "app/src/media/hls")))
            or (name == "server" and path in {
                ROOT / "server/app/src/media/range.rs",
                ROOT / "server/app/src/media/sidecars.rs",
            })
        ]
        if not playback:
            raise ValueError(f"No playback coverage for {name}")
        hits = sum(sum(row.values()) for row in playback)
        size = sum(map(len, playback))
        require_coverage(f"{name} playback lines", hits, size)
    print(f"{name}: {covered}/{total} ({covered / total:.2%})")
    if "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a") as output:
            print(f"{name}={covered}/{total}", file=output)
    return f"{covered}/{total}"


def check(server, web, apple):
    check_counts(server=server, web=web, apple=apple)


def check_counts(**reports):
    if not reports or not all(reports.values()):
        raise SystemExit("Missing coverage result for server, web or apple")
    counts = [tuple(map(int, value.split("/"))) for value in reports.values()]
    if not all(0 <= hit <= size and size > 0 for hit, size in counts):
        raise ValueError("Invalid coverage totals")
    covered = sum(hit for hit, _ in counts)
    total = sum(size for _, size in counts)
    if len(reports) == 3:
        print(f"Project: {covered}/{total} ({covered / total:.2%})")
    failures = [
        f"{name} ({hit}/{size}, missing {(9 * size + 9) // 10 - hit} lines)"
        for name, (hit, size) in zip(reports, counts, strict=True)
        if 10 * hit < 9 * size
    ]
    if failures:
        raise SystemExit("Line coverage below 90%: " + ", ".join(failures))


def server():
    return lcov(
        "server",
        {
            path
            for base in (ROOT / "server", ROOT / "server/crates")
            for path in base.glob("*/src/**/*.rs")
            # Acquisition and discovery are measured together by acquisition/ci/coverage.sh.
            if path.relative_to(ROOT / "server").parts[0] not in (*MEDIA_APPS, "acquisition")
            and not declaration_only(path)
        } | {
            path for app in MEDIA_APPS
            for path in (ROOT / "server" / app / "core/src").rglob("*.rs")
            if not declaration_only(path)
        } | set((ROOT / "server/disc").glob("*.c")),
    )


def apple():
    return lcov(
        "apple",
        {
            p
            for p in (ROOT / "apple/Sources").rglob("*")
            if p.suffix in (".swift", ".c") and "Generated" not in p.parts
        },
    )


if __name__ == "__main__":
    if sys.argv[1:] == ["server-web"]:
        check_counts(server=server(), web=web())
    elif sys.argv[1:] == ["apple"]:
        check_counts(apple=apple())
    elif sys.argv[1:]:
        check(*sys.argv[1:])
    else:
        check(server(), web(), apple())
