"""Count distinct executable source lines and enforce line coverage on each platform."""

import json
import os
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPORTS = ROOT / "coverage"


def test_lines(path):
    # rustfmt closes a #[cfg(test)] module or helper at the attribute's indent.
    indent = None
    for number, line in enumerate(path.read_text().splitlines(), 1):
        if line.strip() == "#[cfg(test)]" and indent is None:
            indent = line.split("#")[0]
        if indent is not None:
            yield number
            if line in (indent + "}", indent + "mod tests;"):
                indent = None
    if indent is not None:
        raise ValueError(f"Cannot determine end of test code in {path}")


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
    for suite in (
        "browser", "overview-browser", "captions", "subtitles", "segments",
        "versions", "movie-sets", "m2", "harvest", "duplicates", "local_media",
        "catalog-works", "catalog-10000", "catalog-100000",
    ):
        for run in json.loads((REPORTS / f"{suite}.json").read_text()):
            for name, data in run.items():
                entries = lines[ROOT / "web" / name]
                for key, loc in data["statementMap"].items():
                    number = loc["start"]["line"]
                    entries[number] = entries.get(number, False) or data["s"][key] > 0
    return summarize("web", sources, lines)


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
    print(f"{name}: {covered}/{total} ({covered / total:.2%})")
    if "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a") as output:
            print(f"{name}={covered}/{total}", file=output)
    return f"{covered}/{total}"


def check(server, web, apple):
    if not all((server, web, apple)):
        raise SystemExit("Missing coverage result for server, web or apple")
    counts = [tuple(map(int, value.split("/"))) for value in (server, web, apple)]
    if not all(0 <= hit <= size and size > 0 for hit, size in counts):
        raise ValueError("Invalid coverage totals")
    covered = sum(hit for hit, _ in counts)
    total = sum(size for _, size in counts)
    print(f"Project: {covered}/{total} ({covered / total:.2%})")
    failures = [
        f"{name} ({hit}/{size}, missing {(9 * size + 9) // 10 - hit} lines)"
        for name, (hit, size) in zip(("server", "web", "apple"), counts, strict=True)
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
            if path.name != "tests.rs"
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
        server()
        web()
    elif sys.argv[1:] == ["apple"]:
        apple()
    elif sys.argv[1:]:
        check(*sys.argv[1:])
    else:
        check(server(), web(), apple())
