"""Smoke-test two server processes against a disposable empty database."""

import os
import json
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.request import Request, urlopen

import psycopg
from harness import SCHEMA, server, url, wait_for, wait_for_idle_library
from module_policy import check_schema
from render_query import render_statement
from structured_migration import V1, check_structured_upgrade, upgrade_scripts


def subtitle_task(row):
    names = ("item_id review auto_fill lease version digest reserved_identity language receipt_id tag generated_digest generated_timing "
             "timing_source private kind covered file_id root path duration").split()
    task = dict(zip(names, row, strict=True))
    for key in ("item_id", "lease"):
        task[key] = str(task[key])
    task["generated"] = None
    if task["tag"]:
        task["generated"] = dict(tag=task["tag"], digest=task["generated_digest"], timingSource=task["generated_timing"])
        entries=db.execute("SELECT source,reason FROM mymedia.subtitle_rejected_source WHERE item_id=%s",
                           (task["item_id"],)).fetchall()
        task["generated"]["rejectedSources"] = dict(entries)
    return task


def check_sidecar_inventory(db, item, script):
    # Use the same statement for the first scan after an upgrade and subsequent
    # scans. A file absent from the new inventory may have lost its sidecar.
    with db.transaction(force_rollback=True), psycopg.ClientCursor(db) as cur:
        lib, root, path = cur.execute("""UPDATE mymedia.catalog SET probe_present=true,probe_sidecar=NULL,probe_subtitle_target=NULL,probe_caption_review=NULL
            WHERE id=%s RETURNING library_id,root,path""", (item,)).fetchone()
        version, language = cur.execute("""UPDATE mymedia.library SET retired=false,roots=ARRAY[%s]
            WHERE id=%s RETURNING rules_version,language""", (root, lib)).fetchone()
        scan, token = cur.execute("""INSERT INTO mymedia.scan(library_id,trigger_kind,status,lease,expires)
            VALUES(%s,'event','running',gen_random_uuid(),now()+interval '1 minute') RETURNING id,lease""",
                                  (lib,)).fetchone()
        cur.execute("CREATE TEMP TABLE scan_sidecars(path text PRIMARY KEY,sidecar text,target boolean) ON COMMIT DROP")
        cur.execute("PREPARE refresh_inventory(text,text,text,text,bigint) AS " + script)

        def refresh(labels, rules=version):
            cur.execute("DELETE FROM scan_sidecars")
            cur.executemany("INSERT INTO scan_sidecars VALUES(%s,%s,%s)", [(k,v["sidecar"],v["target"]) for k,v in labels.items()])
            result = cur.execute("EXECUTE refresh_inventory(%s,%s,%s,%s,%s)",
                                 (str(scan), str(token), str(lib), root, rules))
            return [{"path": path} for (path,) in result.fetchall()]

        def current():
            sidecar, target, revision = cur.execute(
                'SELECT probe_sidecar,probe_subtitle_target,revision FROM mymedia.catalog WHERE id=%s',
                (item,)).fetchone()
            return {k: v for k, v in (("sidecar", sidecar), ("subtitleTarget", target)) if v is not None}, revision

        for mode in ("force_generic_plan", "force_custom_plan"):
            with db.transaction(force_rollback=True):
                cur.execute("SET LOCAL plan_cache_mode=" + mode)
                inventory = {f"{path}.{n}": {"sidecar": "yes", "target": True} for n in range(512)}
                old = current()
                assert refresh(inventory, version + 1) == [] and current() == old
                assert refresh(inventory) == []  # Legacy marker initialization.
                assert current() == ({"subtitleTarget": ""}, old[1] + 1)
                inventory[path] = {"sidecar": None, "target": True}
                assert refresh(inventory) == [{"path": path}]
                covered = current()
                assert covered[0] == {"subtitleTarget": language}
                assert refresh(inventory) == [] and current() == covered
                inventory[path] = {"sidecar": "yes", "target": False}
                assert refresh(inventory) == [{"path": path}]
                assert current()[0] == {"sidecar": "yes", "subtitleTarget": ""}
                assert refresh({}) == [{"path": path}]
                assert current()[0] == {"subtitleTarget": ""}
                cur.execute("""UPDATE mymedia.subtitle_job SET auto_fill=true,language='zh-CN'
                    WHERE item_id=%s""", (item,))
                assert refresh({}) == [{"path": path}]  # Language-only recheck.
                assert refresh(inventory) == [{"path": path}]  # Both branches agree.
                cur.execute("UPDATE mymedia.scan SET expires=now()-interval '1 second' WHERE id=%s", (scan,))
                last = current()
                assert refresh({}) == [] and current() == last


def check_policy_functions_removed(db):
    obsolete = db.execute("""
        SELECT p.proname FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
        WHERE n.nspname='mymedia' AND p.proname IN
           ('prior_work','remember_work','subtitle_chinese','subtitle_timing','subtitle_needed',
            'complete_episode','episode_targets')
    """).fetchall()
    assert not obsolete, obsolete


def check_subtitle_ownership(db, item, script):
    # Run the production statement while both servers are stopped.
    with db.transaction(force_rollback=True), psycopg.ClientCursor(db) as cur:
        lib, root, path = cur.execute("""UPDATE mymedia.catalog SET
            fingerprint='1:2:100:4:5:6:7:0', probe_present=true,probe_subtitle_target='en-US'
            WHERE id=%s RETURNING library_id,root,path""", (item,)).fetchone()
        cur.execute("UPDATE mymedia.library SET retired=false,roots=ARRAY[%s] WHERE id=%s", (root, lib))
        scan = cur.execute("""INSERT INTO mymedia.scan(library_id,trigger_kind)
            VALUES(%s,'event') RETURNING id""", (lib,)).fetchone()[0]
        cur.execute("DELETE FROM mymedia.subtitle_job WHERE item_id=%s", (item,))
        cur.execute("PREPARE subtitle_intake(text,text,text,bool,bool,bool,text,bool,text,text,text) AS "
                    + render_statement(script))

        def enqueue(arrival, recheck, timing=None, enabled=True, private=False):
            cur.execute("EXECUTE subtitle_intake(%s,%s,%s,%s,%s,%s,%s,%s,NULL,%s,NULL)",
                        (str(scan), str(lib), root, enabled, private, recheck, path, arrival, timing))
            return cur.execute("""SELECT status,auto_fill,review,language
                FROM mymedia.subtitle_job WHERE item_id=%s""", (item,)).fetchone()

        def source():
            return cur.execute("SELECT timing_source FROM mymedia.subtitle_job WHERE item_id=%s",
                               (item,)).fetchone()[0]

        digest = "a" * 64
        assert enqueue(False, False, digest) is None  # Re-probing grants no permission.
        assert enqueue(True, False, digest, enabled=False) is None
        with db.transaction(force_rollback=True):
            cur.execute("UPDATE mymedia.catalog SET provider='av' WHERE id=%s", (item,))
            assert enqueue(True, False, digest, private=True)[0] == "done" and source() is None
        with db.transaction(force_rollback=True):
            assert enqueue(True, False, "invalid")[0] == "done" and source() is None
        with db.transaction(force_rollback=True):
            assert enqueue(True, False, digest) == ("queued", True, False, "en-US")
            assert enqueue(False, True)[0] == "queued" and source() == digest
            cur.execute("UPDATE mymedia.subtitle_job SET status='failed' WHERE item_id=%s", (item,))
            assert enqueue(False, True)[0] == "failed" and source() == digest
            with db.transaction(force_rollback=True):
                cur.execute("UPDATE mymedia.library SET language='zh-CN' WHERE id=%s", (lib,))
                assert enqueue(False, True) == ("queued", True, True, "zh-CN") and source() is None
            with db.transaction(force_rollback=True):
                cur.execute("UPDATE mymedia.catalog SET fingerprint='1:2:100:4:5:6:8:0' WHERE id=%s", (item,))
                assert enqueue(True, False)[0] == "done" and source() is None
            cur.execute("""UPDATE mymedia.catalog SET probe_present=true,probe_subtitle_target='' WHERE id=%s""", (item,))
            assert enqueue(False, True) == ("queued", True, False, "en-US") and source() is None
        assert enqueue(True, False) == ("done", True, False, "en-US")
        cur.execute("""UPDATE mymedia.catalog SET probe_present=true,probe_sidecar='unknown',probe_subtitle_target=''
            WHERE id=%s""", (item,))
        assert enqueue(False, True) == ("queued", True, False, "en-US")
        cur.execute("UPDATE mymedia.subtitle_job SET status='done' WHERE item_id=%s", (item,))
        cur.execute("UPDATE mymedia.library SET language='zh-CN' WHERE id=%s", (lib,))
        assert enqueue(False, True) == ("queued", True, True, "zh-CN")
        cur.execute("UPDATE mymedia.library SET language='ja' WHERE id=%s", (lib,))
        for status in ("paused", "cancelled"):
            cur.execute("UPDATE mymedia.subtitle_job SET status=%s WHERE item_id=%s", (status, item))
            assert enqueue(False, True) == (status, True, True, "zh-CN")
        cur.execute("DEALLOCATE subtitle_intake")


def check_archive_identity(db, cur, source, task, stage):
    # Exercise the production snapshot and all three writes under the same lease.
    item, lease = task["item_id"], task["lease"]
    cur.execute("""UPDATE mymedia.catalog SET provider='wikidata',external_id='Q123',year='1999',
        refreshed_at=now(),refresh_failures=0,note='已采集',
        meta_title='Sample Film',meta_original='Title',meta_date='1999-10-10' WHERE id=%s""", (item,))
    for name, directory, types in [
        ("snapshot", "host", "text,text,text,text,text,text,text"),
        ("reserve", "process", "text,text,text,text,text,text,text"),
        ("stale", "process", "text,text,text,text,text,text"),
        ("record", "process", "text,text,text,text,text,bool,text,text,bool,text"),
    ]:
        cur.execute(f"PREPARE archive_{name}({types}) AS " + render_statement((source / directory / (name + ".sql")).read_text()))
    edit_sql = (source.parent / "library/catalog/edit.sql").read_text()

    def snapshot():
        row = cur.execute("EXECUTE archive_snapshot(%s,%s,%s,%s,%s,%s,%s)",
                          (lease, item, task["version"], task["path"], task["root"],
                           task["language"], task["kind"])).fetchone()
        pending, eligible, *data = row
        names = "kind provider external_id series original year date season episode guard".split()
        return {"pending": pending, "metadata": dict(zip(names, data, strict=True)) if eligible else None}

    def edit(patch, unlock):
        lib, rev = cur.execute("SELECT library_id::text,revision::text FROM mymedia.catalog WHERE id=%s",
                               (item,)).fetchone()
        cur.execute("PREPARE archive_edit(text,text,text,uuid,bigint,text,text,text,text) AS " + edit_sql)
        selected = cur.execute("""EXECUTE archive_edit(%s,'item','edit',%s,%s,NULL,NULL,NULL,NULL)""",
                               (lib, item, rev)).fetchall()
        assert len(selected) == 1
        cur.execute("DEALLOCATE archive_edit")
        # Stage the post-edit state for the subtitle guard. The editor's Rust tests
        # cover marker invalidation for changed and unlocked titles.
        for k in ("title", "original"):
            if k in patch or k in unlock:
                cur.execute(f"""UPDATE mymedia.catalog SET meta_verified_{k}=CASE WHEN
                        %s OR meta_{k} IS DISTINCT FROM %s THEN NULL ELSE meta_verified_{k} END,
                        meta_{k}=coalesce(%s,meta_{k}),note='',revision=revision+1,locked=%s WHERE id=%s""",
                    (k in unlock,patch.get(k),patch.get(k),list(patch),item))
        title,original=cur.execute("SELECT meta_verified_title,meta_verified_original FROM mymedia.catalog WHERE id=%s",(item,)).fetchone()
        return {key: v for key,v in [("_verifiedTitle",title),("_verifiedOriginal",original)] if v}

    # Existing installations did not record the origin of unlocked titles.
    # Neither success notes nor an external ID prove that a title is public.
    assert snapshot()["metadata"] is None
    cur.execute("""UPDATE mymedia.catalog SET meta_verified_title=NULL WHERE id=%s""", (item,))
    assert snapshot()["metadata"] is None
    cur.execute("""UPDATE mymedia.catalog SET meta_verified_title=true WHERE id=%s""", (item,))
    assert snapshot()["metadata"]["original"] == ""
    cur.execute("""UPDATE mymedia.catalog SET meta_verified_original=true WHERE id=%s""", (item,))
    assert snapshot()["metadata"]["original"] == "Title"
    guard = snapshot()["metadata"]["guard"]
    with db.transaction(force_rollback=True):
        assert edit({"title": "Sample Film"}, [])["_verifiedTitle"]
        assert "_verifiedTitle" not in edit({}, ["title"])
    for field in ("title", "original"):
        with db.transaction(force_rollback=True):
            assert "_verified" + field.title() not in edit({field: "Personal label"}, [])
            edit({}, [field])
            assert snapshot()["metadata"] is None
            cur.execute("""UPDATE mymedia.catalog SET claim=gen_random_uuid(),
                claimed_until=now()+interval '1 minute' WHERE id=%s""", (item,))
            assert snapshot() == {"metadata": None, "pending": "running"}
            cur.execute("""UPDATE mymedia.catalog SET claim=NULL,claimed_until=NULL,
                note='未采集',refresh_failures=1 WHERE id=%s""", (item,))
            assert snapshot() == {"metadata": None, "pending": None}
            # A successful merge can preserve a user-supplied value.
            cur.execute("UPDATE mymedia.catalog SET note='已采集',refresh_failures=0 WHERE id=%s", (item,))
            metadata = snapshot()["metadata"]
            if field == "title":
                assert metadata is None
            else:
                assert metadata["series"] == "Sample Film" and metadata["original"] == ""
    digest = "c" * 64

    rejected = {"e" * 64: "a" * 64}

    def reserve():
        n = cur.execute("EXECUTE archive_reserve(%s,%s,%s,%s,NULL,%s,%s)",
                        (lease, digest, task["path"], task["language"], item, guard)).rowcount
        if n:
            cur.execute("DELETE FROM mymedia.reserved_rejection WHERE item_id=%s", (item,))
            cur.executemany("INSERT INTO mymedia.reserved_rejection VALUES(%s,%s,%s,%s)",
                            [(item, i, k, v) for i,(k,v) in enumerate(rejected.items(),1)])
        return n

    def record(key=guard):
        n = cur.execute("EXECUTE archive_record(%s,%s,%s,%s,%s,false,NULL,%s,false,%s)",
                        (lease, task["path"], task["language"], digest, "en", item, key)).rowcount
        if n:
            cur.execute("""INSERT INTO mymedia.subtitle_rejected_source
                SELECT item_id,source,reason FROM mymedia.reserved_rejection WHERE item_id=%s ON CONFLICT DO NOTHING""", (item,))
        return n

    def stale():
        return cur.execute("EXECUTE archive_stale(%s,%s,%s,%s,%s,%s)",
                           (item, lease, digest, guard, task["path"], task["language"])).fetchone()

    cur.execute("""UPDATE mymedia.catalog SET meta_poster='changed' WHERE id=%s""", (item,))
    assert stage(task, guard=guard) == "running" and reserve() == 1
    assert len(guard) == 64 and stale() is None
    cur.execute("CREATE TEMP TABLE scan_sidecars(path text PRIMARY KEY,sidecar text,target boolean) ON COMMIT DROP")
    cur.execute("PREPARE archive_scan(text,text,text,text,bigint) AS "
                + (source.parent / "ingestion/scanner/sidecars.sql").read_text())

    def rescan():
        lib, version = cur.execute("""SELECT l.id,l.rules_version FROM mymedia.catalog c
            JOIN mymedia.library l ON l.id=c.library_id WHERE c.id=%s""", (item,)).fetchone()
        scan, token = cur.execute("""INSERT INTO mymedia.scan(library_id,trigger_kind,status,lease,expires)
            VALUES(%s,'event','running',gen_random_uuid(),now()+interval '1 minute') RETURNING id,lease""",
                                  (lib,)).fetchone()
        cur.execute("INSERT INTO scan_sidecars VALUES (%s,'no',true) ON CONFLICT DO NOTHING", (task["path"],))
        cur.execute("EXECUTE archive_scan(%s,%s,%s,%s,%s)",
                    (str(scan), str(token), str(lib), task["root"], version))
        cur.execute("UPDATE mymedia.scan SET status='completed' WHERE id=%s", (scan,))
        return cur.execute("SELECT probe_subtitle_target FROM mymedia.catalog WHERE id=%s",
                           (item,)).fetchone()[0]

    for state in ["running", "paused", "failed", "cancelled"]:
        with db.transaction(force_rollback=True):
            cur.execute("UPDATE mymedia.subtitle_job SET status=%s WHERE item_id=%s", (state, item))
            assert rescan() == ""
    with db.transaction(force_rollback=True):
        cur.execute("UPDATE mymedia.subtitle_job SET archive_identity=NULL WHERE item_id=%s", (item,))
        assert rescan() == task["language"]  # Ordinary imports still take effect.
    # A restart after persist_noclobber must restore the original reservation,
    # even if the current title changed between write and index publication.
    with db.transaction(force_rollback=True):
        cur.execute("UPDATE mymedia.catalog SET external_id='Q124' WHERE id=%s", (item,))
        cur.execute("UPDATE mymedia.subtitle_job SET status='queued',lease=NULL WHERE item_id=%s", (item,))
        assert stale() is None
        assert rescan() == ""
        restored = subtitle_task(cur.execute("EXECUTE batch_claim(false)").fetchone())
        assert restored["reserved_identity"] == guard and restored["digest"] == digest
        original_lease, lease = lease, restored["lease"]
        assert stale() == (digest,) and record(None) == 0 and record() == 0
        assert stage(restored, guard=guard) == "queued"
        fresh = subtitle_task(cur.execute("EXECUTE batch_claim(false)").fetchone())
        assert stage(fresh) == "running"  # The orphan's removal does not skip new discovery.
        lease = original_lease
    with db.transaction(force_rollback=True):
        cur.execute("UPDATE mymedia.subtitle_job SET status='queued',lease=NULL WHERE item_id=%s", (item,))
        restored = subtitle_task(cur.execute("EXECUTE batch_claim(false)").fetchone())
        original_lease, lease = lease, restored["lease"]
        assert restored["reserved_identity"] == guard and record(None) == 0 and record() == 1
        cur.execute("UPDATE mymedia.catalog SET external_id='Q124' WHERE id=%s", (item,))
        assert stale() is None  # An acknowledged file is no longer pending.
        cur.execute("UPDATE mymedia.subtitle_job SET status='queued',lease=NULL WHERE item_id=%s", (item,))
        committed = subtitle_task(cur.execute("EXECUTE batch_claim(false)").fetchone())
        assert committed["covered"] and committed["generated"]["digest"] == digest
        assert committed["generated"]["rejectedSources"] == rejected
        lease = original_lease
    for change in ["external_id='Q124'", "episode='2'", "year='2000'", "locked=ARRAY['title']",
                   """meta_verified_title=NULL""",
                   """meta_title='Other Film'"""]:
        with db.transaction(force_rollback=True):
            cur.execute(f"UPDATE mymedia.catalog SET {change} WHERE id=%s", (item,))
            assert reserve() == 0 and record() == 0 and stale() == (digest,)
            assert stage(task, guard=guard) == "queued"
            assert stage(task) is None
    assert record() == 1
    for name in ("snapshot", "reserve", "record", "stale", "scan"):
        cur.execute(f"DEALLOCATE archive_{name}")


def check_subtitle_batches(db, item, source):
    # Run the actual claim, progress and refusal statements under PostgreSQL's
    # lease and retry triggers. Roll back every change to the migration fixture.
    with db.transaction(force_rollback=True), psycopg.ClientCursor(db) as cur:
        lib, root, path, fp = cur.execute("""UPDATE mymedia.catalog SET
            fingerprint='1:2:100:4:5:6:7:0', probe_present=true,probe_subtitle_target='',probe_duration=20
            WHERE id=%s RETURNING library_id,root,path,fingerprint""", (item,)).fetchone()
        cur.execute("UPDATE mymedia.library SET retired=false,roots=ARRAY[%s] WHERE id=%s", (root, lib))
        cur.execute("UPDATE mymedia.work_limit SET retries=0,delay=5 WHERE kind='subtitle'")
        cur.execute("""UPDATE mymedia.subtitle_job SET status='queued',auto_fill=true,
            version=%s,digest=NULL WHERE item_id=%s""", (fp, item))
        for name, types in [("claim", "bool"), ("retry", "text"), ("defer", "text,text,bool,text,text,bool"),
                            ("finish", "text,text,text,bool,text,text"),
                            ("stage", "text,text,float8,text,text,text,text,bool,bool,bool,bool,bool,text,text,text")]:
            cur.execute(f"PREPARE batch_{name}({types}) AS " + render_statement((source / (name + ".sql")).read_text()))

        def claim():
            row = cur.execute("EXECUTE batch_claim(false)").fetchone()
            return subtitle_task(row) if row else None

        def defer(t, busy=False):
            return cur.execute("""EXECUTE batch_defer(%s,'等待备用字幕',%s,%s,%s,%s)""",
                               (t["lease"], busy, t["path"], t["root"], t["private"])).rowcount

        def stage(t, enabled=True, valid=True, guard=None):
            row = cur.execute("""EXECUTE batch_stage(%s,'翻译',1,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s)""",
                              (t["lease"], fp, t["language"], path, root, t["auto_fill"],
                               t["review"], t["private"], enabled, valid, t["item_id"], t["timing_source"], guard)).fetchone()
            return row[0] if row else None

        with db.transaction(force_rollback=True):
            digest = "b" * 64
            cur.execute("""UPDATE mymedia.catalog SET probe_present=true,probe_subtitle_target='en-US',probe_duration=20
                WHERE id=%s""", (item,))
            cur.execute("UPDATE mymedia.subtitle_job SET timing_source=%s WHERE item_id=%s", (digest, item))
            with db.transaction(force_rollback=True):
                cur.execute("UPDATE mymedia.catalog SET provider='av' WHERE id=%s", (item,))
                denied = claim()
                assert denied["private"] and not denied["path"] and denied["timing_source"] is None
            task = claim()
            assert task["covered"] and task["timing_source"] == digest and stage(task) == "running"
            with db.transaction(force_rollback=True):
                assert defer(task) == 1 and defer(task) == 0 and claim() is None
                assert cur.execute("""SELECT timing_source,lease,retry_at=now()+interval '15 minutes'
                    FROM mymedia.subtitle_job WHERE item_id=%s""", (item,)).fetchone() == (digest, None, True)
            with db.transaction(force_rollback=True):
                assert stage(dict(task, timing_source="c" * 64)) == "queued"
            with db.transaction(force_rollback=True):
                cur.execute("UPDATE mymedia.library SET language='zh-CN',dirty_at=NULL WHERE id=%s", (lib,))
                assert stage(task) == "queued"
                changed = claim()
                assert changed["review"] and changed["timing_source"] is None
            cur.execute("""UPDATE mymedia.catalog SET probe_present=true,probe_subtitle_target='',probe_duration=20
                WHERE id=%s""", (item,))
            with db.transaction(force_rollback=True):
                assert stage(task) == "queued" and claim()["timing_source"] is None
            cur.execute("EXECUTE batch_finish(%s,'failed','source gone',false,%s,%s)",
                        (task["lease"], path, str(item)))
            assert cur.execute("SELECT status,timing_source FROM mymedia.subtitle_job WHERE item_id=%s",
                               (item,)).fetchone() == ("queued", None)

        task = claim()
        assert stage(task) == "running"
        with db.transaction(force_rollback=True):
            check_archive_identity(db, cur, source, task, stage)
        for update, expected in [
            ("UPDATE mymedia.catalog SET fingerprint='1:2:100:4:5:6:8:0' WHERE id=%s", "cancelled"),
            ("""UPDATE mymedia.catalog SET probe_present=true,probe_caption_review='hard' WHERE id=%s""", "cancelled"),
            ("""UPDATE mymedia.catalog SET probe_present=true,probe_subtitle_target='en-US' WHERE id=%s""", "done"),
            ("UPDATE mymedia.catalog SET provider='av' WHERE id=%s", "paused"),
            ("UPDATE mymedia.subtitle_job SET status='paused' WHERE item_id=%s", None),
            ("UPDATE mymedia.subtitle_job SET lease=gen_random_uuid() WHERE item_id=%s", None),
        ]:
            with db.transaction(force_rollback=True):
                cur.execute(update, (item,))
                assert defer(task) == 0
                assert stage(task) == expected
                assert stage(task) is None  # The revoked lease cannot start another batch.
        for enabled, valid, expected in [(False, True, "paused"), (True, False, "cancelled")]:
            with db.transaction(force_rollback=True):
                assert stage(task, enabled, valid) == expected

        # The transport fallback never adds retries on top of a configured policy.
        with db.transaction(force_rollback=True):
            cur.execute("UPDATE mymedia.work_limit SET retries=1 WHERE kind='subtitle'")
            assert cur.execute("EXECUTE batch_retry(%s)", (task["lease"],)).rowcount == 0
            assert defer(task) == 0
            cur.execute("UPDATE mymedia.subtitle_job SET status='failed',lease=NULL WHERE item_id=%s", (item,))
            assert cur.execute("SELECT status,failures FROM mymedia.subtitle_job WHERE item_id=%s",
                               (item,)).fetchone() == ("queued", 1)
        for failure in (1, 2):
            assert cur.execute("EXECUTE batch_retry(%s)", (task["lease"],)).rowcount == 1
            assert cur.execute("""SELECT status,failures,retry_at=now()+interval '5 seconds'
                FROM mymedia.subtitle_job WHERE item_id=%s""", (item,)).fetchone() == ("queued", failure, True)
            assert claim() is None
            cur.execute("UPDATE mymedia.subtitle_job SET retry_at=now() WHERE item_id=%s", (item,))
            task = claim()
            assert stage(task) == "running"
        assert cur.execute("EXECUTE batch_retry(%s)", (task["lease"],)).rowcount == 0
        with db.transaction(force_rollback=True):
            pending = task
            for minutes in (15, 30, 60, 120, 240, 360, 360):
                assert defer(pending, busy=True) == 1 and claim() is None
                row = cur.execute("""SELECT status,lease,extract(epoch from retry_at-now())::int
                    FROM mymedia.subtitle_job WHERE item_id=%s""", (item,)).fetchone()
                assert row == ("queued", None, 60 * minutes), row
                cur.execute("UPDATE mymedia.subtitle_job SET retry_at=now() WHERE item_id=%s", (item,))
                pending = claim()
                assert pending["lease"] != task["lease"] and stage(pending) == "running"
        cur.execute("UPDATE mymedia.library SET language='ja',dirty_at=NULL WHERE id=%s", (lib,))
        assert stage(task) == "queued"
        replacement = claim()
        assert replacement["language"] == "ja" and stage(task) is None
        assert stage(replacement) == "running"
        assert cur.execute("SELECT failures,attempt FROM mymedia.subtitle_job WHERE item_id=%s",
                           (item,)).fetchone() == (0, 1)
        cur.execute("UPDATE mymedia.subtitle_job SET auto_fill=false WHERE item_id=%s", (item,))
        assert cur.execute("EXECUTE batch_retry(%s)", (replacement["lease"],)).rowcount == 0
        assert defer(replacement) == 0
        for name in ("claim", "retry", "defer", "stage", "finish"):
            cur.execute(f"DEALLOCATE batch_{name}")


def migration_status(node):
    # Health is live while the startup worker holds the migration lock.
    deadline = time.monotonic() + 10
    status = node("GetStatus")
    while status["database"] == "busy" and time.monotonic() < deadline:
        time.sleep(0.05)
        status = node("GetStatus")
    return status


def check_v42_layouts(db, root, migrations):
    # Two development builds recorded v42 with different tables. Start the real
    # migrator on each layout so neither can skip a step or replay a CREATE.
    scripts = upgrade_scripts(migrations)
    for progress in (False, True):
        with db.transaction():
            db.execute((migrations / "0038_initial.sql").read_text())
            for sql in scripts[38:41]:
                db.execute(sql)
            db.execute(scripts[43] if progress else scripts[41])
            db.execute("INSERT INTO mymedia.settings(server_name,cache_gib) VALUES('Original',5)")
            db.execute("UPDATE mymedia.schema_version SET version=42")
            db.execute("INSERT INTO mymedia.upgrade_log(previous,target,build) VALUES(41,42,'preview')")
            if progress:
                item = db.execute("""WITH l AS (
                    INSERT INTO mymedia.library(name,kind,language,roots,retired)
                    VALUES('Archive','music','zh-CN','{}',true) RETURNING id
                ) INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,series,season,
                    episode,year,technical,problem,provider)
                    SELECT id,'/disc','/disc/a.flac','stamp','Disc','','','','','','local' FROM l
                    RETURNING id""").fetchone()[0]
                db.execute("""INSERT INTO mymedia.local_media_progress
                    (item_id,version,unit_index,position_ms,fraction) VALUES(%s,7,0,9800,0)""", (item,))
                db.execute("ALTER TABLE mymedia.acquisition_revision ADD COLUMN mapped boolean")
        if progress:
            # The late switch failure must roll back v43 and preserve the cursor.
            with server(root, 44) as broken:
                assert migration_status(broken)["database"] == "incompatible"
            assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (42,)
            assert db.execute("SELECT to_regclass('mymedia.novel_chapter')").fetchone() == (None,)
            db.execute("ALTER TABLE mymedia.acquisition_revision DROP COLUMN mapped")
        with server(root, 45 if progress else 46) as upgraded:
            status = migration_status(upgraded)
            assert status.get("initialized"), status
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (SCHEMA,)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id").fetchall() == [
            (i, i + 1) for i in range(41, SCHEMA)]
        assert not db.execute("SELECT FROM mymedia.novel_chapter").fetchall()
        assert not db.execute("SELECT FROM mymedia.acquisition_switch").fetchall()
        assert not db.execute("SELECT FROM mymedia.play_session WHERE superseded").fetchall()
        assert not db.execute("SELECT FROM mymedia.acquisition_revision WHERE mapped").fetchall()
        rows = db.execute("SELECT item_id,version,position_ms FROM mymedia.local_media_progress").fetchall()
        assert rows == ([(item, 7, 9800)] if progress else [])
        db.execute("DROP SCHEMA mymedia CASCADE")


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
    migrations = Path(__file__).resolve().parents[1] / "server/migrations"
    check_structured_upgrade(db, migrations)
    db.execute(V1.read_text())
    db.execute("INSERT INTO mymedia.settings(server_name,cache_gib) VALUES('Original',5)")
    db.execute("INSERT INTO mymedia.upgrade_log(previous,target,build) VALUES(0,1,'baseline')")
    db.execute("INSERT INTO mymedia.favorite(kind,identity,name) VALUES('person','alex','Alex')")
    # Preserve the original locale and receipt of a pre-upgrade subtitle job.
    # A retired fixture library keeps unrelated workers out of this migration.
    legacy = db.execute("""WITH l AS (
        INSERT INTO mymedia.library(name,kind,language,roots,retired)
        VALUES('Archived','movie','en-US','{}',true) RETURNING id
    ) INSERT INTO mymedia.catalog(library_id,root,path,fingerprint,series,season,
        episode,year,technical,problem,provider)
        SELECT id,%s,%s,'legacy','Archived','','','','','','local' FROM l
        RETURNING id""", (str(a), str(a / "archive.mkv"))).fetchone()[0]
    db.execute("""INSERT INTO mymedia.subtitle_job(item_id,version,status,digest)
        VALUES(%s,'legacy','done','receipt')""", (legacy,))
    db.execute("CREATE TABLE mymedia.favorite_clock(test int)")
    with server(root, 41) as broken:
        assert migration_status(broken)["database"] == "incompatible"
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (1,)
        assert db.execute("SELECT count(*) FROM mymedia.upgrade_log").fetchone() == (1,)
    db.execute("DROP TABLE mymedia.favorite_clock")
    with server(root, 42) as first, server(root, 43) as second:
        for node in [first, second]:
            status = migration_status(node)
            assert status.get("initialized"), status
        assert db.execute("SELECT server_name FROM mymedia.settings").fetchone() == ("Original",)
        assert db.execute("SELECT identity FROM mymedia.favorite_clock").fetchall() == [("alex",)]
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id").fetchall() == [(i, i + 1) for i in range(SCHEMA)]
    assert db.execute("""SELECT version,status,digest,language,timing_source,archive_identity,(SELECT reason FROM mymedia.reserved_rejection WHERE item_id=%s) FROM mymedia.subtitle_job
        WHERE item_id=%s""", (legacy,legacy)).fetchone() == ("legacy", "done", "receipt", "en-US", None, None, None)
    check_sidecar_inventory(db, legacy, (migrations.parent / "app/src/ingestion/scanner/sidecars.sql").read_text())
    check_policy_functions_removed(db)
    check_subtitle_ownership(db, legacy, (migrations.parent / "app/src/ingestion/scanner/subtitles.sql").read_text())
    check_subtitle_batches(db, legacy, migrations.parent / "app/src/subtitles")
    for info, language, automatic, resume, expected in [
        ({"chinese": "yes"}, "zh-CN", True, False, False),
        ({"chinese": "yes"}, "en-US", True, False, True),
        ({"sidecar": "unknown", "subtitleTarget": ""}, "zh-CN", True, False, True),
        ({"sidecar": "yes", "subtitleTarget": "en-US"}, "en-US", True, False, False),
        ({"subtitleTarget": "en-US"}, "en-US", True, True, True),
        ({"captionReview": "hard"}, "zh-CN", True, False, False),
        ({"captionReview": "autoHard"}, "ja", True, False, True),
        ({"captionReview": "missing"}, "en-US", False, False, True),
    ]:
        statement = render_statement("""SELECT {{needed|probe|locale|automatic|false|resume}}
            FROM (VALUES (TRUE,%s::text,%s::text,%s::text,%s::text,%s::text,%s::bool,%s::bool))
              AS args(probe_present,probe_chinese,probe_sidecar,probe_subtitle_target,probe_caption_review,
                      locale,automatic,resume)""")
        assert db.execute(statement, (info.get("chinese"), info.get("sidecar"), info.get("subtitleTarget"),
                                      info.get("captionReview"), language, automatic, resume)).fetchone() == (expected,)
    assert db.execute("SELECT playback_cache_mib FROM mymedia.settings").fetchone() == (1024,)
    migration = upgrade_scripts(migrations)[18]
    for mode, budget in [("memory", 256), ("disk", 128), ("hybrid", 128)]:
        db.execute("UPDATE mymedia.settings SET playback_cache_mode=%s, playback_cache_mib=%s",
                   (mode, budget))
        db.execute(migration)
        assert db.execute("SELECT playback_cache_mib FROM mymedia.settings").fetchone() == (budget,)
    db.execute("DROP SCHEMA mymedia CASCADE")
    check_v42_layouts(db, root, migrations)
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
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (SCHEMA,)
        check_schema(db)
        check_policy_functions_removed(db)
        assert db.execute("SELECT previous,target FROM mymedia.upgrade_log ORDER BY id").fetchall() == [(0, 38)] + [(i, i + 1) for i in range(38, SCHEMA)]
        assert db.execute("""SELECT count(*) FROM pg_indexes WHERE schemaname='mymedia'
            AND indexname IN ('catalog_air_day','catalog_home_work','catalog_work_added',
                              'catalog_subscription_identity')""").fetchone() == (4,)
        # Committed changes wake other connections. Aborted updates must not wake workers.
        with psycopg.connect(url, autocommit=True) as listener:
            listener.execute("LISTEN mymedia_workers")
            with db.transaction(force_rollback=True):
                db.execute("UPDATE mymedia.library SET roots=roots")
            # Other workers can publish unrelated topics on the same channel.
            assert not any(n.payload == "library" for n in listener.notifies(timeout=0.1))
            with db.transaction():
                db.execute("UPDATE mymedia.library SET roots=roots")
                db.execute("UPDATE mymedia.library SET watch=watch")
            assert sum(n.payload == "library" for n in listener.notifies(timeout=1)) == 1
        for version in (0, *range(SCHEMA + 1, SCHEMA + 3), 99):
            db.execute("UPDATE mymedia.schema_version SET version=%s", (version,))
            assert first("GetStatus")["database"] == "incompatible"
            first("Configure", config, 400)
            first("ListLibraries", {}, 400)
            assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (version,)
        db.execute("UPDATE mymedia.schema_version SET version=%s", (SCHEMA,))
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
        db.execute("""UPDATE mymedia.library SET watch=false,dirty_at=NULL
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
        db.execute("""UPDATE mymedia.library SET watch=false,dirty_at=NULL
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
               probe_sidecar='zh' WHERE id=%s""",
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
            """SELECT missing_since,held,removed,probe_sidecar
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
