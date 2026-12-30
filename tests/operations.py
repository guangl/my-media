"""Integration coverage for scheduling, settings and credential boundaries."""

import json
import os
import secrets
import socket
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Event, Thread
from urllib.error import HTTPError
from urllib.parse import parse_qs
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for


class MetadataProbe(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path != "/mymedia.metadata.v1.MetadataService/Validate":
            return self.send_error(404)
        self.server.requests.append((self.headers.get("Authorization"),
                                     self.rfile.read(int(self.headers["Content-Length"]))))
        self.send_response(self.server.result)
        self.send_header("Content-Type", "application/proto")
        self.send_header("Content-Length", "0")
        self.end_headers()


class Probe(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/api/v2/auth/login"
        form = parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode())
        ok = form == {"username": ["tester"], "password": ["secret-value"]}
        if getattr(self.server, "reject_login", False):
            return self.send_error(401)
        if ok and hasattr(self.server, "session"):
            self.send_response(204)
            self.send_header("Set-Cookie", self.server.session + "; Path=/")
            self.end_headers()
            return
        self.send_response(200 if ok else 401)
        if ok:
            self.send_header("Content-Length", "3")
            self.send_header("Set-Cookie", "SID=fixture; Path=/")
        self.end_headers()
        if ok:
            self.wfile.write(b"Ok.")

    def do_GET(self):
        if self.path in ("/release", "/current", "/draft", "/redirect"):
            if self.path == "/redirect":
                self.send_response(302)
                self.send_header("Location", "/release")
                self.end_headers()
                self.wfile.write(b'{"tag_name":"v99.0.0"}')
                return
            self.send_response(200)
            self.end_headers()
            self.wfile.write(json.dumps({
                "tag_name": "v0.0.1" if self.path == "/current" else "v99.0.0",
                "body": "测试版本",
                "draft": self.path == "/draft",
            }).encode())
            return
        ok = (
            self.path.startswith("/api/v2/torrents/info?filter=")
            and self.headers.get("Cookie") == getattr(self.server, "session", "SID=fixture")
            and not getattr(self.server, "denied", False)
        )
        if hasattr(self.server, "cookies"):
            self.server.cookies.append(self.headers.get("Cookie"))
        self.send_response(200 if ok else 401)
        self.end_headers()
        if ok:
            self.wfile.write(b"[]")


def downloader(mock):
    return dict(MYMEDIA_VALKEY_URL="", MYMEDIA_QBITTORRENT_URL=f"http://127.0.0.1:{mock.server_port}",
                MYMEDIA_QBITTORRENT_USERNAME="tester", MYMEDIA_QBITTORRENT_PASSWORD="secret-value")


def degraded_playback(root, offline, movie, path):
    started = Event()
    release = Event()

    class SlowProbe(Probe):
        def do_GET(self):
            if not release.is_set():
                started.set()
                release.wait(12)
            else:
                super().do_GET()

    def diagnose():
        request = Request(api.base + "/manage/diagnostics", b"null",
                          {"Content-Type": "application/json"})
        return json.load(urlopen(request, timeout=12))

    with ThreadingHTTPServer(("127.0.0.1", 0), SlowProbe) as mock, server(root, 3, **downloader(mock)) as api:
        Thread(target=mock.serve_forever, daemon=True).start()
        try:
            with ThreadPoolExecutor(max_workers=1) as worker:
                diagnostic = worker.submit(diagnose)
                assert started.wait(5)
                playing = read_movie(api, movie, path)
                assert not diagnostic.done()
                failed = diagnostic.result()
            assert any(str(offline) in d and "不可读" in d for d in failed["directories"])
            check = failed["services"][0]
            assert check["provider"] == "qbittorrent" and not check["ok"] and check["timedOut"] and check["ms"] >= 4500
            assert any(e["category"] == "network" and e["warning"] and "qbittorrent 检测超时" in e["message"]
                       for e in failed["logs"]["events"])
            release.set()
            recovered = diagnose()["services"][0]
            assert recovered["ok"] and not recovered["timedOut"]
            mock.denied = True
            rejected = diagnose()["services"][0]
            assert not rejected["ok"] and not rejected["timedOut"]
            read_range(api, playing, path)
            api("WatchState", {"action": "close", "session": playing["session"]})
            print("Timeout during playback (ms)", check["ms"])
        finally:
            release.set()
            mock.shutdown()


def read_range(api, playing, path):
    request = Request(api.base + playing["url"], headers={"Range": "bytes=512-1023"})
    with urlopen(request, timeout=4) as response:
        assert response.status == 206 and response.read() == path.read_bytes()[512:1024]


def read_movie(api, movie, path):
    playing = api("Playback", {"itemId": movie, "player": "apple", "mode": "direct"})
    read_range(api, playing, path)
    return playing


def checkpoint_recovery(api, db, movie, path):
    playing = read_movie(api, movie, path)
    checkpoint = dict(action="progress", session=playing["session"], sequence=1, position=12, elapsed=10)
    assert api("WatchState", checkpoint)["affected"] == 1
    newer = dict(checkpoint, sequence=2, position=25, elapsed=20)
    # Fail the resume write after play_session was updated in the same statement.
    db.execute("""
        CREATE FUNCTION mymedia.reject_checkpoint() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'fixture connection failure' USING ERRCODE = '08006';
        END $$;
        CREATE TRIGGER reject_checkpoint BEFORE INSERT ON mymedia.resume
        FOR EACH ROW EXECUTE FUNCTION mymedia.reject_checkpoint()
    """)
    try:
        api("WatchState", newer, 503)
        read_range(api, playing, path)
        assert db.execute("""SELECT p.sequence,p.position,r.position FROM mymedia.play_session p
                             JOIN mymedia.resume r ON r.session=p.id WHERE p.id=%s""",
                          (playing["session"],)).fetchone() == (1, 12, 12)
    finally:
        db.execute("DROP TRIGGER reject_checkpoint ON mymedia.resume; DROP FUNCTION mymedia.reject_checkpoint()")
    with ThreadPoolExecutor(4) as pool:
        replies = list(pool.map(lambda request: api("WatchState", request), [newer, checkpoint, newer, newer]))
    assert sum(reply.get("affected", 0) for reply in replies) == 1
    assert api("WatchState", dict(action="resume", itemId=movie))["records"][0]["position"] == 25
    api("WatchState", dict(action="close", session=playing["session"]))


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


def background(api, db):
    endpoint = api.base + "/manage/background"

    def change(data=None, expected=200):
        request = Request(endpoint, json.dumps(data).encode(), {"Content-Type": "application/json"}) if data else endpoint
        try:
            snapshot = json.load(urlopen(request))
            assert expected == 200
            return snapshot
        except HTTPError as err:
            assert err.code == expected, (err.code, err.read())

    def controls():
        return [r["control"] for r in change()["recent"] if r["kind"] == "deep"]

    current = next(r for r in change()["limits"] if r["kind"]=="segment")
    schedule = dict(kind="segment", cron="15 2 * * *", minutes=30, revision=current["revision"])
    change(dict(schedule, minutes=0),400)
    change(dict(schedule, cron="broken"),400)
    window = next(w for w in change(schedule)["windows"] if w["kind"]=="segment")
    assert window["due"] and not window["open"]
    change(schedule,400)
    db.execute("UPDATE mymedia.work_limit SET due=now() WHERE kind='segment'")
    for _ in range(130):
        if db.execute("SELECT mymedia.in_window('segment')").fetchone()[0]:
            break
        time.sleep(.1)
    else:
        raise AssertionError("segment schedule did not open")
    change(dict(schedule,revision=current["revision"]+1,cron=""))
    # Startup tunes concurrency for the host and may advance each revision.
    revisions = {row["kind"]: row["revision"] for row in change()["limits"]}
    metadata = dict(kind="metadata", slots=0, cooldown=0, revision=revisions["metadata"], idle=True, retries=2, delay=30)
    change(metadata)
    db.execute("""UPDATE mymedia.catalog SET refreshed_at=now(),refresh_at=now()+interval '1 day',
        claim=NULL,claimed_until=NULL,note='已采集，部分资料待翻译'""")
    waiting = json.load(urlopen(endpoint + "?kind=metadata&bucket=queued"))
    assert waiting["pending"] == 2 and len(waiting["recent"]) == 2
    assert all(row["retry_at"] and not row["failures"] for row in waiting["recent"])
    change(dict(kind="metadata", action="priority", tokens=[r["control"] for r in waiting["recent"]], priority=3))
    db.execute("UPDATE mymedia.catalog SET note='已采集'")
    assert len(json.load(urlopen(endpoint + "?kind=metadata&bucket=done"))["recent"]) == 2
    db.execute("UPDATE mymedia.catalog SET refresh_at=now(),claim=NULL,claimed_until=NULL")
    for action, expected in [("pause","paused"),("priority","paused"),("resume","queued"),("cancel","cancelled"),("retry","queued")]:
        rows = [r for r in change()["recent"] if r["kind"] == "metadata"]
        assert len(rows)==2
        snapshot=change(dict(kind="metadata",action=action,tokens=[r["control"] for r in rows],priority=4 if action=="priority" else None))
        assert all(r["status"]==expected for r in snapshot["recent"] if r["kind"]=="metadata")
    change(dict(metadata, revision=metadata["revision"] + 1, slots=2))
    policy = dict(kind="deep", slots=2, cooldown=0, revision=revisions["deep"], idle=True, retries=1, delay=30)
    change(dict(policy, slots=5), 400)
    change(dict(policy, delay=1), 400)
    assert dict(policy, revision=policy["revision"] + 1) in change(policy)["limits"]
    change(policy, 400)
    db.execute("""INSERT INTO mymedia.deep_check(item_id,fingerprint,due)
        SELECT id,fingerprint,now()+interval '1 hour' FROM mymedia.catalog""")
    old = controls()
    assert len(old) == 2
    command = dict(kind="deep", tokens=old, action="pause")
    change(command)
    change(dict(command, action="resume", tokens=[old[0], controls()[0]]), 400)
    assert db.execute("SELECT count(*) FROM mymedia.deep_check WHERE status='paused'").fetchone()[0] == 2
    change(dict(command, action="priority", tokens=controls(), priority=9))
    change(dict(command, action="resume", tokens=controls()))
    assert db.execute("SELECT count(*) FROM mymedia.deep_check WHERE priority=9 AND status='queued'").fetchone()[0] == 2
    assert db.execute("SELECT mymedia.work_claim('deep',false), mymedia.work_claim('deep',true)").fetchone() == (True, False)
    db.execute("UPDATE mymedia.deep_check SET status='running', lease=gen_random_uuid()")
    assert not db.execute("SELECT mymedia.work_claim('deep',false)").fetchone()[0]
    old_lease = db.execute("SELECT lease FROM mymedia.deep_check LIMIT 1").fetchone()[0]
    change(dict(command, action="cancel", tokens=controls()))
    assert not db.execute("UPDATE mymedia.deep_check SET status='done' WHERE lease=%s", (old_lease,)).rowcount
    change(dict(command, action="retry", tokens=controls()))
    for status in ("queued", "failed"):
        db.execute("UPDATE mymedia.deep_check SET status='running', lease=gen_random_uuid()")
        db.execute("UPDATE mymedia.deep_check SET status='failed', lease=NULL")
        assert db.execute("SELECT count(*) FROM mymedia.deep_check WHERE status=%s AND failures=1", (status,)).fetchone()[0] == 2
        if status == "queued":
            assert all(r["retry_at"] for r in change()["recent"] if r["kind"] == "deep")
    db.execute("UPDATE mymedia.work_limit SET cooldown=30 WHERE kind='deep'")
    timed = json.load(urlopen(endpoint + "?kind=deep"))
    assert 0 < timed["cooldownLeft"] <= 30 and not db.execute("SELECT mymedia.work_ready('deep')").fetchone()[0]
    policy = dict(policy, revision=policy["revision"] + 1, idle=False)
    change(policy)
    assert db.execute("SELECT mymedia.work_claim('deep',true)").fetchone()[0]
    # Run real simultaneous FFmpeg jobs and abort them with their current leases.
    change(dict(command, action="retry", tokens=controls()))
    db.execute("UPDATE mymedia.library SET unavailable=roots")
    try:
        db.execute("UPDATE mymedia.deep_check SET due=now()")
        time.sleep(2)
        assert db.execute("SELECT count(*) FROM mymedia.deep_check WHERE status='queued' AND lease IS NULL").fetchone()[0] == 2
    finally:
        db.execute("UPDATE mymedia.library SET unavailable='{}'")
    for _ in range(120):
        rows = [r for r in change()["recent"] if r["kind"] == "deep"]
        if all(r["status"] == "running" and r["progress"] and r["total"] for r in rows) and len(rows) == 2:
            break
        time.sleep(.15)
    else:
        raise AssertionError(rows)
    change(dict(command, action="pause", tokens=controls()))
    change(dict(command, action="cancel", tokens=controls()))
    assert all(r["status"] == "cancelled" for r in change()["recent"] if r["kind"] == "deep")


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
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=s=96x64:r=5:d=60",
                    "-f", "lavfi", "-i", "sine=duration=60", "-c:v", "libx264", "-c:a", "aac",
                    str(a / "film.mp4")], check=True)
    (b / "series.mkv").write_bytes((a / "film.mp4").read_bytes())
    with ThreadingHTTPServer(("127.0.0.1", 0), Probe) as mock, server(root, 1, **downloader(mock)) as api:
        Thread(target=mock.serve_forever, daemon=True).start()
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
        odd = {"motion": True, "posterTint": False, "blur": 0.75,
               "sidebar": ["tasks", "movies"], "hidden": ["library"],
               "theme": None, "columns": "auto", "tint": [], "font": {"family": "自定义"},
               "custom": {"quotes": 'a,"b"\\c', "nested": [None, {}, [], True, 1.25, "", ""]},
               "_extensions": ["client"]}
        assert update(odd, 2) == 200
        assert json.load(urlopen(address)) == {"settings": odd, "revision": 3}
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
        reply = api("Services", dict(action="list"))
        assert reply["services"] == [{"provider": name, "hasSecret": True} for name in ("qbittorrent", "integrations")]
        cfg = dict(provider="qbittorrent", endpoint="http://127.0.0.1:1", username="another", secret="wrong")
        api("Services", dict(cfg, action="test"))
        for session in ("SID=fixture", "QBT_SID_host=fixture"):
            mock.session = session
            api("Services", dict(cfg, action="test"))
        for session in ("SID=", "unrelated=fixture"):
            mock.session = session
            api("Services", dict(cfg, action="test"), 400)
        del mock.session
        mock.reject_login = True
        api("Services", dict(cfg, action="test"), 400)
        mock.reject_login = False
        for action in ("save", "verify_save", "remove"):
            api("Services", dict(cfg, action=action), 400)
        for retired in ("sublarr", "ani-rss", "redis", "valkey", "qbittorrent"):
            db.execute("INSERT INTO mymedia.services VALUES (%s, %s, 'tester', 'obsolete')",
                       (retired, cfg["endpoint"]))
        assert api("Services", {"action": "list"}) == reply
        diagnosis = Request(api.base + "/manage/diagnostics", b"null",
                            {"Content-Type": "application/json"})
        health = json.load(urlopen(diagnosis, timeout=10))
        assert health["services"][0]["ok"] and health["services"][0]["provider"] == "qbittorrent"
        assert "secret-value" not in json.dumps(health)
        assert sorted(health["summary"]["providers"]) == ["integrations", "qbittorrent"]
        assert any(e["category"] == "network" for e in health["logs"]["events"])
        lib = {"name": "电影", "kind": "movie", "language": "zh-CN", "roots": [str(a)]}
        api("CreateLibrary", dict(lib, language=""), 400)
        api("ManageTask", {"action": "scan", "priority": 11}, 400)
        api("ManageTask", {"action": "pause", "ids": ["a"] * 101}, 400)
        for bad in [
            {"provider": "unknown"},
            {"provider": "tmdb", "secret": "a\nb"},
            {"provider": "qbittorrent", "endpoint": "http://example.invalid/?query=1"},
            {"provider": "bangumi", "action": "unknown"},
        ]:
            api("Services", {"action": "save", **bad}, 400)
        first = api("CreateLibrary", lib)["id"]
        api("CreateLibrary", lib, 409)
        api("ScanRules", {"libraryId": first, "action": "unknown"}, 400)
        for invalid in [{"refreshDays": 3651}, {"globs": "["}]:
            api("ScanRules", {"libraryId": first, "action": "preview", **invalid}, 400)
        parent = wait_for(api, "completed")["id"]
        # An expired protection session must be renewed by the integration
        # service before the scan may trust the download list.
        mock.session = "SID=renewed"
        mock.cookies = []
        second = api(
            "CreateLibrary", dict(lib, name="剧集", kind="series", roots=[str(b)])
        )["id"]
        assert wait_for(api, "completed")["library"] == "剧集"
        assert mock.cookies[:2] == ["SID=fixture", "SID=renewed"], mock.cookies
        background(api, db)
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
        for invalid_name in ["../{title}", "{title}/../file", "{title}/.hidden/file", "{title}/{unknown}"]:
            api("UpdateLibrary", dict(plan, naming=invalid_name), 400)
        nested = "{title} ({year})/{title} {tags}"
        api("UpdateLibrary", dict(plan, naming=nested))
        assert api("ListLibraries")["libraries"][0]["naming"] == nested
        assert api("ListLibraries")["libraries"][1]["naming"] == "{flat}{title}"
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
        movie = api("Catalog", {"libraryId": first})["items"][0]["id"]
        mock.shutdown()
    b.rename(root / "gone")
    with server(root, 1) as api, server(root, 2) as peer:
        assert peer("GetStatus")["serverName"] == "测试"
        task_for(db, "cron")
        assert db.execute(
            "SELECT count(*) FROM mymedia.scan WHERE trigger_kind='cron'"
        ).fetchone() == (1,)
        assert api("ListLibraries")["libraries"][1]["unavailable"] == [str(b)]
        checkpoint_recovery(api, db, movie, a / "film.mp4")
    degraded_playback(root, b, movie, a / "film.mp4")
    (root / "gone").rename(b)
    with server(root, 1) as api:
        task_for(db, "recovery")
        assert not api("ListLibraries")["libraries"][1].get("unavailable")
        playing = read_movie(api, movie, a / "film.mp4")
        api("WatchState", {"action": "close", "session": playing["session"]})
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
        if os.getenv("MYMEDIA_TEST_VALKEY"):
            import valkey

            cache = valkey.Valkey.from_url(os.environ["MYMEDIA_TEST_VALKEY"])
            key = "immich:sample:" + secrets.token_hex(12)
            assert cache.set(key, "keep", ex=90, nx=True)
            api("UpdateSettings", {"clearCache": True})
            assert "读写正常" in api("Services", {"action": "valkey"})["result"]
            assert cache.get(key) == b"keep" and cache.ttl(key) > 0
            assert not list(cache.scan_iter("mymedia:v1:probe:*"))
            cache.delete(key)

    # Service inventory must not disclose credentials or probe arbitrary dependencies.
    deps = ["metadata", "translation", "translation-fallback",
            "metadata-translation", "release", "inspector", "organizer", "subtitles", "apprise"]
    keys = {name: name.upper().replace("-", "_") for name in deps}
    managed = {f"MYMEDIA_{key}_URL": "http://127.0.0.1:1/private" for key in keys.values()}
    managed.update({f"MYMEDIA_{keys[name]}_TOKEN": "private-fixture-token" for name in [*deps[:3], "subtitles"]})
    with server(root, 1, MYMEDIA_VALKEY_URL="valkey://user:private@127.0.0.1:1/0",
                MYMEDIA_TMDB_API_KEY="  private  ", MYMEDIA_BANGUMI_TOKEN="private", **managed) as api:
        rows = api("Services", {"action": "list"})["services"]
        assert "private" not in json.dumps(rows)
        assert len({r["provider"] for r in rows}) == len(rows)
        services = {r["provider"]: r for r in rows}
        assert "subscriptions" not in services
        assert not {"tmdb", "bangumi"}.intersection(services)
        for name in [*deps, "integrations", "valkey"]:
            row = services[name]
            assert not row.get("endpoint") and not row.get("username")
            assert bool(row.get("hasSecret")) == (name not in ("inspector", "organizer"))
            api("Services", dict(action="save", provider=name, secret="override"), 400)
        summary = json.load(urlopen(api.base + "/manage/summary", timeout=5))
        assert sorted(summary["providers"]) == sorted(services)
    with server(root, 1, MYMEDIA_VALKEY_URL="") as api:
        for provider in ("qbittorrent", "tmdb", "unknown"):
            api("Services", dict(action="test", provider=provider), 400)
    for address in ("redis://127.0.0.1:1", "valkey://203.0.113.1:6379"):
        with server(root, 1, MYMEDIA_VALKEY_URL=address) as api:
            api("Services", {"action": "valkey"}, 400)
            assert not api("Services", {"action": "list"}).get("services")

    # Only the configured peer receives a credential probe. The browser cannot
    # supply a different destination or change the token used for the RPC.
    with ThreadingHTTPServer(("127.0.0.1", 0), MetadataProbe) as metadata:
        token = secrets.token_hex(16)
        metadata.requests = []
        Thread(target=metadata.serve_forever, daemon=True).start()
        with server(root, 1, MYMEDIA_METADATA_URL=f"http://127.0.0.1:{metadata.server_port}",
                    MYMEDIA_METADATA_TOKEN=token) as api:
            probe = dict(provider="tmdb", action="test", endpoint="http://127.0.0.1:1",
                         secret="browser-override")
            for result, status in [(200, 200), (503, 400), (401, 400)]:
                metadata.result = result
                api("Services", probe, status)
            assert metadata.requests == [(f"Bearer {token}", b"\x0a\x04tmdb")] * 3
        metadata.shutdown()

    def degraded(address):
        with server(root, 1, MYMEDIA_VALKEY_URL=address) as api:
            start = time.monotonic()
            assert "已跳过" in api("Services", {"action": "valkey"})["result"]
            assert time.monotonic() - start < 2
            assert len(api("ListLibraries")["libraries"]) == 2
            job = api("ManageTask", {"action": "scan", "id": first})["id"]
            assert wait_for(api, "completed", job)["files"] == 1

    with socket.socket() as hung:
        hung.bind(("127.0.0.1", 0))
        address = f"valkey://127.0.0.1:{hung.getsockname()[1]}"
        hung.listen()
        degraded(address)
    degraded(address)
    if os.getenv("MYMEDIA_TEST_READONLY_VALKEY"):
        degraded(os.environ["MYMEDIA_TEST_READONLY_VALKEY"])
        with server(root, 1, MYMEDIA_VALKEY_URL=os.environ["MYMEDIA_TEST_READONLY_VALKEY"]) as api:
            api("Services", dict(action="test", provider="valkey"), 400)
    print("Operations OK: cache, services, cron, dependency, batch rollback, recovery")
    with ThreadingHTTPServer(("127.0.0.1", 0), Probe) as releases:
        Thread(target=releases.serve_forever, daemon=True).start()
        for route, expected in [("/release", "available"), ("/current", "current"),
                                ("/draft", "failed"), ("/redirect", "failed"), ("/offline", "failed")]:
            with server(root, 1, MYMEDIA_RELEASE_URL=f"http://127.0.0.1:{releases.server_port}"+route) as api:
                for _ in range(80):
                    with urlopen(api.base + "/manage/release", timeout=3) as response:
                        assert response.headers["Cache-Control"] == "no-store"
                        release = json.load(response)
                    if release["state"]==expected:
                        break
                    time.sleep(.1)
                assert release == json.load(urlopen(api.base + "/manage/summary"))["release"]
                assert release["state"]==expected and int(release["built"])>0 and release["api"]==1
                assert release["running"]==api("GetStatus")["version"] and release["checked"]
                if expected=="available":
                    assert release["tag"]=="v99.0.0" and release["notes"]=="测试版本"
        releases.shutdown()
    print("Version monitor OK")
