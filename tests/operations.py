"""Integration coverage for v4 scheduling, settings and credential boundaries."""

import json
import os
import secrets
import socket
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for


class Probe(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/release":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(json.dumps({"tag_name":"v99.0.0", "body":"测试版本"}).encode())
            return
        ok = (
            self.path == "/api/v1/health"
            and self.headers.get("X-Api-Key") == "secret-value"
        )
        self.send_response(200 if ok else 401)
        self.end_headers()


def task_for(db, kind):
    for _ in range(240):
        row = db.execute(
            "SELECT id::text FROM mymedia.scan WHERE trigger_kind=%s AND status='completed'",
            (kind,),
        ).fetchone()
        if row:
            return row[0]
        time.sleep(0.1)
    raise AssertionError(kind)


with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError("Requires empty mymedia_test database")
    root = Path(tmp).resolve()
    a = root / "media/a"
    b = root / "media/b"
    a.mkdir(parents=True)
    b.mkdir()
    (a / "film.mp4").touch()
    (b / "series.mkv").touch()
    with server(root, 1) as api:
        api("Configure", {"apply": True, "cacheGib": 1}, 400)
        api("Configure", {"apply": True, "serverName": "test", "cacheGib": 1})
        address = api.base + "/api/appearance"
        assert json.load(urlopen(address)) == {"revision": 0, "settings": None}

        def update(settings, revision=0):
            body = json.dumps(dict(settings=settings, revision=revision)).encode()
            try:
                response = urlopen(Request(address, body, {"Content-Type": "application/json"}))
                assert response.headers["Cache-Control"] == "no-store"
                assert json.load(response) == {"settings": settings, "revision": revision+1}
                return response.status
            except HTTPError as error:
                return error.code

        assert update(None) == 400 and update({"image":"x" * (1<<20)}) == 400
        with ThreadPoolExecutor(2) as pool:
            assert sorted(pool.map(update, [{"theme":"dark"},{"theme":"light"}])) == [200,409]
        assert json.load(urlopen(address))["revision"] == 1
        assert update({"theme":"auto","columns":6}, 1) == 200
        assert "可读" in api("CheckPaths", {"roots": [str(a)]})["results"][0]
        api("CheckPaths", {"roots": [str(root)]}, 400)
        api("CheckPaths", {}, 400)
        settings = {"serverName": "测试", "cacheGib": 1, "scanLimit": 2}
        api("UpdateSettings", dict(settings, scanLimit=0), 400)
        cache = root / "1/cache/mymedia-derived"
        with (cache / "large").open("wb") as f:
            f.truncate(2**30 + 1)
        (cache / "link").symlink_to(a / "film.mp4")
        api("UpdateSettings", settings)
        assert not (cache / "large").exists()
        (cache / "small").touch()
        api("UpdateSettings", settings)
        assert (cache / "small").exists()
        api("UpdateSettings", {"clearCache": True})
        assert not (cache / "small").exists() and (cache / "link").exists()
        assert api("GetStatus")["scanLimit"] == 2
        with ThreadingHTTPServer(("127.0.0.1", 0), Probe) as mock:
            Thread(target=mock.serve_forever, daemon=True).start()
            address = f"http://127.0.0.1:{mock.server_port}"
            cfg = {"provider": "sublarr", "endpoint": address}
            reply = api("Services", dict(cfg, action="save", secret="secret-value"))
            assert (
                "secret-value" not in json.dumps(reply)
                and reply["services"][0]["hasSecret"]
            )
            api("Services", dict(cfg, action="test"))
            api("Services", dict(cfg, action="test", endpoint=address + "/other"), 400)
            api("Services", dict(cfg, action="remove"))
            assert not api("Services", {"action": "list"}).get("services")
            mock.shutdown()
        lib = {"name": "电影", "kind": "movie", "language": "zh-CN", "roots": [str(a)]}
        api("CreateLibrary", dict(lib, language=""), 400)
        api("ManageTask", {"action": "scan", "priority": 11}, 400)
        api("ManageTask", {"action": "pause", "ids": ["a"] * 101}, 400)
        for bad in [
            {"provider": "unknown"},
            {"provider": "tmdb", "secret": "a\nb"},
            {"provider": "sublarr", "endpoint": "http://example.invalid/?query=1"},
            {"provider": "bangumi", "action": "unknown"},
        ]:
            api("Services", {"action": "save", **bad}, 400)
        first = api("CreateLibrary", lib)["id"]
        api("CreateLibrary", lib, 409)
        api("ScanRules", {"libraryId": first, "action": "unknown"}, 400)
        for invalid in [{"refreshDays": 3651}, {"globs": "["}]:
            api("ScanRules", {"libraryId": first, "action": "preview", **invalid}, 400)
        parent = wait_for(api, "completed")["id"]
        second = api(
            "CreateLibrary", dict(lib, name="剧集", kind="series", roots=[str(b)])
        )["id"]
        assert wait_for(api, "completed")["library"] == "剧集"
        db.execute("UPDATE mymedia.scan SET status='paused' WHERE id=%s", (parent,))
        child = api(
            "ManageTask",
            {"action": "scan", "id": second, "dependsOn": parent, "priority": 7},
        )["id"]
        assert wait_for(api, "queued", child)["dependsOn"] == parent
        api("ManageTask", {"action": "pause", "ids": [child, parent]}, 400)
        assert wait_for(api, "queued", child)["priority"] == 7
        api("ManageTask", {"action": "priority", "ids": [child, parent], "priority": 5})
        assert wait_for(api, "paused", parent)["priority"] == 5
        api("ManageTask", {"action": "pause", "id": child})
        api("ManageTask", {"action": "resume", "ids": [child, parent]})
        assert wait_for(api, "completed", child)["files"] == 1
        plan = {
            "id": first,
            "naming": "{title} ({year})",
            "cron": "15 3 * * MON",
            "idleOnly": True,
        }
        api("UpdateLibrary", dict(plan, naming="../{title}"), 400)
        api("UpdateLibrary", dict(plan, cron="bad"), 400)
        api("UpdateLibrary", plan)
        assert api("ListLibraries")["libraries"][0]["nextScan"]
        db.execute(
            "UPDATE mymedia.library SET next_scan=now()-interval '1 minute' WHERE id=%s",
            (first,),
        )
        metrics = urlopen(api.base + "/metrics").read()
        for name in [
            b"cpu_seconds",
            b"peak_resident_bytes",
            b"subprocesses",
            b"queue_wait",
        ]:
            assert name in metrics
    b.rename(root / "gone")
    with server(root, 1) as api, server(root, 2) as peer:
        assert peer("GetStatus")["serverName"] == "测试"
        task_for(db, "cron")
        assert db.execute(
            "SELECT count(*) FROM mymedia.scan WHERE trigger_kind='cron'"
        ).fetchone() == (1,)
        assert api("ListLibraries")["libraries"][1]["unavailable"] == [str(b)]
    (root / "gone").rename(b)
    with server(root, 1) as api:
        task_for(db, "recovery")
        assert not api("ListLibraries")["libraries"][1].get("unavailable")
        active = db.execute(
            "INSERT INTO mymedia.scan(library_id,status,lease,expires) VALUES (%s,'running',gen_random_uuid(),now()+interval '1 minute') RETURNING id::text",
            (first,),
        ).fetchone()[0]
        api("UpdateSettings", dict(settings, scanLimit=1))
        blocked = api("ManageTask", {"action": "scan", "id": second})["id"]
        time.sleep(0.3)
        assert api("ListTasks", {"id": blocked})["tasks"][0]["status"] == "queued"
        db.execute(
            "UPDATE mymedia.scan SET expires=now()-interval '1 second' WHERE id=%s",
            (active,),
        )
        api("ManageTask", {"action": "priority", "id": blocked, "priority": 9})
        wait_for(api, "completed", active)
        wait_for(api, "completed", blocked)
        ordered = db.execute(
            "SELECT id::text FROM mymedia.scan WHERE id IN (%s,%s) ORDER BY updated",
            (active, blocked),
        ).fetchall()
        assert ordered == [(blocked,), (active,)], ordered
        if os.getenv("MYMEDIA_TEST_REDIS"):
            import redis

            cache = redis.Redis.from_url(os.environ["MYMEDIA_TEST_REDIS"])
            key = "immich:sample:" + secrets.token_hex(12)
            assert cache.set(key, "keep", ex=90, nx=True)
            api("UpdateSettings", {"clearCache": True})
            assert "读写正常" in api("Services", {"action": "redis"})["result"]
            assert cache.get(key) == b"keep" and cache.ttl(key) > 0
            assert not list(cache.scan_iter("mymedia:v1:probe:*"))
            cache.delete(key)

    def degraded(address):
        with server(root, 1, MYMEDIA_REDIS_URL=address) as api:
            start = time.monotonic()
            assert "已跳过" in api("Services", {"action": "redis"})["result"]
            assert time.monotonic() - start < 2
            assert len(api("ListLibraries")["libraries"]) == 2
            job = api("ManageTask", {"action": "scan", "id": first})["id"]
            assert wait_for(api, "completed", job)["files"] == 1

    with socket.socket() as hung:
        hung.bind(("127.0.0.1", 0))
        address = f"redis://127.0.0.1:{hung.getsockname()[1]}"
        hung.listen()
        degraded(address)
    degraded(address)
    if os.getenv("MYMEDIA_TEST_READONLY_REDIS"):
        degraded(os.environ["MYMEDIA_TEST_READONLY_REDIS"])
    print("Operations OK: cache, services, cron, dependency, batch rollback, recovery")
    with ThreadingHTTPServer(("127.0.0.1", 0), Probe) as releases:
        Thread(target=releases.serve_forever, daemon=True).start()
        for route, expected in [("/release","available"),("/offline","failed")]:
            with server(root, 1, MYMEDIA_RELEASE_URL=f"http://127.0.0.1:{releases.server_port}"+route) as api:
                for _ in range(80):
                    release=json.load(urlopen(api.base+"/manage/summary"))["release"]
                    if release["state"]==expected:
                        break
                    time.sleep(.1)
                assert release["state"]==expected and int(release["built"])>0 and release["api"]==1
                assert release["running"]==api("GetStatus")["version"] and release["checked"]
                if expected=="available":
                    assert release["tag"]=="v99.0.0" and release["notes"]=="测试版本"
        releases.shutdown()
    print("Version monitor OK")
