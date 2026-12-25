"""Real FFmpeg and PyAV, isolated PostgreSQL, local qBittorrent response fixture."""

import json
import os
import shutil
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from typing import ClassVar
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import av
import psycopg
from coverage_suites import run_mac_probe
from harness import server, url, wait_for, wait_for_idle_library


class TorrentFixture(BaseHTTPRequestHandler):
    paths: ClassVar[list[Path]] = []
    unavailable = False
    queries: ClassVar[list[str]] = []

    def log_message(self, *_):
        pass

    def do_GET(self):
        self.queries.append(self.path)
        if self.unavailable:
            self.send_error(503)
            return
        if self.path == "/api/v2/torrents/info?filter=incomplete":
            payload = []
        elif self.path == "/api/v2/torrents/info?filter=all":
            payload = [
                {"state": "uploading", "progress": 1, "content_path": str(p)}
                for p in self.paths
            ]
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(payload).encode())


def request(address, data=None, expected=200):
    req = Request(
        address,
        None if data is None else json.dumps(data).encode(),
        {"Content-Type": "application/json"},
    )
    try:
        with urlopen(req, timeout=30) as response:
            assert response.status == expected, (response.status, response.read())
            return json.load(response)
    except HTTPError as error:
        assert error.code == expected, (error.code, error.read())
        return error.read().decode()


def until(condition, timeout=25):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if condition():
            return
        time.sleep(0.05)
    raise AssertionError(condition)


def generate(root):
    media = root / "media"
    season = media / "season"
    season.mkdir(parents=True)
    # The same moving intro appears at 4 and 8 seconds, encoded differently.
    for i in (1, 2):
        subprocess.run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x90:d=20:r=4",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=8192:cl=mono:d=86",
                "-vf",
                f"tpad=start_duration={4 * i}:stop_duration={66 - 4 * i}",
                "-threads",
                "1",
                "-c:v",
                "libx264",
                "-crf",
                str(16 + i),
                "-c:a",
                "aac",
                str(season / f"Lake.S01E0{i}.mp4"),
            ],
            check=True,
        )
    # Limit only the initial audio fingerprint reader, leaving actual extraction,
    # cancellation and subsequent analysis in the real service and FFmpeg.
    wrapper = root / "ffmpeg"
    wrapper.write_text("""#!/bin/sh
case "$*" in
  *s16le*pipe:1*) if [ -f "$M7_SLOW" ]; then
     touch "$M7_SLOW.started"
     exec "$M7_FFMPEG" -readrate 2 "$@"
  fi;;
esac
exec "$M7_FFMPEG" "$@"
""")
    wrapper.chmod(0o700)
    (root / "slow").touch()
    return season


def exercise(root, db, api, season, qb):
    api("Configure", {"apply": True, "serverName": "M7", "cacheGib": 1})
    lib = api(
        "CreateLibrary",
        {
            "name": "M7",
            "roots": [str(season)],
            "provider": "local",
            "kind": "series",
            "language": "zh-CN",
        },
    )["id"]

    def scan():
        wait_for(
            api, "completed", api("ManageTask", {"action": "scan", "id": lib})["id"]
        )
        until(
            lambda: (
                not db.execute(
                    "SELECT EXISTS(SELECT FROM mymedia.catalog WHERE library_id=%s AND refresh_at IS NOT NULL)",
                    (lib,),
                ).fetchone()[0]
            )
        )

    def videos():
        return {Path(i["path"]): i for i in api("Catalog", {"libraryId": lib})["items"]}

    scan()
    original = {p: p.read_bytes() for p in season.iterdir()}
    first, second = sorted(original)
    first_id = videos()[first]["id"]

    def play(path, download=False):
        return api(
            "Playback",
            {
                "itemId": videos()[path]["id"],
                "player": "apple",
                "mode": "direct",
                "download": download,
            },
        )

    def close(session):
        api("WatchState", {"action": "close", "session": session["session"]})

    def verify_play(path):
        session = play(path)
        try:
            req = Request(api.base + session["url"], headers={"Range": "bytes=0-1023"})
            with urlopen(req, timeout=10) as res:
                assert res.status == 206 and res.read() == original[first][:1024]
        finally:
            close(session)

    base = api.base + "/manage/"
    deep = base + "deep/" + lib
    segment = base + "segments/" + first_id
    hashes = base + "duplicates/" + lib
    limits = request(base + "background")["limits"]
    revision = next(row["revision"] for row in limits if row["kind"] == "deep")
    request(
        base + "background", {"kind": "deep", "slots": 2, "cooldown": 0, "revision": revision}
    )
    state = request(segment)
    assert (
        request(
            segment,
            {
                "action": "analyze",
                "season": True,
                "revision": state["revision"],
                "generation": state["generation"],
            },
        )["applied"]
        == 2
    )
    until(lambda: (root / "slow.started").is_file())
    request(
        deep,
        {"item": first_id, "revision": int(videos()[first]["revision"]), "delay": 0},
    )

    def states():
        return db.execute("""SELECT (SELECT status FROM mymedia.deep_check),
          (SELECT count(*) FROM mymedia.segment_analysis WHERE status='running'),
          (SELECT count(*) FROM mymedia.segment_analysis WHERE status='queued')""").fetchone()

    until(lambda: states() == ("running", 1, 1))
    (root / "slow").unlink()
    begin = time.monotonic()
    playback = play(first)
    bundle = play(second, True)

    def measure():
        elapsed = {}

        def sample():
            status, running, queued = states()
            if status == "queued":
                elapsed.setdefault("deep", time.monotonic() - begin)
            if not running and queued == 2:
                elapsed.setdefault("segment", time.monotonic() - begin)
            return len(elapsed) == 2

        until(sample, 10)
        return elapsed

    def verify_hash():
        for _ in range(2):
            assert not request(hashes, {})["done"]
        assert request(hashes, {})["done"]
        rows = db.execute("SELECT DISTINCT digest FROM mymedia.file_digest").fetchall()
        assert len(rows) == 2

    def download():
        with urlopen(api.base + bundle["url"], timeout=10) as response:
            assert response.read() == original[second]

    with ThreadPoolExecutor(4) as pool:
        pause = pool.submit(measure)
        loads = [pool.submit(f) for f in (verify_hash, download, scan)]
        with av.open(api.base + playback["url"], timeout=10) as stream:
            for target in (4, 12, 24, 56, 76):
                stream.seek(target * av.time_base)
                frame = next(f for f in stream.decode(video=0) if f.time >= target)
                assert frame.time - target < 0.26
        for job in loads:
            job.result()
        times = pause.result()
    assert states() == ("queued", 0, 2)
    close(bundle)
    close(playback)
    stopped = time.monotonic()
    resumed = {}

    def resumed_tasks():
        status, running, queued = states()
        if status in ("running", "done"):
            resumed.setdefault("deep", time.monotonic() - stopped)
        if running or queued < 2:
            resumed.setdefault("segment", time.monotonic() - stopped)
        return len(resumed) == 2

    until(resumed_tasks)
    print("yield and resume seconds", times, resumed, flush=True)
    # Resume latency was checked above. Allow the full FFmpeg pass and both
    # fingerprint jobs to finish on shared runners, reporting stalled states.
    started = time.monotonic()
    last = None
    while True:
        state = states()
        if state != last:
            print("analysis (deep, running, queued)", state,
                  round(time.monotonic() - started, 1), flush=True)
            last = state
        if state == ("done", 0, 0):
            break
        if state[0] == "failed" or time.monotonic() - started > 180:
            detail = db.execute("SELECT status,findings FROM mymedia.deep_check").fetchall()
            segments = db.execute("SELECT status,updated FROM mymedia.segment_analysis").fetchall()
            raise AssertionError((state, detail, segments))
        time.sleep(0.2)
    candidates = db.execute("""SELECT c.path,s.status,s.candidates FROM mymedia.segment_analysis s
        JOIN mymedia.catalog c ON c.id=s.item_id ORDER BY c.path""").fetchall()
    for i, (path, status, marks) in enumerate(candidates, 1):
        assert (
            status == "done"
            and len(marks) == 1
            and abs(marks[0]["start"] - 4 * i) <= 0.5
        ), (path, status, marks)
    report = request(deep)[0]
    issues = {f["kind"]: f["at"] for f in report["findings"]}
    assert {"冻结", "黑屏", "静音"} <= issues.keys(), report
    target = issues["黑屏"]
    assert abs(target - 24) < 1, report
    review = play(first)
    try:
        with av.open(api.base + review["url"], timeout=10) as stream:
            stream.seek(int(target * av.time_base))
            frame = next(f for f in stream.decode(video=0) if f.time >= target)
            assert frame.time - target < 0.26
            assert max(bytes(frame.planes[0])[: frame.width]) < 32
    finally:
        close(review)
    assert all(p.read_bytes() == data for p, data in original.items())
    print("fingerprints, deep review", candidates, issues, flush=True)
    if os.getenv("MYMEDIA_M7_SWIFT"):
        before = db.execute("SELECT count(*) FROM mymedia.resume").fetchone()
        run_mac_probe(
            [
                "swift",
                "test",
                "--disable-automatic-resolution",
                "--filter",
                "liveDeepReview",
            ],
            cwd=Path(__file__).resolve().parents[1] / "apple",
            env=dict(
                os.environ,
                MYMEDIA_M7_URL=api.base,
                MYMEDIA_M7_LIBRARY=lib,
                MYMEDIA_M7_CLIP=first_id,
            ),
            check=True,
        )

        assert db.execute("SELECT count(*) FROM mymedia.resume").fetchone() == before
    config = {
        "provider": "qbittorrent",
        "endpoint": f"http://127.0.0.1:{qb.server_port}",
    }
    api("Services", dict(config, action="save"))
    # The protection checks need a destination outside the source directory.
    db.execute("""UPDATE mymedia.library SET naming='{title}',rules='{"watch":false}' WHERE id=%s""", (lib,))
    files = base + "files/" + lib
    sub = first.with_suffix(".zh.srt")
    sub.write_text("1\n00:00:00,000 --> 00:00:00,800\n字幕\n")
    scan()

    def preview(action, expected=200):
        wait_for_idle_library(db, lib)
        item = videos()[first]
        return request(
            files,
            {
                "action": action,
                "scope": "version",
                "items": [{"id": item["id"], "revision": int(item["revision"])}],
            },
            expected,
        )

    def execute(plan, expected=200):
        return request(
            files + "/execute",
            {
                "token": plan["token"],
                "confirm": "确认永久删除" if plan["action"] == "delete" else "确认执行",
            },
            expected,
        )

    for action in ("copy", "move", "link", "delete"):
        plan = preview(action)
        TorrentFixture.paths = [first]
        assert "保护" in preview(action, 400)
        assert "保护" in execute(plan, 400)
        TorrentFixture.paths = []
        execute(plan, 400)
        assert first.read_bytes() == original[first] and sub.exists()
    TorrentFixture.paths = [season]
    assert "保护" in preview("delete", 400)
    TorrentFixture.paths = [sub]
    assert "保护" in preview("move", 400)
    TorrentFixture.paths = []
    TorrentFixture.unavailable = True
    assert "下载器不可用" in preview("delete", 400)
    TorrentFixture.unavailable = False
    for action in ("copy", "link", "move"):
        plan = preview(action)
        target = Path(next(f["target"] for f in plan["files"] if f["item"]))
        TorrentFixture.paths = [target.parent]
        assert "保护" in execute(plan, 400)
        TorrentFixture.paths = [second]
        plan = preview(action)
        if action == "move":
            # A missing but live row must reject the whole operation before
            # the subtitle moves. A removed copy may release the same name.
            prior = db.execute(
                "SELECT id FROM mymedia.catalog WHERE library_id=%s AND path=%s AND removed",
                (lib, str(target)),
            ).fetchone()[0]
            db.execute(
                "UPDATE mymedia.catalog SET removed=false,missing_since=now() WHERE id=%s",
                (prior,),
            )
            assert "目标路径" in execute(plan, 400)
            assert sub.is_file() and first.is_file()
            db.execute(
                "UPDATE mymedia.catalog SET removed=true,missing_since=NULL WHERE id=%s",
                (prior,),
            )
            plan = preview(action)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(b"occupied")
        execute(plan, 400)
        assert (
            target.read_bytes() == b"occupied" and first.read_bytes() == original[first]
        )
        target.unlink()
        plan = preview(action)
        assert execute(plan)["completed"] == 2
        target_sub = target.with_suffix(".zh.srt")
        assert target_sub.is_file() and target.read_bytes() == original[first]
        scan()
        verify_play(target)
        if action == "move":
            assert videos()[target]["id"] == first_id
            assert db.execute(
                "SELECT removed AND path<>%s FROM mymedia.catalog WHERE id=%s",
                (str(target), prior),
            ).fetchone()[0]
        if action != "move":
            verify_play(first)
            assert target.samefile(first) == (action == "link")
        # The file watcher may start a follow-up scan after the explicit scan.
        # Execution requires an idle library, including for undo.
        until(lambda: not db.execute(
            "SELECT EXISTS(SELECT FROM mymedia.scan WHERE library_id=%s AND status='running')",
            (lib,),
        ).fetchone()[0])
        undo = request(files + "/undo/" + plan["token"], {})
        assert execute(undo)["completed"] == 2
        scan()
        verify_play(first)
        assert not target.exists() and not target_sub.exists() and sub.is_file()
        assert second.read_bytes() == original[second]
        assert first.read_bytes() == original[first]
    assert "/api/v2/torrents/info?filter=all" in TorrentFixture.queries
    assert not request(base + "playback")
    print("seeding, downloader failure, conflict, play and undo OK")


if __name__ == "__main__":
    with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
        if (
            not __debug__
            or not db.info.dbname.startswith("mymedia_test")
            or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
        ):
            raise RuntimeError("Expected empty disposable mymedia_test database")
        root = Path(tmp).resolve()
        season = generate(root)
        with ThreadingHTTPServer(("127.0.0.1", 0), TorrentFixture) as qb:
            thread = Thread(target=qb.serve_forever, daemon=True)
            thread.start()
            try:
                with server(
                    root,
                    1,
                    PATH=str(root) + os.pathsep + os.environ["PATH"],
                    M7_SLOW=str(root / "slow"),
                    M7_FFMPEG=shutil.which("ffmpeg"),
                ) as api:
                    exercise(root, db, api, season, qb)
            finally:
                qb.shutdown()
                thread.join()
