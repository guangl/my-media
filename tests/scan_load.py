"""Local M1/M2 acceptance. Use a new mymedia_test database and a debug server."""

import json
import os
import re
import shlex
import shutil
import socket
import subprocess
import tempfile
import time
from contextlib import contextmanager
from http.client import HTTPConnection
from pathlib import Path
from urllib.parse import urlsplit
from urllib.request import urlopen
from uuid import uuid4

import psycopg
from coverage_suites import run_mac_probe
from harness import repo, server, url, wait_for


def until(read, timeout=30):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = read()
        if value:
            return value
        time.sleep(0.05)
    raise AssertionError(read)


def metrics(api):
    with urlopen(api.base + "/metrics", timeout=5) as response:
        return {
            row.split()[0].removeprefix("mymedia_"): float(row.split()[1])
            for row in response.read().decode().splitlines()
            if row.startswith("mymedia_")
        }


def report_tools(folder):
    # FFREPORT records AVIO input bytes without changing the server's
    # stderr handling. Distinct process IDs avoid same-second overwrites.
    for name in ["ffmpeg", "ffprobe"]:
        original = shlex.quote(shutil.which(name))
        script = folder / name
        script.write_text(
            "#!/bin/sh\n"
            f"export FFREPORT=file={shlex.quote(str(folder))}/{name}-$$.log:level=48\n"
            f'exec {original} "$@"\n'
        )
        script.chmod(0o700)
    return str(folder) + os.pathsep + os.environ["PATH"]


def compare(api, db, media, reports):
    source = media.parent / "fixture.mp4"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:d=6",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=6",
            "-c:v",
            "mpeg4",
            "-threads",
            "1",
            "-c:a",
            "aac",
            str(source),
        ],
        check=True,
    )
    movies = [media / f"Example.{i}.mp4" for i in range(6)]
    for movie in movies:
        shutil.copyfile(source, movie)
    library = None
    original = []
    print("bytes per fixture", source.stat().st_size)
    for stage, expected in [("first", 6), ("unchanged", 0), ("one replaced", 1)]:
        if stage == "one replaced":
            movies[0].unlink()
            shutil.copyfile(source, movies[0])
        logs = set(reports.glob("*.log"))
        before = metrics(api)
        start = time.monotonic()
        if library is None:
            library = api(
                "CreateLibrary",
                {
                    "name": "Scan",
                    "roots": [str(media)],
                    "kind": "movie",
                    "language": "zh-CN",
                },
            )["id"]
            db.execute(
                """UPDATE mymedia.library SET watch=false
                          WHERE id=%s""",
                (library,),
            )
        else:
            api("ManageTask", {"id": library, "action": "scan"})
        sampled = []
        playable = {}

        def checked(sampled=sampled, playable=playable, start=start, library=library):
            sampled.append(metrics(api))
            rows = api("Catalog", {"libraryId": library}).get("items", [])
            for row in rows:
                if row.get("playable"):
                    playable.setdefault(
                        Path(row["path"]).name, round(time.monotonic() - start, 3)
                    )
            return len(rows) == 6 and all(row["state"] == "review" for row in rows)

        def scanned():
            checked()
            task = api("ListTasks")["tasks"][0]
            return task if task["status"] == "completed" else None

        done = until(scanned)
        elapsed = time.monotonic() - start
        until(checked, 45)
        assert db.execute("""
            SELECT count(*) FROM mymedia.catalog_item
            WHERE library_id=%s AND provider='auto' AND external_id=''
              AND refreshed_at IS NOT NULL AND refresh_at > now()
              AND refresh_failures=0 AND claim IS NULL
        """, (library,)).fetchone()[0] == 6
        assert done["files"] == 6 and len(playable) == 6
        after = metrics(api)
        delta = {
            k: round(after[k] - before[k], 6)
            for k in (
                "file_probes_total",
                "files_ingested_total",
                "file_hashes_total",
                "sql_queries_total",
                "pool_wait_microseconds_total",
                "pool_checkouts_total",
                "scans_claimed_total",
                "queue_wait_milliseconds_total",
                "cpu_seconds_total",
            )
        }
        assert (
            delta["file_probes_total"] == expected
            and delta["files_ingested_total"] == expected
        ), delta
        assert delta["file_hashes_total"] == 0 and delta["scans_claimed_total"] == 1
        reads = {}
        for log in set(reports.glob("*.log")) - logs:
            body = log.read_text(errors="replace")
            for movie in movies:
                if str(movie) in body:
                    # Check actual subprocess arguments, not just the
                    # worker count. Filters and PNG encoding have their own
                    # thread pools in addition to the input decoder.
                    args = body.split("Command line:", 1)[1].splitlines()[1]
                    if log.name.startswith("ffmpeg-"):
                        assert "-filter_threads 1" in args, args
                        assert args.count("-threads 1") == 2, args
                    else:
                        assert "-threads 1" in args, args
                    counts = re.findall(r"Statistics: (\d+) bytes read", body)
                    assert len(counts) == 1, (log, counts)
                    reads.setdefault(movie.name, []).append(
                        (log.name.split("-")[0], int(counts[0]))
                    )
        assert len(reads) == expected, reads
        assert all(
            sum(tool == "ffprobe" for tool, _ in visits) == 1
            for visits in reads.values()
        )
        snapshot = db.execute(
            """SELECT id,revision,refreshed_at FROM mymedia.catalog WHERE library_id=%s
               ORDER BY path""",
            (library,),
        ).fetchall()
        if stage == "unchanged":
            assert snapshot == original
        if stage == "one replaced":
            assert snapshot[1:] == original[1:] and snapshot[0][0] == original[0][0]
            assert list(reads) == [movies[0].name]
        if stage == "first":
            original = snapshot
            print("first playable by file", playable)
        print(
            stage,
            "scan seconds",
            round(elapsed, 3),
            "ready seconds",
            round(time.monotonic() - start, 3),
            "AVIO reads",
            reads,
            "delta",
            delta,
            "child peak",
            max(m["subprocesses"] for m in sampled),
            "RSS/peak",
            after["resident_bytes"],
            after["peak_resident_bytes"],
        )
    # Legacy scans held every batch of five missing files indefinitely.
    db.execute("""INSERT INTO mymedia.catalog
                  (library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,missing_since,held)
                  SELECT library_id,root,root||'/Extras/'||n||'.mp4',fingerprint,
                         series,season,episode,year,technical,problem,provider,now(),true
                  FROM (SELECT * FROM mymedia.catalog WHERE library_id=%s LIMIT 1) c,
                       generate_series(1,5) n""", (library,))
    task = api("ManageTask", {"id": library, "action": "scan"})["id"]
    wait_for(api, "completed", task)
    assert len(api("Catalog", {"libraryId": library})["items"]) == 6
    assert db.execute("SELECT count(*) FROM mymedia.catalog WHERE library_id=%s AND removed AND NOT held", (library,)).fetchone() == (5,)
    # More than one grace period must not confirm a mass disappearance.
    for movie in movies[1:]:
        movie.unlink()
    for _ in range(2):
        task = api("ManageTask", {"id": library, "action": "scan"})["id"]
        wait_for(api, "completed", task)
        rows = api("Catalog", {"libraryId": library})["items"]
        held = [row for row in rows if row["state"] == "held"]
        assert len(rows) == 6 and len(held) == 5
        db.execute(
            """UPDATE mymedia.catalog SET missing_since=now()-interval '1 hour'
                      WHERE library_id=%s AND held""",
            (library,),
        )
    result = api(
        "ChangeItems",
        {
            "libraryId": library,
            "action": "confirm",
            "ids": [r["id"] for r in held],
            "revisions": [r["revision"] for r in held],
        },
    )
    assert (
        result["affected"] == 5
        and len(api("Catalog", {"libraryId": library})["items"]) == 1
    )
    return library


@contextmanager
def watch(api, slow=False):
    uri = urlsplit(api.base)
    conn = HTTPConnection(uri.hostname, uri.port, timeout=7)
    try:
        conn.connect()
        if slow:
            conn.sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
        conn.request(
            "POST",
            "/mymedia.v1.SystemService/WatchTasks",
            b"\0\0\0\0\2{}",
            {
                "Content-Type": "application/connect+json",
                "Connect-Protocol-Version": "1",
            },
        )
        response = conn.getresponse()
        assert response.status == 200, response.status
        with response:

            def read():
                header = response.read(5)
                assert len(header) == 5 and header[0] == 0, header
                return json.loads(response.read(int.from_bytes(header[1:], "big")))[
                    "tasks"
                ]

            yield read
    finally:
        conn.close()


def stalled_reader(api, db, library):
    # Large completed snapshots push beyond a small reader's socket buffer.
    db.execute(
        """INSERT INTO mymedia.scan(library_id,status,reason)
                  SELECT %s,'completed',repeat('s',8192) FROM generate_series(1,99)""",
        (library,),
    )
    task = db.execute(
        """INSERT INTO mymedia.scan(library_id,status)
                         VALUES (%s,'paused') RETURNING id::text""",
        (library,),
    ).fetchone()[0]
    with watch(api, slow=True), watch(api) as fast:
        assert len(fast()) == 100 and metrics(api)["task_streams"] == 2
        before = metrics(api)
        waits = []
        for priority in range(1, 9):
            start = time.monotonic()
            api("ManageTask", {"id": task, "action": "priority", "priority": priority})
            while not any(
                row["id"] == task and row.get("priority") == priority for row in fast()
            ):
                assert time.monotonic() - start < 7
            waits.append(round(time.monotonic() - start, 3))
        after = metrics(api)
        print(
            "stalled reader: fast seconds",
            waits,
            "SQL",
            after["sql_queries_total"] - before["sql_queries_total"],
            "RSS before/after",
            before["resident_bytes"],
            after["resident_bytes"],
        )
        assert after["task_streams"] == 2
    api("ManageTask", {"id": task, "action": "cancel"})
    with watch(api) as resumed:
        assert any(
            row["id"] == task and row["status"] == "cancelled" for row in resumed()
        )
    # Wake the broadcaster once more after both sockets were closed.
    until(lambda: metrics(api)["task_streams"] == 0)


def scan_ids(db, library):
    return {row[0] for row in db.execute(
        "SELECT id::text FROM mymedia.scan WHERE library_id=%s", (library,)
    )}


def interrupted_scans(api, db, root):
    source = root / "media/fixture.mp4"
    api("UpdateSettings", {"serverName": "Load", "cacheGib": 1, "scanLimit": 4})
    libraries = {}
    for kind in ["manual", "cron", "event", "paused", "cancelled"]:
        base = root / "media" / kind
        roots = [base / str(i) for i in range(2)]
        for directory in roots:
            directory.mkdir(parents=True)
        shutil.copyfile(source, roots[0] / "First.mp4")
        libraries[kind] = api(
            "CreateLibrary",
            {
                "name": kind,
                "roots": list(map(str, roots)),
                "language": "zh-CN",
                "kind": "movie",
            },
        )["id"]
    until(
        lambda: (
            db.execute(
                """SELECT count(*) FROM mymedia.scan WHERE library_id=ANY(%s::uuid[])
           AND trigger_kind='initial' AND status='completed'""",
                (list(libraries.values()),),
            ).fetchone()[0]
            == len(libraries)
        )
    )
    db.execute(
        """UPDATE mymedia.library SET watch=false
                  WHERE id IN (%s,%s)""",
        (libraries["manual"], libraries["cron"]),
    )
    time.sleep(2.3)
    # Hold admission, not the scans themselves, until all three independent
    # triggers have queued work. The worker then gets a real two-second
    # stability window in the second directory before SIGKILL.
    db.execute("SELECT pg_advisory_lock(484917303)")
    try:
        # Watchers may already have reconciled the first file during setup.
        # Count every new task from here, including unexpected trigger types.
        baseline = {kind: scan_ids(db, libraries[kind]) for kind in ("manual", "cron", "event")}
        for kind in baseline:
            shutil.copyfile(source, root / "media" / kind / "1/Second.mp4")
        api("ManageTask", {"action": "scan", "id": libraries["manual"]})
        db.execute(
            """UPDATE mymedia.library SET cron='0 1 * * *',next_scan=now()
                      WHERE id=%s""",
            (libraries["cron"],),
        )
        controls = {}
        for kind, action in [("paused", "pause"), ("cancelled", "cancel")]:
            task = api("ManageTask", {"action": "scan", "id": libraries[kind]})["id"]
            api("ManageTask", {"action": action, "id": task})
            controls[task] = kind

        def pending():
            rows = db.execute(
                """SELECT trigger_kind,id::text FROM mymedia.scan WHERE status='queued'
                   AND library_id=ANY(%s::uuid[])""",
                (list(libraries.values()),),
            ).fetchall()
            return dict(rows) if len(rows) == 3 else None

        jobs = until(pending)
        assert set(jobs) == {"manual", "cron", "event"}, jobs
    finally:
        db.execute("SELECT pg_advisory_unlock(484917303)")
    until(
        lambda: (
            db.execute(
                """SELECT count(*) FROM mymedia.scan WHERE id=ANY(%s::uuid[]) AND status='running'
           AND completed_roots=1 AND checkpoint_files=1 AND attempts=1""",
                (list(jobs.values()),),
            ).fetchone()[0]
            == 3
        )
    )
    api.kill()
    return libraries, jobs, controls, baseline


def verify_restart(api, db, libraries, jobs, controls, baseline):
    for task, state in controls.items():
        assert wait_for(api, state, task).get("attempts", 0) == 0
    for kind, task in jobs.items():

        def completed(task=task):
            row = api("ListTasks", {"id": task})["tasks"][0]
            return row if row["status"] == "completed" else None

        row = until(completed, 40)
        assert (
            row["attempts"] == 2 and row["files"] == 2 and row["completedRoots"] == 2
        ), row
        assert row["trigger"] == kind
        library = libraries[kind]
        new_tasks = scan_ids(db, library) - baseline[kind]
        assert new_tasks == {task}, (kind, task, new_tasks)
        assert db.execute(
            "SELECT count(*),count(DISTINCT path) FROM mymedia.catalog WHERE library_id=%s",
            (library,),
        ).fetchone() == (2, 2)
    print("Recovery OK: manual, cron, event checkpoints, pause and cancellation")


def saved_connection(api):
    # The second process receives only the preferences domain, no server URL.
    suite = "mymedia_test." + uuid4().hex
    env = dict(os.environ, MYMEDIA_SAVED_SUITE=suite, MYMEDIA_TEST_URL=api.base)
    cmd = [
        "swift",
        "test",
        "--disable-automatic-resolution",
        "--filter",
        "savedConnection",
    ]
    run_mac_probe(cmd, env=env, cwd=repo / "apple", check=True)
    del env["MYMEDIA_TEST_URL"]
    run_mac_probe(cmd + ["--skip-build"], env=env, cwd=repo / "apple", check=True)


with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError(
            "Use a new disposable mymedia_test database with assertions enabled"
        )
    root = Path(tmp).resolve()
    media = root / "media/scan"
    media.mkdir(parents=True)
    reports = root / "reports"
    reports.mkdir()
    with server(
        root, 1, PATH=report_tools(reports), MYMEDIA_CACHE_CANDIDATES="0"
    ) as api:
        api("Configure", {"serverName": "Load", "cacheGib": 1, "apply": True})
        library = compare(api, db, media, reports)
        stalled_reader(api, db, library)

        interrupted = interrupted_scans(api, db, root)
    with server(root, 1, MYMEDIA_CACHE_CANDIDATES="0") as api:
        verify_restart(api, db, *interrupted)
        if os.getenv("MYMEDIA_SCAN_SWIFT") == "1":
            saved_connection(api)
