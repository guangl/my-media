"""Exercise maintenance policies against a disposable PostgreSQL service."""

import json
import os
import subprocess
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for


class Endpoint(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/notify/temporary"
        self.server.messages.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        self.send_response(503 if len(self.server.messages) == 1 else 200)
        self.end_headers()


def manage(api, **params):
    request = Request(
        api.base + "/manage/maintenance",
        json.dumps(params).encode() if params else None,
        {"Content-Type": "application/json"},
    )
    with urlopen(request, timeout=10) as response:
        return json.load(response)


def rejected(api, **params):
    try:
        manage(api, **params)
    except HTTPError as error:
        assert error.code == 400, (params, error.code)
        return error.read().decode()
    raise AssertionError(f"Unexpectedly accepted {params}")


with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
    if (not __debug__ or not db.info.dbname.startswith("mymedia_test")
            or db.execute("SELECT to_regclass('mymedia.schema_version')").fetchone()[0]):
        raise RuntimeError("Requires a fresh mymedia_test database")
    root = Path(tmp).resolve()
    source = root / "media/incoming"
    target = root / "media/archive"
    source.mkdir(parents=True)
    target.mkdir()
    movie = source / "Original.mp4"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=size=128x96",
                    "-f", "lavfi", "-i", "anullsrc", "-t", "1", "-c:v", "mpeg4", "-c:a", "aac", str(movie)], check=True)
    endpoint = ThreadingHTTPServer(("127.0.0.1", 0), Endpoint)
    endpoint.messages = []
    Thread(target=endpoint.serve_forever, daemon=True).start()
    settings = {"MYMEDIA_APPRISE_URL": f"http://127.0.0.1:{endpoint.server_port}",
                "MYMEDIA_APPRISE_KEY": "temporary", "MYMEDIA_APPRISE_SUCCESS": "1", "MYMEDIA_APPRISE_FAILURE": "1"}
    with server(root, 1, **settings) as api:
        api("Configure", dict(serverName="Maintenance", cacheGib=1, apply=True))
        with urlopen(api.base + "/manage/apprise") as response:
            assert json.load(response)["enabled"]
        # The fixture supplies collected metadata. A concurrent refresh can overwrite it.
        db.execute("UPDATE mymedia.work_limit SET slots=0 WHERE kind='metadata'")
        library = api("CreateLibrary", dict(name="Movies", kind="movie", language="zh-CN",
                                            roots=[str(source), str(target)]))["id"]
        wait_for(api, "completed")
        status = manage(api)
        assert not status["settings"]["ordered"] and not status["libraries"][0]["rule"]
        for action in ("unknown", "ordered", "retry"):
            rejected(api, action=action)
        rejected(api, action="rule", id="malformed", source=str(source), target=str(target), mode="link")
        rejected(api, action="rule", id=library, source=str(root), target=str(target), mode="link")
        assert manage(api, action="ordered", enabled=True)
        assert manage(api)["settings"]["ordered"]
        db.execute("UPDATE mymedia.catalog SET refresh_hold='paused'")
        assert not db.execute("SELECT mymedia.dependencies_ready(id,'deep') FROM mymedia.catalog").fetchone()[0]
        db.execute("UPDATE mymedia.catalog SET refresh_hold=NULL,refresh_at=NULL")
        assert db.execute("SELECT mymedia.dependencies_ready(id,'deep') FROM mymedia.catalog").fetchone()[0]
        assert manage(api, action="rule", id=library, source=str(source), target=str(target), mode="link")
        rule = manage(api)["libraries"][0]["rule"]
        assert (rule["source"], rule["target"], rule["action"]) == (str(source), str(target), "link")
        assert rule["library_id"] == library and all(value is not None for value in rule.values())
        # Simulate an already settled download without waiting for two minutes.
        db.execute("UPDATE mymedia.organize_rule SET since=now()-interval '4 minutes'")
        db.execute("""UPDATE mymedia.catalog SET added_at=now()-interval '3 minutes',
                      meta_title='Organized',note='已采集' WHERE path=%s""", (str(movie),))
        for _ in range(50):
            if list(target.rglob("*.mp4")):
                break
            time.sleep(1)
        files = list(target.rglob("*.mp4"))
        assert len(files) == 1 and files[0].samefile(movie), manage(api)["attempts"]
        assert manage(api, action="disable", id=library)
        assert not manage(api)["libraries"][0]["rule"]
        assert db.execute("SELECT count(*) FROM mymedia.notice WHERE category='扫描完成'").fetchone()[0]
        assert db.execute("SELECT count(*) FROM mymedia.notice WHERE status='等待重试' AND attempts=1").fetchone()[0]
    db.execute("UPDATE mymedia.notice SET due=now() WHERE status='等待重试'")
    with server(root, 1, **settings) as api:
        for _ in range(10):
            if db.execute("SELECT count(*) FROM mymedia.notice WHERE status='已发送' AND attempts=2").fetchone()[0]:
                break
            time.sleep(1)
        else:
            raise AssertionError("Delivery did not survive restart")
        assert len(endpoint.messages) >= 2 and str(movie) not in str(endpoint.messages)
        # Disconnect only this isolated fixture's dedicated listener. A notice
        # committed during the gap must be found again on LISTEN registration.
        listener = """SELECT pid FROM pg_stat_activity WHERE datname=current_database()
                      AND usename=current_user AND state='idle' AND query='LISTEN mymedia_workers'"""
        for _ in range(50):
            row = db.execute(listener).fetchone()
            if row:
                break
            time.sleep(0.1)
        assert row, "No dedicated listener"
        assert db.execute("SELECT pg_terminate_backend(%s)", row).fetchone() == (True,)
        notice = db.execute("""INSERT INTO mymedia.notice(category,library,reason,due)
            VALUES ('扫描完成','Reconnect','after gap',now()+interval '1 second') RETURNING id""").fetchone()
        for _ in range(100):
            replacement = db.execute(listener).fetchone()
            if (replacement and replacement != row and
                    db.execute("SELECT status,attempts FROM mymedia.notice WHERE id=%s", notice).fetchone() == ("已发送", 1)):
                break
            time.sleep(0.1)
        else:
            raise AssertionError("Listener did not recover pending delivery")
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1280, "height": 850})
                page.set_default_timeout(8000)
                requests = []
                page.on("request", lambda request: requests.append(request.url))
                page.goto(api.base + "/tasks")
                page.get_by_role("heading", name="后台任务", exact=True).wait_for()
                assert not page.get_by_role("heading", name="扫描任务").count()
                assert not page.get_by_text("服务维护", exact=True).count()
                assert not any("/manage/maintenance" in path for path in requests)
                assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
                browser.close()
        # A missing or differing air date alone must never enter the review list.
        db.execute("UPDATE mymedia.work_limit SET slots=0 WHERE kind='metadata'")
        db.execute("UPDATE mymedia.library SET kind='anime' WHERE id=%s", (library,))
        item, revision = db.execute("""INSERT INTO mymedia.catalog
            (library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,meta_automatic,meta_episode_title,meta_episode_summary,meta_still)
            VALUES(%s,%s,%s,'fixture','Example','1','2','','','','tmdb',
                   true,'标题','简介','image')
            RETURNING id,revision""", (library, str(source), str(source / '[tmdbid=42] S01E02.mp4'))).fetchone()
        assert manage(api)["count"] == 0
        db.execute("""INSERT INTO mymedia.anime_subject VALUES (10);
            INSERT INTO mymedia.subject_target VALUES (10,1,NULL,42,NULL,NULL);
            INSERT INTO mymedia.anime_episode VALUES(11,10);
            INSERT INTO mymedia.episode_target VALUES(11,1,'tv',42,1,2);
            INSERT INTO mymedia.guide(provider,external_id,language,mapping) VALUES ('tmdb','42','zh-CN','');
            INSERT INTO mymedia.guide_episode(provider,external_id,language,mapping,position,season,episode,air) VALUES ('tmdb','42','zh-CN','',1,1,2,'2025-01-01')""")
        db.execute("""INSERT INTO mymedia.anime_mapping_release(revision,generated_at,subjects,episodes)
                      VALUES ('v1',now(),1,1)""")
        assert manage(api)["release"]["revision"] == "v1"
        rejected(api, action="identify", id=str(item), revision=revision, bid="invalid")
        rejected(api, action="identify", id=str(item), revision=revision, bid=12)
        rejected(api, action="refresh", id=str(item), revision=revision + 1)
        assert db.execute("SELECT revision FROM mymedia.catalog_item WHERE id=%s", (item,)).fetchone() == (revision,)
        assert manage(api, action="identify", id=str(item), revision=revision, bid="11")
        rejected(api, action="identify", id=str(item), revision=revision, bid=11)
        assert db.execute("SELECT air::text FROM mymedia.anime_identification WHERE item_id=%s",
                          (item,)).fetchone()[0] == "2025-01-01"
        db.execute("""UPDATE mymedia.catalog SET episode_air_date='2025-01-03'
                      WHERE id=%s""", (item,))
        assert manage(api)["count"] == 0
        db.execute("UPDATE mymedia.catalog SET meta_still=NULL WHERE id=%s", (item,))
        assert manage(api)["quality"][0]["issues"] == "缺剧照"
        failed, = db.execute("""INSERT INTO mymedia.notice(category,library,reason,attempts,status,due)
            VALUES ('扫描完成','Retry','temporary',5,'发送失败',NULL) RETURNING id""").fetchone()
        assert manage(api, action="retry", id=failed)
        rejected(api, action="retry", id=failed)
        assert db.execute("SELECT attempts<5 FROM mymedia.notice WHERE id=%s", (failed,)).fetchone() == (True,)
    # The main service only starts the synchronization workers when a peer is configured.
    db.execute("INSERT INTO mymedia.catalog_identifier VALUES (%s, 'imdb', 'tt1234')", (item,))
    with server(root, 1, MYMEDIA_ANIME_SYNC="1", MYMEDIA_IMDB_SYNC="1") as api:
        schedule = "SELECT sync_due,ratings_due FROM mymedia.maintenance"
        before = db.execute(schedule).fetchone()
        for action in ("sync", "ratings"):
            assert "未配置元数据服务" in rejected(api, action=action)
        assert db.execute(schedule).fetchone() == before
    endpoint.shutdown()
    endpoint.server_close()
    print("Maintenance OK: dependencies, notification recovery, explicit hard-link rule and disable")
