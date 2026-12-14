"""Smoke-test two server processes against a disposable empty or v1 database."""

import json
import os
import signal
import socket
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from pathlib import Path
from urllib.request import Request, urlopen
from urllib.error import HTTPError
import psycopg

repo = Path(__file__).resolve().parents[1]
url = os.environ["MYMEDIA_TEST_DATABASE_URL"]
if not url.startswith(("postgresql://", "postgres://")):
    raise ValueError("Use a complete PostgreSQL URL including host, port, role and test database")


@contextmanager
def server(root, number):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        bind = "127.0.0.1:" + str(sock.getsockname()[1])
    env = dict(
        os.environ,
        MYMEDIA_DATA_DIR=str(root / str(number)),
        MYMEDIA_MEDIA_ROOT=str(root / "media"),
        MYMEDIA_DATABASE_URL=url,
        MYMEDIA_BIND=bind,
        MYMEDIA_SCAN_RETRIES="1",
        MYMEDIA_SCAN_RETRY_SECONDS="2",
    )
    p = subprocess.Popen([repo / "server/target/debug/mymedia"], cwd=repo, env=env)
    try:

        def call(method, data=None, expected=200, origin=None):
            headers = {
                "Content-Type": "application/json",
                "Connect-Protocol-Version": "1",
            }
            if origin:
                headers["Origin"] = origin
            req = Request(
                f"http://{bind}/mymedia.v1.SystemService/{method}",
                json.dumps(data or {}).encode(),
                headers,
            )
            try:
                with urlopen(req, timeout=8) as r:
                    assert expected == r.status
                    return json.load(r)
            except HTTPError as e:
                assert expected == e.code, (e.code, e.read())

        for _ in range(100):
            try:
                with urlopen(f"http://{bind}/healthz", timeout=1) as r:
                    assert r.read() == b"ok"
                break
            except OSError:
                time.sleep(0.05)
        else:
            raise RuntimeError("server never started")
        yield call
    finally:
        if p.poll() is None:
            p.send_signal(signal.SIGINT)
            try:
                p.wait(timeout=4)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()


def wait_for(call, expected, task_id="", *, retry=False):
    for _ in range(130):
        tasks = call("ListTasks", dict(id=task_id)).get("tasks", [])
        if tasks and tasks[0]["status"] == expected:
            if not retry or tasks[0].get("reason"):
                return tasks[0]
        time.sleep(0.1)
    raise AssertionError(tasks)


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
    config = dict(serverName="Test", cacheGib=10, apply=True)
    with server(root, 1) as first, server(root, 2) as second:
        first("Configure", config, 403, "https://example.invalid")
        first("Configure", dict(apply=False))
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
        db.execute("update mymedia.schema_version set version=99")
        assert first("GetStatus")["database"] == "incompatible"
        first("Configure", config, 400)
        first("ListLibraries", {}, 400)
        db.execute("update mymedia.schema_version set version=3")
        lib = dict(name="Film", kind="movie", language="zh-CN", roots=[str(a), str(b)])
        for paths in [[str(root)], [str(a), str(a)], [str(a / "link")]]:
            first("CreateLibrary", dict(lib, roots=paths), 400)
        library = first("CreateLibrary", lib)["id"]
        assert wait_for(second, "completed")["files"] == 2
        b.rename(root / "hidden")
        task = first("ManageTask", dict(id=library, action="scan"))["id"]
        queued = wait_for(first, "queued", task, retry=True)
        assert "自动重试" in queued["reason"] and queued["attempts"] == 1
        assert first("ManageTask", dict(id=library, action="scan"))["id"] == task
        assert wait_for(first, "failed")["attempts"] == 2
        (root / "hidden").rename(b)
        first("ManageTask", dict(id=task, action="retry"))
        assert wait_for(first, "completed")["files"] == 2
        db.execute("UPDATE mymedia.scan SET status='paused' WHERE id=%s", (task,))
        with ThreadPoolExecutor(6) as ex:
            assert {
                x["id"]
                for x in ex.map(
                    lambda _: first("ManageTask", dict(id=library, action="scan")),
                    range(6),
                )
            } == {task}
    with server(root, 1) as restarted:
        assert restarted("ListLibraries")["libraries"][0]["roots"] == lib["roots"]
        assert wait_for(restarted, "paused")["id"] == task
        restarted("ManageTask", dict(id=task, action="resume"))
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
        assert recovered("ListTasks", dict(id=task))["tasks"] == [resumed]
    # Recreate the v2 shape and verify automatic upgrade without setup.
    db.execute("ALTER TABLE mymedia.scan DROP COLUMN retries, DROP COLUMN retry_at")
    db.execute("UPDATE mymedia.schema_version SET version=2")
    with server(root, 1) as upgrading:
        for _ in range(60):
            if upgrading("GetStatus").get("initialized"):
                break
            time.sleep(0.05)
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (3,)
        b.rename(root / "hidden")
        task = upgrading("ManageTask", dict(id=library, action="scan"))["id"]
        wait_for(upgrading, "queued", task, retry=True)
    (root / "hidden").rename(b)
    with server(root, 1) as restarted, server(root, 2) as peer:
        done = wait_for(restarted, "completed")
        assert done["id"] == task and done["files"] == 2 and done["attempts"] == 2
        assert not done.get("reason")
        b.rename(root / "hidden")
        task = peer("ManageTask", dict(id=library, action="scan"))["id"]
        wait_for(peer, "queued", task, retry=True)
        healthy = root / "media/healthy"
        healthy.mkdir()
        (healthy / "film.mkv").touch()
        peer("CreateLibrary", dict(lib, name="Healthy", roots=[str(healthy)]))
        assert wait_for(peer, "completed")["library"] == "Healthy"
        assert peer("ListTasks", dict(id=task))["tasks"][0]["attempts"] == 1
        peer("ManageTask", dict(id=task, action="pause"))
        assert not wait_for(restarted, "paused", task).get("reason")
        peer("ManageTask", dict(id=task, action="cancel"))
        (root / "hidden").rename(b)
        time.sleep(2.1)
        assert wait_for(restarted, "cancelled", task)["attempts"] == 1
    print(
        "M1 OK: schema lock, version guard, roots, scans, offline retry, deduplication and restart"
    )
