"""All destructive requests here target generated data inside one temporary directory."""

import json
import os
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from http.client import RemoteDisconnected
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener, urlopen

import psycopg
from harness import choose, collect_coverage, server, url, wait_for, wait_for_idle_library
from protobuf_wire import text
from subscription_timing import movie


def check_remote_preview(db, root):
    """Recompute a pure preview only for an outage. Refuse an unsafe successful reply."""
    calls = []

    class Organizer(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            assert self.path == "/mymedia.organizer.v1.OrganizerService/Destinations"
            body = self.rfile.read(int(self.headers["Content-Length"]))
            assert str(root).encode() not in body
            calls.append(self.path)
            if len(calls) == 1:
                self.send_error(503)
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/proto")
            self.end_headers()
            self.wfile.write(text(1, "../unsafe"))

    folder = root / "media" / "preview"
    folder.mkdir()
    original = folder / "Example.mkv"
    movie(original)
    with ThreadingHTTPServer(("127.0.0.1", 0), Organizer) as site:
        Thread(target=site.serve_forever, daemon=True).start()
        with server(root, 1, MYMEDIA_AUTO_ORGANIZE="0", MYMEDIA_AUTO_IMPORT="0",
                    MYMEDIA_ORGANIZER_URL=f"http://127.0.0.1:{site.server_port}") as api:
            lib = api("CreateLibrary", dict(name="Preview", kind="movie", roots=[str(folder)],
                                            language="zh-CN", provider="local"))["id"]
            wait_for(api, "completed")
            wait_for_idle_library(db, lib)
            api("UpdateLibrary", dict(id=lib, naming="Movies/{title}{clean}", cron="", idleOnly=False))
            wait_for_idle_library(db, lib)
            item, rev = db.execute(
                "SELECT id::text,revision FROM mymedia.catalog_item WHERE library_id=%s", (lib,)
            ).fetchone()
            body = dict(action="move", scope="version", root=0, items=[dict(id=item, revision=rev)])
            req = Request(api.base + "/manage/files/" + lib, json.dumps(body).encode(),
                          {"Content-Type": "application/json"})
            with urlopen(req, timeout=5) as reply:
                [entry] = json.load(reply)["files"]
                assert Path(entry["target"]) == folder / "Movies" / original.name, entry
            try:
                with urlopen(req, timeout=5):
                    raise AssertionError("unsafe organizer path accepted")
            except HTTPError as error:
                assert error.code == 502, (error.code, error.read())
            assert len(calls) == 2 and original.is_file() and not (folder / "Movies").exists()
        site.shutdown()
    print("Outage recovered locally, unsafe path rejected, preview left the movie unchanged")



with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError("Expected empty disposable mymedia_test database")
    root = Path(tmp).resolve()
    area = root / "media" / "films"
    area.mkdir(parents=True)
    with server(root, 1) as api:
        api("Configure", dict(apply=True, serverName="文件操作", cacheGib=1))

        dashboard_url = api.base + "/manage/background"

        def set_limit(slots, revision, cooldown=0, expected=200):
            data = dict(kind="file", slots=slots, revision=revision, cooldown=cooldown)
            try:
                req = Request(dashboard_url, json.dumps(data).encode(), {"Content-Type":"application/json"})
                result = json.load(urlopen(req))
                assert expected == 200
                assert dict(data, revision=revision + 1) in result["limits"]
            except HTTPError as error:
                assert error.code == expected

        # A system proxy can replace a deliberate local disconnect with an
        # HTTP error page, hiding the actual crash from the test client.
        local = build_opener(ProxyHandler({}))

        def call(body, suffix="", expected=200):
            req = Request(
                endpoint + suffix,
                json.dumps(body).encode(),
                {"Content-Type": "application/json"},
            )
            try:
                result = json.load(local.open(req, timeout=10))
                assert expected == 200
                return result
            except HTTPError as exc:
                assert exc.code == expected, (exc, exc.read())

        def run(plan, expected=200):
            confirm = "确认永久删除" if plan["action"] == "delete" else "确认执行"
            return call(
                dict(token=plan["token"], confirm=confirm), "/execute", expected
            )

        def wait_for_reconciliation(library):
            # Even a stopped operation schedules a scan. Execution deliberately
            # rejects previews while that scan owns the library.
            # Reconciliation can schedule a 35-second grace period before the next tick.
            for _ in range(600):
                if db.execute(
                    """SELECT dirty_at IS NULL AND NOT EXISTS (
                           SELECT FROM mymedia.scan WHERE library_id=l.id
                           AND status IN ('queued','running'))
                       FROM mymedia.library l WHERE id=%s""", (library,),
                ).fetchone()[0]:
                    return
                time.sleep(0.1)
            raise AssertionError(f"Library {library} did not finish reconciliation")

        # An in-place rename uses only the filename part of each library's
        # template. Each media file and companion keeps its own parent.
        rename_roots = [area / "rename-a", area / "rename-b"]
        original_paths = {}
        expected_paths = {}
        for index, parent in enumerate(rename_roots):
            folder = parent / "incoming"
            folder.mkdir(parents=True)
            (folder / "Subs").mkdir()
            for relative in ("Before.mp4", "Before.nfo", "Subs/Before.zh.srt"):
                path = folder / relative
                original_paths[path] = f"content-{index}-{relative}".encode()
                path.write_bytes(original_paths[path])
                expected_paths[path] = path.with_name(path.name.replace("Before", "New (2024)"))
        rename_lib = api("CreateLibrary", dict(name="模板改名", roots=list(map(str,rename_roots)),
                        kind="movie", provider="local", language="zh-CN"))["id"]
        endpoint = api.base + "/manage/files/" + rename_lib
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=rename_lib))["id"])
        wait_for_idle_library(db, rename_lib)
        db.execute("UPDATE mymedia.library SET watch=false WHERE id=%s", (rename_lib,))
        db.execute("UPDATE mymedia.catalog SET meta_title='New',year='2024' WHERE library_id=%s", (rename_lib,))
        def template(pattern):
            api("UpdateLibrary", dict(id=rename_lib, naming=pattern, cron="", idleOnly=False))
        template("Tools/{title} ({year}){clean}")
        items = [dict(id=i, revision=r) for i, r in db.execute(
            "SELECT id::text,revision FROM mymedia.catalog WHERE library_id=%s", (rename_lib,))]
        assert len(items) == 2
        intent = dict(action="move", scope="rename", items=items)
        call(dict(intent, action="delete"), expected=400)
        call(dict(intent, root=1), expected=400)
        plan = call(intent)
        assert {Path(f["path"]):Path(f["target"]) for f in plan["files"]} == expected_paths, plan
        assert all(p.read_bytes()==data for p,data in original_paths.items())
        template("{title}.{year}{clean}")
        run(plan,400)
        wait_for_reconciliation(rename_lib)
        template("Tools/{title} ({year}){clean}")
        occupied = next(iter(expected_paths.values()))
        occupied.write_bytes(b"existing")
        call(intent,expected=400)
        assert occupied.read_bytes()==b"existing"
        occupied.unlink()
        plan = call(intent)
        assert run(plan)["completed"] == 6
        assert all(not p.exists() and expected_paths[p].read_bytes()==data for p,data in original_paths.items())
        wait_for_reconciliation(rename_lib)
        assert run(call({}, "/undo/" + plan["token"]))["completed"] == 6
        assert all(p.read_bytes()==data and not expected_paths[p].exists() for p,data in original_paths.items())
        print("Per-library rename, template recheck, conflict protection and undo OK", flush=True)

        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright
            wait_for_reconciliation(rename_lib)
            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome",headless=True)
                page = browser.new_page(viewport={"width":1440,"height":1000})
                page.set_default_timeout(10000)
                page.goto(api.base+f"/catalog?library={rename_lib}&files=1")
                boxes = page.locator("[data-item-id] input[type=checkbox]")
                for index in (0,1):
                    boxes.nth(index).check()
                page.get_by_role("button",name="文件操作",exact=True).click()
                drawer = page.get_by_role("dialog",name="文件操作")
                choose(drawer.get_by_role("combobox",name="操作方式"),"rename")
                drawer.get_by_role("button",name="预览实际改名").click()
                execute = drawer.get_by_role("button",name="执行改名")
                execute.wait_for()
                assert execute.is_disabled()
                for path in expected_paths.values():
                    drawer.get_by_text(str(path),exact=False).first.wait_for()
                drawer.get_by_label("请输入“确认执行”").fill("确认执行")
                execute.click()
                drawer.get_by_text("已处理 6 个文件",exact=False).wait_for()
                assert all(p.read_bytes()==original_paths[path] for path,p in expected_paths.items())
                browser.close()
            print("Web template preview and rename OK",flush=True)
        # Work identity follows the catalog even when names disagree. Version
        # selections must also honor manual overrides on unselected siblings.
        scope_root = area / "scopes"
        fixtures = [scope_root / name for name in (
            "Show [tmdbid=111]/Blue.S01E01.mp4",
            "Show [tmdbid=222]/Blue.S01E02.mp4",
            "Other [TMDBID=111]/Other.S01E03.mp4",
            "Video.S01E01.720p.mp4", "Video.S01E01.1080p.mp4", "Different.S01E01.mp4",
        )]
        for path in fixtures:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(path.name.encode())
        scope_lib = api("CreateLibrary", dict(name="范围", roots=[str(scope_root)], kind="series",
                                             provider="local", language="zh-CN"))["id"]
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=scope_lib))["id"])
        wait_for_idle_library(db, scope_lib)
        db.execute("""UPDATE mymedia.catalog SET year='2024', series=CASE
                      WHEN path=%s THEN 'Other' ELSE 'Blue' END WHERE library_id=%s""",
                   (str(fixtures[2]), scope_lib))
        endpoint = api.base + "/manage/files/" + scope_lib

        def selected_file(index):
            key, rev = db.execute("SELECT id::text,revision FROM mymedia.catalog WHERE library_id=%s AND path=%s",
                                  (scope_lib, str(fixtures[index]))).fetchone()
            return dict(id=key, revision=rev)

        def deletion(scope, index, expected):
            preview = call(dict(action="delete", scope=scope, items=[selected_file(index)]))
            assert sorted(f["path"] for f in preview["files"]) == sorted(str(fixtures[i]) for i in expected), preview
            return preview

        def regroup(action, indices):
            rows = [selected_file(i) for i in indices]
            body = dict(action=action, items=[dict(id=r["id"], revision=str(r["revision"])) for r in rows])
            req = Request(api.base + "/manage/versions/" + scope_lib, json.dumps(body).encode(),
                          {"Content-Type": "application/json"})
            assert json.load(local.open(req, timeout=10))["affected"] == len(rows)

        # A TMDB group must agree with the detail group in both directions.
        # 2 shares a TMDB ID with 0 but has another name. 1 only shares the name.
        for indices in ([2], [1], [0, 1, 2]):
            call(dict(action="delete", scope="work",
                      items=[selected_file(i) for i in indices]), expected=400)
        deletion("version", 0, [0])
        db.execute("UPDATE mymedia.catalog SET series='Other' WHERE path=%s", (str(fixtures[0]),))
        aligned = deletion("work", 2, [0, 2])
        # Change only the unselected sibling so the anchor revision still matches.
        db.execute("UPDATE mymedia.catalog SET series='Blue' WHERE path=%s", (str(fixtures[0]),))
        run(aligned, 400)
        stopped = db.execute("SELECT status, message FROM mymedia.file_plan WHERE id=%s",
                             (aligned["token"],)).fetchone()
        assert stopped[0] == "stopped" and "范围不一致" in stopped[1], stopped
        assert all(path.read_bytes() == path.name.encode() for path in fixtures)
        wait_for_reconciliation(scope_lib)
        old_plan = deletion("episode", 4, [3, 4])
        regroup("split", [3])
        run(old_plan, 400)
        assert all(path.read_bytes() == path.name.encode() for path in fixtures)
        wait_for_reconciliation(scope_lib)
        deletion("episode", 3, [3])
        regroup("merge", [4, 5])
        deletion("version", 4, [4])
        merged = deletion("episode", 4, [4, 5])
        assert run(merged) == dict(completed=2, verifiedDelete=merged["token"])
        assert all(not path.exists() for path in fixtures[4:])
        assert all(path.read_bytes() == path.name.encode() for path in fixtures[:4])
        # A watcher can republish the same name after unlink but before the
        # operation receipt. Never announce success or unlink the replacement.
        wait_for_reconciliation(scope_lib)
        replacement = fixtures[3]
        replaced = deletion("version", 3, [3])
        db.execute("""
            CREATE FUNCTION mymedia.pause_delete() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN
                PERFORM pg_advisory_xact_lock(918254);
                RETURN NEW;
            END $$;
            CREATE TRIGGER pause_delete BEFORE UPDATE OF completed_count ON mymedia.file_plan
            FOR EACH ROW EXECUTE FUNCTION mymedia.pause_delete()
        """)
        with ThreadPoolExecutor(1) as worker:
            db.execute("SELECT pg_advisory_lock(918254)")
            try:
                receipt = worker.submit(run, replaced, 400)
                for _ in range(200):
                    if not replacement.exists():
                        break
                    if receipt.done():
                        raise AssertionError(receipt.result())
                    time.sleep(.025)
                assert not replacement.exists()
                with replacement.open("xb") as recreated:
                    recreated.write(b"new arrival")
            finally:
                db.execute("SELECT pg_advisory_unlock(918254)")
            receipt.result(timeout=10)
        db.execute("DROP TRIGGER pause_delete ON mymedia.file_plan; DROP FUNCTION mymedia.pause_delete()")
        assert replacement.read_bytes() == b"new arrival"
        history = json.load(local.open(endpoint, timeout=5))
        stopped = next(job for job in history if job["id"] == replaced["token"])
        assert stopped["status"] == "stopped" and "原路径" in stopped["message"], stopped
        print("Work and manual version scopes OK", flush=True)

        for action in ("copy", "move", "link", "delete"):
            folder = area / action
            folder.mkdir()
            src = folder / "Blue.S01E01.1080p.mp4"
            src.write_bytes(b"test")
            note = src.with_suffix(".nfo")
            note.write_text("details")
            sub = src.with_suffix(".zh.srt")
            sub.write_text("subtitle")
            unrelated = src.with_suffix(".other.title.srt")
            unrelated.write_text("unrelated")
            other = folder / "Blue.S01E02.mp4"
            other.touch()
            symlink = src.with_suffix(".en.srt")
            symlink.symlink_to(other)
            lib = api(
                "CreateLibrary",
                dict(name=action, roots=[str(folder)], kind="series", provider="local", language="zh-CN"),
            )["id"]
            wait_for(
                api, "completed", api("ManageTask", dict(action="scan", id=lib))["id"]
            )
            # Test deliberate file operations without watcher events from fixture edits.
            db.execute("""UPDATE mymedia.library SET naming='{title}',watch=false WHERE id=%s""", (lib,))
            endpoint = api.base + "/manage/files/" + lib
            entries = api("Catalog", dict(libraryId=lib))["items"]
            item = next(i for i in entries if i["path"] == str(src))
            selection = [dict(id=item["id"], revision=int(item["revision"]))]
            intent = dict(action=action, scope="version", items=selection)
            call(dict(intent, items=[]), expected=400)
            call(dict(intent, scope="invalid"), expected=400)
            call(dict(intent, items=[dict(selection[0], revision=-5)]), expected=400)
            if action == "move":
                db.execute(
                    "INSERT INTO mymedia.resume(watch_key,item_id,started,position) SELECT mymedia.watch_key(library_id,path),id,now(),42 FROM mymedia.catalog WHERE id=%s",
                    (item["id"],),
                )
            if action == "copy":
                call(dict(intent, root=999), expected=400)
                dry = call(intent)
                db.execute("UPDATE mymedia.library SET unavailable=roots WHERE id=%s", (lib,))
                try:
                    call(intent, expected=400)
                    run(dry, expected=400)
                    assert src.exists() and not Path(dry["files"][0]["target"]).exists()
                    assert db.execute("SELECT status FROM mymedia.file_plan WHERE id=%s", (dry["token"],)).fetchone()[0] == "preview"
                finally:
                    db.execute("UPDATE mymedia.library SET unavailable='{}' WHERE id=%s", (lib,))
                # Replace the destination directory with a link outside media.
                target_dir = (
                    Path(dry["files"][0]["target"]).relative_to(folder).parts[0]
                )
                escaped = root / "outside"
                escaped.mkdir()
                trap = folder / target_dir
                trap.symlink_to(escaped, target_is_directory=True)
                run(dry, 400)
                assert not list(escaped.iterdir()) and src.read_bytes() == b"test"
                trap.unlink()
                # A different real directory at the same path must also fail.
                trap.mkdir()
                changed_dir = call(intent)
                trap.rename(folder / "previous")
                trap.mkdir()
                run(changed_dir, 400)
                assert src.read_bytes() == b"test" and not list(trap.iterdir())
                trap.rmdir()
                malformed = src.parent / "Subs"
                malformed.mkdir()
                track = malformed / (src.stem + ".en.ass")
                track.write_text("en")
                assert str(track) in {f["path"] for f in call(intent)["files"]}
                track.unlink()
                pair = [track.with_suffix(ext) for ext in [".idx",".SUB"]]
                pair[0].write_bytes(b"# VobSub index file")
                assert str(pair[0]) not in {f["path"] for f in call(intent)["files"]}
                pair[1].write_bytes(b"VobSub data")
                graphics = pair + [src.with_suffix(".zh.sup"), src.with_suffix(".ja.mks")]
                for extra in graphics[2:]:
                    extra.write_bytes(b"bitmap")
                assert set(map(str,graphics)) <= {f["path"] for f in call(intent)["files"]}
                for extra in graphics:
                    extra.unlink()
            # A language suffix can itself be part of another video's name.
            longer = src.with_suffix(".zh.mkv")
            longer.touch()
            assert str(sub) not in {f["path"] for f in call(intent)["files"]}
            longer.unlink()
            shared = src.with_suffix(".mkv")
            shared.touch()
            assert len(call(intent)["files"]) == 1
            shared.unlink()
            if action == "copy":
                # A second name for the same attachment must not cause a
                # predictable mid-operation failure after the first mutation.
                sub.unlink()
                sub.hardlink_to(note)
                assert len(call(intent)["files"]) == 3
                for mutation in ("delete", "move", "link"):
                    call(dict(intent, action=mutation), expected=400)
                assert sub.samefile(note) and src.is_file()
                sub.unlink()
                sub.write_text("subtitle")
            plan = call(intent)
            assert {i["path"] for i in plan["files"]} == set(map(str, (src, note, sub)))
            assert plan["bytes"] == 19
            call(dict(token=plan["token"], confirm="wrong"), "/execute", 400)
            if action == "delete":
                assert len(call(dict(intent, scope="work"))["files"]) == 4
                assert len(call(dict(intent, scope="episode"))["files"]) == 3
                expired = call(intent)
                db.execute(
                    "UPDATE mymedia.file_plan SET created=now()-interval '11 minutes' WHERE id=%s",
                    (expired["token"],),
                )
                run(expired, 400)
                blocked = call(intent)
                stage = folder / (".mymedia-" + blocked["token"])
                stage.symlink_to(root, target_is_directory=True)
                run(blocked, 400)
                assert stage.is_symlink() and not (root / "original").exists()
                stage.unlink()
                run(blocked, 400)
                assert note.read_text() == "details" and sub.read_text() == "subtitle"
                note.write_text("new")
                run(plan, 400)
                assert src.is_file() and sub.is_file()
                plan = call(intent)
            if action == "copy":
                set_limit(2, 0, expected=400)
                set_limit(0, 0)
                set_limit(1, 0, expected=400)
                run(plan, 400)
                assert src.is_file()
                set_limit(1, 1)
            wait_for_reconciliation(lib)
            assert run(plan)["completed"] == 3
            assert not list(folder.rglob(".mymedia-" + plan["token"]))
            if action == "copy":
                set_limit(1, 2, cooldown=60)
                assert not db.execute("SELECT mymedia.work_ready('file')").fetchone()[0]
                set_limit(1, 3)
                assert db.execute("SELECT mymedia.work_ready('file')").fetchone()[0]
            dashboard = json.load(urlopen(api.base + "/manage/background"))
            assert dashboard["recent"][0]["kind"] == "file"
            assert dashboard["recent"][0]["status"] == "done"
            run(plan, 400)
            history = json.load(urlopen(endpoint))
            assert history[0]["status"] == "done" and history[0]["count"] == 3
            assert (
                unrelated.read_text() == "unrelated"
                and other.is_file()
                and symlink.is_symlink()
            )
            if action == "delete":
                assert not src.exists() and not sub.exists() and not note.exists()
                call({}, "/undo/" + plan["token"], 400)
            else:
                target = Path(next(f["target"] for f in plan["files"] if f["item"]))
                assert target.is_relative_to(folder) and target.read_bytes() == b"test"
                assert src.exists() == (action != "move")
                if action == "move":
                    moved = next(
                        i
                        for i in api("Catalog", dict(libraryId=lib))["items"]
                        if i["id"] == item["id"]
                    )
                    assert moved["path"] == str(target)
                    assert db.execute(
                        "SELECT position FROM mymedia.resume r JOIN mymedia.catalog c ON c.id=r.item_id AND r.watch_key=mymedia.watch_key(c.library_id,c.path) WHERE c.id=%s",
                        (item["id"],),
                    ).fetchone() == (42,)
                if action == "link":
                    assert target.samefile(src)
                if action == "copy":
                    assert not target.samefile(src)
                    call(intent, expected=400)
                wait_for_reconciliation(lib)
                if action == "move":
                    # Existing successful moves must remain reversible across
                    # an upgrade. Only the fresh preview may bind a directory.
                    modern = call({}, "/undo/" + plan["token"])
                    assert all(f["destination_dir"] for f in modern["files"])
                    db.execute(
                        """UPDATE mymedia.plan_receipt
                        SET destination_path=NULL,destination_device=NULL,destination_inode=NULL
                        WHERE plan_id=%s""",
                        (plan["token"],),
                    )
                undo = call({}, "/undo/" + plan["token"])
                assert run(undo)["completed"] == 3
                assert (
                    not target.exists()
                    and src.read_bytes() == b"test"
                    and sub.read_text() == "subtitle"
                )
                call({}, "/undo/" + plan["token"], 400)
            print(action, "OK")

        # Exercise a fresh flat library with an old nested source, then undo.
        folder = area / "flat"
        old = folder / "Orbit (2024) [tmdbid=123]" / "Season 01"
        old.mkdir(parents=True)
        video = old / "Orbit.S01E02.1080p.mp4"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                        "color=size=64x64:duration=1", str(video)], check=True)
        video.with_suffix(".zh.srt").write_text("1\n00:00:00,100 --> 00:00:00,800\nTest\n")
        video.with_suffix(".ja.m4a").write_bytes(b"audio")
        lib = api("CreateLibrary", dict(name="平铺", roots=[str(folder)], kind="series",
                                        provider="local", language="zh-CN"))["id"]
        endpoint = api.base + "/manage/files/" + lib
        wait_for_reconciliation(lib)
        item = api("Catalog", dict(libraryId=lib))["items"][0]
        db.execute("""INSERT INTO mymedia.resume(watch_key,item_id,started,position)
                      SELECT mymedia.watch_key(library_id,path),id,now(),0.5
                      FROM mymedia.catalog WHERE id=%s""", (item["id"],))
        plan = call(dict(action="move", scope="version",
                         items=[dict(id=item["id"], revision=int(item["revision"]))]))
        dest = Path(next(f["target"] for f in plan["files"] if f["item"]))
        assert dest.parent == folder and "Orbit (2024) [tmdbid=123].S01E02.1080p" in dest.name, dest
        assert run(plan)["completed"] == 3
        wait_for_reconciliation(lib)
        for _ in range(2):
            wait_for(api, "completed", api("ManageTask", dict(action="scan", id=lib))["id"])
            entries = api("Catalog", dict(libraryId=lib))["items"]
            assert [(i["id"], i["path"]) for i in entries] == [(item["id"], str(dest))]
        assert dest.with_suffix(".ja.m4a").read_bytes() == b"audio"
        assert "Test" in dest.with_suffix(".zh.srt").read_text()
        assert db.execute("""SELECT position FROM mymedia.resume r JOIN mymedia.catalog c
                             ON r.item_id=c.id AND r.watch_key=mymedia.watch_key(c.library_id,c.path)
                             WHERE c.id=%s""", (item["id"],)).fetchone() == (0.5,)
        data = root / "1"
        binary = os.getenv("MYMEDIA_TEST_SERVER_BIN") or Path(__file__).resolve().parents[1] / "server/target/debug/mymedia"
        subprocess.run([binary, "--sync-layout"],
                       env=dict(os.environ, MYMEDIA_DATA_DIR=str(data), MYMEDIA_DATABASE_URL=url,
                                MYMEDIA_MEDIA_ROOT=str(root / "media")), check=True)
        directory = data / "libraries" / lib
        work = directory / "works" / json.loads((directory / "library.json").read_text())["works"][item["id"]]
        episode = json.loads((work / "seasons/01/episodes/02.json").read_text())
        info = json.loads((work / "files" / episode["files"][0] / "file.json").read_text())
        assert info["path"] == dest.name and info["root"] == 1
        assert str(root) not in json.dumps(info)
        assert run(call({}, "/undo/" + plan["token"]))["completed"] == 3
        assert video.is_file() and not dest.exists() and video.with_suffix(".zh.srt").is_file()
        wait_for_reconciliation(lib)
        restored = api("Catalog", dict(libraryId=lib))["items"]
        assert [(row["id"], row["path"]) for row in restored] == [(item["id"], str(video))]
        assert db.execute("""SELECT position FROM mymedia.resume r JOIN mymedia.catalog c
                             ON r.item_id=c.id AND r.watch_key=mymedia.watch_key(c.library_id,c.path)
                             WHERE c.id=%s""", (item["id"],)).fetchall() == [(0.5,)]
        assert video.with_suffix(".ja.m4a").read_bytes() == b"audio"
        print("flat layout and undo OK")

        folder = area / "duplicates"
        folder.mkdir()
        original = folder / "Alpha.S01E01.720p.mp4"
        original.write_bytes(b"a" * 8192)
        link = folder / "other.mp4"
        link.hardlink_to(original)
        copy = folder / "copy.mp4"
        copy.write_bytes(original.read_bytes())
        variant = folder / "Alpha.S01E01.1080p.mp4"
        variant.write_bytes(b"a" * 4096 + b"b" + b"a" * 4095)
        group = api(
            "CreateLibrary",
            dict(name="查重", roots=[str(folder)], kind="series", provider="local", language="zh-CN"),
        )["id"]

        # Only scan completed fixtures. A watcher can otherwise start a scan
        # while FFmpeg is still writing and coalesce the explicit rescan.
        db.execute(
            """UPDATE mymedia.library SET naming='{title}',watch=false, dirty_at=NULL
               WHERE id=%s""", (group,)
        )

        def rescan():
            wait_for(
                api, "completed", api("ManageTask", dict(action="scan", id=group))["id"]
            )
            # First inspection (including after restore) changes the revision
            # used by deep checks and file plans after the scan has completed.
            for _ in range(200):
                pending = db.execute(
                    """SELECT path FROM mymedia.catalog
                       WHERE library_id=%s AND NOT removed AND missing_since IS NULL
                         AND problem='' AND refresh_at IS NOT NULL""",
                    (group,),
                ).fetchall()
                if not pending:
                    return
                time.sleep(0.1)
            raise AssertionError(f"Metadata refresh did not settle for {pending}")

        rescan()
        endpoint = api.base + "/manage/duplicates/" + group

        def report():
            return json.load(urlopen(endpoint))

        assert report()["pending"] == 4
        for _ in range(4):
            assert not call({})["done"]
        assert call({})["done"]
        result = report()
        assert result["pending"] == 0 and result["total"] == 2, result
        exact, related = result["groups"]
        assert "recommendation" not in exact and "recommendation" not in related
        assert exact["kind"] == "exact" and len(exact["files"]) == 3
        assert all(int(f["allocated"]) == Path(f["path"]).stat().st_blocks * 512 for f in exact["files"])
        assert len({f["inode"] for f in exact["files"]}) == 2
        assert related["kind"] == "related" and len(related["files"]) == 2
        assert not json.load(urlopen(endpoint + "?offset=2"))["groups"]
        summary = json.load(urlopen(api.base + "/manage/summary"))
        assert sum(lib["duplicates"] for lib in summary["libraries"]) == 2
        assert summary["runtime"]["disk"]["total"] > 0
        assert summary["background"]["waiting"] >= 0
        diag = Request(api.base + "/manage/diagnostics", b"null", {"Content-Type": "application/json"})
        diagnostics = json.load(urlopen(diag, timeout=10))
        assert diagnostics["database"] == "connected" and diagnostics["directories"]
        assert diagnostics["summary"]["libraries"] and diagnostics["logs"]["events"]
        copy.write_bytes(b"x" * 8192)
        rescan()
        assert report()["pending"] == 1
        assert not call({})["done"]
        assert len(report()["groups"][0]["files"]) == 2
        work = related["files"][0]
        identity = dict(series=work["series"], year=work["year"])
        call(dict(ignore=True, **identity))
        assert report()["ignored"] == [identity] and report()["total"] == 0
        call(dict(ignore=False, **identity))
        assert report()["total"] == 2
        print("digest OK")

        first_clip = folder / "SampleAlpha.mp4"
        second_clip = folder / "SampleBeta.mkv"
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                        "testsrc2=s=320x180:r=24:d=32", "-f", "lavfi", "-i",
                        "anoisesrc=d=32:seed=42", "-c:v", "mpeg4", "-c:a", "aac", str(first_clip)], check=True)
        subtitle = root / "test.srt"
        subtitle.write_text("1\n00:00:01,000 --> 00:00:03,000\n测试字幕\n")
        subprocess.run(["ffmpeg", "-v", "error", "-i", str(first_clip), "-i", str(subtitle),
                        "-map", "0", "-map", "1", "-c:s", "srt", "-metadata:s:s:0", "language=zho",
                        "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "copy", str(second_clip)], check=True)
        rescan()
        result = report()
        assert result["samples"] == 2, result
        for _ in range(2):
            assert call(dict(sample=True))["sampled"]
        assert call(dict(sample=True))["done"]
        pair, = [g for g in report()["groups"] if g["kind"] == "sample"]
        assert {f["path"] for f in pair["files"]} == {str(first_clip), str(second_clip)}
        assert all(f["info"]["tracks"][0]["codec"] == "aac" for f in pair["files"])
        subtitled = next(f for f in pair["files"] if f["path"] == str(second_clip))
        assert pair.get("recommendation") == {"id": subtitled["id"], "reason": "chinese_subtitles"}, pair
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1440, "height": 1050})
                page.set_default_timeout(8000)
                save = collect_coverage(page, "duplicates")
                target_id = next(i["id"] for i in api("Catalog",dict(libraryId=group))["items"] if i["path"] == str(first_clip))
                page.goto(api.base + f"/catalog?library={group}&item={target_id}")
                page.get_by_role("tab", name="文件", exact=True).click()
                page.get_by_role("dialog").get_by_text(str(first_clip),exact=True).wait_for()
                page.goto(api.base + "/catalog")
                choose(page.get_by_role("combobox", name="当前媒体库"), group)
                page.goto(api.base+f"/catalog?library={group}&files=1")
                boxes=page.locator("[data-item-id] input[type=checkbox]")
                boxes.nth(0).check()
                page.get_by_role("button", name="文件操作", exact=True).click()
                drawer = page.get_by_role("dialog", name="文件操作")
                drawer.get_by_text("已选 1 项", exact=True).wait_for()
                action = drawer.get_by_role("combobox", name="操作方式")
                for value in ("copy", "move", "link", "delete"):
                    choose(action, value)
                drawer.get_by_role("button", name="预览文件清单").click()
                drawer.locator('button:enabled').filter(has_text="取消预览").focus()
                assert drawer.get_by_role("button", name="执行永久删除").is_disabled()
                page.keyboard.press("Escape")
                drawer.wait_for(state="detached")
                assert boxes.nth(0).is_checked()
                boxes.nth(1).check()
                page.get_by_role("button", name="轨道与版本对比").click()
                page.get_by_text("三段指纹相似", exact=False).wait_for()
                page.get_by_text("建议保留 · 中文字幕", exact=True).wait_for()
                ignore = page.get_by_role("button", name="忽略作品").first
                page.route("**/manage/duplicates/*", lambda route: route.fulfill(status=409, body="已变化"), times=1)
                ignore.click()
                page.get_by_text("Error: 已变化", exact=True).wait_for()
                ignore.click()
                page.get_by_text("已忽略 1 部作品").click()
                page.get_by_role("button", name="恢复 ").first.click()
                page.get_by_text("已忽略 1 部作品").wait_for(state="hidden")
                assert not report()["ignored"]
                page.get_by_label(str(second_clip), exact=True).check()
                page.get_by_label(str(first_clip), exact=True).check()
                page.get_by_text("在两个版本之间保留音轨或字幕").click()
                choose(page.get_by_role("combobox", name="要保留的轨道"), "1")
                page.get_by_role("button", name="核对清理清单").click()
                page.get_by_role("button", name="预览文件清单").click()
                # A disabled execute button alone does not mean preview has finished.
                # Wait until the dialog is dismissible before sending Escape.
                page.locator('button:enabled').filter(has_text="取消预览").focus()
                assert page.get_by_role("button", name="执行永久删除").is_disabled()
                page.keyboard.press("Escape")
                page.get_by_role("dialog",name="文件操作").wait_for(state="detached")
                page.get_by_text("在两个版本之间保留音轨或字幕").scroll_into_view_if_needed()
                if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                    page.screenshot(path=Path(dest) / "duplicates.png")
                page.get_by_text("预览提取轨道").click()
                page.get_by_role("button", name="预览文件清单").click()
                page.get_by_role("button", name="执行提取轨道").wait_for()
                if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                    page.screenshot(path=Path(dest) / "extraction.png")
                # A lost response must be reconciled against history, never auto-retried.
                page.route("**/manage/files/*/execute", lambda route: route.abort())
                page.get_by_label("请输入“确认执行”").fill("确认执行")
                page.get_by_role("button", name="执行提取轨道").click()
                page.get_by_text("无法确认本次操作结果", exact=False).wait_for()
                page.unroute("**/manage/files/*/execute")
                page.keyboard.press("Escape")
                page.get_by_role("dialog",name="文件操作").wait_for(state="detached")
                page.get_by_role("dialog", name="轨道与版本对比").wait_for(state="detached")
                if save:
                    save()
                browser.close()
        endpoint = api.base + "/manage/files/" + group
        for track in (0, 1):
            entries = api("Catalog", dict(libraryId=group))["items"]
            selections = [next(dict(id=i["id"], revision=int(i["revision"])) for i in entries
                               if i["path"] == str(path)) for path in (second_clip, first_clip)]
            intent = dict(action="extract", scope="version", items=selections, track=track)
            call(dict(intent, track=99), expected=400)
            plan = call(intent)
            dest = Path(plan["files"][0]["target"])
            assert dest.name.startswith(first_clip.stem + ".")
            assert run(plan)["completed"] == 1
            assert dest.stat().st_size and first_clip.exists() and second_clip.exists()
            if track:
                assert "测试字幕" in dest.read_text()
            else:
                assert dest.suffix == ".mka"
                subprocess.run(["ffmpeg","-v","error","-xerror","-i",str(dest),"-f","null","-"],check=True)
            # Extraction and undo each schedule a separate background scan
            # that can still own the library after the explicit scan finishes.
            rescan()
            wait_for_reconciliation(group)
            call(intent, expected=400)
            undo = call({}, "/undo/" + plan["token"])
            assert run(undo)["completed"] == 1
            assert not dest.exists() and first_clip.exists() and second_clip.exists()
            rescan()
            wait_for_reconciliation(group)
        print("track extraction OK")
        endpoint = api.base + "/manage/duplicates/" + group
        second_clip.write_bytes(b"changed")
        rescan()
        assert not any(g["kind"] == "sample" for g in report()["groups"])
        first_clip.unlink()
        second_clip.unlink()
        rescan()
        print("sample OK")
        endpoint = api.base + "/manage/events"

        def logs(suffix=""):
            return json.load(urlopen(endpoint + suffix))

        rows = logs("?category=files&q=delete")["events"]
        assert len(rows) > 1 and all("delete" in r["message"] for r in rows)
        assert (
            logs("?category=files&q=delete&before=" + str(rows[-1]["id"]))["events"]
            == []
        )
        assert logs("?warnings=true")["events"]
        call(dict(days=0, mib=1), expected=400)
        db.execute(
            "UPDATE mymedia.event_log SET created=now()-interval '10 days' WHERE category='files'"
        )
        db.execute(
            "INSERT INTO mymedia.event_log(category,subject,warning,message) SELECT 'scan',gen_random_uuid(),false,repeat('test',100) FROM generate_series(1,4000)"
        )
        assert not logs("?until=2001-01-01T00:00:00Z")["events"]
        assert not logs("?from=2099-01-01T00:00:00Z")["events"]
        for invalid in ["?level=debug", "?until=bad", "?from=2026-01-01T00:00:00Z&until=2025-01-01T00:00:00Z"]:
            try:
                logs(invalid)
                raise AssertionError(invalid)
            except HTTPError as error:
                assert error.code == 400
        query = "?level=info&category=scan&q=test&from=2000-01-01T00:00:00Z"
        assert len(logs(query)["events"]) == 100
        with urlopen(endpoint + "/export" + query + "&before=1", timeout=15) as response:
            exported = [json.loads(line) for line in response]
        assert len({event["id"] for event in exported}) == len(exported) == 4000
        assert all(event["level"] == "info" for event in exported)
        policy = Request(
            endpoint,
            json.dumps(dict(days=5, mib=1)).encode(),
            {"Content-Type": "application/json"},
        )
        assert urlopen(policy).status == 204
        assert not logs("?category=files")["events"] and logs()["days"] == 5
        assert (
            0
            < db.execute(
                "SELECT sum(pg_column_size(e)) FROM mymedia.event_log e"
            ).fetchone()[0]
            <= 1048576
        )
        print("retention OK")
        clip = folder / "dark.mp4"
        subprocess.run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=160x90:r=10:d=5",
                "-itsoffset",
                "0.6",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=44100:cl=stereo:d=5",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
                str(clip),
            ],
            check=True,
        )
        rescan()
        endpoint = api.base + "/manage/deep/" + group

        def check_request(path, delay=0):
            item = next(
                i
                for i in api("Catalog", dict(libraryId=group))["items"]
                if i["path"] == str(path)
            )
            return dict(item=item["id"], revision=int(item["revision"]), delay=delay)

        limit=dict(days=0,rate=3,revision=0,delay=0,mibPerSecond=1,cpuPercent=65)
        for invalid_cpu in (0,101):
            call(dict(limit,cpuPercent=invalid_cpu),"/schedule",400)
        call(dict(limit,mibPerSecond=-1),"/schedule",400)
        call(dict(limit,mibPerSecond=1025),"/schedule",400)
        assert call(limit,"/schedule")["cpuPercent"]==65
        call(check_request(clip, -1), expected=400)
        call(check_request(copy, 10))
        call(check_request(copy, 10), expected=400)
        call(check_request(clip))
        call(check_request(variant))
        for _ in range(100):
            tasks = {r["path"]: r for r in json.load(urlopen(endpoint))}
            if (
                tasks[str(clip)]["status"] == "done"
                and tasks[str(variant)]["status"] == "failed"
            ):
                break
            time.sleep(0.25)
        else:
            raise AssertionError(tasks)
        assert tasks[str(copy)]["status"] == "queued"
        assert {"黑屏", "静音", "冻结"} <= {
            f["kind"] for f in tasks[str(clip)]["findings"]
        }, tasks
        assert clip.is_file() and variant.is_file()
        assert any(f["kind"]=="疑似音画不同步" and 550<=f["offsetMs"]<=650
                   for f in tasks[str(clip)]["findings"]), tasks
        plan = json.load(urlopen(endpoint+"/schedule"))
        assert plan["revision"]==1 and plan["days"]==0 and plan["rate"]==3
        req=dict(days=7,rate=2,revision=1,delay=0)
        call(dict(req,days=2),"/schedule",400)
        assert call(req,"/schedule")["revision"]==2
        assert json.load(urlopen(endpoint+"/schedule"))["mibPerSecond"]==1
        call(req,"/schedule",400)
        for _ in range(80):
            if db.execute("SELECT due>now()+interval '6 days' FROM mymedia.deep_schedule").fetchone()==(True,):
                break
            time.sleep(.25)
        else:
            raise AssertionError("schedule did not advance")
        rows={r["path"]: r for r in json.load(urlopen(endpoint))}
        assert rows[str(clip)]==tasks[str(clip)]
        assert rows[str(variant)]["automatic"]
        off=call(dict(req,days=0,revision=2),"/schedule")
        assert off["due"] is None and off["revision"]==3
        assert not db.execute("SELECT count(*) FROM mymedia.deep_check WHERE automatic AND status='queued'").fetchone()[0]
        assert any(r["path"]==str(copy) and r["status"]=="queued" for r in json.load(urlopen(endpoint)))
        custom = dict(req,days=0,revision=3,cron="0 3 * * SUN")
        call(dict(custom,cron="invalid"),"/schedule",400)
        call(dict(custom,days=1),"/schedule",400)
        saved=call(custom,"/schedule")
        assert saved["cron"]==custom["cron"] and saved["due"]
        db.execute("UPDATE mymedia.deep_schedule SET due=now()-interval '1 hour'")
        for _ in range(80):
            if db.execute("SELECT due>now() AND extract(hour FROM due AT TIME ZONE 'Asia/Shanghai')=3 FROM mymedia.deep_schedule").fetchone()==(True,):
                break
            time.sleep(.25)
        else:
            raise AssertionError("cron did not advance")
        call(dict(req,days=0,revision=4),"/schedule")
        print("deep check and schedule OK")

        endpoint = api.base + "/manage/files/" + group
        item = check_request(clip)
        # Simulate recovery claiming an interrupted batch just after its first
        # journal append. The old worker cannot finish the batch or overwrite
        # the interrupted status even if its own connection remains usable.
        sidecar = clip.with_suffix(".nfo")
        sidecar.write_text("test")
        action = dict(action="delete", scope="version",
                      items=[dict(id=item["item"], revision=item["revision"])])
        interrupted = call(action)
        assert len(interrupted["files"]) == 2
        db.execute("""
            CREATE FUNCTION mymedia.interrupt_batch() RETURNS trigger AS $$
            BEGIN
              NEW.status := 'interrupted';
              NEW.message := 'verify manually';
              RETURN NEW;
            END;
            $$ LANGUAGE plpgsql;
            CREATE TRIGGER interrupt_batch BEFORE UPDATE OF completed_count
            ON mymedia.file_plan FOR EACH ROW EXECUTE FUNCTION mymedia.interrupt_batch();
        """)
        try:
            run(interrupted, 400)
        finally:
            db.execute("DROP TRIGGER interrupt_batch ON mymedia.file_plan; DROP FUNCTION mymedia.interrupt_batch()")
        assert not sidecar.exists() and clip.is_file()
        assert db.execute(
            "SELECT status,message,completed_count FROM mymedia.file_plan WHERE id=%s",
            (interrupted["token"],)
        ).fetchone() == ("interrupted", "verify manually", 1)
        run(interrupted, 400)
        assert clip.is_file()
        print("interrupted batch OK")

    # Block the real journal append after the filesystem change. Even if
    # PostgreSQL outlives the client, the blocked statement must roll back.
    db.execute("""
        CREATE FUNCTION mymedia.block_journal() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            PERFORM pg_advisory_xact_lock(918253);
            RAISE EXCEPTION 'injected journal interruption';
        END $$;
        CREATE TRIGGER block_journal BEFORE UPDATE OF completed_count ON mymedia.file_plan
        FOR EACH ROW EXECUTE FUNCTION mymedia.block_journal()
    """)
    for action, source in (("delete", clip), ("move", variant)):
        with server(root, 1) as api:
            endpoint = api.base + "/manage/files/" + group
            rescan()
            item = check_request(source)
            plan = call(dict(
                action=action, scope="version",
                items=[dict(id=item["item"], revision=item["revision"])],
            ))
            assert len(plan["files"]) == 1
            original_bytes = source.read_bytes()
            target = Path(plan["files"][0]["target"]) if action == "move" else None
            with ThreadPoolExecutor(1) as executor:
                db.execute("SELECT pg_advisory_lock(918253)")
                try:
                    reply = executor.submit(run, plan)
                    for _ in range(100):
                        if db.execute(
                            """SELECT EXISTS(SELECT FROM pg_locks WHERE locktype='advisory'
                               AND classid=0 AND objid=918253 AND NOT granted
                               AND pg_backend_pid()=ANY(pg_blocking_pids(pid)))"""
                        ).fetchone()[0]:
                            break
                        if reply.done():
                            raise AssertionError(reply.result())
                        time.sleep(0.05)
                    else:
                        raise AssertionError("journal append never reached")
                    assert not source.exists()
                    api.kill()
                    try:
                        reply.result(timeout=5)
                    except (RemoteDisconnected, ConnectionResetError):
                        pass
                    else:
                        raise AssertionError("operation returned before journal commit")
                finally:
                    db.execute("SELECT pg_advisory_unlock(918253)")
        stage = source.parent / (".mymedia-" + plan["token"])
        if action == "delete":
            # Also emulate a kill between the exclusive rename and unlink.
            stage.mkdir(mode=0o700)
            (stage / "original").write_bytes(original_bytes)
        source.write_bytes(b"new version")
        with server(root, 1) as api:
            endpoint = api.base + "/manage/files/" + group
            for _ in range(350):
                history = json.load(urlopen(endpoint, timeout=5))
                entry = next(row for row in history if row["id"] == plan["token"])
                if entry["status"] == "interrupted":
                    break
                time.sleep(0.1)
            else:
                raise AssertionError(history)
            assert stage.name in entry["message"] and not entry["reversible"] and entry["count"] == 0
            run(plan, 400)
            call({}, "/undo/" + plan["token"], 400)
            # Let recovery's own scan finish before restarting again. A
            # stopped worker retains its lease until expiry.
            for _ in range(350):
                if db.execute(
                    """SELECT EXISTS(SELECT FROM mymedia.scan s
                       JOIN mymedia.file_plan p ON p.library_id=s.library_id
                       WHERE p.id=%s AND s.created_at>=p.updated
                       AND s.trigger_kind='event' AND s.status='completed')""",
                    (plan["token"],),
                ).fetchone()[0]:
                    break
                time.sleep(0.1)
            else:
                raise AssertionError("recovery did not reconcile the library")
            assert source.read_bytes() == b"new version"
            if target:
                assert target.read_bytes() == original_bytes
            else:
                assert (stage / "original").read_bytes() == original_bytes
            print(action, "crash recovery OK")
    db.execute("DROP FUNCTION mymedia.block_journal() CASCADE")

    with server(root, 1) as api:
        folder = area / "tracks"
        folder.mkdir()
        first = folder / "Lake.S01E01.720p.mkv"
        second = folder / "Lake.S01E01.1080p.mkv"
        next_episode = folder / "Lake.S01E02.mkv"
        unrelated = folder / "River.S01E01.mkv"
        sub = second.with_suffix(".zh.srt")
        sub.write_text("1\n00:00:00,000 --> 00:00:00,800\n你好\n")
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=s=160x90:d=2",
            "-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo:d=2",
            "-c:v", "mpeg4", "-c:a", "aac", "-metadata:s:a:0", "language=jpn", str(first),
        ], check=True)
        subprocess.run([
            "ffmpeg", "-v", "error", "-i", str(first), "-i", str(sub),
            "-map", "0", "-map", "0:a", "-map", "1:s", "-c", "copy",
            "-metadata:s:a:1", "language=eng", "-metadata:s:a:1", "title=Commentary",
            "-metadata:s:s:0", "language=zho", "-t", "1", str(second),
        ], check=True)
        next_episode.write_bytes(first.read_bytes())
        unrelated.hardlink_to(next_episode)
        originals = {path: path.read_bytes() for path in folder.iterdir()}
        group = api(
            "CreateLibrary",
            dict(name="轨道", roots=[str(folder)], kind="series", provider="local", language="zh-CN"),
        )["id"]
        db.execute("""UPDATE mymedia.library SET watch=false WHERE id=%s""", (group,))
        rescan()
        endpoint = api.base + "/manage/duplicates/" + group
        for _ in range(4):
            assert not call({})["done"]
        assert call({})["done"]
        related = next(g for g in report()["groups"] if g["kind"] == "related")
        lengths = {f["path"]: f["info"]["duration"] for f in related["files"]}
        assert lengths[str(first)] - lengths[str(second)] > 0.5
        warnings = {f["path"]: f["warnings"] for f in related["files"]}
        assert warnings[str(first)] == [], warnings
        unique = "\n".join(warnings[str(second)])
        assert "音轨 aac eng Commentary" in unique and "内封字幕 subrip zho" in unique, unique
        assert "外挂中文字幕" in unique and "jpn" not in unique
        print("unique tracks OK")

        address = api.base + "/manage/library/" + group

        def manage(action, **args):
            version = json.load(urlopen(address))["version"]
            req = Request(
                address,
                json.dumps(dict(action=action, version=version, **args)).encode(),
                {"Content-Type": "application/json"},
            )
            assert urlopen(req).status == 204

        def selection_for(path):
            item = check_request(path)
            return dict(id=item["item"], revision=item["revision"])

        selected = selection_for(first)
        manage("hide", item=selected["id"], revision=selected["revision"])
        rescan()
        assert {i["path"] for i in api("Catalog", dict(libraryId=group))["items"]} == {str(unrelated)}
        assert all(path.read_bytes() == data for path, data in originals.items())
        manage("restore", identity=json.load(urlopen(address))["hidden"][0]["identity"])
        rescan()
        endpoint = api.base + "/manage/files/" + group
        for scope, path, expected, estimate in (
            ("version", first, {first}, len(originals[first])),
            ("work", second, {second, sub, next_episode}, len(originals[second]) + len(originals[sub])),
        ):
            wait_for_idle_library(db, group)
            plan = call(dict(action="delete", scope=scope, items=[selection_for(path)]))
            assert {Path(f["path"]): f["bytes"] for f in plan["files"]} == {
                p: len(originals[p]) for p in expected
            }
            assert plan["reclaimable"] == estimate
            call(dict(token=plan["token"], confirm="确认执行"), "/execute", 400)
            assert all(p.is_file() for p in expected)
            assert run(plan)["completed"] == len(expected)
            assert all(not p.exists() for p in expected)
            assert unrelated.read_bytes() == originals[unrelated]
            entry = next(row for row in json.load(urlopen(endpoint)) if row["id"] == plan["token"])
            assert entry["status"] == "done" and entry["count"] == len(expected)
            assert entry["action"] == "delete" and not entry["reversible"]
            rescan()
        manage("remove", confirm="轨道")
        assert group not in {v["id"] for v in api("ListLibraries")["libraries"]}
        assert unrelated.read_bytes() == originals[unrelated]
        print("hide, restore, version and work deletion, retained hard link and library removal OK")

        # Browser deletion fixture: keep the browser away from the crash-recovery cases above.
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            folder = area / "browser-delete"
            folder.mkdir()
            videos = [folder / f"Blue.S01E0{n}.mp4" for n in (1, 2)]
            for video in videos:
                video.write_bytes(video.name.encode())
            subtitle = videos[0].with_suffix(".zh.srt")
            subtitle.write_text("subtitle")
            group = api("CreateLibrary", dict(name="删除范围", roots=[str(folder)], kind="series",
                                             provider="local", language="zh-CN"))["id"]
            wait_for(api, "completed", api("ManageTask", dict(action="scan", id=group))["id"])
            wait_for_idle_library(db, group)
            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1440, "height": 1050})
                page.set_default_timeout(8000)
                save = collect_coverage(page, "deletion")
                page.goto(api.base + f"/catalog?library={group}&files=1")
                page.locator("[data-item-id] input[type=checkbox]").first.check()
                page.get_by_role("button", name="文件操作", exact=True).click()
                drawer = page.get_by_role("dialog", name="文件操作")
                choose(drawer.get_by_role("combobox", name="操作方式"), "delete")
                scope = drawer.get_by_role("combobox", name="操作范围")
                preview = drawer.get_by_role("button", name="预览文件清单")
                choose(scope, "episode")
                preview.click()
                drawer.get_by_role("button", name="取消预览").click()
                choose(scope, "work")
                preview.click()
                drawer.get_by_text("永久删除 · 3 个文件", exact=True).wait_for()
                for video in videos:
                    drawer.get_by_text("源文件 · " + str(video), exact=True).wait_for()
                drawer.get_by_text("附件 · " + str(subtitle), exact=True).wait_for()
                if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                    page.screenshot(path=Path(dest) / "deletion.png")

                def mismatch(route):
                    response = route.fetch()
                    receipt = response.json()
                    assert receipt["completed"] == 3 and receipt["verifiedDelete"]
                    route.fulfill(response=response, json=dict(receipt, verifiedDelete="different"))

                page.route("**/manage/files/*/execute", mismatch, times=1)
                drawer.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
                drawer.get_by_role("button", name="执行永久删除").click()
                drawer.get_by_text("未收到匹配的删除回执", exact=False).wait_for()
                assert all(not path.exists() for path in [*videos, subtitle])
                page.reload()
                page.get_by_role("button", name="文件操作", exact=True).click()
                drawer.get_by_text("未核实删除回执", exact=False).wait_for()
                drawer.get_by_role("button", name="已核对磁盘", exact=False).click()
                assert not drawer.get_by_role("alert").count()
                if save:
                    save()
                browser.close()
            print("Web deletion scope and unverified receipt recovery OK")

    check_remote_preview(db, root)
