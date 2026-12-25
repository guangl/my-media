"""Smoke-test two server processes against a disposable empty database."""

import os
import json
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for, wait_for_idle_library

with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("select to_regclass('mymedia.schema_version')").fetchone()[0]
    ):
        raise RuntimeError(
            "Requires disposable uninitialized mymedia_test database and assertions"
        )
    root = Path(tmp).resolve()
    a = root / "media/a"
    b = root / "media/b"
    a.mkdir(parents=True)
    b.mkdir()
    (a / "a.MKV").touch()
    (b / "b.mp4").touch()
    (a / "link").symlink_to(b)
    config = {"serverName": "Test", "cacheGib": 10, "apply": True}
    # Start from the consolidated v1 baseline. A failed step must leave all
    # prior data and the version intact, even when retried by the status UI.
    baseline = Path(__file__).resolve().parents[1] / "server/migrations/0001_initial.sql"
    db.execute(baseline.read_text())
    db.execute("INSERT INTO mymedia.settings(server_name,cache_gib) VALUES('Original',5)")
    db.execute("INSERT INTO mymedia.upgrade_log(previous,target,build) VALUES(0,1,'baseline')")
    db.execute("INSERT INTO mymedia.favorite(kind,identity,name) VALUES('person','alex','Alex')")
    db.execute("CREATE TABLE mymedia.favorite_clock(test int)")
    with server(root, 41) as broken:
        assert broken("GetStatus")["database"] == "incompatible"
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (1,)
        assert db.execute("SELECT count(*) FROM mymedia.upgrade_log").fetchone() == (1,)
    db.execute("DROP TABLE mymedia.favorite_clock")
    with server(root, 42) as first, server(root, 43) as second:
        for node in [first, second]:
            assert node("GetStatus")["initialized"]
        assert db.execute("SELECT server_name FROM mymedia.settings").fetchone() == ("Original",)
        assert db.execute("SELECT identity FROM mymedia.favorite_clock").fetchall() == [("alex",)]
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id").fetchall() == [(i, i + 1) for i in range(22)]
    assert db.execute("SELECT playback_cache_mib FROM mymedia.settings").fetchone() == (1024,)
    migration = (baseline.parent / "0019_playback_budget.sql").read_text()
    for mode, budget in [("memory", 256), ("disk", 128), ("hybrid", 128)]:
        db.execute("UPDATE mymedia.settings SET playback_cache_mode=%s, playback_cache_mib=%s",
                   (mode, budget))
        db.execute(migration)
        assert db.execute("SELECT playback_cache_mib FROM mymedia.settings").fetchone() == (budget,)
    db.execute("DROP SCHEMA mymedia CASCADE")
    with server(root, 1) as first, server(root, 2) as second:
        first("Configure", config, 403, "https://example.invalid")
        first("Configure", {"apply": False})
        assert not first("GetStatus").get("initialized")
        # The old outbox-only schema must never be mistaken for the new v1.
        db.execute("CREATE SCHEMA mymedia; CREATE TABLE mymedia.outbox(dummy int)")
        assert first("GetStatus")["database"] == "incompatible"
        first("Configure", config, 400)
        assert not db.execute("select to_regclass('mymedia.settings')").fetchone()[0]
        db.execute("DROP TABLE mymedia.outbox; DROP SCHEMA mymedia")
        # A development prototype used version 1 without the initialization log.
        db.execute("CREATE SCHEMA mymedia; CREATE TABLE mymedia.schema_version(singleton boolean, version int); INSERT INTO mymedia.schema_version VALUES(true, 1)")
        assert first("GetStatus")["database"] == "incompatible"
        first("Configure", config, 400)
        db.execute("DROP TABLE mymedia.schema_version; DROP SCHEMA mymedia")
        with ThreadPoolExecutor(2) as ex:
            results = list(ex.map(lambda f: f("Configure", config), [first, second]))
        assert all(r["applied"] for r in results)
        assert db.execute("select count(*) from mymedia.settings").fetchone() == (1,)
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (22,)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id").fetchall() == [(i, i + 1) for i in range(22)]
        assert db.execute("""SELECT count(*) FROM pg_indexes WHERE schemaname='mymedia'
            AND indexname IN ('catalog_air_day','catalog_home_work','catalog_work_added')""").fetchone() == (3,)
        # Committed changes wake other connections. Aborted updates must not wake workers.
        with psycopg.connect(url, autocommit=True) as listener:
            listener.execute("LISTEN mymedia_workers")
            with db.transaction(force_rollback=True):
                db.execute("UPDATE mymedia.library SET roots=roots")
            assert not list(listener.notifies(timeout=0.1))
            with db.transaction():
                db.execute("UPDATE mymedia.library SET roots=roots")
                db.execute("UPDATE mymedia.library SET rules=rules")
            assert [n.payload for n in listener.notifies(timeout=1)] == ["library"]
        for version in (0, *range(23, 25), 99):
            db.execute("UPDATE mymedia.schema_version SET version=%s", (version,))
            assert first("GetStatus")["database"] == "incompatible"
            first("Configure", config, 400)
            first("ListLibraries", {}, 400)
            assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (version,)
        db.execute("UPDATE mymedia.schema_version SET version=22")
        lib = {
            "name": "Film",
            "kind": "movie",
            "language": "zh-CN",
            "roots": [str(a), str(b)],
        }
        if os.geteuid() != 0:
            original_mode = a.stat().st_mode
            try:
                a.chmod(0o555)
                first("CheckPaths", {"roots": [str(a)]}, 400)
                first("CreateLibrary", dict(lib, roots=[str(a)]), 400)
            finally:
                a.chmod(original_mode)
        for paths in [[str(root)], [str(a), str(a)], [str(a / "link")]]:
            first("CreateLibrary", dict(lib, roots=paths), 400)
        for kind in ("music", "novel", "comic"):
            first("CreateLibrary", dict(lib, kind=kind), 400)
        library = first("CreateLibrary", lib)["id"]
        assert wait_for(second, "completed")["files"] == 2
        # Root renames below drive explicit retries. A watcher-triggered scan
        # could take the unique active slot before we simulate an expired lease.
        db.execute("""UPDATE mymedia.library SET rules='{"watch":false}',dirty_at=NULL
                      WHERE id=%s""", (library,))
        b.rename(root / "hidden")
        task = first("ManageTask", {"id": library, "action": "scan"})["id"]
        queued = wait_for(first, "queued", task, retry=True)
        assert queued["completedRoots"] == 1 and queued["files"] == 1
        assert "自动重试" in queued["reason"] and queued["attempts"] == 1
        assert first("ManageTask", {"id": library, "action": "scan"})["id"] == task
        assert wait_for(first, "failed", task)["attempts"] == 2
        (root / "hidden").rename(b)
        # Restoring a mount can queue a recovery scan independently of the watcher.
        wait_for_idle_library(db, library)
        first("ManageTask", {"id": task, "action": "retry"})
        assert wait_for(first, "completed", task)["files"] == 2
        db.execute("UPDATE mymedia.scan SET status='paused' WHERE id=%s", (task,))
        with ThreadPoolExecutor(6) as ex:
            assert {
                x["id"]
                for x in ex.map(
                    lambda _: first("ManageTask", {"id": library, "action": "scan"}),
                    range(6),
                )
            } == {task}
    with server(root, 1) as restarted:
        assert restarted("ListLibraries")["libraries"][0]["roots"] == lib["roots"]
        assert wait_for(restarted, "paused", task)["id"] == task
        restarted("ManageTask", {"id": task, "action": "resume"})
        assert wait_for(restarted, "completed", task)["id"] == task
        assert db.execute(
            "SELECT count(*) FROM mymedia.outbox WHERE object_id=%s AND published IS NOT NULL",
            (library,),
        ).fetchone() == (1,)
        assert not list(a.glob("*.nfo"))
    # A dead worker left an expired lease. The next process must reclaim the
    # existing task and record exactly one new attempt.
    db.execute(
        "UPDATE mymedia.scan SET status='running',lease=gen_random_uuid(),expires=now()-interval '1 second',attempts=1 WHERE id=%s",
        (task,),
    )
    with server(root, 1) as recovered:
        resumed = wait_for(recovered, "completed", task)
        assert resumed["attempts"] == 2 and resumed["id"] == task
        assert recovered("ListTasks", {"id": task})["tasks"] == [resumed]
        b.rename(root / "hidden")
        task = recovered("ManageTask", {"id": library, "action": "scan"})["id"]
        wait_for(recovered, "queued", task, retry=True)
    (root / "hidden").rename(b)
    with server(root, 1) as restarted, server(root, 2) as peer:
        done = wait_for(restarted, "completed", task)
        assert done["id"] == task and done["files"] == 2 and done["attempts"] == 2
        assert not done.get("reason")
        b.rename(root / "hidden")
        task = peer("ManageTask", {"id": library, "action": "scan"})["id"]
        wait_for(peer, "queued", task, retry=True)
        healthy = root / "media/healthy"
        healthy.mkdir()
        (healthy / "film.mkv").touch()
        healthy_id = peer("CreateLibrary", dict(lib, name="Healthy", roots=[str(healthy)]))["id"]
        initial = db.execute(
            "SELECT id::text FROM mymedia.scan WHERE library_id=%s AND trigger_kind='initial'",
            (healthy_id,),
        ).fetchone()[0]
        assert wait_for(peer, "completed", initial)["library"] == "Healthy"
        assert peer("ListTasks", {"id": task})["tasks"][0]["attempts"] == 1
        peer("ManageTask", {"id": task, "action": "pause"})
        assert not wait_for(restarted, "paused", task).get("reason")
        peer("ManageTask", {"id": task, "action": "cancel"})
        (root / "hidden").rename(b)
        time.sleep(2.1)
        assert wait_for(restarted, "cancelled", task)["attempts"] == 1
        # This fixture issues its own scans. A watcher scan still running when
        # both peers exit would retain the only slot for a 15-second lease.
        db.execute("""UPDATE mymedia.library SET rules='{"watch":false}',dirty_at=NULL
                      WHERE id=%s""", (healthy_id,))
        # Simulate an unmounted nested volume without requiring mount privileges.
        # Its empty mount point is readable and two sibling files remain online.
        volume = healthy / "mounted"
        volume.mkdir()
        film = volume / "feature.mp4"
        film.touch()
        (healthy / "second.mkv").touch()
        scan = {"id": healthy_id, "action": "scan"}
        wait_for(peer, "completed", peer("ManageTask", scan)["id"])
        item, fingerprint = db.execute(
            "SELECT id,fingerprint FROM mymedia.catalog WHERE path=%s", (str(film),)
        ).fetchone()
        former_device = str(volume.stat().st_dev + 1)
        db.execute(
            """UPDATE mymedia.catalog SET fingerprint=%s,
               media_info=jsonb_build_object('sidecar','zh') WHERE id=%s""",
            (former_device + fingerprint[fingerprint.index(":"):], item),
        )
        # Neither a forced probe nor a type change may discard the device guard.
        def recheck():
            revision = db.execute(
                "SELECT revision FROM mymedia.catalog WHERE id=%s", (item,)
            ).fetchone()[0]
            peer("ChangeItems", dict(libraryId=healthy_id, ids=[str(item)],
                                     revisions=[str(revision)], action="recheck"))
            return db.execute(
                "SELECT fingerprint FROM mymedia.catalog WHERE id=%s", (item,)
            ).fetchone()[0]

        film.rename(root / "detached.mp4")
        assert recheck() == former_device + ":recheck"
        wait_for_idle_library(db, healthy_id)
        address = peer.base + "/manage/library/" + healthy_id
        with urlopen(address) as response:
            version = json.load(response)["version"]
        edit = dict(lib, action="edit", version=version, name="Healthy",
                    roots=[str(healthy)], kind="series")
        with urlopen(Request(address, data=json.dumps(edit).encode(),
                             headers={"Content-Type": "application/json"})) as response:
            assert response.status == 204
        assert recheck() == former_device + ":kind"
        retry_id = peer("ManageTask", scan)["id"]
        retry = wait_for(peer, "queued", retry_id, retry=True)
        assert "媒体目录所在设备已变化" in retry["reason"]
        assert db.execute(
            """SELECT missing_since,held,removed,media_info->>'sidecar'
               FROM mymedia.catalog WHERE id=%s""",
            (item,),
        ).fetchone() == (None, False, False, "zh")
        (root / "detached.mp4").rename(film)
        assert wait_for(peer, "completed", retry_id)["files"] == 3
        assert db.execute(
            "SELECT id FROM mymedia.catalog WHERE path=%s AND NOT removed", (str(film),)
        ).fetchone() == (item,)
        # Editing the kind marks the library dirty even with watch disabled.
        # Retire both fixtures before stopping the peers so a background scan
        # cannot keep the only slot leased across the next server restart.
        for library_id, name in ((library, "Film"), (healthy_id, "Healthy")):
            address = peer.base + "/manage/library/" + library_id
            with urlopen(address) as response:
                version = json.load(response)["version"]
            remove = dict(action="remove", version=version, confirm=name)
            with urlopen(Request(address, data=json.dumps(remove).encode(),
                                 headers={"Content-Type": "application/json"})) as response:
                assert response.status == 204
        assert not db.execute(
            "SELECT id FROM mymedia.scan WHERE status IN ('running', 'queued')"
        ).fetchall()
    # The two-second stability check outlives a one-second attempt budget.
    # A fresh library with no files can still complete during retry backoff.
    slow = root / "media/slow"
    empty = root / "media/empty"
    slow.mkdir()
    empty.mkdir()
    movie = slow / "Timeout.mp4"
    movie.write_bytes(b"pending")
    with server(root, 3, MYMEDIA_SCAN_TIMEOUT_SECONDS="1") as node:
        slow_id = node("CreateLibrary", dict(lib, name="Slow", roots=[str(slow)]))["id"]
        timed = db.execute(
            "SELECT id::text FROM mymedia.scan WHERE library_id=%s", (slow_id,)
        ).fetchone()[0]
        retry = wait_for(node, "queued", timed, retry=True)
        assert retry["attempts"] == 1 and "扫描超时" in retry["reason"]
        deadline = db.execute(
            "SELECT retry_at, retry_at-updated=interval '2 seconds' FROM mymedia.scan WHERE id=%s",
            (timed,),
        ).fetchone()
        assert deadline[1]
        empty_id = node("CreateLibrary", dict(lib, name="Empty", roots=[str(empty)]))["id"]
        independent = db.execute(
            "SELECT id::text FROM mymedia.scan WHERE library_id=%s", (empty_id,)
        ).fetchone()[0]
        wait_for(node, "completed", independent)
        failed = wait_for(node, "failed", timed)
        assert failed["attempts"] == 2 and failed["reason"] == "扫描超时"
        assert db.execute(
            "SELECT updated >= %s AND retries=1 AND retry_at IS NULL FROM mymedia.scan WHERE id=%s",
            (deadline[0], timed),
        ).fetchone() == (True,)
        assert not db.execute(
            "SELECT FROM mymedia.catalog WHERE library_id=%s", (slow_id,)
        ).fetchall()
    # Kill the process during the quiet interval. Neither the queued task nor
    # its lease is edited by the test. Wait for real lease expiry on restart.
    with server(root, 3) as node:
        node("ManageTask", {"id": timed, "action": "retry"})
        assert wait_for(node, "running", timed)["attempts"] == 1
        node.kill()
    with server(root, 3) as successor:
        expires_in = db.execute(
            "SELECT extract(epoch FROM expires-clock_timestamp()) FROM mymedia.scan WHERE id=%s",
            (timed,),
        ).fetchone()[0]
        assert expires_in > 0
        time.sleep(float(expires_in))
        resumed = wait_for(successor, "completed", timed)
        assert resumed["attempts"] == 2 and resumed["files"] == 1
        assert db.execute(
            "SELECT count(*) FROM mymedia.catalog WHERE library_id=%s AND path=%s",
            (slow_id, str(movie)),
        ).fetchone() == (1,)
    # Two services share one admission limit. All four initial scans must
    # pass the two-second quiet interval before probing their files.
    with server(root, 4) as first, server(root, 5) as second:
        original = dict(serverName="Test", cacheGib=10, scanLimit=2)
        assert first("GetStatus")["playbackCacheMib"] == 1024
        assert first("GetStatus")["completionMode"] == "next"
        assert first("GetStatus")["subtitleMode"] == "zh"
        for mode, limit in [("other", 128), ("disk", 15), ("memory", 2049), ("", 64)]:
            first("UpdateSettings", dict(original, playbackCacheMode=mode, playbackCacheMib=limit), 400)
        first("UpdateSettings", dict(original, completionMode="invalid"), 400)
        first("UpdateSettings", dict(original, subtitleMode="invalid"), 400)
        first("UpdateSettings", dict(original, completionMode="stop", subtitleMode="off"))
        first("UpdateSettings", dict(original, playbackCacheMode="hybrid", playbackCacheMib=256))
        assert first("GetStatus")["completionMode"] == "stop"
        assert first("GetStatus")["subtitleMode"] == "off"
        first("UpdateSettings", original)
        saved = first("GetStatus")
        assert (saved["playbackCacheMode"], saved["playbackCacheMib"]) == ("hybrid", 256)

        kinds = ["movie", "series", "anime", "documentary"]
        extra = root / "media/additional"
        extra.mkdir()

        def start_scan(index):
            folder = root / f"media/batch{index}"
            folder.mkdir()
            (folder / "Feature.mp4").write_bytes(b"pending")
            node = (first, second)[index % 2]
            return node(
                "CreateLibrary", dict(lib, name=f"Concurrent {index}", kind=kinds[index],
                                      roots=[str(folder)] + ([str(extra)] if index == 0 else []))
            )["id"]

        with ThreadPoolExecutor(4) as workers:
            libraries = list(workers.map(start_scan, range(4)))
        peak = 0
        for _ in range(200):
            running, completed = db.execute(
                """SELECT count(*) FILTER (WHERE status='running'),
                          count(*) FILTER (WHERE status='completed')
                   FROM mymedia.scan WHERE library_id=ANY(%s::uuid[])
                   AND trigger_kind='initial'""", (libraries,)
            ).fetchone()
            peak = max(peak, running)
            if completed == 4:
                break
            time.sleep(0.1)
        assert peak == 2 and completed == 4, (peak, completed)
    with server(root, 4) as restarted:
        saved = {row["id"]: row for row in restarted("ListLibraries")["libraries"]}
        for index, library in enumerate(libraries):
            assert saved[library]["kind"] == kinds[index]
            roots = [str(root / f"media/batch{index}")]
            if index == 0:
                roots.append(str(extra))
            assert sorted(saved[library]["roots"]) == sorted(roots)
    if os.geteuid() != 0:
        def check_access(warning):
            with server(root, 4):
                for _ in range(450):
                    if db.execute("""
                        SELECT FROM mymedia.event_log e JOIN mymedia.library l ON l.id=e.subject
                        WHERE e.category='scan' AND e.subject=%s AND e.warning=%s
                          AND strpos(e.message,%s)>0 AND (%s=ANY(l.unavailable))=%s
                          AND (%s OR EXISTS(SELECT FROM mymedia.scan
                              WHERE library_id=l.id AND trigger_kind='recovery'))
                    """, (libraries[0], warning, str(extra), str(extra), warning, warning)).fetchone() is not None:
                        return
                    time.sleep(0.1)
                raise AssertionError(("directory permission transition", warning))

        mode = extra.stat().st_mode
        try:
            extra.chmod(0o555)
            check_access(True)
        finally:
            extra.chmod(mode)
        check_access(False)
    print(
        "M1 OK: schema lock, version guard, roots, scans, offline retry, deduplication and restart"
    )
