"""Exercise the production SwiftData descriptor on a disposable macOS store."""

import re
import sqlite3
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def check(directory):
    probe = directory / "paging"
    store = directory / "cards.store"
    subprocess.run(
        ["xcrun", "swiftc", "-O", "apple/Sources/MyMediaKit/Library/LibraryCard.swift",
         "tests/LibraryPaging.swift", "-o", probe],
        cwd=ROOT, check=True,
    )
    subprocess.run([probe, store, "seed"], check=True, stderr=subprocess.PIPE)
    result = subprocess.run(
        [probe, store, "read", "-com.apple.CoreData.SQLDebug", "1"],
        text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=True,
    )
    statements = []
    for line in result.stdout.splitlines():
        if line.startswith("offset="):
            print(line)
        if "CoreData: sql: SELECT" in line and "FROM ZLIBRARYCARD " in line:
            statements.append(line.split("CoreData: sql: ", 1)[1])
    sizes = [10, 50, 100] * 2
    if len(statements) != len(sizes):
        raise RuntimeError(result.stdout)
    with sqlite3.connect(f"{store.as_uri()}?mode=ro", uri=True) as db:
        if db.execute("SELECT count(*) FROM ZLIBRARYCARD").fetchone() != (100_000,):
            raise RuntimeError("Incomplete sample")
        for index, sql in enumerate(statements):
            if not re.search(rf" LIMIT {sizes[index]}\s*$", sql):
                raise RuntimeError(sql)
            cursor = "" if index < 3 else "00090000"
            plan = list(db.execute("EXPLAIN QUERY PLAN " + sql, (cursor,)))
            print(plan)
            if len(plan) != 1 or "SEARCH " not in plan[0][3] or "INDEX " not in plan[0][3]:
                raise RuntimeError("Expected a single indexed range search")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        check(Path(temp))
