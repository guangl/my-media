"""Smoke-test two server processes against a disposable empty database."""

import json
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for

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
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id").fetchall() == [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)]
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
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (5,)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id").fetchall() == [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)]
        for version in (0, *range(6, 16), 99):
            db.execute("UPDATE mymedia.schema_version SET version=%s", (version,))
            assert first("GetStatus")["database"] == "incompatible"
            first("Configure", config, 400)
            first("ListLibraries", {}, 400)
            assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (version,)
        db.execute("UPDATE mymedia.schema_version SET version=5")
        lib = {
            "name": "Film",
            "kind": "movie",
            "language": "zh-CN",
            "roots": [str(a), str(b)],
        }
        for paths in [[str(root)], [str(a), str(a)], [str(a / "link")]]:
            first("CreateLibrary", dict(lib, roots=paths), 400)
        for kind in ("music", "novel", "comic"):
            first("CreateLibrary", dict(lib, kind=kind), 400)
        library = first("CreateLibrary", lib)["id"]
        assert wait_for(second, "completed")["files"] == 2
        b.rename(root / "hidden")
        task = first("ManageTask", {"id": library, "action": "scan"})["id"]
        queued = wait_for(first, "queued", task, retry=True)
        assert queued["completedRoots"] == 1 and queued["files"] == 1
        assert "自动重试" in queued["reason"] and queued["attempts"] == 1
        assert first("ManageTask", {"id": library, "action": "scan"})["id"] == task
        assert wait_for(first, "failed")["attempts"] == 2
        (root / "hidden").rename(b)
        first("ManageTask", {"id": task, "action": "retry"})
        assert wait_for(first, "completed")["files"] == 2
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
        assert wait_for(restarted, "paused")["id"] == task
        restarted("ManageTask", {"id": task, "action": "resume"})
        assert wait_for(restarted, "completed")["id"] == task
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
        resumed = wait_for(recovered, "completed")
        assert resumed["attempts"] == 2 and resumed["id"] == task
        assert recovered("ListTasks", {"id": task})["tasks"] == [resumed]
        b.rename(root / "hidden")
        task = recovered("ManageTask", {"id": library, "action": "scan"})["id"]
        wait_for(recovered, "queued", task, retry=True)
    (root / "hidden").rename(b)
    with server(root, 1) as restarted, server(root, 2) as peer:
        done = wait_for(restarted, "completed")
        assert done["id"] == task and done["files"] == 2 and done["attempts"] == 2
        assert not done.get("reason")
        b.rename(root / "hidden")
        task = peer("ManageTask", {"id": library, "action": "scan"})["id"]
        wait_for(peer, "queued", task, retry=True)
        healthy = root / "media/healthy"
        healthy.mkdir()
        (healthy / "film.mkv").touch()
        healthy_id = peer("CreateLibrary", dict(lib, name="Healthy", roots=[str(healthy)]))["id"]
        assert wait_for(peer, "completed")["library"] == "Healthy"
        assert peer("ListTasks", {"id": task})["tasks"][0]["attempts"] == 1
        peer("ManageTask", {"id": task, "action": "pause"})
        assert not wait_for(restarted, "paused", task).get("reason")
        peer("ManageTask", {"id": task, "action": "cancel"})
        (root / "hidden").rename(b)
        time.sleep(2.1)
        assert wait_for(restarted, "cancelled", task)["attempts"] == 1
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
    print(
        "M1 OK: schema lock, version guard, roots, scans, offline retry, deduplication and restart"
    )
