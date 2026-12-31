"""Exercise ingest using genuine media, isolated PostgreSQL and a local provider."""

import hashlib
import io
import zipfile
import json
import os
import shutil
import subprocess
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Event, Thread, Timer
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlparse
from urllib.request import Request, urlopen

import psycopg
from harness import SCHEMA, choose, collect_coverage, server, url, wait_for
from metadata_service import metadata_service
from render_query import render_query

gate = Event()
started = Event()
notices = []
calls = []
downloads = []
logins = []
slow = Event()
slow_request = Event()
unavailable = Event()
parallel_languages = Event()
english_pending = Event()
chinese_received = Event()
overlap = Event()


def snapshot_assets(version="a", *, orphan=False):
    target = dict(type="tv", id=10, season=0, episode=1)
    extra = {'key"\\,': [None, True, -1.25, "片\t屿\n\\N", [], {}]}
    targets = [dict(target, extension=extra)]
    if version == "c":
        targets.extend([dict(type="movie", id=99)] * 2)
    assets = {
        "subjects.json": dict(schemaVersion=1, subjects=[dict(bangumiId=42, targets=targets)]),
        "episodes.json": dict(schemaVersion=1, episodes=[
            dict(bangumiId=999 if orphan else 42, bangumiEpisodeId=555, targets=targets)
        ]),
    }
    assets["manifest.json"] = dict(
        schemaVersion=1, sourceDirty=False, sourceCommit=version * 40,
        generatedAt="2026-03-01T00:00:00Z" if version == "a" else "2026-03-02T00:00:00Z",
        counts=dict(subjects=1, episodes=2 if version == "b" else 1),
        files={k: dict(sha256=hashlib.sha256(json.dumps(v).encode()).hexdigest())
               for k, v in assets.items()},
    )
    return assets


def anime_zip():
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as archive:
        def write(name, rows):
            archive.writestr(name+".jsonlines", "".join(json.dumps(row)+"\n" for row in rows))
        write("subject", [dict(id=n, type=2, platform=1, name="Show "+str(n), date="2026-04-01",
                               infobox="|话数=2") for n in (42,43,44)])
        write("episode", [dict(id=n*10+i, subject_id=n, type=0, sort=i, airdate=f"2026-04-{(n-42)*2+i:02}")
                          for n in (42,43,44) for i in (1,2)])
        write("subject-relations", [dict(subject_id=42,related_subject_id=43,relation_type=3),
                                    dict(subject_id=44,related_subject_id=43,relation_type=2)])
    return buf.getvalue()


archive = anime_zip()
assets = snapshot_assets()


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if self.path == "/notify/local-test":
            notices.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            self.send_response(200)
            self.end_headers()
            return
        if self.path.endswith("/login"):
            self.send_response(200)
            self.send_header("Content-Length", "3")
            logins.append(time.monotonic())
            self.send_header("Set-Cookie", "SID=test; Path=/")
            self.end_headers()
            self.wfile.write(b"Ok.")
            return
        self.do_GET()

    def do_GET(self):
        path = urlparse(self.path)
        query = parse_qs(path.query)
        lang = query.get("language", [""])[0]
        calls.append(self.path)
        if path.path == "/archive/raw/latest.json":
            self.send_error(503)
            return
        if path.path.startswith("/archive/"):
            payload = json.dumps(dict(name="dump-2026-04-01.zip",digest="sha256:"+hashlib.sha256(archive).hexdigest(),
                                      size=len(archive))).encode() if path.path.endswith("latest.json") else archive
            self.send_response(200)
            self.end_headers()
            self.wfile.write(payload)
            return
        if path.path.startswith(("/latest/download/", "/download/data-")):
            payload = json.dumps(assets[path.path.split("/")[-1]]).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
            return
        if path.path.startswith("/api/v2"):
            assert self.headers.get("Cookie") == "SID=test"
            data = downloads
        elif path.path == "/bangumi/search/subjects":
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert body["keyword"] == "Show"
            data = {"data": [{"id": 42, "type": 2, "name": "Show", "name_cn": "剧集"}]}
        elif path.path == "/bangumi/subjects/42":
            data = {"name": "Show", "name_cn": "剧集", "tags": [{"name": "科幻"}]}
        elif path.path == "/bangumi/subjects/42/subjects":
            data = [dict(id=43,type=2,name_cn="星轨",relation="续集"),
                    dict(id=43,type=2,name="星轨",relation="续集"),
                    dict(id=44,type=1,name="漫画",relation="外传"),
                    dict(id=42,type=2,name="自身",relation="前传")]
        elif path.path == "/bangumi/subjects/42/characters":
            data = [dict(id=55, name="晓", relation="主角", actors=[dict(id=72, name="叶")])]
        elif path.path == "/bangumi/characters/55":
            data = dict(id=55, name="晓", summary="星空探险者")
        elif path.path == "/bangumi/characters/55/subjects":
            data = [dict(id=42, name="Show", staff="主角", eps="3,5")]
        elif path.path == "/bangumi/characters/55/persons":
            data = [dict(id=72, name="叶", subject_id=42, subject_name="Show", staff="国语配音")]
        elif path.path == "/tmdb/find/31415":
            data = dict(tv_episode_results=[dict(show_id=10, season_number=0, episode_number=1, air_date="2020-02-03")])
        elif path.path == "/bangumi/episodes/556":
            data = dict(id=556, subject_id=42, airdate="2020-03-03", name_cn="第三集", desc="核实后的剧情")
        elif path.path == "/bangumi/episodes/555":
            data = dict(id=555, subject_id=42, airdate="2020-02-03", name_cn="第三集", desc="核实后的剧情")
        elif path.path == "/tmdb/tv/10/season/0/episode/1":
            data = dict(season_number=0, episode_number=1, air_date="2020-02-03", name="OVA")
        elif path.path == "/tmdb/tv/10/season/2/episode/99":
            self.send_error(404, "fixture-secret")
            return
        elif path.path == "/bangumi/episodes":
            if query["type"] == ["1"]:
                data = {"data": []}
            elif query["offset"] == ["0"]:
                data = {"total": 101, "data": [{"sort": n} for n in range(4, 104)]}
            else:
                assert query["offset"] == ["100"]
                data = {"total": 101, "data": [{
                    "sort": 104, "ep": 3, "name_cn": "第三集",
                    "airdate": "2020-02-03", "desc": "确认后的分集简介",
                }]}
        elif path.path == "/tvmaze/search/shows":
            data = [
                {"show": {"id": 5, "name": query["q"][0], "premiered": "2020-01-01"}}
            ]
        elif path.path == "/tvmaze/shows/5/episodes":
            data = [{"season":2,"number":3,"airdate":"2020-10-11","name":"Episode 3"}]
        elif path.path == "/tvmaze/shows/5":
            data = {
                "name": "Maze",
                "_embedded": {"cast": [{"person": {"name": "Lee"}}]},
            }
        elif path.path == "/tvmaze/shows/5/episodebynumber":
            data = {"name": "Episode " + query["number"][0]}
        elif path.path == "/wikidata/w/api.php":
            data = {
                "search": [
                    {"id": "Q7", "label": "Orbit"},
                    {"id": "7", "label": "Invalid"},
                ]
            }
        elif path.path == "/wikidata/wiki/Special:EntityData/Q7.json":
            data = {"entities": {"Q7": {"labels": {"zh": {"value": "轨道"}}}}}
        elif path.path == "/tmdb/tv/episode_group/group-1":
            data = {
                "groups": [
                    {
                        "order": 2,
                        "name": "Part II",
                        "episodes": [{"order": 2, "name": "Alternate", "air_date": "2020-02-03"}],
                    }
                ]
            }
        elif "/search/" in path.path:
            title = query["query"][0]
            data = {
                "results": [{"id": 10, "name": title, "first_air_date": "2020-01-01"}]
            }
            if title == "Ambiguous":
                data["results"].append({"id": 11, "name": title})
        elif "/season/" in path.path and "/episode/" not in path.path:
            season = int(path.path.split("/")[-1])
            data = {"season_number": season, "episodes": [
                {"episode_number": n, "show_id": 10, "season_number": season,
                 "name": "归途" if n == 4 else f"第{n}集", "overview": "剧情", "still_path": "/frame.jpg",
                 "air_date": "2099-05-01" if n == 4 else None if n == 5 else "2020-01-01"}
                for n in range(1, 6 if season == 2 else 2)
            ]}
        elif "/episode/" in path.path:
            data = {
                "name": "Episode " + path.path.split("/")[-1],
                "overview": "details",
                "translations": {"translations": [
                    {"iso_639_1": "zh", "iso_3166_1": "CN", "data": {"name": "重逢"}}
                ]},
            }
        else:
            if parallel_languages.is_set() and path.path.endswith("/10"):
                if lang == "en-US":
                    english_pending.set()
                    if chinese_received.wait(5):
                        overlap.set()
                elif lang == "zh-CN":
                    chinese_received.set()
            if unavailable.is_set() and path.path.endswith("/99"):
                self.send_error(503, "fixture-secret")
                return
            if slow.is_set() and path.path.endswith("/99"):
                slow_request.set()
                time.sleep(9)
                return
            if path.path.endswith("/21"):
                started.set()
                gate.wait(6)
            data = {
                "name": "Show " + lang + " " + path.path.split("/")[-1],
                "alternative_titles": {"results": [{"title": "另一片名"}]},
                "backdrop_path": "/show.jpg",
                "seasons": [{"season_number": n} for n in (0, 1, 2)],
                "credits": {
                    "cast": [{"character": "Hero"}],
                    "crew": [{"job": "Director", "name": "Alex"}],
                },
                "overview": "Summary",
                "vote_average": 8.3,
                "vote_count": 391,
                "images": {"backdrops":[{"file_path":"/scene.jpg"}]},
                "content_ratings":{"results":[{"iso_3166_1":"US","rating":"TV-PG"}]},
                "production_countries": [{"name": "中国"}],
                "original_language": "zh",
                "status": "Ended",
                "last_air_date": "2020-01-01",
            }
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())


def until(fn, timeout=25):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(0.15)
    raise AssertionError(fn)


def check_mapping_changes(db, library, root):
    """Apply a replacement snapshot, including ambiguous and removed links."""
    query = render_query(Path(__file__).resolve().parents[1] / "server/app/src/metadata/mapping_sync/apply.sql")
    with db.transaction(force_rollback=True):
        # An already linked item must never be rebound from its TMDB hint.
        cases = [
            ("same", 101, 1, 101, False),
            ("changed", 102, 2, 102, True),
            ("reparented", 103, 3, 103, True),
            ("deleted", 104, 4, 104, True),
            ("lost-target", 105, 5, 105, True),
            ("new-target", 106, 6, 106, True),
            ("manual", 102, 2, 102, False),
            ("disappeared", None, 4, None, False),
            ("ambiguous", None, 7, None, False),
            ("multiple-targets", None, 8, None, False),
            ("new-link", None, 9, 110, True),
            ("already-linked", 101, 9, 101, False),
        ]
        db.execute("""INSERT INTO mymedia.anime_subject VALUES (81);
            INSERT INTO mymedia.anime_episode SELECT n,81 FROM generate_series(101,106) n;
            INSERT INTO mymedia.episode_target
                SELECT n,1,'tv',8100,1,n-100 FROM generate_series(101,105) n""")
        ids = {}
        for name, previous, number, _, _ in cases:
            item, = db.execute("""INSERT INTO mymedia.catalog_item
                (library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,
                 meta_automatic,force_refresh)
                VALUES (%s,%s,%s,'snapshot','Series','1',%s,'','','','tmdb',%s,false) RETURNING id""",
                (library, str(root), str(root / (name + ".mkv")), str(number), name != "manual")).fetchone()
            ids[name] = item
            db.execute("""INSERT INTO mymedia.anime_identification
                (item_id,fingerprint,bangumi_episode,air,verified_kind,verified_tmdb_id,verified_season,verified_episode)
                VALUES (%s,'snapshot',%s,'2026-01-01','tv',8100,1,%s)""", (item, previous, number))
        db.execute("""CREATE TEMP TABLE new_subject (LIKE mymedia.anime_subject) ON COMMIT DROP;
            CREATE TEMP TABLE new_episode (LIKE mymedia.anime_episode) ON COMMIT DROP;
            CREATE TEMP TABLE new_subject_target (LIKE mymedia.subject_target) ON COMMIT DROP;
            CREATE TEMP TABLE new_episode_target (LIKE mymedia.episode_target) ON COMMIT DROP;
            CREATE TEMP TABLE new_subject_property (LIKE mymedia.subject_target_property) ON COMMIT DROP;
            CREATE TEMP TABLE new_episode_property (LIKE mymedia.episode_target_property) ON COMMIT DROP;
            INSERT INTO new_subject VALUES (81),(82);
            INSERT INTO new_episode VALUES (101,81),(102,81),(103,82),(105,81),(106,81),
                (107,81),(108,81),(109,81),(110,81);
            INSERT INTO new_episode_target VALUES
                (101,1,'tv',8100,1,1),(102,1,'tv',8100,1,NULL),(103,1,'tv',8100,1,3),
                (106,1,'tv',8100,1,6),(107,1,'tv',8100,1,7),(108,1,'tv',8100,1,7),
                (109,1,'tv',8100,1,8),(109,2,'tv',8100,2,8),(110,1,'tv',8100,1,9)""")
        db.execute(query)
        for name, _, _, expected, refresh in cases:
            actual = db.execute("""SELECT i.bangumi_episode,c.force_refresh FROM mymedia.anime_identification i
                JOIN mymedia.catalog_item c ON i.item_id=c.id WHERE c.id=%s""", (ids[name],)).fetchone()
            assert actual == (expected, refresh), (name, actual)


def probes(api):
    return int(
        next(
            l.split()[-1]
            for l in urlopen(api.base + "/metrics").read().decode().splitlines()
            if l.startswith("mymedia_file_probes_total ")
        )
    )


with (
    psycopg.connect(url, autocommit=True) as db,
    tempfile.TemporaryDirectory() as tmp,
    ThreadingHTTPServer(("127.0.0.1", 0), Provider) as http,
    metadata_service(http.server_port) as metadata_env,
):
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError("Requires a new mymedia_test database")
    Thread(target=http.serve_forever, daemon=True).start()
    root = Path(tmp).resolve()
    media = root / "media/shows"
    media.mkdir(parents=True)
    original = media / "Show.S02E03.mp4"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=160x90:d=2,drawbox=color=black:t=fill:enable=lt(t\\,0.4)",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=2",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            str(original),
        ],
        check=True,
    )
    for name in [
        "Sample.mp4",
        ".hidden.mp4",
        "temp.mp4.!qB",
        "@eaDir/skip.mp4",
        "#recycle/gone.mp4",
        "extras/trailer.mp4",
        "ignored/other.mp4",
    ]:
        path = media / name
        path.parent.mkdir(exist_ok=True)
        path.touch()
    (media / "ignored/.ignore").touch()
    original.with_suffix(".ass").write_text("[Events]\n")
    original.with_suffix(".vtt").write_text("bad subtitles")
    for n in range(101):
        (media / f".notes-{n}.txt").touch()
    metadata_env.update(
        MYMEDIA_QBITTORRENT_URL=f"http://127.0.0.1:{http.server_port}",
        MYMEDIA_QBITTORRENT_USERNAME="tester", MYMEDIA_QBITTORRENT_PASSWORD="dummy",
    )
    with server(root, 1, MYMEDIA_FIXTURE_PORT=str(http.server_port), **metadata_env) as api:
        api("Configure", {"serverName": "M2", "cacheGib": 1, "apply": True})
        api("Services", dict(provider="qbittorrent", action="test"))

        def library(name, language, directory=media):
            return api(
                "CreateLibrary",
                {
                    "name": name,
                    "kind": "series",
                    "roots": [str(directory)],
                    "language": language,
                    "provider": "tmdb",
                },
            )["id"]

        start = time.perf_counter()
        lib = library("中文", "zh-CN")

        def items(library_id=lib):
            return api("Catalog", {"libraryId": library_id}).get("items", [])

        def get_ready():
            rows = items()
            return rows and rows[0]["state"] == "ready" and rows[0]

        def scan():
            task = api("ManageTask", {"id": lib, "action": "scan"})["id"]
            return wait_for(api, "completed", task)

        def change(item, action, **kw):
            return api(
                "ChangeItems",
                {
                    "libraryId": lib,
                    "ids": [item["id"]],
                    "revisions": [item["revision"]],
                    "action": action,
                    **kw,
                },
            )

        assert wait_for(api, "completed")["files"] == 1
        row = until(get_ready)
        print(
            "First ready incl. metadata (s)",
            round(time.perf_counter() - start, 3),
            flush=True,
        )
        assert row["episode"] == "3" and row["season"] == "2" and row["playable"]
        assert (
            row["title"] == "Show zh-CN 10"
            and urlopen(api.base + row["thumbnail"]).read(4) == b"RIFF"
        )
        # A two-second clip starts black and has no frame at the preferred seek time.
        rgb = subprocess.check_output(
            ["ffmpeg", "-v", "error", "-i", "pipe:0", "-vf", "scale=1:1",
             "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"],
            input=urlopen(api.base + row["thumbnail"]).read(), timeout=10,
        )
        assert len(rgb) == 3 and rgb[2] > 160, rgb
        info = {f["key"]: f.get("value") for f in row["fields"]}
        assert (info["tmdbScore"],info["tmdbVotes"],info["classification"]) == ("8.3","391","US TV-PG")
        assert info["aliases"] == "另一片名" and info["episodeTitle"] == "重逢"
        assert info["gallery"].endswith("/scene.jpg")
        assert (info["country"], info["language"], info["votes"]) == ("中国", "zh", "391")
        assert "外挂字幕异常" in row["technical"]
        assert probes(api) == 1
        endpoint = api.base + "/manage/episodes/" + lib
        summary = json.load(urlopen(api.base + "/manage/summary"))
        assert summary["runtime"]["schema"] == summary["upgrades"][0]["target"] == SCHEMA
        assert summary["libraries"][0]["episodes"] == 1 and summary["libraries"][0]["bytes"] > 0

        def report():
            return json.load(urlopen(endpoint))[0]

        def correct(season, episode, action):
            value = dict(series=row["series"],year=report()["year"],season=season,episode=episode,action=action)
            req = Request(endpoint, data=json.dumps(value).encode(), headers={"Content-Type":"application/json"})
            assert urlopen(req).status == 204

        assert report()["missing"] == 3 and report()["present"] == 1, report()
        assert report()["upcoming"] == "2099-05-01"
        assert report()["seasons"][1]["unknown"] == 1
        assert api("Catalog",dict(libraryId=lib,criteria=[dict(key="gaps",value="yes")]))["items"][0]["id"] == row["id"]
        correct(0, 0, "ignore")
        assert report()["missing"] == 3
        correct(2, 1, "present")
        assert report()["missing"] == 2
        correct(2, 6, "expected")
        assert report()["missing"] == 3
        correct(-1, 0, "ignore")
        assert report()["missing"] == 0
        for season, episode in [(-1,0), (0,0), (2,1), (2,6)]:
            correct(season,episode,"reset")
        assert report()["missing"] == 3
        previous = len(calls)
        start = time.perf_counter()
        scan()
        print("Unchanged scan (s)", round(time.perf_counter() - start, 3))
        assert (
            probes(api) == 1
            and all(p.startswith("/api/v2/torrents/info?") for p in calls[previous:])
            and items()[0]["revision"] == row["revision"]
        )
        db.execute("UPDATE mymedia.catalog SET probe_present=false WHERE id=%s", (row["id"],))
        scan()
        assert items()[0] == row and probes(api) == 2 and all(p.startswith("/api/v2/torrents/info?") for p in calls[previous:])
        scan()
        assert probes(api) == 2
        rules = {
            "libraryId": lib,
            "provider": "tmdb",
            "action": "preview",
            "watch": True,
            "patterns": "^bad",
            "folders": "extras",
            "extensions": "avi",
            "globs": "*.bak.*",
        }
        preview = api("ScanRules", rules)
        assert preview["included"] == 1 and preview["excluded"] >= 6, preview
        assert len(preview["preview"]) == 100
        second = api("ScanRules", dict(rules, after=preview["next"]))
        assert second["preview"][0]["key"] > preview["next"]
        assert not api("ScanRules", dict(rules, globs="*.mp4")).get("included")
        assert not api("ScanRules", dict(rules, extensions="mp4")).get("included")
        api("ScanRules", dict(rules, patterns="("), 400)
        assert not api("ScanRules", dict(rules, minSeconds=60)).get("included")
        request = {"libraryId": lib, "title": "Show", "provider": "tvmaze"}
        api("Candidates", dict(request, year="bad"), 400)
        api("Candidates", dict(request, provider="local"), 400)
        assert not api("Candidates", dict(request, year="2021")).get("matches")
        edit = {
            "libraryId": lib,
            "ids": [row["id"]],
            "revisions": [row["revision"]],
            "action": "edit",
        }
        for patch in [
            {"ids": []},
            {"scope": "series"},
            {"unlock": ["unknown"]},
            {"action": "match", "provider": "wikidata", "externalId": "7"},
            {"action": "match", "provider": "invalid", "externalId": "7"},
            {"action": "confirm"},
        ]:
            api("ChangeItems", {**edit, **patch}, 400)
        for key, value in [
            ("episode", "-1"),
            ("title", " "),
            ("mediaType", "bad"),
            ("groupId", "a/b"),
            ("unknown", "x"),
        ]:
            api("ChangeItems", dict(edit, fields=[{"key": key, "value": value}]), 400)
        for provider, external, title, field, value in [
            ("bangumi", "42", "剧集", "episodeTitle", "第三集"),
            ("tvmaze", "5", "Maze", "actors", "Lee"),
            ("wikidata", "Q7", "轨道", "wikidata", "Q7"),
        ]:
            hits = api("Candidates", dict(request, provider=provider))["matches"]
            assert [hit["externalId"] for hit in hits] == [external]
            change(row, "match", provider=provider, externalId=external)
            row = until(get_ready)
            assert row["title"] == title, row
            assert {f["key"]: f.get("value") for f in row["fields"]}[field] == value
            if provider == "bangumi":
                fields = {f["key"]: f.get("value") for f in row["fields"]}
                assert report()["related"] == [dict(id="43",title="星轨",relation="续作")], report()
                assert fields["characters"] == "晓" and fields["voices"] == "叶"
                assert json.loads(fields["_credits"])[0]["id"] == "55"
                profile = json.load(urlopen(api.base + "/api/characters/55", timeout=5))
                assert profile["works"][0]["itemId"] == row["id"]
                assert profile["people"][0]["role"] == "国语配音"
        change(
            row,
            "match",
            provider="tmdb",
            externalId="10",
            fields=[{"key": "groupId", "value": "group-1"}, {"key": "bangumiId", "value": "42"}],
        )
        row = until(get_ready)
        assert {f["key"]: f.get("value") for f in row["fields"]}[
            "episodeTitle"
        ] == "Alternate"
        assert {f["key"]: f.get("value") for f in row["fields"]}["episodeSummary"] == "确认后的分集简介"
        change(row, "match", provider="tmdb", externalId="21", unlock=["groupId", "bangumiId"])
        assert started.wait(6)
        updated = items()[0]
        change(
            updated,
            "match",
            provider="tmdb",
            externalId="22",
            fields=[
                {"key": "title", "value": "锁定标题"},
                {"key": "episode", "value": "7"},
            ],
        )
        gate.set()
        corrected = until(get_ready)
        assert corrected["externalId"] == "22" and corrected["title"] == "锁定标题"
        assert corrected["episode"] == "7" and "title" in corrected["locked"]
        change(corrected, "refresh", scope="season")
        assert until(get_ready)["title"] == "锁定标题"
        other = library("English", "en-US")
        until(lambda: items(other) and items(other)[0]["state"] == "ready")
        assert items(other)[0]["title"] == "Show en-US 10"
        assert items()[0]["title"] == "锁定标题"
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1150, "height": 850})
                page.set_default_timeout(8000)
                save = collect_coverage(page, "m2")
                errors = []
                page.on("pageerror", lambda e: errors.append(str(e)))
                page.goto(api.base + "/catalog")
                page.get_by_role("combobox", name="作品范围").wait_for()
                assert not page.get_by_role("button", name="缺集", exact=True).count()
                page.goto(api.base+"/catalog?files=1")
                page.get_by_role("button", name="锁定标题").click()
                page.get_by_role("tab", name="概览").wait_for()
                if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                    page.screenshot(path=Path(dest) / "catalog.png", full_page=True)
                page.get_by_role("tab", name="匹配").click()
                source = page.get_by_role("combobox",name="来源", exact=True)
                choose(source, "tvmaze")
                choose(source, "tmdb")
                kind = page.get_by_role("combobox", name="类型", exact=True)
                choose(kind, "movie")
                choose(kind, "tv")
                page.get_by_label("中文名或原名").fill("Ambiguous")
                page.get_by_label("年份").fill("2020")
                page.get_by_role("button", name="搜索候选").click()
                page.get_by_text("使用此匹配").first.wait_for()
                page.get_by_label("直接指定来源 ID").fill("22")
                page.get_by_role("dialog").get_by_role("button", name="关闭").click()
                page.get_by_label("选择 锁定标题").uncheck()
                page.get_by_role("button", name="更多操作", exact=True).click()
                page.get_by_role("menuitem", name="选择已加载").click()
                assert not page.get_by_role("button", name="编辑所选").count()
                page.locator("[data-item-id] .itemName").first.click()
                page.get_by_role("tab", name="资料").click()
                page.set_viewport_size({"width": 375, "height": 840})
                # Let the open dialog finish resizing before measuring the narrow layout.
                page.wait_for_function("innerWidth === 375 && document.documentElement.scrollWidth <= innerWidth")
                assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
                page.get_by_label("显示名称", exact=True).fill("更改草稿")
                page.get_by_role("dialog").get_by_role("button", name="关闭").click()
                page.get_by_text("实时监听与扫描规则").click()
                page.get_by_role("button", name="预览规则").click()
                page.get_by_text("纳入 1 · 排除", exact=False).wait_for()
                page.get_by_role("button", name="下一页", exact=True).first.click()
                assert not page.get_by_role("combobox", name="处理状态").count()
                page.get_by_label("查找").fill("锁定标题")
                page.get_by_role("button", name="查询", exact=True).click()
                page.get_by_role("button", name="锁定标题").click()
                page.get_by_role("tab", name="资料").click()
                page.get_by_label("别名", exact=True).fill("测试别名")
                page.get_by_role("button", name="保存修改").click()
                page.get_by_text("已更新 1 条记录。").wait_for()
                assert "aliases" in items()[0]["locked"]
                assert not errors, errors
                if save:
                    save()
                browser.close()
        time.sleep(2.2)
        new = media / "Show.SP01.mp4"
        shutil.copyfile(original, new)
        until(lambda: len(items()) == 2 and len(items(other)) == 2)
        until(lambda: all(i["state"] == "ready" for i in items()))
        assert any(i["season"] == "0" and i["episode"] == "1" for i in items())
        special = next(i for i in items() if i["season"] == "0")
        other_season = next(i for i in items() if i["season"] == "2")
        for scope in ("season", "item"):
            assert change(special, "refresh", scope=scope)["affected"] == 1
            until(lambda: all(i["state"] == "ready" for i in items()))
            special = next(i for i in items() if i["season"] == "0")
            assert next(i for i in items() if i["season"] == "2") == other_season
        before = probes(api)
        scan()
        assert probes(api) == before
        new.unlink()
        scan()
        held = next(i for i in items() if i["state"] == "held")
        assert not held.get("playable")
        change(held, "confirm")
        assert len(items()) == 1 and original.exists()
        api("ScanRules", dict(rules, action="save", watch=False))
        gate.clear()
        started.clear()
        change(items()[0], "match", provider="tmdb", externalId="21")
        assert started.wait(8)
        identity = items()[0]["id"]
        original.touch()
        gate.set()
        assert until(get_ready)["id"] == identity
        for category in ("anime", "movie", "documentary"):
            folder = root / "media" / category
            folder.mkdir()
            film = folder / (
                "Ambiguous.mp4" if category == "movie" else "Film.2020.mp4"
            )
            shutil.copyfile(original, film)
            if category == "anime":
                downloads.append({"content_path": str(film)})
            key = api(
                "CreateLibrary",
                {
                    "kind": category,
                    "name": category,
                    "language": "zh-CN",
                    "provider": "tmdb",
                    "roots": [str(folder)],
                },
            )["id"]
            if downloads:
                wait_for(
                    api,
                    "completed",
                    api("ManageTask", {"id": key, "action": "scan"})["id"],
                )
                assert not items(key)
                downloads.clear()
            state = "review" if category == "movie" else "ready"
            until(
                lambda key=key, state=state: (
                    items(key) and items(key)[0]["state"] == state
                )
            )
            assert items(key)[0]["playable"]
        a, b = [root / "media" / name for name in ("a", "b")]
        a.mkdir()
        b.mkdir()
        shutil.copyfile(original, a / "A.mp4")
        key = api(
            "CreateLibrary",
            {
                "name": "mixed",
                "kind": "movie",
                "language": "zh",
                "roots": [str(a), str(b)],
            },
        )["id"]
        until(lambda: items(key))
        a.rename(root / "offline")
        shutil.copyfile(original, b / "B.mp4")
        api("ManageTask", {"id": key, "action": "scan"})
        until(lambda: len(items(key)) == 2)
        (root / "offline").rename(a)
        db.execute("UPDATE mymedia.library SET reconcile_at=now() WHERE id=%s", (lib,))
        shutil.copyfile(original, media / "Show.S02E08.mp4")
        until(lambda: len(items()) == 2)
        until(lambda: all(i["state"] == "ready" for i in items()))
        group = items()
        correction = {
            "libraryId": lib,
            "ids": [i["id"] for i in group],
            "revisions": [i["revision"] for i in group],
            "action": "match",
            "externalId": "42",
            "provider": "tmdb",
        }
        assert api("ChangeItems", correction)["affected"] == 2
        api("ChangeItems", correction, 400)
        until(
            lambda: all(
                i["state"] == "ready" and i["externalId"] == "42" for i in items()
            )
        )

        def measure(label):
            def metrics():
                return {
                    k: int(v)
                    for k, v in (
                        line.split()
                        for line in urlopen(api.base + "/metrics")
                        .read()
                        .decode()
                        .splitlines()
                        if line.startswith("mymedia_") and "cpu_seconds" not in line
                    )
                }

            pre = metrics()
            t = time.perf_counter()
            ms = []
            for _ in range(120):
                begin = time.perf_counter()
                items()
                ms.append((time.perf_counter() - begin) * 1000)
            ms.sort()
            duration = time.perf_counter() - t
            post = metrics()
            wait = "mymedia_pool_wait_microseconds_total"
            checkouts = "mymedia_pool_checkouts_total"
            print(
                label,
                "P50/P95 ms",
                round(ms[59], 2),
                round(ms[113], 2),
                "queries/s",
                round(120 / duration),
                "avg pool wait us",
                round(
                    (post[wait] - pre[wait]) / max(1, post[checkouts] - pre[checkouts]),
                    2,
                ),
                "peak RSS",
                post["mymedia_peak_resident_bytes"],
                flush=True,
            )

        measure("Idle")
        batch = root / "media/batch"
        batch.mkdir()
        for episode in range(12):
            shutil.copyfile(original, batch / f"Batch.S01E{episode + 1:02}.mp4")
        batch_id = api(
            "CreateLibrary",
            {
                "name": "Batch",
                "kind": "series",
                "language": "zh-CN",
                "provider": "tmdb",
                "roots": [str(batch)],
            },
        )["id"]
        until(lambda: items(batch_id))
        measure("Batch")
        until(
            lambda: (
                len(items(batch_id)) == 12
                and all(i["state"] == "ready" for i in items(batch_id))
            )
        )
        # Two stable observations are required even if the file already decodes.
        writing = batch / "Batch.S02E01.mp4"
        shutil.copyfile(original, writing)
        task_id = api("ManageTask", {"id": batch_id, "action": "scan"})["id"]
        for _ in range(12):
            writing.touch()
            time.sleep(0.25)
        wait_for(api, "completed", task_id)
        assert len(items(batch_id)) == 12
        until(lambda: len(items(batch_id)) == 13)
        # Duration-excluded clips should also be skipped on an unchanged pass.
        clips = root / "media/clips"
        clips.mkdir()
        clip_id = api(
            "CreateLibrary",
            {"kind": "movie", "name": "Clips", "roots": [str(clips)], "language": "zh"},
        )["id"]
        api(
            "ScanRules",
            {
                "action": "save",
                "provider": "local",
                "libraryId": clip_id,
                "minSeconds": 60,
            },
        )
        shutil.copyfile(original, clips / "short.mp4")

        def clip_scan():
            task = api("ManageTask", {"id": clip_id, "action": "scan"})["id"]
            return wait_for(api, "completed", task)

        clip_scan()
        until(
            lambda: db.execute(
                "SELECT count(*) FROM mymedia.short_file WHERE library_id=%s",
                (clip_id,),
            ).fetchone()[0]
        )
        before = probes(api)
        clip_scan()
        assert probes(api) == before and not items(clip_id)
        # Use the actual retry timer. A restart must not lose the queued attempt.
        db.execute("UPDATE mymedia.work_limit SET retries=1, delay=5 WHERE kind='metadata'")
        slow.set()
        target = items()[0]
        change(target, "match", provider="tmdb", externalId="99")

        def target_row():
            return next(i for i in items() if i["id"] == target["id"])

        def retry_state():
            return db.execute(
                "SELECT status,failures,retry_at IS NOT NULL FROM mymedia.metadata_queue WHERE item_id=%s",
                (target["id"],),
            ).fetchone()

        assert slow_request.wait(25)
        started_at = time.monotonic()
        play = api("Playback", dict(itemId=target["id"], player="mpv", mode="direct"))
        request = Request(api.base + play["url"], headers={"Range": "bytes=8-4095"})
        with urlopen(request, timeout=5) as response:
            assert response.status == 206
            assert response.read() == Path(target["path"]).read_bytes()[8:4096]
        assert retry_state()[0] == "running"
        print("Direct playback during slow metadata request (ms)",
              round((time.monotonic() - started_at) * 1000, 1))
        until(lambda: target_row().get("reason") == "TMDB 读取详情失败，元数据来源响应超时，稍后重试")
        assert target_row()["playable"] and retry_state() == ("queued", 1, True)
        slow.clear()
    with server(root, 1, MYMEDIA_FIXTURE_PORT=str(http.server_port),
                MYMEDIA_APPRISE_URL=f"http://127.0.0.1:{http.server_port}",
                MYMEDIA_APPRISE_KEY="local-test", MYMEDIA_APPRISE_METADATA_FAILURE="1", **metadata_env) as api:
        with urlopen(api.base + "/manage/apprise") as response:
            assert json.load(response)["metadataFailure"]
        until(lambda: target_row().get("reason") == "已采集")
        recovered = target_row()
        assert recovered["state"] == "ready" and recovered["externalId"] == "99"
        assert retry_state() == ("done", 0, False)

        # With retries disabled a 503 must not promise a retry or replace valid data.
        db.execute("UPDATE mymedia.work_limit SET retries=0 WHERE kind='metadata'")
        unavailable.set()
        change(recovered, "refresh")
        until(lambda: target_row().get("reason") == "TMDB 读取详情失败，来源服务异常（HTTP 503）")
        failed = target_row()
        assert failed["playable"] and failed["fields"] == recovered["fields"]
        assert retry_state() == ("failed", 1, False)
        unavailable.clear()
        change(failed, "refresh")
        until(lambda: target_row().get("reason") == "已采集")
        assert retry_state() == ("done", 0, False)
        assert len(items()) == 2
        # Hold the first response until another worker fetches the same ID
        # in a different language. A serial fallback must not satisfy this test.
        db.execute("UPDATE mymedia.work_limit SET slots=2 WHERE kind='metadata'")
        shared = root / "media/parallel"
        shared.mkdir()
        shutil.copyfile(original, shared / original.name)
        parallel_languages.set()
        english = library("Parallel EN", "en-US", shared)
        assert english_pending.wait(10)
        chinese = library("Parallel ZH", "zh-CN", shared)
        assert overlap.wait(6)
        for key, language in [(english, "en-US"), (chinese, "zh-CN")]:
            until(lambda: items(key) and items(key)[0]["state"] == "ready")
            assert items(key)[0]["title"] == f"Show {language} 10"
        print("Parallel metadata languages OK")
        # Ongoing writes to another file must not starve a finished download.
        busy = root / "media/busy"
        busy.mkdir()
        busy_id = api(
            "CreateLibrary",
            dict(name="Busy", roots=[str(busy)], kind="movie", language="zh"),
        )["id"]
        first_scan = db.execute(
            "SELECT id::text FROM mymedia.scan WHERE library_id=%s", (busy_id,)
        ).fetchone()[0]
        wait_for(api, "completed", first_scan)
        time.sleep(2.2)
        shutil.copyfile(original, busy / "Finished.mp4")

        def write_while_waiting():
            (busy / "Unfinished.part").touch()
            return items(busy_id)

        finished = until(write_while_waiting)
        assert len(finished) == 1
        assert db.execute(
            """SELECT count(*) FROM mymedia.scan WHERE library_id=%s
               AND trigger_kind='event' AND status IN ('running','completed')""",
            (busy_id,),
        ).fetchone()[0] >= 1
        print("Continuous directory activity OK")
        auto_dir = root / "media/automatic"
        auto_dir.mkdir()
        for episode in range(3, 7):
            shutil.copyfile(original, auto_dir / f"Show.S02E{episode:02}.mp4")
        batch_start = len(calls)
        automatic = api("CreateLibrary", dict(
            name="Automatic", kind="anime", language="zh-CN",
            roots=[str(auto_dir)], provider="auto",
        ))["id"]
        def merged_fields():
            row = db.execute(
                """SELECT c.provider,c.external_id,r.score,c.meta_voices,c.meta_episode_title,c.meta_bangumi_id
                   FROM mymedia.catalog_item c LEFT JOIN mymedia.catalog_rating r ON r.item_id=c.id AND r.provider='tmdb'
                   WHERE library_id=%s AND episode='3' AND note='已采集'""",
                (automatic,),
            ).fetchone()
            return row
        source_name, external_id, score, voices, title, bangumi = until(merged_fields)
        auto_fields = dict(tmdbScore=score, voices=voices, episodeTitle=title, bangumiId=bangumi)
        assert (source_name, external_id) == ("tmdb", "10")
        assert auto_fields["tmdbScore"] == "8.3" and auto_fields["voices"] == "叶", auto_fields
        assert auto_fields["episodeTitle"] == "重逢"
        assert auto_fields["bangumiId"] == "42"
        until(lambda: db.execute(
            "SELECT count(*) FROM mymedia.catalog WHERE library_id=%s AND note='已采集'",
            (automatic,),
        ).fetchone()[0] == 4)
        paths = [urlparse(p).path for p in calls[batch_start:]]
        # Each independent episode lookup starts with a fresh provider context.
        requests = 4
        for path in ("/tmdb/tv/10", "/bangumi/subjects/42/characters", "/tvmaze/shows/5"):
            assert paths.count(path) == requests, paths
        assert paths.count("/tmdb/tv/10/season/2") == requests, paths
        assert paths.count("/tvmaze/shows/5/episodebynumber") == 3, paths
        for n in range(3, 7):
            assert paths.count(f"/tmdb/tv/10/season/2/episode/{n}") == (0 if n == 4 else 1), paths
        assert db.execute(
            "SELECT meta_episode_title,meta_episode_summary FROM mymedia.catalog WHERE library_id=%s AND episode='4'",
            (automatic,),
        ).fetchone() == ("归途", "剧情")
        until(lambda: notices)
        assert notices[0]["type"] == "failure" and "HTTP 503" in notices[0]["body"]
        assert "fixture-secret" not in str(notices) and target["path"] not in str(notices)
        print("Automatic field merge and shared series requests OK")
        # Disconnect the root while a provider response is in flight. Neither
        # an older copy preview nor the provider may alter the offline item.
        primary, sibling = root / "media/primary", root / "media/sibling"
        primary.mkdir()
        sibling.mkdir()
        src = primary / original.name
        shutil.copyfile(original, src)
        protected = api("CreateLibrary", dict(
            name="Offline", kind="series", language="zh-CN",
            roots=[str(primary), str(sibling)], provider="tmdb",
        ))["id"]
        # Creation already queued the initial scan. Disable the watcher before
        # waiting for metadata, or a delayed directory event can queue a second scan.
        db.execute(
            """UPDATE mymedia.library SET watch=false,dirty_at=NULL
               WHERE id=%s""", (protected,)
        )
        until(lambda: items(protected) and items(protected)[0]["state"] == "ready")
        gate.clear()
        started.clear()
        ident = items(protected)[0]["id"]
        api("ChangeItems", dict(
            libraryId=protected, ids=[ident], revisions=[items(protected)[0]["revision"]],
            action="match", provider="tmdb", externalId="21",
        ))
        assert started.wait(8)
        before = items(protected)[0]

        def snapshot():
            row = db.execute("SELECT * FROM mymedia.catalog_item WHERE id=%s", (ident,))
            stable = {"fingerprint","revision","thumbnail","problem","refresh_at","refresh_failures"}
            return {col.name: value for col, value in zip(row.description, row.fetchone(), strict=True)
                    if col.name in stable or col.name.startswith("meta_")}

        def plan(payload, suffix=""):
            req = Request(api.base + "/manage/files/" + protected + suffix,
                          json.dumps(payload).encode(), {"Content-Type": "application/json"})
            return json.load(urlopen(req, timeout=5))

        baseline = snapshot()
        intent = dict(action="copy", scope="version", root=1,
                      items=[dict(id=ident, revision=int(before["revision"]))])
        preview = plan(intent)
        detached = root / "disconnected"
        primary.rename(detached)
        gate.set()
        until(lambda: items(protected)[0]["state"] == "offline")
        until(lambda: db.execute(
            "SELECT claim IS NULL FROM mymedia.catalog WHERE id=%s", (ident,)
        ).fetchone()[0])
        assert snapshot() == baseline and not items(protected)[0].get("playable")
        try:
            plan(intent)
            raise AssertionError("Offline copy preview unexpectedly permitted")
        except HTTPError as exc:
            assert exc.code == 400
        assert not list(sibling.iterdir()) and (detached / src.name).is_file()
        sibling.rename(root / "other-disconnected")

    link = dict(library_id=automatic, season=2, episode=13, tmdb=10, tmdb_season=0,
                tmdb_episode=1, bangumi=42, bangumi_episode=556, air="2020-02-03", bangumi_air="2020-03-03")
    (root / "1/config/episode-map.json").write_text(json.dumps([link]))

    def offline_roots():
        return next(l for l in api("ListLibraries")["libraries"] if l["id"] == protected).get("unavailable", [])

    sync_env = dict(MYMEDIA_FIXTURE_PORT=str(http.server_port), MYMEDIA_ANIME_SYNC="1",
                    MYMEDIA_MAPPING_FIXTURE_PORT=str(http.server_port), **metadata_env)
    with server(root, 1, **sync_env) as api:
        until(lambda: len(offline_roots()) == 2)
        assert until(lambda: db.execute("SELECT revision FROM mymedia.anime_mapping_release").fetchone()) == ("a"*40,)
        until(lambda: db.execute("SELECT revision FROM mymedia.anime_archive").fetchone())
        assert calls.index("/archive/raw/latest.json") < calls.index("/archive/latest.json")
        assert db.execute("""SELECT subject,sequel,listed FROM mymedia.anime_quarters LEFT JOIN mymedia.anime_sequel USING(subject)
            WHERE quarter_start='2026-04-01' ORDER BY subject""").fetchall() == [(42,43,2),(43,44,2),(44,None,2)]
        # One local season, two consecutive Bangumi chapters. A conflicting air date vetoes the link.
        with db.transaction(force_rollback=True):
            db.execute("""INSERT INTO mymedia.catalog(library_id,root,path,fingerprint,series,season,episode,
                year,technical,problem,provider,external_id,meta_bangumi_id)
                VALUES(%s,%s,%s,'test','Previous','1','2','','','','tmdb','4500','42')""",
                       (automatic,str(auto_dir),str(auto_dir / "previous.mp4")))
            entries = [dict(season=2,episode=i,air=f"2026-04-{i+2:02}") for i in range(1,5)]
            db.execute("INSERT INTO mymedia.guide(provider,external_id,language,mapping) VALUES ('tmdb','4500','zh-CN','')")
            with db.cursor() as cur:
                cur.executemany("""INSERT INTO mymedia.guide_episode(provider,external_id,language,mapping,position,season,episode,air)
                    VALUES ('tmdb','4500','zh-CN','',%s,%s,%s,%s)""",
                    [(i, e["season"], e["episode"], e["air"]) for i, e in enumerate(entries, 1)])
            sql = render_query(Path(__file__).resolve().parents[1]/"server/app/src/metadata/refresh/chapters.sql")
            db.execute("PREPARE chapters(integer,integer,integer,text,text) AS "+sql)
            # The host supplies facts in one snapshot. Matching and rejection cases
            # run in metadata/tests/unit/providers/refresh/chapters.rs.
            check = f"EXECUTE chapters(4500,2,6,'zh-CN','{automatic}')"
            rows = db.execute(check).fetchall()
            assert sorted(row[1] for row in rows if row[0] == "guide") == [1, 2, 3, 4]
            assert [(r[3], r[4], r[1]) for r in rows if r[0] == "anchor"] == [(42, 1, 2)]
            assert sorted((r[3], r[6]) for r in rows if r[0] == "subject") == [(42, 43), (43, 44), (44, None)]
            assert [(r[3], r[7], r[9]) for r in rows if r[8] == 441] == [(44, 1, False)]
            db.execute("""UPDATE mymedia.catalog SET season='2',episode='1'
                          WHERE library_id=%s AND external_id='4500'""", (automatic,))
            assert [(r[3], r[4], r[1]) for r in db.execute(check) if r[0] == "anchor"] == [(42, 2, 1)]
        login_start = len(logins)
        mapped_start = len(calls)
        tagged = auto_dir / "Mapped [tmdbid=10]"
        tagged.mkdir()
        (tagged / "Mapped.S02E14.nfo").write_text('<episodedetails><uniqueid type="tvdb">31415</uniqueid></episodedetails>')
        for number in (13, 14, 99):
            shutil.copyfile(original, tagged / f"Mapped.S02E{number}.mp4")
        def mapped_row(number):
            return db.execute(
                """SELECT meta_episode_title, meta_episode_summary, note
                   FROM mymedia.catalog WHERE library_id=%s AND season='2' AND episode=%s
                   AND refreshed_at IS NOT NULL""", (automatic, str(number)),
            ).fetchone()
        assert until(lambda: mapped_row(13)) == ("第三集", "核实后的剧情", "已采集")
        assert until(lambda: mapped_row(14)) == ("第三集", "核实后的剧情", "已采集")
        assert db.execute("""SELECT count(*) FROM mymedia.catalog WHERE library_id=%s
            AND season='2' AND episode IN ('13','14') AND meta_episode_title<>'' AND meta_episode_summary<>'' AND meta_still<>''
            AND refresh_at=refreshed_at+interval '365 days'""", (automatic,)).fetchone() == (2,)
        assert db.execute("""SELECT i.bangumi_episode, i.verified_season::text
            FROM mymedia.anime_identification i JOIN mymedia.catalog c
            ON c.id=i.item_id AND c.fingerprint=i.fingerprint
            WHERE library_id=%s AND episode='14'""", (automatic,)).fetchone() == (555, "0")
        missing = until(lambda: mapped_row(99))[2]
        # Intake waits for a successful metadata refresh. Episode 99 has no
        # title yet, so only the two verified episodes can move at this point.
        def moved_episodes():
            return db.execute("""SELECT count(*) FROM mymedia.catalog WHERE library_id=%s
                AND season='2' AND episode IN ('13','14','99') AND path NOT LIKE %s""",
                (automatic, str(tagged) + "/%")).fetchone()[0]
        until(lambda: moved_episodes() == 2)
        assert (tagged / "Mapped.S02E99.mp4").is_file()
        mapped_calls = calls[mapped_start:]
        mapped_paths = [urlparse(p).path for p in mapped_calls]
        for path in ("/tmdb/tv/10/season/0/episode/1", "/bangumi/episodes/555", "/bangumi/episodes/556"):
            assert mapped_paths.count(path) == 1, mapped_paths
        # One live downloader check per move.
        checks = [p for p in mapped_calls if p.startswith("/api/v2/torrents/info")]
        assert checks.count("/api/v2/torrents/info?filter=all") == 2, checks
        assert len(logins) - login_start <= 1
        # The host shares the verified special across the two mapped episodes.
        # E99 fails once. Its separate work-only fallback fills missing series
        # fields without retrying the episode or retaining the failed RPC's data.
        assert mapped_paths.count("/tmdb/tv/10/season/2/episode/99") == 1, mapped_paths
        assert mapped_paths.count("/tmdb/tv/10") == 3, mapped_paths
        assert "TMDB" in missing and "S02E99" in missing and "HTTP 404" in missing
        assert "fixture-secret" not in missing
        db.execute("""INSERT INTO mymedia.anime_identification
                   SELECT id,fingerprint,555,'2020-02-03' FROM mymedia.catalog WHERE library_id=%s AND episode='99'""", (automatic,))
        def refresh_missing():
            item, rev = db.execute("SELECT id,revision FROM mymedia.catalog WHERE library_id=%s AND episode='99'", (automatic,)).fetchone()
            api("ChangeItems", dict(libraryId=automatic, ids=[str(item)], revisions=[str(rev)], action="refresh"))
        refresh_missing()
        until(lambda: mapped_row(99) == ("第三集", "核实后的剧情", "已采集"))
        until(lambda: moved_episodes() == 3)
        assert calls[mapped_start:].count("/api/v2/torrents/info?filter=all") == 3
        db.execute("UPDATE mymedia.anime_identification SET fingerprint='replaced'")
        refresh_missing()
        until(lambda: "HTTP 404" in mapped_row(99)[2])
        print("Verified Bangumi and TMDB episode mapping and missing episode reason OK")
        assert snapshot() == baseline
        try:
            plan(dict(token=preview["token"], confirm="确认执行"), "/execute")
            raise AssertionError("Offline copy unexpectedly permitted")
        except HTTPError as exc:
            assert exc.code == 400
        assert not list((root / "other-disconnected").iterdir())
        wait_for_count = len(calls)
        time.sleep(2.3)
        assert db.execute(
            "SELECT count(*) FROM mymedia.scan WHERE library_id=%s", (protected,)
        ).fetchone() == (1,)
        assert not any(urlparse(p).path.endswith("/21") for p in calls[wait_for_count:])
        assert snapshot() == baseline
    detached.rename(primary)
    shutil.copyfile(src, primary / "Show.S02E06.mp4")
    assets = snapshot_assets("b")
    with server(root, 1, **sync_env) as api:
        until(lambda: offline_roots() == [str(sibling)])
        until(lambda: any("b"*40 + "/episodes.json" in path for path in calls))
        until(lambda: len(items(protected)) == 2)
        until(lambda: all(i["state"] == "ready" for i in items(protected)))
        restored = next(i for i in items(protected) if i["id"] == ident)
        assert restored["playable"] and restored["title"] == "Show zh-CN 21"
        assert db.execute(
            """SELECT trigger_kind,status,attempts,reason FROM mymedia.scan
               WHERE library_id=%s AND trigger_kind<>'initial'""", (protected,)
        ).fetchall() == [("recovery", "completed", 1, "已跳过离线目录，恢复后自动补扫")]
        print("Offline metadata, copy protection and partial recovery OK")
        # Exit the context (SIGINT) with one response still pending.
        gate.clear()
        started.clear()
        api("ChangeItems", dict(
            libraryId=protected, ids=[ident], revisions=[restored["revision"]], action="refresh",
        ))
        assert started.wait(8)
        release = Timer(0.35, gate.set)
        release.start()
    release.join()
    assert db.execute("SELECT revision FROM mymedia.anime_mapping_release").fetchone() == ("a"*40,)
    assert db.execute("SELECT bangumi_episode FROM mymedia.anime_episode").fetchall() == [(555,)]
    assert db.execute(
        """SELECT claim IS NULL,refresh_at>now(),note FROM mymedia.catalog WHERE id=%s""",
        (ident,),
    ).fetchone() == (True, True, "已采集")
    check_mapping_changes(db, automatic, auto_dir)
    # Valid provider payload, but an invalid parent fails after COPY and after
    # the revision has been written. Nothing from the transaction may escape.
    previous = db.execute("SELECT revision,synced_at FROM mymedia.anime_mapping_release").fetchone()
    last_log = db.execute("SELECT max(id) FROM mymedia.sync_log").fetchone()[0]
    assets = snapshot_assets("c", orphan=True)
    with server(root, 1, **sync_env):
        until(lambda: db.execute("""SELECT 1 FROM mymedia.sync_log
            WHERE id>%s AND source='Bangumi' AND result='snapshot import'""", (last_log,)).fetchone())
    assert db.execute("SELECT revision,synced_at FROM mymedia.anime_mapping_release").fetchone() == previous
    assert db.execute("SELECT bangumi FROM mymedia.anime_episode").fetchall() == [(42,)]
    assert db.execute("SELECT tmdb_id FROM mymedia.subject_target").fetchall() == [(10,)]
    # Retry the same revision, preserving repeated targets and all typed child rows.
    assets = snapshot_assets("c")
    with server(root, 1, **sync_env):
        until(lambda: db.execute("SELECT 1 FROM mymedia.anime_mapping_release WHERE revision=%s",
                                 ("c"*40,)).fetchone())
    for kind in ("episode", "subject"):
        assert db.execute(f"""SELECT position,kind,tmdb_id,season,episode
            FROM mymedia.{kind}_target ORDER BY position""").fetchall() == [
            (1, "tv", 10, 0, 1), (2, "movie", 99, None, None), (3, "movie", 99, None, None)
        ]
        rows = db.execute(f"""SELECT path,kind,string_value,number_value,boolean_value
            FROM mymedia.{kind}_target_property WHERE position=1 ORDER BY ordinal""").fetchall()
        prefix = ["extension", 'key"\\,']
        assert rows == [
            (["extension"], "object", None, None, None), (prefix, "array", None, None, None),
            (prefix+["0"], "null", None, None, None), (prefix+["1"], "boolean", None, None, True),
            (prefix+["2"], "number", None, -1.25, None), (prefix+["3"], "string", "片\t屿\n\\N", None, None),
            (prefix+["4"], "array", None, None, None), (prefix+["5"], "object", None, None, None),
        ]
    # A replica may serve a valid but older release after a successful update.
    # Do not replace the newer rows or change the last successful installation time.
    previous = db.execute("SELECT revision,synced_at FROM mymedia.anime_mapping_release").fetchone()
    last_log = db.execute("SELECT max(id) FROM mymedia.sync_log").fetchone()[0]
    assets = snapshot_assets("a")
    with server(root, 1, **sync_env):
        until(lambda: db.execute("""SELECT 1 FROM mymedia.sync_log
            WHERE id>%s AND source='Bangumi' AND result='成功' AND revision=%s""",
            (last_log, "c"*40)).fetchone())
    assert db.execute("SELECT revision,synced_at FROM mymedia.anime_mapping_release").fetchone() == previous
    for kind in ("episode", "subject"):
        assert db.execute(f"SELECT tmdb_id FROM mymedia.{kind}_target ORDER BY position").fetchall() == [
            (10,), (99,), (99,)
        ]
    print("Mapping COPY, atomic rollback, retry and stale release protection OK")
    print("Metadata graceful restart OK")
    print(
        "M2 OK: inspection, metadata, refresh, provider race, locks, watch, scope and missing-file protection"
    )
    http.shutdown()
