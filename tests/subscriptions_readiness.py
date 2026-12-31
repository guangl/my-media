"""Check delivery receipts through the real gateway and a fresh PostgreSQL library."""

import json
import shutil
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Event, Thread
from time import monotonic, sleep
from pathlib import Path
from uuid import UUID
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from acquisition_storage import check_storage
from harness import server, url, wait_for, wait_for_idle_library


def identity(video):
    stat = video.stat()
    receipt = [stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime_ns]
    stamp = [*receipt[:3], *divmod(stat.st_mtime_ns, 10**9), *divmod(stat.st_ctime_ns, 10**9), 0]
    return receipt, ":".join(map(str, stamp))


def seed(db, media):
    """Use real device/inode stamps but synthetic probes and completed worker records."""
    libraries = {}
    cases = {}
    for kind, folder, language, provider in [
        ("movie", "movie", "en-GB", "tmdb"),
        ("series", "series", "zh-CN", "tvmaze"),
        ("av", ".private-video", "zh-TW", "av"),
    ]:
        root = media / folder
        root.mkdir()
        (root / ".media-subscriptions-root").touch()
        category = "series" if kind == "series" else "movie"
        library = db.execute(
            """INSERT INTO mymedia.library(name,kind,language,provider,roots)
               VALUES (%s,%s,%s,%s,%s) RETURNING id""",
            (kind, category, language, provider, [str(root)]),
        ).fetchone()[0]
        libraries[kind] = library, root, language, provider

    def add(tag, expected, kind="movie", *, info=None, fields=None, season="2", episode="3",
            removed=False, note="已采集", link=None):
        library, root, language, provider = libraries[kind]
        video = root / (tag + ".mkv")
        if link:
            video.hardlink_to(root / (link + ".mkv"))
        else:
            video.write_bytes(b"receipt fixture")
        receipt, stamp = identity(video)
        cases[tag] = kind, receipt, expected
        probe = {
            "video": "hevc",
            "width": 1920,
            "height": 1080,
            "duration": 90,
            "audio": ["aac"],
            "subtitleTarget": language,
        }
        labels = {
            "title": "Coast",
            "summary": "A journey to the sea. PrivateSentinel",
            "original": "海への旅",
            "actors": "山田さん",
            "genres": "Drama",
        }
        if kind != "movie":
            labels.update(summary="一场前往海边的旅程。", genres="剧情", language="en", country="US")
        if kind == "av":
            labels.update(title="TEST-123", summary="一場前往海邊的旅程。", genres="劇情")
        if kind == "series":
            labels.update(episodeTitle="BBC", episodeSummary="旅行从这里开始。")
        else:
            season = episode = ""
        labels.update(fields or {})
        probe.update(info or {})
        keys = ("title", "summary", "original", "actors", "genres", "language", "country", "episodeTitle", "episodeSummary")
        item = db.execute(
            """INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,series,season,episode,
                   year,technical,problem,provider,external_id,meta_title,meta_summary,meta_original,meta_actors,
                   meta_genres,meta_language,meta_country,meta_episode_title,meta_episode_summary,
                   probe_present,probe_video,probe_width,probe_height,probe_duration,probe_audio,probe_subtitle_target,
                   probe_chinese,probe_sidecar,note,removed,refreshed_at,refresh_at)
               VALUES (%s,%s,%s,%s,'Fixture',%s,%s,'2025','video','',%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,
                       true,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,now(),now()+interval '1 day') RETURNING id""",
            (library, str(root), str(video), stamp, season, episode, provider, tag,
             *(labels[k] if isinstance(labels.get(k), str) else None for k in keys),
             probe["video"], probe["width"], probe["height"], probe["duration"], probe["audio"],
             probe["subtitleTarget"], probe.get("chinese"), probe.get("sidecar"), note, removed),
        ).fetchone()[0]
        for key, text in labels.get("_machine", {}).items():
            db.execute("""INSERT INTO mymedia.catalog_translation(item_id,field,translated,target_language)
                       VALUES (%s,%s,%s,%s)""", (item, key, text, labels["_machineTarget"][key]))
        return item

    for kind in libraries:
        add(kind, "ready", kind)
    unlinked = add("unlinked", "media")
    db.execute("DELETE FROM mymedia.media_file WHERE edition_id IN "
               "(SELECT id FROM mymedia.edition WHERE media_id=%s)", (unlinked,))
    add("organizing", "organizing", note="等待入库整理")
    add("missing_summary", "metadata", fields={"summary": ""})
    add("invalid_summary", "metadata", fields={"summary": {}})
    add("missing_episode", "metadata", "series", fields={"episodeSummary": ""})
    add("wrong_season", "metadata", "series", season="1")
    add("wrong_episode", "metadata", "series", episode="4")
    add("no_audio", "media", info={"audio": []})
    add("no_video", "media", info={"video": ""})
    add("no_target", "subtitles", info={"subtitleTarget": "", "chinese": "yes", "sidecar": "yes"})
    add("foreign_text", "translation", fields={"summary": "这是其他语言的简介。"})
    add("latin_mismatch", "translation", fields={
        "summary": "Une exploratrice arrive dans un village tranquille et découvre une vieille carte. "
                   "Le groupe traverse un désert et trouve de l'aide dans un endroit inattendu.",
    })
    add("latin_match", "ready", fields={
        "summary": "An explorer arrives at a quiet village and discovers an old map. "
                   "As the group travels across a desert, they find help in an unexpected place.",
    })
    add("foreign_episode", "translation", "series", fields={"episodeSummary": "こちらは別の言語です。"})
    add("foreign_genre", "translation", "series", fields={"genres": "Drama"})
    add("previous_locale", "translation", fields={
        "_machine": {"title": "Coast"}, "_machineTarget": {"title": "fr-FR"},
    })
    add("pending", "translation", note="已采集，部分资料待翻译")
    add("removed", "awaiting_catalog", removed=True)
    add("ambiguous", "awaiting_catalog")
    add("hard_link", "awaiting_catalog", link="ambiguous")
    for tag, expected, language, stage in [
        ("failed", "subtitles", "en-GB", "查找媒体库语言字幕"),
        ("translation_failed", "translation", "en-GB", "翻译和校对字幕 1/2"),
        ("obsolete", "ready", "fr-FR", "翻译和校对字幕 1/2"),
    ]:
        item = add(tag, expected)
        db.execute(
            """INSERT INTO mymedia.subtitle_job(item_id,version,language,status,stage,detail)
               SELECT id,fingerprint,%s,'failed',%s,'PrivateSentinel' FROM mymedia.catalog WHERE id=%s""",
            (language, stage, item),
        )
    for tag, expected, detail in [
        ("seeking", "subtitles", "暂无合格替代字幕"),
        ("busy", "translation", "翻译服务暂不可用"),
    ]:
        item = add(tag, expected)
        db.execute(
            """INSERT INTO mymedia.subtitle_job(item_id,version,language,status,auto_fill,retry_at,detail)
               SELECT id,fingerprint,'en-GB','queued',true,now()+interval '15 minutes',%s
               FROM mymedia.catalog WHERE id=%s""",
            (detail, item),
        )
    for index, field in enumerate(["device", "inode", "size", "mtime"]):
        proof = cases["movie"][1].copy()
        proof[index] = 2**64 - 1 if index == 1 else proof[index] + 1
        cases[field] = "movie", proof, "awaiting_catalog"
    cases["anime"] = "anime", cases["series"][1], "ready"
    cases["anime_mismatch"] = "anime", cases["wrong_season"][1], "metadata"
    cases["wrong_kind"] = "series", cases["movie"][1], "awaiting_catalog"
    cases["wrong_private"] = "movie", cases["av"][1], "awaiting_catalog"
    cases["legacy"] = "movie", cases["movie"][1][1:], None
    return cases


def seed_state(root, cases):
    """Generate the host's persisted delivery records, including migrated private entries."""
    state = dict(live=False, shows={}, jobs={}, history={})
    for index, (tag, (kind, proof, _)) in enumerate(cases.items(), 1):
        key = UUID(int=index).hex
        episode = 3 if kind in ("series", "anime") else 1
        show = dict(kind=kind, title="Fixture " + str(index), season=2, ref=f"tmdb:{index}",
                    year=2025, total=3, skip=[], enabled=False)
        if kind == "anime":
            show.update(start=1, day=1, bgm=123, include=[], exclude=[], prefer=[],
                        feeds=[dict(url="https://feed.invalid/feed", offset=-12)])
        if kind == "av":
            show = dict(kind="movie", title="私密影片 · " + key[:8], ref="local:" + key,
                        enabled=False, notify=False, total=1, season=1, skip=[], updated=5,
                        image="", originalTitle="", year=0, bgm=0, day=0)
        state["shows"][key] = show
        record = dict(path="/other-mount/video.mkv", url="urn:fixture:" + tag)
        job = dict(tag=tag, key=key, state="完成", n=episode, kind=show["kind"], **record)
        if kind == "av":
            job["_legacyShow"] = {"kind": "av"}
        state["jobs"][tag] = job
        receipt = dict(identity=proof[-3:], **record)
        if len(proof) == 4:
            receipt["device"] = proof[0]
        state["history"][key] = {str(episode): receipt}
    path = root / "delivery-state.json"
    path.write_text(json.dumps(state))
    return str(path)


def check(api, cases, compact=False, locked=False):
    request = Request(api.base + "/api/subscriptions/state", b'{"compact":true}' if compact else b'{}',
                      {"Content-Type": "application/json"})
    with urlopen(request, timeout=4) as reply:
        assert reply.headers["cache-control"] == "no-store"
        raw = reply.read()
    for private in (b"_readiness", b"_deliveries", b"PrivateSentinel", b".private-video"):
        assert private not in raw
    jobs = json.loads(raw)["jobs"]
    assert jobs.keys() == cases.keys()
    for tag, (_, _, expected) in cases.items():
        job = jobs[tag]
        assert job["state"] == "完成"
        if expected is None:
            assert "readiness" not in job
            continue
        stage = "unavailable" if locked else expected
        result = job["readiness"]
        assert set(result) == {"stage", "ready", "reason"}
        assert result["stage"] == stage and result["ready"] == (stage == "ready"), (tag, result)
        assert result["reason"]
        if tag == "anime" and not locked:
            assert job["n"] == 3 and job["playableId"] == jobs["series"]["movieId"]
        if tag == "anime_mismatch" or locked:
            assert "playableId" not in job
        if tag in ("movie", "series", "av") and not locked:
            request = Request(api.base + "/api/subscriptions/quality", json.dumps({
                "op": "upgrade", "itemId": job["movieId"], "_movie": {"relative": "../wrong"},
                "url": "file:///wrong",
            }).encode(), {"Content-Type": "application/json"})
            try:
                with urlopen(request, timeout=4):
                    raise AssertionError("a paused owner accepted a download")
            except HTTPError as error:
                detail = json.load(error)["detail"]
                if tag == "av":
                    assert error.code == 503 and detail == "请先匹配作品资料，并确认文件已入库、可播放"
                else:
                    assert error.code == 400 and detail == "调度已暂停", (error.code, detail)
        if tag == "seeking" and not locked:
            assert "自动重试" in result["reason"]


def check_slow_downloader(root):
    entered, release = Event(), Event()

    class SlowDownloader(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path == "/api/v2/app/version":
                entered.set()
                release.wait(4)
                data = b"v5.2.1"
            else:
                data = b"[]"
            self.send_response(200)
            self.end_headers()
            self.wfile.write(data)

    path = str(root / "slow-state.json")
    settings = dict(MYMEDIA_SUBSCRIPTIONS_STATE=path, MYMEDIA_SUBSCRIPTION_PREFETCH="0",
                    MYMEDIA_AUTO_IMPORT="0", MYMEDIA_VALKEY_URL="", QB_USER="", QB_PASSWORD="")

    def post(action, **payload):
        request = Request(api.base + "/api/subscriptions/" + action, json.dumps(payload).encode(),
                          {"Content-Type": "application/json"})
        with urlopen(request, timeout=1) as response:
            return json.load(response)

    with ThreadingHTTPServer(("127.0.0.1", 0), SlowDownloader) as mock:
        Thread(target=mock.serve_forever, daemon=True).start()
        try:
            with server(root, 2, QB_URL=f"http://127.0.0.1:{mock.server_port}", **settings) as api:
                try:
                    assert entered.wait(3), "background probe did not start"
                    start = monotonic()
                    assert post("interval", minutes=29)["ok"]
                    with ThreadPoolExecutor(4) as pool:
                        results = list(pool.map(lambda _: post("state", compact=True), range(12)))
                    elapsed = monotonic() - start
                    assert all(row["interval"] == 29 and row["downloader"] is None for row in results)
                    assert elapsed < 1, elapsed
                    print(f"12 polls and a durable update during a stalled download probe: {elapsed:.3f}s")
                finally:
                    release.set()
        finally:
            mock.shutdown()
    with server(root, 2, **settings) as api:
        assert post("state")["interval"] == 29


def check_saturated_arrivals(root, db):
    """Hold all command slots while a history-only delivery and a new film arrive."""
    area = root / "media" / "arrivals"
    ordinary = root / "media" / "ordinary"
    area.mkdir()
    ordinary.mkdir()
    (area / ".media-subscriptions-root").touch()
    stage = root / "staging"
    stage.mkdir()
    delivered, fresh = stage / "晨光.mkv", stage / "初雪.mkv"
    subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=1920x1080:r=5:d=1",
        "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo:d=1", "-c:a", "aac",
        "-c:v", "mpeg4", "-threads", "1", str(delivered),
    ], check=True, timeout=20)
    shutil.copyfile(delivered, fresh)
    # More than the worker's 32 items per round, all pending on one root.
    batch = [stage / f"晚霞{index:02}.mkv" for index in range(33)]
    for pending in batch:
        shutil.copyfile(delivered, pending)
    proof = identity(delivered)[0]
    known = (delivered, *batch)
    state = Path(seed_state(stage, {p.stem: ("movie", identity(p)[0], "ready") for p in known}))
    data = json.loads(state.read_text())
    for p in known:
        job = data["jobs"][p.stem]
        receipt = data["history"][job["key"]]["1"]
        job["path"] = receipt["path"] = str(area / p.name)
        receipt["_organized"] = p.name
    state.write_text(json.dumps(data))

    entered, release, calls = Event(), Event(), []
    writing, finish = Event(), Event()

    class MetadataServer(ThreadingHTTPServer):
        request_queue_size = 16

    class SlowMetadata(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            if self.path == "/api/v2/app/version":
                # Keep the background probe separate from the start command.
                self.send_error(503)
                return
            assert self.path == "/api/v2/torrents/info"
            writing.set()
            finish.wait(14)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"[]")

        def do_POST(self):
            assert self.path == "/mymedia.subscriptions.v1.SubscriptionsService/Execute"
            assert self.headers["Authorization"] == "Bearer fixture-discovery"
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert request["action"] == "query"
            query = json.loads(request["parametersJson"])["query"]
            if query == "Labels":
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(json.dumps({"resultJson": json.dumps(["TMDB", "TMDB"])}).encode())
                return
            assert query == {"Seasons": "tmdb:42"}
            calls.append(self.path)
            if len(calls) == 8:
                entered.set()
            release.wait(15)
            info = [1]
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps({"resultJson": json.dumps(info)}).encode())

    def request(action="seasons", body=b'{"ref":"tmdb:42"}'):
        req = Request(api.base + "/api/subscriptions/" + action, body,
                      {"Content-Type": "application/json"})
        try:
            with urlopen(req, timeout=18) as response:
                return response.status
        except HTTPError as error:
            return error.code

    with MetadataServer(("127.0.0.1", 0), SlowMetadata) as site:
        Thread(target=site.serve_forever, daemon=True).start()
        with server(
            root, 1, MYMEDIA_SUBSCRIPTIONS_STATE=str(state), MYMEDIA_SUBSCRIPTION_PREFETCH="0",
            MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_ORGANIZE="1", MYMEDIA_AUTO_CAPTION_REVIEW="0",
            MYMEDIA_METADATA_URL=f"http://127.0.0.1:{site.server_port}", MYMEDIA_METADATA_TOKEN="fixture",
            MYMEDIA_DISCOVERY_URL=f"http://127.0.0.1:{site.server_port}", MYMEDIA_DISCOVERY_TOKEN="fixture-discovery",
            MYMEDIA_VALKEY_URL="",
            QB_URL=f"http://127.0.0.1:{site.server_port}", QB_USER="", QB_PASSWORD="",
        ) as api:
            config = dict(name="Arrivals", kind="movie", language="zh-CN", provider="local",
                          roots=[str(area), str(ordinary)])
            lib = api("CreateLibrary", config)["id"]
            wait_for(api, "completed")
            wait_for_idle_library(db, lib)
            api("UpdateLibrary", dict(id=lib, naming="Movies/{title}{clean}", cron="", idleOnly=False))
            wait_for_idle_library(db, lib)
            with ThreadPoolExecutor(8) as pool:
                futures = [pool.submit(request) for _ in range(8)]
                try:
                    assert entered.wait(5) and request() == 503, calls
                    for path in (delivered, fresh):
                        path.rename(area / path.name)
                    db.execute("UPDATE mymedia.library SET dirty_at=now() WHERE id=%s", (lib,))
                    deadline = monotonic() + 9
                    while monotonic() < deadline:
                        rows = db.execute(
                            "SELECT path, note FROM mymedia.catalog_item WHERE library_id=%s AND NOT removed", (lib,)
                        ).fetchall()
                        if len(rows) == 2:
                            break
                        sleep(.05)
                    assert len(rows) == 2 and not any(f.done() for f in futures), rows
                    assert dict(rows)[str(area / delivered.name)] != "等待入库整理", rows
                finally:
                    release.set()
                assert [f.result() for f in futures] == [200] * 8
            target = area / "Movies" / fresh.name
            deadline = monotonic() + 25
            # The rename precedes the plan commit. Scan idleness alone does
            # not guarantee that the intake transaction has finished.
            while True:
                plans = db.execute(
                    "SELECT status FROM mymedia.file_plan WHERE library_id=%s AND plan_scope='intake'", (lib,)
                ).fetchall()
                if (target.is_file() and plans == [("done",)]) or monotonic() >= deadline:
                    break
                sleep(.1)
            wait_for_idle_library(db, lib)
            assert identity(area / delivered.name)[0] == proof
            assert target.is_file()
            assert plans == [("done",)], plans
            print("Saturated command queue preserved the exact receipt and organized only the new film")

            # The start check holds the writer until the downloader answers.
            # Deliberately omit the confirmation so the scheduler stays paused.
            late = area / batch[0].name

            def waiting():
                return db.execute(
                    """SELECT count(*) FROM mymedia.catalog_item WHERE library_id=%s
                       AND root=%s AND note='等待入库整理' AND NOT removed""",
                    (lib, str(area)),
                ).fetchone()[0]

            with ThreadPoolExecutor(1) as pool:
                start = pool.submit(request, "start", b"{}")
                try:
                    assert writing.wait(3)
                    for pending in batch:
                        pending.rename(area / pending.name)
                    db.execute("UPDATE mymedia.library SET dirty_at=now() WHERE id=%s", (lib,))
                    deadline = monotonic() + 9
                    while monotonic() < deadline and waiting() != len(batch):
                        sleep(.05)
                    assert waiting() == len(batch), waiting()
                    # A blocked root must not consume each round's entire budget.
                    control = ordinary / "星空.mkv"
                    shutil.copyfile(late, control)
                    db.execute("UPDATE mymedia.library SET dirty_at=now() WHERE id=%s", (lib,))
                    deadline = monotonic() + 9
                    moved = ordinary / "Movies" / control.name
                    while monotonic() < deadline and not moved.exists():
                        sleep(.1)
                    assert moved.exists() and not start.done(), waiting()
                    assert waiting() == len(batch)
                finally:
                    finish.set()
                assert start.result() == 400
            deadline = monotonic() + 15
            while monotonic() < deadline and waiting():
                sleep(.1)
            assert not waiting(), waiting()
            for pending in batch:
                key = data["jobs"][pending.stem]["key"]
                assert identity(area / pending.name)[0][-3:] == data["history"][key]["1"]["identity"]
            wait_for_idle_library(db, lib)
            assert db.execute(
                "SELECT count(*) FROM mymedia.file_plan WHERE library_id=%s AND plan_scope='intake'", (lib,)
            ).fetchone() == (2,)
            print("A busy writer deferred 33 deliveries without starving an unrelated root")
        site.shutdown()


def main():
    cases = {}
    with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
        if not (__debug__ and db.info.dbname.startswith("mymedia_test")) or db.execute(
            "SELECT to_regnamespace('mymedia') IS NOT NULL"
        ).fetchone()[0]:
            raise RuntimeError("Use a fresh mymedia_test database and enable assertions")
        root = Path(tmp).resolve()
        media = root / "media"
        media.mkdir()
        with server(root, 1) as api:
            api("Configure", {"apply": True, "serverName": "订阅状态测试", "cacheGib": 1})
        check_storage(root, db)
        with db.transaction():
            cases.update(seed(db, media))
        with server(
            root, 1, MYMEDIA_SUBSCRIPTIONS_STATE=seed_state(root, cases), MYMEDIA_SUBSCRIPTION_PREFETCH="0",
            MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_ORGANIZE="0", MYMEDIA_AUTO_CAPTION_REVIEW="0",
            MYMEDIA_AUTO_TRANSLATE_LIBRARIES="", MYMEDIA_VALKEY_URL="",
        ) as api:
            versions = "SELECT id,xmin::text FROM mymedia.catalog_item ORDER BY id"
            before = db.execute(versions).fetchall()
            check(api, cases)
            with db.transaction():
                db.execute("SET LOCAL lock_timeout='2s'")
                db.execute("LOCK TABLE mymedia.catalog_item IN ACCESS EXCLUSIVE MODE")
                check(api, cases, compact=True, locked=True)
            check(api, cases, compact=True)
            assert db.execute(versions).fetchall() == before
            def retry(key):
                request = Request(api.base + "/api/subscriptions/retrySubtitle",
                                  json.dumps(dict(tag="failed", key=key)).encode(),
                                  {"Content-Type": "application/json"})
                with urlopen(request, timeout=5) as reply:
                    assert json.load(reply) == {"queued": True}

            try:
                retry("wrong-owner")
                raise AssertionError("accepted the wrong subscription key")
            except HTTPError as error:
                assert error.code == 503
            revision = db.execute("SELECT revision FROM mymedia.acquisition_state").fetchone()
            retry(UUID(int=list(cases).index("failed")+1).hex)
            assert db.execute("SELECT revision FROM mymedia.acquisition_state").fetchone() == revision
            assert db.execute("""SELECT j.status FROM mymedia.subtitle_job j
                JOIN mymedia.catalog_item c ON c.id=j.item_id WHERE c.external_id='failed'""").fetchone()[0] != "failed"
            print(f"Subscription readiness OK for {len(cases)} cases, including lock recovery")
        db.execute("DELETE FROM mymedia.acquisition_state")
        check_slow_downloader(root)
        db.execute("DELETE FROM mymedia.acquisition_state")
        check_saturated_arrivals(root, db)


if __name__ == "__main__":
    main()
