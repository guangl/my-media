"""Scan real files, match and translate against an isolated DeepSeek fixture."""

import json
import os
import shutil
import socket
import subprocess
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.parse import parse_qs, urlparse
from urllib.request import Request, urlopen

import psycopg
from harness import server, url
from local_server import translation_binary
from metadata_service import metadata_service

discovery = []
matches = []
translations = []
reviews = []
fills = []
requests_seen = []


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, data):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_GET(self):
        path = urlparse(self.path)
        requests_seen.append(path.path)
        if path.path.startswith("/images/"):
            self.send_response(200)
            self.send_header("Content-Type", "image/jpeg")
            self.end_headers()
            self.wfile.write(art)
        elif "/season/" in path.path:
            ep = {
                "episode_number": int(path.path.rsplit("/", 1)[1]) if "/episode/" in path.path else 3,
                "season_number": 2,
                "show_id": 31,
                "name": "海浪",
                "overview": "海浪涌上海岸。",
                "air_date": "2020-01-02",
                "still_path": "/ocean.jpg",
            }
            self.reply(ep if "/episode/" in path.path else {"season_number": 2, "episodes": [ep]})
        elif path.path.endswith(("/31", "/32")):
            self.reply(
                {
                    "id": int(path.path.split("/")[-1]),
                    "name": "蓝色星球" if path.path.endswith("/31") else "Rain",
                    "title": "Rain",
                    "overview": "Story",
                    "seasons": [{"season_number": 2, "poster_path": "/season.jpg"}],
                    "poster_path": "/cover.jpg",
                    "backdrop_path": "/sky.jpg",
                    "images": {
                        "backdrops": [
                            {
                                "file_path": "/gallery.jpg",
                                "iso_639_1": "en",
                                "aspect_ratio": 1.78,
                                "width": 1920,
                            }
                        ]
                    },
                }
            )
        elif path.path == "/tmdb/collection/501":
            time.sleep(1.6)
            self.reply(dict(id=501, name="Set", parts=[dict(id=10), dict(id=11)]))
        elif "/search/" in path.path:
            title = parse_qs(path.query)["query"][0]
            results = [{"id": 10, "title": title}]
            if title in ("Blue Planet", "Rain"):
                discovery.append((title, expected[title].is_file()))
                results = [
                    {"id": 31 if title == "Blue Planet" else 32, "name": title, "release_date": "2020-01-01"}
                ]
            elif title == "Typo":
                results = []
            elif title != "Exact":
                results.append({"id": 11, "title": title})
            self.reply({"results": results})
        else:
            self.reply({"id": int(path.path.split("/")[-1]), "title": "原片名", "overview": "Story", "belongs_to_collection": {"id": 501}})

    def do_POST(self):
        assert self.path == "/chat/completions" and self.headers["Authorization"] == "Bearer fixture"
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert body["thinking"]["type"] == "disabled"
        data = json.loads(body["messages"][1]["content"])
        assert body["model"] == ("fixture-translation" if "texts" in data else "fixture-metadata")
        if "missing" in data:
            fills.append(data)
            assert data["target_language"] in ("zh-CN", "en-US")
            result = (
                {"tags": "Nature", "genres": "Documentary", "rating": "999", "title": "Unauthorized"}
                if data["target_language"] == "en-US"
                else {"tags": "自然", "genres": "纪录片", "rating": "999", "title": "不允许覆盖"}
            )
        elif "drafts" in data:
            assert data["drafts"].keys() == data["texts"].keys()
            reviews.append(data)
            result = {k: ("再见" if v == "Bye" else None) for k, v in data["texts"].items()}
        elif "texts" in data:
            translations.append(data)
            if data["subtitle"] and len(data["texts"]) == 12:
                assert data["context"]["next"] == ["Hello", "Bye"]
            if not data["subtitle"]:
                assert set(data["fields"]) <= {"title", "summary", "episodeTitle", "episodeSummary"}
            if data["target_language"] == "en-US" and {"title", "episodeTitle"} <= set(data["fields"]):
                # A malformed mixed result permits splitting. A provider outage must not be replayed.
                self.reply({"choices": [{"message": {"content": "{}"}}]})
                return
            if data["target_language"] == "en-US":
                result = {
                    k: {
                        "蓝色星球": "Blue Planet",
                        "海浪": "Waves",
                        "海浪涌上海岸。": "Waves roll onto the shore.",
                        "Story": "Story",
                    }[v]
                    for k, v in data["texts"].items()
                }
            else:
                result = {
                    k: {
                        "Story": "故事",
                        "Hello": "你好",
                        "Bye": "初译待校",
                        "Blue Planet": "蓝色星球",
                        "Waves": "海浪",
                        "Rain": "雨",
                    }[v]
                    for k, v in reversed(list(data["texts"].items()))
                }
        else:
            assert set(data) == {"kind", "title", "year", "candidates"}
            title = data["title"]
            matches.append(title)
            result = {"index": 1, "confident": title != "Review"}
            if title == "Typo":
                result = {"index": None, "search_title": "Exact"}
            if title == "Broken":
                self.send_error(503)
                return
        self.reply({"choices": [{"message": {"content": json.dumps(result)}}]})


def wait(check, failure=None):
    for _ in range(200):
        if value := check():
            return value
        time.sleep(0.1)
    raise AssertionError(failure or (matches, translations))


with (
    psycopg.connect(url, autocommit=True) as db,
    tempfile.TemporaryDirectory() as tmp,
    ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as http,
    metadata_service(
        http.server_port,
        MYMEDIA_DEEPSEEK_API_KEY="dummy",
        MYMEDIA_DEEPSEEK_TEST_PORT=str(http.server_port),
        MYMEDIA_DEEPSEEK_MODEL="fixture-metadata",
    ) as metadata,
):
    assert (
        db.info.dbname.startswith("mymedia_test")
        and not db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    )
    Thread(target=http.serve_forever, daemon=True).start()
    root = Path(tmp).resolve()
    area = root / "media/movies"
    area.mkdir(parents=True)
    shows = root / "media/shows"
    shows.mkdir()
    art = subprocess.check_output(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=720x960",
            "-frames:v",
            "1",
            "-vcodec",
            "mjpeg",
            "-f",
            "image2pipe",
            "pipe:1",
        ]
    )
    video = area / "Ambiguous.mp4"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=160x90:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=3",
            "-c:a",
            "aac",
            "-c:v",
            "mpeg4",
            str(video),
        ],
        check=True,
    )
    for name in ("Exact", "Review", "Typo", "Broken", "Unknown.2020"):
        shutil.copyfile(video, area / (name + ".mp4"))
    english = "".join(
        f"{n + 1}\n00:00:0{n // 5},{n % 5 * 200:03} --> 00:00:0{n // 5},{n % 5 * 200 + 150:03}\n"
        + ("Hello" if n % 2 == 0 else "Bye")
        + "\n\n"
        for n in range(14)
    )
    video.with_suffix(".en.srt").write_text(english)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        bind = f"127.0.0.1:{sock.getsockname()[1]}"
    fixture = {
        "MYMEDIA_DEEPSEEK_API_KEY": "dummy",
        "MYMEDIA_DEEPSEEK_TEST_PORT": str(http.server_port),
        "MYMEDIA_TRANSLATION_TOKEN": "test",
    }
    settings = {
        **metadata,
        "MYMEDIA_TRANSLATION_TOKEN": "test",
        "MYMEDIA_TRANSLATION_URL": "http://" + bind,
        "MYMEDIA_METADATA_TRANSLATION_URL": "",
        "MYMEDIA_METADATA_TRANSLATION_TOKEN": "",
    }
    # The translator has no database, media root or application settings.
    translator_env = dict(fixture, MYMEDIA_BIND=bind, MYMEDIA_DEEPSEEK_MODEL="fixture-translation")
    process = subprocess.Popen([translation_binary()], cwd=root, env=translator_env)
    try:
        base = settings["MYMEDIA_TRANSLATION_URL"]

        def ready():
            if process.poll() is not None:
                raise RuntimeError(
                    f"Translation service exited with code {process.returncode} before listening on {bind}. "
                    "Check its startup log and rebuild the translation service in debug mode."
                )
            try:
                return urlopen(base + "/health", timeout=1).status == 204
            except OSError:
                return False

        wait(ready, f"Expected HTTP 204 from {base}/health. Check MYMEDIA_BIND and the service log.")
        # Exercise the default policy independently of the developer's environment.
        os.environ.pop("MYMEDIA_AUTO_AI_LIBRARIES", None)
        os.environ.pop("MYMEDIA_AUTO_TRANSLATE_LIBRARIES", None)
        with server(root, 1, **settings, MYMEDIA_FIXTURE_PORT=str(http.server_port)) as api:
            api("Configure", {"apply": True, "serverName": "DeepSeek", "cacheGib": 1})
            lib = api(
                "CreateLibrary",
                {
                    "name": "影片",
                    "kind": "movie",
                    "roots": [str(area)],
                    "provider": "auto",
                    "language": "zh-CN",
                },
            )["id"]
            wait(
                lambda: (
                    db.execute(
                        "SELECT count(*) FROM mymedia.catalog WHERE refreshed_at IS NOT NULL"
                    ).fetchone()[0]
                    == 6
                )
            )
            rows = {
                Path(path).stem: (external, dict(title=title,summary=summary,_aiMatch=matched), note)
                for path, external, title, summary, matched, note in db.execute(
                    "SELECT path,external_id,meta_title,meta_summary,EXISTS(SELECT FROM mymedia.catalog_property p WHERE p.item_id=catalog.id AND p.path[1]='_aiMatch' AND p.kind<>'null' AND p.boolean_value IS DISTINCT FROM false),note FROM mymedia.catalog WHERE library_id=%s", (lib,)
                )
            }
            assert sorted(matches) == ["Ambiguous", "Broken", "Review", "Typo", "Unknown"], (rows, matches)
            for name, expected in [("Ambiguous", "11"), ("Exact", "10"), ("Typo", "10")]:
                external, fields, note = rows[name]
                assert external == expected and fields["summary"] == "故事" and fields["title"] == "原片名", (
                    rows
                )
                assert bool(fields.get("_aiMatch")) == (name != "Exact")
            for name in ("Review", "Broken", "Unknown.2020"):
                assert rows[name][0] == "" and rows[name][2] == "未找到唯一匹配", rows

            assert requests_seen.count("/tmdb/movie/10") == 1, requests_seen
            assert requests_seen.count("/tmdb/collection/501") == 1, requests_seen
            assert len(fills) == 1, fills
            assert sum(not t["subtitle"] for t in translations) == 1, translations
            # Requeue the same unresolved candidate set. The previous decision is reusable.
            db.execute("UPDATE mymedia.catalog SET refreshed_at=NULL,refresh_at=now() WHERE series='Review'")
            wait(
                lambda: db.execute(
                    "SELECT refreshed_at FROM mymedia.catalog WHERE series='Review'"
                ).fetchone()[0]
            )
            assert matches.count("Review") == 1

            def item():
                return next(
                    row for row in api("Catalog", {"libraryId": lib})["items"] if row["path"] == str(video)
                )

            selected = item()
            api(
                "ChangeItems",
                {
                    "libraryId": lib,
                    "ids": [selected["id"]],
                    "revisions": [selected["revision"]],
                    "action": "captionMissing",
                },
            )
            selected = item()
            payload = {"all": False, "items": [{"id": selected["id"], "revision": selected["revision"]}]}
            queue = Request(
                api.base + "/manage/subtitles/" + lib,
                json.dumps(payload).encode(),
                {"Content-Type": "application/json"},
            )
            assert json.load(urlopen(queue))["queued"] == 1
            file_id = db.execute("SELECT id FROM mymedia.media_file WHERE path=%s", (str(video),)).fetchone()[
                0
            ]
            output = root / "1/shared/subtitles/active" / str(file_id) / "mymedia.zh.srt"
            wait(output.exists)
            assert (
                output.read_text().strip() == english.replace("Hello", "你好").replace("Bye", "再见").strip()
            )
            assert any(not row["subtitle"] for row in reviews)
            assert reviews[-1]["context"] == translations[-1]["context"]
            assert translations[-1]["context"] == {
                "previous": [["Bye", "再见"], ["Hello", "你好"], ["Bye", "再见"]],
                "next": [],
            }
            # Install the watch on an empty library, then copy new arrivals without requesting a scan.
            series = api(
                "CreateLibrary",
                {
                    "name": "剧集",
                    "kind": "series",
                    "roots": [str(shows)],
                    "provider": "tmdb",
                    "language": "en-US",
                },
            )["id"]
            wait(
                lambda: db.execute(
                    "SELECT EXISTS(SELECT FROM mymedia.scan WHERE library_id=%s AND status='completed')",
                    (series,),
                ).fetchone()[0]
            )
            time.sleep(2.5)
            filename = "[Fansub] Blue.Planet.S02E03.1080p.mp4"
            expected = {
                "Blue Planet": shows / "Blue Planet" / "Season 02" / filename,
                "Rain": area / "[Group] Rain.2020.1080p.mp4",
            }
            (shows / filename).with_suffix(".en.srt").write_text(english)
            shutil.copyfile(video, shows / filename)
            shutil.copyfile(video, expected["Rain"])

            def ready_at(path, library):
                return next(
                    (
                        row
                        for row in api("Catalog", {"libraryId": library}).get("items", [])
                        if row["path"] == str(path) and row.get("state") == "ready"
                    ),
                    None,
                )

            episode = wait(lambda: ready_at(expected["Blue Planet"], series))
            # A movie keeps its original filename until matching supplies the Chinese title.
            movie = wait(lambda: ready_at(area / "雨.mp4", lib))
            assert all(ok for _, ok in discovery) and len(discovery) >= 2, discovery
            assert expected["Blue Planet"].with_suffix(".en.srt").read_text() == english
            batches = [set(t["fields"]) for t in translations if t["target_language"] == "en-US"]
            assert any({"episodeTitle", "title"} <= keys for keys in batches), batches
            assert {"episodeTitle", "episodeSummary"} in batches, batches
            assert episode["title"] == "Blue Planet" and movie["title"] == "雨"
            fields = {f["key"]: f.get("value") for f in episode["fields"]}
            assert (
                fields["episodeTitle"] == "Waves"
                and fields["episodeSummary"] == "Waves roll onto the shore."
                and fields["tags"] == "Nature"
                and fields.get("rating") != "999"
            ), fields
            assert urlopen(api.base + episode["thumbnail"]).read()
            assert urlopen(api.base + "/images/tmdb/w500/ocean.jpg").read() == art
            work = root / "1/libraries" / series / "works" / episode["id"]
            wait(
                lambda: (
                    (work / "artwork/metadata/tmdb/w500/ocean.jpg").exists() and (work / "work.json").exists()
                )
            )
            assert (work / "artwork/metadata/tmdb/original/cover.jpg").read_bytes() == art
            assert (work / "artwork/metadata/tmdb/w500/gallery.jpg").read_bytes() == art
            assert (work / "artwork/metadata/tmdb/w500/season.jpg").read_bytes() == art
            assert (work / "artwork/metadata/tmdb/w1280/gallery.jpg").read_bytes() == art
            assert (work / "artwork/metadata/tmdb/w500/sky.jpg").read_bytes() == art
            assert (
                json.loads((work / "work.json").read_text())["items"][0]["fields"]["title"] == "Blue Planet"
            )
            if os.getenv("MYMEDIA_TEST_BROWSER"):
                from playwright.sync_api import sync_playwright

                with sync_playwright() as pw:
                    browser = pw.chromium.launch(channel="chrome", headless=True)
                    page = browser.new_page(viewport={"width": 1280, "height": 860})
                    page.goto(api.base + "/catalog?files=1&library=" + series)
                    page.wait_for_function(
                        """() => Array.from(document.images).some(i=>i.src.endsWith('/images/tmdb/w500/ocean.jpg') && i.naturalWidth>0)""",
                        timeout=12000,
                    )
                    assert "Waves" in page.locator("body").inner_text()
                    if folder := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                        page.screenshot(path=Path(folder) / "intake.png")
                    browser.close()
            assert requests_seen.count("/images/original/cover.jpg") == 1, requests_seen
            # Changing the locale refreshes existing records in place without losing manual edits.
            current = ready_at(expected["Blue Planet"], series)
            api(
                "ChangeItems",
                {
                    "libraryId": series,
                    "ids": [current["id"]],
                    "revisions": [current["revision"]],
                    "action": "edit",
                    "fields": [{"key": "summary", "value": "Locked synopsis"}],
                },
            )
            wait(
                lambda: (
                    not db.execute(
                        "SELECT EXISTS(SELECT FROM mymedia.scan WHERE library_id=%s AND status IN ('running','queued'))",
                        (series,),
                    ).fetchone()[0]
                )
            )
            address = api.base + "/manage/library/" + series
            with urlopen(address) as response:
                version = json.load(response)["version"]
            edit = {
                "action": "edit",
                "name": "剧集",
                "kind": "series",
                "version": version,
                "language": "zh-CN",
                "roots": [str(shows)],
            }
            with urlopen(
                Request(address, json.dumps(edit).encode(), {"Content-Type": "application/json"})
            ) as response:
                assert response.status == 204
            wait(
                lambda: (
                    db.execute(
                        "SELECT meta_title,meta_summary,meta_episode_title,meta_tags FROM mymedia.catalog WHERE library_id=%s",
                        (series,),
                    ).fetchone()
                    == ("蓝色星球", "Locked synopsis", "海浪", "自然")
                )
            )
            assert expected["Blue Planet"].exists()
            print("Changing library language preserves manual locks and file paths")
            def story_requests():
                return sum("Story" in t["texts"].values() for t in translations
                           if not t["subtitle"] and t["target_language"] == "zh-CN")
            initial = story_requests()
            initial_fills = len(fills)
            alias_file = "[Fansub] 蓝色星球.2x04.1080p.mp4"
            shutil.copyfile(video, shows / alias_file)
            shutil.copyfile(video, shows / alias_file.replace("2x04", "2x07"))
            # The series identity survives a locale change. Only new files
            # follow the Chinese layout, and both arrivals use the same folder.
            localized = shows / "蓝色星球" / "Season 02"
            alias_path = localized / "蓝色星球 S02E04.mp4"
            wait(lambda: ready_at(alias_path, series))
            assert db.execute(
                "SELECT series,external_id,(SELECT string_value FROM mymedia.catalog_property p WHERE p.item_id=catalog.id AND path=ARRAY['_remember','id']) FROM mymedia.catalog WHERE path=%s",
                (str(alias_path),),
            ).fetchone() == ("Blue Planet", "31", "31")
            wait(lambda: ready_at(localized / "蓝色星球 S02E07.mp4", series))
            assert expected["Blue Planet"].exists()
            assert not (shows / alias_file).exists()
            # Sibling episodes share the work synopsis, including across a restart.
            wait(lambda: db.execute("""SELECT count(*) FROM mymedia.catalog
                WHERE library_id=%s AND episode IN ('4','7') AND meta_summary='故事'""",
                (series,)).fetchone()[0] == 2)
            before = story_requests()
            assert before == initial + 1, translations
            print("Cross-language identity and season folder reuse OK")
        # Hold back watcher registration until both files have arrived.
        db.execute("UPDATE mymedia.library SET dirty_at=NULL WHERE id=%s", (series,))
        db.execute("BEGIN")
        db.execute("LOCK TABLE mymedia.library IN ACCESS EXCLUSIVE MODE")
        with server(root, 1, **settings, MYMEDIA_FIXTURE_PORT=str(http.server_port)) as api:
            for number in (5, 6):
                shutil.copyfile(video, shows / alias_file.replace("2x04", f"2x0{number}"))
            db.execute("COMMIT")
            wait(lambda: db.execute("""SELECT count(*) FROM mymedia.catalog
                WHERE library_id=%s AND episode IN ('5','6') AND meta_summary='故事'
                AND EXISTS(SELECT FROM mymedia.catalog_translation WHERE item_id=catalog.id AND field='summary' AND source_text='Story')""", (series,)).fetchone()[0] == 2)
            assert story_requests() == before, translations
            assert len(fills) == initial_fills + 1, fills
            assert requests_seen.count("/images/original/cover.jpg") == 1, requests_seen
            print("Persisted work translation reuse OK")
            print("Watch -> organize -> collect -> fill -> translate -> persist -> catalog OK", discovery)
    finally:
        process.terminate()
        process.wait(timeout=5)

print("DeepSeek OK: exact, disambiguation, rewrite, review, year guard, failure and translation")
