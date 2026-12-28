"""Check delivery receipts through the real gateway and a fresh PostgreSQL library."""

import json
import tempfile
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
import subscriptions_rpc
from harness import server, url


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
    cases["wrong_kind"] = "series", cases["movie"][1], "awaiting_catalog"
    cases["wrong_private"] = "movie", cases["av"][1], "awaiting_catalog"
    cases["legacy"] = "movie", cases["movie"][1][1:], None
    return cases


@contextmanager
def service(cases):
    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            action, payload = subscriptions_rpc.request(self)
            assert self.headers["Authorization"] == "Bearer test-only"
            if action == "quality" and payload["op"] == "plan":
                return subscriptions_rpc.reply(self, {})
            if action == "quality":
                item = payload["_movie"]
                assert payload["op"] == "upgrade" and "url" not in payload
                assert item["relative"] == item["kind"] + ".mkv" and not item.get("path")
                assert item["fingerprint"] and item["kind"] in ("movie", "series")
                return subscriptions_rpc.reply(self, {"queued": True, "_movie": item})
            assert action == "state", action
            assert payload.pop("_readiness") is True and payload in ({}, {"compact": True})
            body = {"shows": {}, "jobs": {}, "_deliveries": {}}
            for tag, (kind, proof, _) in cases.items():
                body["shows"][tag] = {"kind": kind, "season": 2}
                job = {"tag": tag, "key": tag, "state": "完成"}
                if kind == "series":
                    job["n"] = 3
                if not payload.get("compact") and kind != "av":
                    job.update(kind=kind, path="/other-mount/video.mkv")
                body["jobs"][tag] = job
                body["_deliveries"][tag] = proof
            subscriptions_rpc.reply(self, body)

    with HTTPServer(("127.0.0.1", 0), Handler) as site:
        thread = Thread(target=site.serve_forever)
        thread.start()
        try:
            yield "http://127.0.0.1:" + str(site.server_port)
        finally:
            site.shutdown()
            thread.join()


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
        if tag in ("movie", "series", "av") and not locked:
            request = Request(api.base + "/api/subscriptions/quality", json.dumps({
                "op": "upgrade", "itemId": job["movieId"], "_movie": {"relative": "../wrong"},
                "url": "file:///wrong",
            }).encode(), {"Content-Type": "application/json"})
            try:
                with urlopen(request, timeout=4) as response:
                    assert tag != "av" and json.load(response) == {"queued": True}
            except HTTPError as error:
                if tag != "av" or error.code != 503:
                    raise
                assert json.load(error) == {"detail": "请先匹配作品资料，并确认文件已入库、可播放"}
        if tag == "seeking" and not locked:
            assert "自动重试" in result["reason"]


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
        with service(cases) as endpoint, server(
            root, 1, MYMEDIA_SUBSCRIPTIONS_URL=endpoint, MYMEDIA_SUBSCRIPTIONS_TOKEN="test-only",
            MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_ORGANIZE="0", MYMEDIA_AUTO_CAPTION_REVIEW="0",
            MYMEDIA_AUTO_TRANSLATE_LIBRARIES="", MYMEDIA_VALKEY_URL="",
        ) as api:
            api("Configure", {"apply": True, "serverName": "订阅状态测试", "cacheGib": 1})
            with db.transaction():
                cases.update(seed(db, media))
            versions = "SELECT id,xmin::text FROM mymedia.catalog_item ORDER BY id"
            before = db.execute(versions).fetchall()
            check(api, cases)
            with db.transaction():
                db.execute("SET LOCAL lock_timeout='2s'")
                db.execute("LOCK TABLE mymedia.catalog_item IN ACCESS EXCLUSIVE MODE")
                check(api, cases, compact=True, locked=True)
            check(api, cases, compact=True)
            assert db.execute(versions).fetchall() == before
            print(f"Subscription readiness OK for {len(cases)} cases, including lock recovery")


if __name__ == "__main__":
    main()
