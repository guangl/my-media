"""Exercise the real directory watcher after a simulated subscription download."""

import argparse
import json
import os
import shutil
import subprocess
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.request import Request, urlopen

import psycopg
import translation_rpc
from harness import server, url, wait_for, wait_for_idle_library
from subscriptions_readiness import check, identity, service

FOLDERS = {"movie": "movie", "series": "series"}


def prepare(api, db, media):
    folders = [*FOLDERS.values(), "anime", "stage"]
    for name in folders:
        folder = media / name
        folder.mkdir()
        (folder / ".media-subscriptions-root").touch()
    api("Configure", {"apply": True, "serverName": "订阅交付测试", "cacheGib": 1})
    libraries = {}
    for name, folder in FOLDERS.items():
        roots = [str(media / folder)]
        library = api(
            "CreateLibrary",
            {
                "name": name,
                "kind": "series" if name == "series" else "movie",
                "language": "zh-CN",
                "provider": "local",
                "roots": roots,
            },
        )["id"]
        wait_for(api, "completed")
        wait_for_idle_library(db, library)
        assert not api("Catalog", {"libraryId": library}).get("items")
        libraries[name] = library
    return libraries


def publish(project, root):
    output = root / "subscription-deliveries.json"
    subprocess.run(
        ["cargo", "test", "--locked", "--test", "runtime", "--", "--exact", "runtime"],
        env=dict(os.environ, MYMEDIA_TEST_MEDIA=str(root / "media"),
                 MYMEDIA_TEST_RESULT=str(output)),
        cwd=project, check=True,
    )
    targets = json.loads(output.read_bytes())
    assert targets.keys() == FOLDERS.keys()
    return targets


def wait_for_deliveries(api, libraries):
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        rows = {k: api("Catalog", {"libraryId": lib}).get("items", [])
                for k, lib in libraries.items()}
        if all(len(v) == 1 and v[0].get("playable") for v in rows.values()):
            return {k: v[0] for k, v in rows.items()}
        time.sleep(0.25)
    raise AssertionError({k: [(row.get("state"), row.get("reason")) for row in v]
                          for k, v in rows.items()})


def check_session(api, item, video, subtitle):
    # Direct byte ranges and the session-scoped caption must be the files just delivered.
    stream = api("Playback", {"itemId": item["id"], "player": "mpv", "mode": "direct"})
    try:
        address = api.base + stream["url"]
        with urlopen(Request(address, headers={"Range": "bytes=0-63"}), timeout=5) as response:
            assert response.status == 206 and response.read() == video.read_bytes()[:64]
        assert stream.get("sidecars") == [subtitle.name], stream.get("sidecars")
        with urlopen(address.rsplit("/", 1)[0] + "/sidecar-0", timeout=5) as response:
            assert response.read() == subtitle.read_bytes()
    finally:
        api("WatchState", {"action": "close", "session": stream["session"]})


def exercise(project, db, root):
    media = root / "media"
    media.mkdir()
    # Leave automatic organization on. The watcher must consume each final path
    # even when the subscription process has exited and RPC is unavailable.
    with server(root, 1, MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_ORGANIZE="1", MYMEDIA_AUTO_CAPTION_REVIEW="0",
                MYMEDIA_VALKEY_URL="", MYMEDIA_SUBSCRIPTIONS_URL="", MYMEDIA_SUBSCRIPTIONS_TOKEN="") as api:
        libraries = prepare(api, db, media)
        targets = publish(project, root)
        assert targets == {"movie": "movie/灯塔.mkv", "series": "series/试播剧/Season 02/试播剧 S02E01.mkv"}, targets
        items = wait_for_deliveries(api, libraries)
        for kind, item in items.items():
            video = media / targets[kind]
            assert video.resolve().is_relative_to(media / FOLDERS[kind])
            assert video == Path(item["path"]) and item["videoHeight"] == 1080, item
            assert not db.execute(
                "SELECT 1 FROM mymedia.file_plan WHERE plan_scope='intake'"
            ).fetchone(), "a delivered file was queued for a second organization"
            if kind == "series":
                assert (item.get("season"), item.get("episode")) == ("2", "1"), item
            folder = video.parent / "Subs"
            subtitle = folder / (video.stem + ".chs.srt")
            assert subtitle.is_file() and item.get("chineseSubtitles") == "track", item
            check_session(api, item, video, subtitle)
            print(kind, "watch, playback and sidecar OK")
        for lib in libraries.values():
            wait_for_idle_library(db, lib)
        for kind, lib in libraries.items():
            [again] = api("Catalog", {"libraryId": lib})["items"]
            assert again["id"] == items[kind]["id"]
        source = root / "source.mkv"
        shutil.copyfile(items["movie"]["path"], source)
        check_tagged_season(api, db, media / "anime", source)
    exercise_private_arrival(db, root, source)
    exercise_managed_arrival(db, root, source)


def check_tagged_season(api, db, area, source):
    """A new episode must remain visible from an older exact-series detail page."""
    season = area / "湖！ (2025) [tmdbid=73]" / "Season 1"
    season.mkdir(parents=True)
    shutil.copyfile(source, season / "湖！ S01E01.mkv")
    lib = api("CreateLibrary", dict(name="番剧", kind="anime", language="zh-CN",
                                    provider="local", roots=[str(area)]))["id"]
    wait_for(api, "completed")
    wait_for_idle_library(db, lib)
    assert db.execute("UPDATE mymedia.catalog SET series='湖！' WHERE library_id=%s AND episode='1'",
                      (lib,)).rowcount == 1
    target = season / "湖！ S01E02.mkv"
    staged = source.with_name("incoming.mkv")
    shutil.copyfile(source, staged)
    staged.rename(target)
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        row = db.execute("SELECT path, note FROM mymedia.catalog WHERE library_id=%s AND episode='2'",
                         (lib,)).fetchone()
        if row and row[1] != "等待入库整理":
            break
        time.sleep(.25)
    else:
        raise AssertionError(row)
    assert target.is_file() and row[0] == str(target)
    rows = api("Catalog", dict(libraryId=lib, exactSeries="湖！", sort="last_watch_desc"))["items"]
    assert sorted(r["episode"] for r in rows) == ["1", "2"]
    assert len({r["workKey"] for r in rows}) == 1 and all(r["playable"] for r in rows)
    print("Tagged anime season, legacy punctuation and exact episode navigation OK")


def exercise_private_arrival(db, root, source):
    """Only synthetic files and loopback metadata. The client sends no repair commands."""
    area = root / "media" / "vault" / ".private-video"
    area.mkdir(parents=True)
    (area / ".media-subscriptions-root").touch()
    code = "ZZZ-891"
    video = root / f"{code}.mkv"
    shutil.copyfile(source, video)
    cases = {"fixture": ("av", identity(video)[0], "awaiting_catalog")}
    requests = []
    cover = subprocess.check_output([
        "ffmpeg", "-v", "error", "-nostdin", "-f", "lavfi", "-i", "testsrc=size=400x600",
        "-frames:v", "1", "-threads", "1", "-f", "mjpeg", "pipe:1",
    ], timeout=20)

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            origin = self.path.split("/")[1]
            requests.append(origin)
            if origin == "R18.dev":
                data = json.dumps(
                    {
                        "dvd_id": code,
                        "content_id": "zzz891",
                        "title_ja": "信号测试片",
                        "comment_ja": "测试人员接收到了一段奇怪的信号。",
                        "jacket_full_url": "https://pics.dmm.co.jp/fixture.jpg",
                    }
                ).encode()
            elif origin == "images":
                data = cover
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_POST(self):
            requests.append("unexpected translation")
            self.send_error(403)

    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as site, service(cases) as endpoint:
        Thread(target=site.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{site.server_port}"
        with server(root, 1, MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_ORGANIZE="1",
                    MYMEDIA_PRIVATE_AUTO_CAPTIONS="1", MYMEDIA_AUTO_CAPTION_REVIEW="1",
                    MYMEDIA_FIXTURE_PORT=str(site.server_port), MYMEDIA_AUTO_TRANSLATE_LIBRARIES="",
                    MYMEDIA_SUBTITLE_MIRROR=base + "/forbidden", MYMEDIA_TRANSLATION_URL=base,
                    MYMEDIA_TRANSLATION_TOKEN="fixture", MYMEDIA_OPENSUBTITLES_API_KEY="",
                    MYMEDIA_VALKEY_URL="", MYMEDIA_SUBSCRIPTIONS_URL=endpoint,
                    MYMEDIA_SUBSCRIPTIONS_TOKEN="test-only") as api:
            lib = api(
                "CreateLibrary",
                {
                    "name": "Private",
                    "kind": "movie",
                    "provider": "auto",
                    "language": "zh-CN",
                    "roots": [str(area)],
                },
            )["id"]
            wait_for(api, "completed")
            wait_for_idle_library(db, lib)
            check(api, cases)
            (area / f"{code}.chs.srt").write_text("1\n00:00:00,000 --> 00:00:00,180\n测试字幕\n")
            video.rename(area / video.name)
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                items = api("Catalog", {"libraryId": lib}).get("items", [])
                if len(items) == 1 and items[0].get("provider") == "av":
                    break
                time.sleep(.25)
            else:
                raise AssertionError(("private import timed out", requests))
            wait_for_idle_library(db, lib)
            [item] = api("Catalog", {"libraryId": lib})["items"]
            fields = {f["key"]: f.get("value") for f in item["fields"]}
            assert fields["title"] == "信号测试片" and "奇怪的信号" in fields["summary"]
            assert fields["poster"].startswith("/images/") and item["audioCodecs"]
            assert item.get("chineseSubtitles") == "track"
            cases["fixture"] = ("av", cases["fixture"][1], "ready")
            check(api, cases, compact=True)
            assert set(requests) == {"R18.dev", "JAVDatabase", "JavDB", "images"}, requests
            print("Private intake, fixture metadata, poster, local caption and readiness OK")
        site.shutdown()


def exercise_managed_arrival(db, root, source):
    """No scan, subtitle or metadata command is sent after subscribing."""
    area = root / "media" / "watched"
    area.mkdir()
    (area / ".media-subscriptions-root").touch()
    translated = []
    refused = []
    standby_requests = []
    requested = []

    class Mirror(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def reply(self, status, data=b""):
            self.send_response(status)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            requested.append(self.path)
            # Verify that the station sees the organized name. The only matching
            # English download belongs to a longer cut and must be rejected.
            if self.path == "/mirror/Autumn.mkv.en.srt":
                self.reply(200, b"1\n00:00:00,000 --> 00:00:10,000\nWrong cut\n")
            elif self.path == "/mirror/Autumn.mkv.ja.srt":
                cues = [f"{i + 1}\n00:00:00,{i*12:03d} --> 00:00:00,{i*12+10:03d}\nこんにちは"
                        for i in range(13)]
                self.reply(200, "\n\n".join(cues).encode())
            else:
                self.reply(404)

        def do_POST(self):
            assert self.path in (translation_rpc.TRANSLATE, "/standby" + translation_rpc.TRANSLATE)
            standby = self.path == "/standby" + translation_rpc.TRANSLATE
            assert self.headers["Authorization"] == ("Bearer backup" if standby else "Bearer fixture")
            body = translation_rpc.request(self)
            count = len(body["texts"])
            assert body["subtitle"] and body["texts"] == ["こんにちは"] * count
            assert count in (1, 12)
            target = body["target_language"]
            text = {"en-GB": "Hello", "fr-FR": "Bonjour"}[target]
            if standby:
                standby_requests.append((target, count))
                if target == "en-GB":
                    self.reply(503)
                    return
            elif target == "fr-FR":
                assert count == 12  # The tail should go straight to standby after success.
                self.reply(503)
                return
            if count == 1:
                assert body["context"]["previous"] == [["こんにちは", text]] * 3
                # Refuse the entire first set of immediate retries. The server
                # must resume automatically without paying for the first batch twice.
                if target == "en-GB" and len(refused) < 3:
                    refused.append(time.monotonic())
                    self.reply(502)
                    return
            translated.append((target, count))
            translation_rpc.reply(self, [text] * count, proofread=True)

    def completed(language):
        deadline = time.monotonic() + 100
        while time.monotonic() < deadline:
            row = db.execute(
                """SELECT f.id, c.path, j.status, j.detail, j.version=c.fingerprint,
                          j.language, c.probe_subtitle_target, j.auto_fill
                   FROM mymedia.catalog c JOIN mymedia.subtitle_job j ON c.id=j.item_id
                   JOIN mymedia.edition e ON e.media_id=c.id
                   JOIN mymedia.media_file f ON f.edition_id=e.id AND f.path=c.path
                   WHERE c.library_id=%s AND NOT c.removed""", (lib,)
            ).fetchone()
            if row and row[2] == "done" and row[4:] == (True, language, language, True):
                return row[0], Path(row[1])
            time.sleep(.25)
        raise AssertionError((row, requested, translated))

    with ThreadingHTTPServer(("127.0.0.1", 0), Mirror) as site:
        Thread(target=site.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{site.server_port}"
        with server(root, 1, MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_ORGANIZE="1",
                    MYMEDIA_AUTO_CAPTION_REVIEW="1", MYMEDIA_SUBTITLE_INBOX="",
                    MYMEDIA_OPENSUBTITLES_API_KEY="", MYMEDIA_TRANSLATION_TOKEN="fixture",
                    MYMEDIA_SUBTITLE_MIRROR=base + "/mirror", MYMEDIA_TRANSLATION_URL=base,
                    MYMEDIA_TRANSLATION_FALLBACK_URL=base + "/standby",
                    MYMEDIA_TRANSLATION_FALLBACK_TOKEN="backup",
                    MYMEDIA_VALKEY_URL="", MYMEDIA_SUBSCRIPTIONS_URL="") as api:
            config = {"name": "Autumn", "kind": "movie", "roots": [str(area)]}
            lib = api("CreateLibrary", dict(**config, provider="local", language="en-GB"))["id"]
            wait_for(api, "completed")
            wait_for_idle_library(db, lib)
            assert not api("Catalog", {"libraryId": lib}).get("items")
            db.execute("UPDATE mymedia.work_limit SET delay=5, retries=0 WHERE kind='subtitle'")
            folder = area / "Autumn (2025)"
            folder.mkdir()
            source.rename(folder / "Autumn (2025).mkv")
            file_id, path = completed("en-GB")
            assert path == area / "Autumn.mkv"
            active = root / "1/shared/subtitles/active" / str(file_id)
            assert "Hello" in (active / "mymedia.en.srt").read_text()
            assert "/mirror/Autumn.mkv.en.srt" in requested
            assert "/mirror/Autumn.mkv.ja.srt" in requested
            assert db.execute(
                "SELECT status FROM mymedia.file_plan WHERE library_id=%s AND plan_scope='intake'",
                (lib,),
            ).fetchall() == [("done",)]
            wait_for_idle_library(db, lib)
            address = api.base + "/manage/library/" + lib
            with urlopen(address) as r:
                version = json.load(r)["version"]
            change = dict(**config, version=version, action="edit", language="fr-FR")
            with urlopen(Request(address, json.dumps(change).encode(), {"Content-Type": "application/json"})) as r:
                assert r.status == 204
            assert completed("fr-FR") == (file_id, path)
            wait_for_idle_library(db, lib)
            assert sorted(p.name for p in active.glob("*.srt")) == ["mymedia.fr.srt"]
            assert "Bonjour" in (active / "mymedia.fr.srt").read_text()
            assert len(refused) == 3
            assert standby_requests == [("en-GB", 1)] * 3 + [("fr-FR", 12), ("fr-FR", 1)]
            assert translated == [("en-GB", 12), ("en-GB", 1), ("fr-FR", 12), ("fr-FR", 1)]
            [item] = api("Catalog", {"libraryId": lib})["items"]
            check_session(api, item, path, active / "mymedia.fr.srt")
            print("Automatic intake, version handoff, wrong-cut rejection, batch recovery and locale change OK")
        site.shutdown()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path, help="Rust subscription service checkout")
    args = parser.parse_args()
    with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
        if not (__debug__ and db.info.dbname.startswith("mymedia_test")) or db.execute(
            "SELECT to_regnamespace('mymedia') IS NOT NULL"
        ).fetchone()[0]:
            raise RuntimeError("Use a fresh mymedia_test database and enable assertions")
        exercise(args.project.resolve(), db, Path(tmp).resolve())


if __name__ == "__main__":
    main()
