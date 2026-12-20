"""Exercise maintenance policies against a disposable PostgreSQL service."""

import json
import subprocess
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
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
    settings = {"MYMEDIA_APPRISE_URL": f"http://127.0.0.1:{endpoint.server_port}"}
    with server(root, 1, **settings) as api:
        api("Configure", dict(serverName="Maintenance", cacheGib=1, apply=True))
        config = dict(action="save", key="temporary", tag="", enabled=True, success=True, failure=True)
        with urlopen(Request(api.base + "/manage/apprise", json.dumps(config).encode(),
                             {"Content-Type": "application/json"})) as response:
            assert json.load(response)["enabled"]
        library = api("CreateLibrary", dict(name="Movies", kind="movie", language="zh-CN",
                                            roots=[str(source), str(target)]))["id"]
        wait_for(api, "completed")
        status = manage(api)
        assert not status["settings"]["ordered"] and not status["libraries"][0]["rule"]
        assert manage(api, action="ordered", enabled=True)
        assert manage(api)["settings"]["ordered"]
        db.execute("UPDATE mymedia.catalog SET refresh_hold='paused'")
        assert not db.execute("SELECT mymedia.dependencies_ready(id,'deep') FROM mymedia.catalog").fetchone()[0]
        db.execute("UPDATE mymedia.catalog SET refresh_hold=NULL,refresh_at=NULL")
        assert db.execute("SELECT mymedia.dependencies_ready(id,'deep') FROM mymedia.catalog").fetchone()[0]
        assert manage(api, action="rule", id=library, source=str(source), target=str(target), mode="link")
        # Simulate an already settled download without waiting for two minutes.
        db.execute("UPDATE mymedia.organize_rule SET since=now()-interval '4 minutes'")
        db.execute("""UPDATE mymedia.catalog SET added_at=now()-interval '3 minutes',
                      fields='{"title":"Organized"}',note='已采集' WHERE path=%s""", (str(movie),))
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
    with server(root, 1, **settings):
        for _ in range(10):
            if db.execute("SELECT count(*) FROM mymedia.notice WHERE status='已发送' AND attempts=2").fetchone()[0]:
                break
            time.sleep(1)
        else:
            raise AssertionError("Delivery did not survive restart")
        assert len(endpoint.messages) >= 2 and str(movie) not in str(endpoint.messages)
    endpoint.shutdown()
    endpoint.server_close()
    print("Maintenance OK: dependencies, notification recovery, explicit hard-link rule and disable")
