"""Smoke-test two server processes against a disposable empty or v1 database."""

import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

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
    with server(root, 1) as first, server(root, 2) as second:
        first("Configure", config, 403, "https://example.invalid")
        first("Configure", {"apply": False})
        assert not first("GetStatus").get("initialized")
        # Force a collision partway through migration. Earlier DDL must roll back.
        if db.execute("select to_regclass('mymedia.outbox')").fetchone()[0]:
            db.execute("CREATE TABLE mymedia.media(dummy int)")
            first("Configure", config, 400)
            assert not db.execute("select to_regclass('mymedia.settings')").fetchone()[
                0
            ]
            db.execute("DROP TABLE mymedia.media")
        with ThreadPoolExecutor(2) as ex:
            results = list(ex.map(lambda f: f("Configure", config), [first, second]))
        assert all(r["applied"] for r in results)
        assert db.execute("select count(*) from mymedia.settings").fetchone() == (1,)
        assert db.execute("select count(*) from mymedia.upgrade_log").fetchone() == (1,)
        db.execute("update mymedia.schema_version set version=99")
        assert first("GetStatus")["database"] == "incompatible"
        first("Configure", config, 400)
        first("ListLibraries", {}, 400)
        db.execute("update mymedia.schema_version set version=15")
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
    drop_v15 = """
        DROP FUNCTION mymedia.work_ready(text);
        DROP TABLE mymedia.work_limit, mymedia.subtitle_job, mymedia.appearance;
        DROP INDEX mymedia.deep_recent, mymedia.file_recent, mymedia.segment_recent;
    """
    db.execute(drop_v15 + "UPDATE mymedia.schema_version SET version=14")
    with server(root, 1) as upgrading:
        for _ in range(80):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.1)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id DESC LIMIT 1").fetchone() == (14,15)
        assert db.execute("SELECT count(*) FROM mymedia.subtitle_job").fetchone() == (0,)
        assert db.execute("SELECT revision FROM mymedia.appearance").fetchall() == [(0,)]
        assert any(row["id"] == library for row in upgrading("ListLibraries")["libraries"])
    drop_analysis = drop_v15 + "DROP TABLE mymedia.segment_analysis;"
    db.execute(drop_analysis + "UPDATE mymedia.schema_version SET version=13")
    with server(root, 1) as upgrading:
        for _ in range(80):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.1)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id DESC LIMIT 1").fetchone() == (13,15)
        assert db.execute("SELECT count(*) FROM mymedia.segment_analysis").fetchone() == (0,)
        assert any(row["id"] == library for row in upgrading("ListLibraries")["libraries"])
    drop_versions = drop_analysis + """DROP TABLE mymedia.skip_marks,mymedia.skip_policy,mymedia.preferred_version; DROP INDEX mymedia.catalog_cut;
        DROP FUNCTION mymedia.cut_key(uuid,text,uuid); ALTER TABLE mymedia.catalog DROP COLUMN manual_cut;"""
    db.execute(drop_versions + "UPDATE mymedia.schema_version SET version=12")
    with server(root, 1) as upgrading:
        for _ in range(80):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.1)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id DESC LIMIT 1").fetchone() == (12,15)
        assert any(row["id"] == library for row in upgrading("ListLibraries")["libraries"])
    drop_sets = drop_versions + "DROP TABLE mymedia.deep_schedule; ALTER TABLE mymedia.deep_check DROP COLUMN automatic; DROP TABLE mymedia.collection_source, mymedia.collection_settings;"
    db.execute(drop_sets + "UPDATE mymedia.schema_version SET version=11")
    with server(root, 1) as upgrading:
        for _ in range(80):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.1)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id DESC LIMIT 1").fetchone() == (11,15)
        assert any(row["id"] == library for row in upgrading("ListLibraries")["libraries"])
    drop_guide = drop_sets + """DROP TRIGGER log_scan ON mymedia.scan;
        DROP TRIGGER log_play ON mymedia.play_session;
        DROP TRIGGER log_files ON mymedia.file_plan;
        DROP TRIGGER log_metadata ON mymedia.catalog_log;
        DROP FUNCTION mymedia.capture_event(),mymedia.trim_events();
        DROP TABLE mymedia.event_log,mymedia.event_policy;
        DROP TABLE mymedia.deep_check; DROP VIEW mymedia.review_file; DROP TABLE mymedia.file_digest; DROP TABLE mymedia.file_plan; DROP TRIGGER keep_hidden ON mymedia.catalog;
        DROP FUNCTION mymedia.keep_hidden(); DROP TABLE mymedia.hidden_work;
        ALTER TABLE mymedia.library DROP COLUMN retired,DROP COLUMN cover,
          ADD CONSTRAINT library_roots_check CHECK(cardinality(roots) BETWEEN 1 AND 32);
        DROP VIEW mymedia.episode_inventory;
        DROP TABLE mymedia.guide,mymedia.episode_override,mymedia.upgrade_log;"""
    db.execute(drop_guide + "UPDATE mymedia.schema_version SET version=10")
    with server(root, 1) as upgrading:
        for _ in range(80):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.1)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log").fetchall() == [(10,15)]
        assert any(row["id"] == library for row in upgrading("ListLibraries")["libraries"])
    drop_info = drop_guide + "ALTER TABLE mymedia.catalog DROP COLUMN media_info;"
    db.execute(drop_info + "UPDATE mymedia.schema_version SET version=9")
    with server(root, 1) as upgrading:
        for _ in range(80):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.1)
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (15,)
        assert any(row["id"] == library for row in upgrading("ListLibraries")["libraries"])
    drop_shelf = drop_info + """DROP TABLE mymedia.playlist,mymedia.favorite;
        DROP TRIGGER shelf_updated ON mymedia.catalog; DROP FUNCTION mymedia.record_change_time();
        ALTER TABLE mymedia.catalog DROP COLUMN added_at,DROP COLUMN changed_at;
        ALTER TABLE mymedia.resume DROP COLUMN dismissed;
        DROP FUNCTION mymedia.work_key(uuid,text,text,uuid);"""
    db.execute(drop_shelf + "UPDATE mymedia.schema_version SET version=8")
    with server(root, 1) as upgrading:
        for _ in range(80):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.1)
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (15,)
        assert any(row["id"] == library for row in upgrading("ListLibraries")["libraries"])
    db.execute(drop_shelf)
    db.execute("DROP TABLE mymedia.bookmark; UPDATE mymedia.schema_version SET version=7")
    with server(root, 1) as upgrading:
        for _ in range(80):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.1)
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (15,)
        assert db.execute("SELECT count(*) FROM mymedia.bookmark").fetchone() == (0,)
        assert any(row["id"] == library for row in upgrading("ListLibraries")["libraries"])
    db.execute(drop_shelf)
    db.execute("DROP TABLE mymedia.bookmark, mymedia.resume, mymedia.play_session; DROP INDEX mymedia.catalog_watch_key; DROP FUNCTION mymedia.watch_key(uuid,text)")
    db.execute("CREATE TABLE mymedia.play_session (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), file_id uuid NOT NULL REFERENCES mymedia.media_file, started_at timestamptz NOT NULL DEFAULT now())")
    # Recreate the v2 shape and verify automatic upgrade without setup.
    db.execute(
        "DROP TABLE mymedia.short_file, mymedia.catalog_log, mymedia.catalog; DROP FUNCTION mymedia.catalog_changed()"
    )
    db.execute(
        "ALTER TABLE mymedia.library DROP COLUMN provider,DROP COLUMN rules,DROP COLUMN dirty_at,DROP COLUMN reconcile_at,DROP COLUMN rules_version"
    )
    db.execute(
        "DROP INDEX mymedia.file_path; ALTER TABLE mymedia.media_file ADD UNIQUE(path)"
    )
    db.execute("DROP TABLE mymedia.services; DROP INDEX mymedia.scan_by_library")
    db.execute("ALTER TABLE mymedia.settings DROP COLUMN scan_limit")
    db.execute(
        "ALTER TABLE mymedia.library DROP COLUMN cron, DROP COLUMN next_scan, DROP COLUMN naming, DROP COLUMN idle_only, DROP COLUMN unavailable"
    )
    db.execute(
        "ALTER TABLE mymedia.scan DROP COLUMN depends_on, DROP COLUMN trigger_kind, DROP COLUMN completed_roots, DROP COLUMN checkpoint_files, DROP COLUMN speed, DROP COLUMN expected"
    )
    db.execute("ALTER TABLE mymedia.scan DROP COLUMN retries, DROP COLUMN retry_at")
    db.execute("UPDATE mymedia.schema_version SET version=2")
    with server(root, 1) as upgrading:
        for _ in range(60):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.05)
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (
            15,
        )
        b.rename(root / "hidden")
        task = upgrading("ManageTask", {"id": library, "action": "scan"})["id"]
        wait_for(upgrading, "queued", task, retry=True)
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
        peer("CreateLibrary", dict(lib, name="Healthy", roots=[str(healthy)]))
        assert wait_for(peer, "completed")["library"] == "Healthy"
        assert peer("ListTasks", {"id": task})["tasks"][0]["attempts"] == 1
        peer("ManageTask", {"id": task, "action": "pause"})
        assert not wait_for(restarted, "paused", task).get("reason")
        peer("ManageTask", {"id": task, "action": "cancel"})
        (root / "hidden").rename(b)
        time.sleep(2.1)
        assert wait_for(restarted, "cancelled", task)["attempts"] == 1
    print(
        "M1 OK: schema lock, version guard, roots, scans, offline retry, deduplication and restart"
    )
