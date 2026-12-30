"""Run native collection with local source fixtures and a fresh PostgreSQL database."""

import base64
import io
import json
import os
import socket
import subprocess
import tempfile
import time
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlparse
from urllib.request import Request, urlopen

import psycopg
from metadata_service import metadata_service
from harness import collect_coverage, server, url, wait_for, wait_for_idle_library

calls = []


class Sources(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = urlparse(self.path).path
        calls.append(path)
        if path == "/images/t/p/original/poster.png" and getattr(self.server, "image_error", None):
            self.send_error(self.server.image_error)
            return
        if path.startswith("/images/"):
            image = base64.b64decode(
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/aX8AAAAASUVORK5CYII="
            )
            if path.startswith("/images/digital/video/"):
                image = jacket.read_bytes()
            self.send_response(200)
            self.send_header("Content-Length", str(len(image)))
            self.end_headers()
            self.wfile.write(image)
            return
        body = json.loads(
            self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}"
        )
        if path == "/custom/localization":
            assert self.headers["Content-Type"] == "application/json"
            assert "Connect-Protocol-Version" not in self.headers
            assert self.headers["Authorization"] == "Bearer local"
            assert "confidential" not in str(body) and ".private-video" not in str(body)
            # The cast and the individual actress credit must agree.
            credits = {"Alex、Lee": "亚历克斯、李", "Alex": "亚历克斯", "Lee": "李"}
            data = {"translations": [credits.get(v, "译文" + v) if body["target_language"] == "zh-CN"
                                     else "译文" + v for v in body["texts"]]}
        elif path == "/match":
            assert "targets" not in str(body) and "source_files" not in str(body)
            data = {
                "choices": [
                    {
                        "message": {
                            "content": json.dumps({"confident": True, "index": 0})
                        }
                    }
                ]
            }
        elif path == "/TMDB/3/search/movie":
            data = {
                "results": [
                    dict(id=i, title="Orbit", release_date="2020-02-02")
                    for i in (12, 13)
                ]
            }
        elif path == "/TMDB/3/movie/401":
            self.send_error(401)
            return
        elif path == "/TMDB/3/authentication":
            data = {"success": True}
        elif path.startswith("/TMDB/3/movie/") and path.split("/")[-1].isdigit():
            data = dict(
                id=int(path.split("/")[-1]),
                title="Orbit",
                original_title="Orbit",
                imdb_id="tt1234567",
                poster_path="/poster.png" if path.endswith("/13") else None,
                original_language="en",
                overview="A journey",
                vote_average=8,
                vote_count=20,
                release_date="2020-02-02",
                translations={
                    "translations": [
                        {
                            "iso_639_1": "zh",
                            "iso_3166_1": "CN",
                            "data": {"title": "轨道"},
                        }
                    ]
                },
            )
        elif path == "/Bangumi/v0/me":
            data = {"id": 1}
        elif path == "/Bangumi/v0/subjects/42":
            data = dict(
                id=42,
                type=2,
                platform="TV",
                name="Demo",
                name_cn="星辰",
                summary="作品简介",
                infobox=[
                    dict(key="单集片长", value="24分钟"),
                    dict(key="语言", value="日语、英语、日语"),
                    dict(key="别名", value=[dict(v="Demo TV")]),
                ],
                tags=[dict(name="科幻")],
                images=dict(small="https://lain.bgm.tv/pic/cover/s/42.png"),
            )
        elif path == "/Bangumi/v0/episodes":
            data = {
                "data": [
                    dict(id=53, type=0, sort=1, ep=1, name_cn="相遇", desc="剧情")
                ],
                "offset": 0,
                "total": 1,
            }
        elif path.startswith("/Bangumi/v0/subjects/42/"):
            data = []
        elif path == "/Bangumi/v0/search/subjects":
            data = {"data": [
                dict(id=42, type=2, platform="TV", name="Demo", name_cn="星辰"),
                dict(id=43, type=2, platform="电影", name="Demo Movie"),
            ] if body.get("keyword") == "Demo" else []}
        elif path == "/TVmaze/search/shows":
            data = [dict(show=dict(id=5, name="Demo", premiered="2020-01-01",
                                   language="English", image=dict(medium="https://static.tvmaze.com/demo.png"))),
                    dict(show=dict(name="No ID"))]
        elif path == "/Wikidata/w/api.php":
            term = parse_qs(urlparse(self.path).query).get("srsearch", [""])[0]
            hits = [{"title": "Q7"}, {"title": "invalid"}] if "Starlight" in term else []
            data = {"query": {"search": hits}, "entities": {
                "Q9": {"labels": {"zh": {"value": "导演甲"}}},
            }}
        elif path == "/Wikidata/wiki/Special:EntityData/Q7.json":
            claims = {
                k: [{"mainsnak": {"datavalue": {"value": v}}}]
                for k, v in [
                    ("P31", {"id": "Q5398426"}),
                    ("P8600", "5"),
                    ("P5732", "42"),
                    ("P364", {"id": "Q1860"}),
                    ("P1476", {"language": "en", "text": "Starlight"}),
                    ("P577", {"time": "+2020-01-02T00:00:00Z", "precision": 11}),
                    ("P582", {"time": "+2022-10-01T00:00:00Z", "precision": 10}),
                    ("P2047", {"amount": "+1440", "unit": "http://www.wikidata.org/entity/Q11574"}),
                    ("P57", {"id": "Q9"}),
                    ("P18", "Star light.jpg"),
                ]
            }
            data = {
                "entities": {
                    "Q7": {
                        "id": "Q7",
                        "claims": claims,
                        "labels": {"en": {"value": "Demo"}},
                        "aliases": {"en": [{"value": "Stars"}]},
                    }
                }
            }
        elif path == "/TVmaze/shows/5":
            data = dict(
                id=5, name="Demo", language="English", summary="<p>Synopsis</p>"
            )
        elif path == "/TVmaze/shows/5/episodes":
            data = [dict(id=51, number=1, season=1, name="First")]
        elif path.startswith("/R18.dev/"):
            data = dict(
                dvd_id="ABC-123",
                content_id="abc123",
                title_en="Sample",
                actresses=[{"name": "Alex"}],
                actors=[{"name": "Alex"}, {"name": "Lee"}],
                comment_ja="Original",
            )
        elif path.startswith("/JAVDatabase/"):
            data = '<div class="movietable"><p class="mb-1"><b>DVD ID:</b> ABC-123</p></div>'
        elif path == "/JavDB/search":
            data = '<div class="movie-list"><a class="box" href="/v/item"><div class="video-title"><strong>ABC-123</strong></div></a></div>'
        elif path == "/JavDB/v/item":
            data = '<div class="movie-panel-info"><div class="first-block"><span class="value">ABC-123</span></div></div>'
        else:
            self.send_error(404)
            return
        blob = (data if isinstance(data, str) else json.dumps(data)).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(blob)))
        self.end_headers()
        self.wfile.write(blob)

    do_POST = do_GET


with (
    psycopg.connect(url, autocommit=True) as db,
    tempfile.TemporaryDirectory() as tmp,
    ThreadingHTTPServer(("127.0.0.1", 0), Sources) as src,
    metadata_service(
        src.server_port,
        MYMEDIA_METADATA_AI_URL=f"http://127.0.0.1:{src.server_port}/match",
        MYMEDIA_METADATA_AI_MODEL="test",
    ) as metadata,
):
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError("Requires a fresh disposable database")
    Thread(target=src.serve_forever, daemon=True).start()
    root = Path(tmp).resolve()
    folder = root / "media" / "movies"
    folder.mkdir(parents=True)
    # A catalog-only row becomes missing when startup reconciliation runs
    # during the browser assertions. Keep the file present across restarts.
    video = folder / "Orbit.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=s=160x90:d=1",
        "-f", "lavfi", "-i", "anullsrc=d=1", "-c:v", "mpeg4", "-c:a", "aac", str(video),
    ], check=True, timeout=20)
    base = f"http://127.0.0.1:{src.server_port}"
    env = dict(
        **metadata,
        MYMEDIA_FIXTURE_PORT=str(src.server_port),
        MYMEDIA_TMDB_API_KEY="" if metadata["MYMEDIA_METADATA_URL"] else "fixture",
        MYMEDIA_BANGUMI_TOKEN="" if metadata["MYMEDIA_METADATA_URL"] else "fixture",
        MYMEDIA_METADATA_TRANSLATION_URL=base + "/custom/localization",
        MYMEDIA_METADATA_TRANSLATION_TOKEN="local",
    )

    def call(action, expected=200, library=None, **kwargs):
        req = Request(
            api.base + "/manage/harvest",
            json.dumps(dict(action=action, library=library or lib, **kwargs)).encode(),
            {"Content-Type": "application/json"},
        )
        try:
            with urlopen(req, timeout=10) as response:
                assert response.status == expected
                return response.read() if action == "export" and not kwargs.get("download") else json.load(response)
        except HTTPError as e:
            assert e.code == expected, (action, e.read())

    def wait(batch, states):
        for _ in range(150):
            rows = call("list", batch=batch)
            if sorted(i["status"] for i in rows) == sorted(states):
                return {i["request"]["query"]: i for i in rows}
            time.sleep(0.2)
        raise AssertionError((rows, calls))

    with server(root, 1, **env) as api:
        (root / "1/shared" / "imdb-ratings.json").write_text(
            '{"tt1234567":{"value":8.1,"count":370}}'
        )
        api("Configure", dict(serverName="Collections", cacheGib=1, apply=True))
        lib = api(
            "CreateLibrary",
            dict(name="Movies", kind="movie", provider="local", language="zh-CN", roots=[str(folder)]),
        )["id"]
        wait_for(api, "completed")
        assert call("settings") == dict(ai=True, translation=True)
        call("preview", paths=["../x.mp4"], expected=400)
        preview = call(
            "preview",
            paths=[
                "Shows/Dark (2017)/Season 01/S01E01.mkv",
                "Shows/Dark (2017)/Season 01/S01E02.mp4",
                "Shows/trailer.mp4",
            ],
        )
        assert len(preview["works"]) == 1 and preview["files"] == 2, preview
        call(
            "submit",
            items=[dict(query="Test", kind="movie", languages=["wrong"])],
            expected=400,
        )
        db.execute(
            "UPDATE mymedia.work_limit SET slots=0,retries=0 WHERE kind='metadata'"
        )
        batch = call(
            "submit",
            items=[
                dict(query="Orbit", kind="movie", ai=False, languages=["zh-CN", "ja"]),
                dict(query="Q7", kind="series"),
                dict(query="ABC-123", kind="av"),
                dict(query="Other", kind="movie"),
                dict(query="tvmaze:5", kind="series"),
            ],
        )["batch"]
        assert call("pause", batch=batch)["count"] == 5
        assert len(call("list", status="paused")) == 5
    with server(root, 1, MYMEDIA_ANIME_SYNC="1", MYMEDIA_IMDB_SYNC="1", MYMEDIA_AUTO_IMPORT="0",
                MYMEDIA_METADATA_URL="", MYMEDIA_METADATA_TOKEN="") as api:
        assert call("resume", batch=batch)["count"] == 5
        db.execute("UPDATE mymedia.work_limit SET slots=2 WHERE kind='metadata'")
        time.sleep(2.1)  # Let a full polling interval elapse without a metadata peer.
        rows = call("list", batch=batch)
        assert len(rows) == 5 and all(row["status"] == "queued" for row in rows), rows
    with server(root, 1, MYMEDIA_AUTO_IMPORT="1", **env) as api:
        rows = wait(batch, ["done"] * 4 + ["review"])
        # The Wikidata and direct TVmaze jobs independently resolve show 5 in separate stateless requests.
        assert calls.count("/TVmaze/shows/5") == 2, calls
        assert calls.count("/TVmaze/shows/5/episodes") == 2, calls
        assert len(rows["Orbit"]["candidates"]) == 2 and "/match" in calls
        movie = rows["Orbit"]["id"]
        assert call("correct", id=movie, provider="tmdb", external="12")["count"] == 1
        wait(batch, ["done"] * 5)
        detail = call("detail", id=movie)
        assert (
            detail["fields"]["title"] == "轨道"
            and detail["field_sources"]["title"] == "TMDB"
        ), detail
        assert detail["localized_metadata"]["ja"]["description"] == "译文A journey", (
            detail
        )
        assert len(call("list", language="en", q="Orbit", kind="movie")) >= 1
        for query, expected in [
            ("Q7", ["Bangumi", "Wikidata", "TVmaze"]),
            ("ABC-123", ["R18.dev", "JAVDatabase", "JavDB"]),
        ]:
            sources = call("detail", id=rows[query]["id"])["sources"]
            assert [
                s["provider"] for s in sources if s["status"] == "ok"
            ] == expected, sources
        opts = dict(
            metadata=True,
            nfo=True,
            raw=True,
            episodes=True,
            synopsis=True,
            credits=True,
            ratings=True,
            directory="{title}",
            prefix="{title} S{seasonFormat}E{episodeFormat}",
        )
        call("export", expected=400, ids=[], options=opts, download=True)
        ticket = call("export", ids=[movie], options=dict(metadata=True), download=True)["ticket"]
        download_url = api.base + "/manage/harvest/download/" + ticket
        with urlopen(download_url, timeout=5) as response:
            assert response.headers["Cache-Control"] == "no-store"
            assert response.headers.get_filename() == "片屿.zip"
            body = response.read()
            assert int(response.headers["Content-Length"]) == len(body)
            with zipfile.ZipFile(io.BytesIO(body)) as archive:
                assert archive.testzip() is None
        try:
            urlopen(download_url, timeout=5)
            raise AssertionError("Download ticket was reusable")
        except HTTPError as e:
            assert e.code == 404
        data = call("export", ids=[movie, rows["tvmaze:5"]["id"]], options=opts)
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            assert z.testzip() is None
            assert any(p.endswith("S01E01-metadata.json") for p in z.namelist())
            assert b'name="imdb"' in z.read(
                next(p for p in z.namelist() if p.endswith("movie.nfo"))
            )
            assert all(
                any(p.endswith(k) for p in z.namelist())
                for k in [
                    "movie.nfo",
                    "tvshow.nfo",
                    "S01E01.nfo",
                    "metadata.json",
                    "sources.json",
                    "files.json",
                ]
            ), z.namelist()
        # A restart may still be reconciling the file and advancing its revision.
        wait_for_idle_library(db, lib)
        target, revision = db.execute(
            """UPDATE mymedia.catalog SET series='Orbit', year='2020',
               meta_title='自定', locked='{title}'
               WHERE library_id=%s AND path=%s AND missing_since IS NULL AND problem=''
               RETURNING id, revision""",
            (lib, str(video)),
        ).fetchone()
        targets = [dict(id=str(target), revision=str(revision))]
        assert call("apply", id=movie, targets=targets, replace=True)["count"] == 1
        call("apply", id=movie, targets=targets, replace=True, expected=400)
        saved = db.execute(
            "SELECT meta_title,meta_summary,external_id FROM mymedia.catalog WHERE id=%s", (target,)
        ).fetchone()
        assert (
            saved[0] == "自定" and saved[1] and saved[2] == "12"
        ), saved
        assert (
            call("correct", ids=[movie], provider="tmdb", external="13")["count"] == 1
        )
        wait(batch, ["done"] * 6)
        assert call("detail", id=movie)["identity"]["id"] == "12"
        rerun = call("submit", items=[dict(kind="movie", query="Orbit")])["batch"]
        assert wait(rerun, ["done"])["Orbit"]["request"]["external"] == "13"
        for provider in ("tmdb", "bangumi"):
            assert call("validate", provider=provider)["ok"]
        assert (
            len(
                call(
                    "search",
                    item=dict(query="Orbit", kind="movie", provider="tmdb", year=2020),
                )["candidates"]
            )
            == 2
        )
        query = dict(query="Orbit", kind="movie", provider="tmdb", year=2020)
        assert call("suggest", item=query)["match"]["id"] == "12"
        assert call("suggest", item={**query, "year": 2021})["match"] is None
        call("suggest", item=dict(query="ABC-123", kind="av"), expected=400)
        # Source-specific lookups must honor the requested kind and year.
        def search(query, **options):
            return call("search", item=dict(query=query, **options))

        (show,) = search("Demo", kind="series", provider="tvmaze", year=2020)["candidates"]
        assert (show["id"], show["original_languages"]) == ("5", ["en"])
        assert not search("Demo", kind="series", provider="tvmaze", year=2021)["candidates"]
        assert search("Demo", kind="movie", provider="tvmaze")["notes"]
        (animated,) = search("Demo", kind="series", provider="bangumi")["candidates"]
        assert animated["id"] == "42" and animated["title"] == "星辰"
        (direct,) = search("bangumi:42", kind="series")["candidates"]
        assert direct["original_languages"] == ["ja", "en"]
        assert "Demo TV" in direct["match_titles"] and direct["cover_url"].endswith("/42.png")
        assert search("bangumi:42", kind="movie")["notes"]
        (wiki,) = search("Starlight", kind="series", provider="wikidata", year=2020)["candidates"]
        assert wiki["id"] == "Q7" and wiki["original_languages"] == ["en"], wiki
        assert {"Stars", "Starlight"} <= set(wiki["match_titles"])
        assert "Star%20light.jpg" in wiki["cover_url"]
        assert not search("Starlight", kind="movie", provider="wikidata")["candidates"]
        call("search", item=dict(query="tmdb:bad", kind="movie"), expected=400)
        call("search", item=dict(query="bangumi:bad", kind="series"), expected=400)
        (film,) = search("tmdb:12", kind="movie")["candidates"]
        assert film["id"] == "12"
        assert not call("library", missing="summary")
        (entry,) = call("library", missing="poster")
        assert entry["id"] == str(target)
        selection = [dict(id=entry["id"], revision=entry["revision"])]
        preview = call("previewLibrary", kind="movie", missing="poster")
        assert preview["count"] == 1 and preview["works"][0]["targets"] == selection
        assert preview["works"][0]["source_files"] == [video.name]
        assert call("previewLibrary", kind="movie", targets=selection) == preview
        assert call("previewLibrary", kind="av", targets=selection)["works"][0]["query"] == (entry["externalId"] or video.stem)
        for bad in ([], selection * 2, [dict(id=entry["id"], revision="-1")]):
            call("previewLibrary", kind="movie", targets=bad, expected=400)
        job = dict(
            query="tmdb:12",
            kind="movie",
            targets=[dict(id=entry["id"], revision=entry["revision"])],
        )
        again = call("submit", items=[job])["batch"]
        ready = wait(again, ["done"])["tmdb:12"]["id"]
        call("apply", ids=[ready, movie], expected=400)
        assert call("apply", ids=[ready])["count"] == 1
        auto = call(
            "submit",
            items=[
                dict(
                    kind="movie",
                    query="tmdb:13",
                    export=dict(metadata=True, poster=True),
                )
            ],
        )["batch"]
        wait(auto, ["done"])
        for _ in range(100):
            output = call("list", batch=auto)[0]["output"]
            if output != "pending":
                break
            time.sleep(0.2)
        assert output.startswith("exports/"), output
        with zipfile.ZipFile(root / "1" / output) as z:
            assert z.testzip() is None and any(
                p.endswith(".png") for p in z.namelist()
            ), (z.namelist(), calls)
        snapshots = [call("list", batch=b)[0]["id"] for b in (rerun, auto)]
        assert len(set(snapshots)) == 2
        begin = len(calls)
        data = call("export", ids=snapshots, options=dict(metadata=True, poster=True))
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            images = [n for n in archive.namelist() if n.endswith(".png")]
            assert len(images) == 2 and archive.read(images[0]) == archive.read(images[1])
        assert calls[begin:].count("/images/t/p/original/poster.png") == 1
        av = rows["ABC-123"]["id"]
        data = call("export", ids=[av], options=dict(metadata=True))
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            fields = json.loads(
                z.read(next(p for p in z.namelist() if p.endswith("metadata.json")))
            )["fields"]
            assert not {
                "actors",
                "actresses",
                "other_cast",
                "description_original",
                "description",
            }.intersection(fields)
        denied = call("submit", items=[dict(kind="movie", query="tmdb:401")])["batch"]
        assert "TMDB" in wait(denied, ["failed"])["tmdb:401"]["note"]
        assert "HTTP 401" in call("list", batch=denied)[0]["note"]
        bad = call("submit", items=[dict(kind="series", query="tvmaze:99")])["batch"]
        wait(bad, ["failed"])
        assert call("retry", batch=bad)["count"] == 1
        assert call("cancel", batch=bad)["count"] == 1
        wait(bad, ["cancelled"])
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(
                    channel="chrome" if os.getenv("MYMEDIA_TEST_CHROME") else None
                )
                page = browser.new_page(viewport={"width": 1280, "height": 820})
                page.route("https://**/*", lambda route: route.abort())
                save = collect_coverage(page, "harvest")
                page.goto(api.base + "/catalog?library=" + lib)

                page.get_by_role("button", name="查询", exact=True).wait_for()
                assert not page.get_by_role("button", name="元数据采集").count()
                page.goto(api.base + "/catalog?library=" + lib + "&item=" + str(target))
                page.get_by_role("tab", name="匹配", exact=True).click(timeout=5000)
                page.get_by_label("中文名或原名").fill("Orbit")
                source_id = page.get_by_label("直接指定来源 ID")
                source_id.fill("13")
                page.get_by_role("button", name="AI 补全").click()
                page.get_by_text("AI 推荐", exact=False).wait_for(timeout=5000)
                assert source_id.input_value() == "12"
                for width in (1280, 390):
                    page.set_viewport_size({"width": width, "height": 820})
                    assert page.locator(".matchSearch button.mantine-Button-root").evaluate_all(
                        "buttons => buttons.length === 2 && buttons[0].offsetTop === buttons[1].offsetTop"
                    )
                    assert page.locator(".matchSearch").evaluate("el=>el.scrollWidth<=el.clientWidth")
                    if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                        page.screenshot(path=str(Path(dest) / f"match-{width}.png"))
                page.get_by_label("年份", exact=True).fill("2021")
                assert source_id.input_value() == "13"
                page.set_viewport_size({"width": 1280, "height": 820})
                if save:
                    page.goto(api.base + "/tests/component-test.html?library=" + lib)

                    def select(label, option):
                        page.get_by_role("combobox", name=label).click()
                        page.get_by_role("option", name=option, exact=True).click()

                    def click(name):
                        panel = page if name == "元数据采集" else page.get_by_role("dialog")
                        panel.get_by_role("button", name=name, exact=True).first.click(
                            timeout=5000
                        )

                    click("元数据采集")
                    click("批次与历史")
                    click("新增采集")
                    select("默认类型", "剧集")
                    select("默认类型", "电影")
                    page.get_by_label("语言（首项优先）").fill("zh-CN, en")
                    upload = root / "preview"
                    upload.mkdir()
                    for name in ("Orbit.2025.mp4", "River.2024.mkv"):
                        (upload / name).touch()
                    page.locator("input[webkitdirectory]").set_input_files(upload)
                    page.get_by_text("已选 2 / 2 部").wait_for(timeout=5000)
                    page.get_by_placeholder("查找片名或文件").fill("Orbit")
                    click("仅选当前结果")
                    page.get_by_text("已选 1 / 2 部").wait_for(timeout=5000)
                    page.locator(".harvest article input[type=checkbox]").first.uncheck()
                    page.get_by_text("已选 0 / 2 部").wait_for(timeout=5000)
                    click("全选")
                    page.get_by_text("已选 2 / 2 部").wait_for(timeout=5000)
                    select("影视来源", "TMDB")
                    click("验证来源凭据")
                    page.get_by_text("来源验证通过").wait_for(timeout=5000)
                    select("从当前媒体库筛选", "缺少海报")
                    click("预览片库")
                    page.get_by_text("找到 1 部作品，共 1 个文件").wait_for(timeout=5000)
                    page.get_by_label("每行一部作品").fill("电影：tmdb:12")
                    click("预览清单")
                    click("开始采集")
                    page.get_by_role("button", name="查看结果", exact=True).first.wait_for(timeout=10000)
                    select("任务状态", "已完成")
                    select("作品类型", "电影")
                    page.get_by_placeholder("原始语言，如 ja").fill("zz")
                    page.get_by_text("暂无匹配记录").wait_for(timeout=5000)
                    page.get_by_placeholder("原始语言，如 ja").clear()
                    click("选择本页")
                    click("清空 (1)")
                    page.locator(".harvest article input[type=checkbox]").first.check()
                    page.get_by_text("统一纠正所选作品", exact=True).click()
                    select("指定来源", "TMDB")
                    page.get_by_label("外部 ID").fill("12")
                    page.get_by_text("导出内容与命名", exact=True).click()
                    page.get_by_label("作品目录", exact=True).fill("{title}")
                    page.get_by_label("文件名前缀", exact=True).fill("batch")
                    with page.expect_download() as batch_download:
                        click("导出所选作品")
                    assert batch_download.value.suggested_filename == "片屿.zip"
                    click("查看结果")
                    click("返回列表")
                    click("查看结果")
                    page.get_by_text("轨道", exact=True).first.wait_for(timeout=5000)
                    page.get_by_text("IMDb 评分", exact=True).first.wait_for(timeout=5000)
                    if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                        page.screenshot(path=str(Path(dest) / "harvest.png"))
                    with page.expect_download() as download:
                        click("下载此作品")
                    assert download.value.suggested_filename == "片屿.zip"
                    page.set_viewport_size({"width": 390, "height": 844})
                    page.get_by_label("片名或来源编号").fill("Orbit")
                    click("搜索候选")
                    click("选用")
                    page.get_by_text("已更新 1 条").wait_for(timeout=5000)
                    click("全部批次")
                    page.get_by_placeholder("搜索历史").fill("Orbit")
                    click("查看批次")
                    assert page.locator('[role="dialog"]').evaluate(
                        "el=>el.scrollWidth<=el.clientWidth"
                    )

                    save()
                browser.close()
        (entry,) = call("library")
        assert (
            call(
                "apply",
                id=av,
                targets=[dict(id=entry["id"], revision=entry["revision"])],
                replace=True,
            )["count"]
            == 1
        )
        assert db.execute(
            "SELECT meta_actors FROM mymedia.catalog WHERE id=%s", (target,)
        ).fetchone() == ("Alex、Lee",)
        # A private scan must use only the normalized identifier, even for folder matches.
        private = root / "media/.private-video"
        subdir = private / "ABC-123"
        subdir.mkdir(parents=True)
        jacket = root / "jacket.png"
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=blue:s=800x538",
                        "-frames:v", "1", str(jacket)], check=True)
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=s=160x90:d=1",
                        "-f", "lavfi", "-i", "sine=duration=1", "-c:v", "mpeg4", "-c:a", "aac",
                        str(subdir / "confidential.mp4")], check=True)
        (subdir / "fanart.jpg").write_bytes(jacket.read_bytes())
        traditional = subdir / "confidential.zh-TW.srt"
        english = subdir / "confidential.en.srt"
        traditional.write_text("1\n00:00:00,000 --> 00:00:00,900\n電影\n")
        english.write_text("1\n00:00:00,000 --> 00:00:00,900\nTest\n")
        for source in [traditional, english]:
            os.utime(source, (1, 1))
        calls.clear()
        private_id = api("CreateLibrary", dict(name="Private", kind="movie", language="zh-CN",
                                               provider="auto", roots=[str(private)]))["id"]
        wait_for(api, "completed")
        assert call("suggest", library=private_id, item=query)["match"]["id"] == "12"
        assert "/match" in calls
        for _ in range(100):
            row = db.execute("""SELECT provider,external_id,meta_actors,thumbnail,note
                FROM mymedia.catalog WHERE library_id=%s AND refreshed_at IS NOT NULL""",
                (private_id,)).fetchone()
            if row:
                break
            time.sleep(0.1)
        assert row and row[:3] == ("av", "ABC-123", "亚历克斯、李"), (row, calls)
        assert call("previewLibrary", library=private_id, kind="movie")["works"][0]["kind"] == "av"
        assert row[3].endswith("-1440-q90-v1.webp"), row
        assert db.execute("SELECT meta_backdrop FROM mymedia.catalog WHERE library_id=%s",
                          (private_id,)).fetchone()[0].endswith("-960-q82-v1.webp")
        assert "/images/digital/video/abc00123/abc00123pl.jpg" in calls
        assert not any("confidential" in path or ".private-video" in path for path in calls)
        assert not traditional.exists() and not english.exists()
        assert any("电影" in p.read_text() for p in (root / "1/shared/subtitles/active").glob("*/*.zh-Hans.srt"))
        assert len(list((root / "1/shared/subtitles/original").glob("*/confidential.*.srt"))) == 2
        # Reproduce a legacy display name and a full jacket without separate fanart.
        (subdir / "fanart.jpg").unlink()
        db.execute("""UPDATE mymedia.catalog SET series='@ABC-123', meta_backdrop=NULL,
                      probe_file_bytes=NULL,probe_frame_rate=NULL,probe_caption_review='hard',
                      force_refresh=true, refresh_at=now() WHERE library_id=%s""", (private_id,))
        for _ in range(150):
            restored = db.execute("""SELECT series, meta_poster, meta_backdrop
                FROM mymedia.catalog WHERE library_id=%s AND NOT force_refresh""",
                (private_id,)).fetchone()
            if restored:
                break
            time.sleep(0.1)
        assert restored and restored == ("ABC-123", row[3], row[3]), restored
        keys = ("fileBytes", "frameRate", "pixelFormat", "bitrate", "container", "captionReview")
        columns = "probe_file_bytes,probe_frame_rate,probe_pixel_format,probe_bitrate,probe_container,probe_caption_review"
        details = dict(zip(keys, db.execute(f"SELECT {columns} FROM mymedia.catalog WHERE library_id=%s",
                                            (private_id,)).fetchone(), strict=True))
        assert details["fileBytes"] == (subdir / "confidential.mp4").stat().st_size
        assert details["frameRate"] == "25/1" and details["pixelFormat"] == "yuv420p"
        assert details["bitrate"] > 0 and "mp4" in details["container"]
        assert details["captionReview"] == "hard"
        # Exercise legacy post-harvest organization via a manual scan. A watcher
        # scan can otherwise route the same file through new-file intake first.
        db.execute("""UPDATE mymedia.library SET naming='{title}', watch=false
                      WHERE id=%s""", (private_id,))
        # ManageTask coalesces scans. Drain any work from subtitle import and
        # fanart removal before creating a file the earlier scan cannot see.
        wait_for_idle_library(db, private_id)
        loose = private / "[example.test]@ABC-123_[4K].mp4"
        organized = private / "ABC-123_[4K]/ABC-123_[4K].mp4"
        calls.clear()
        loose.write_bytes((subdir / "confidential.mp4").read_bytes())
        scan = api("ManageTask", dict(action="scan", id=private_id))["id"]
        wait_for(api, "completed", scan)
        trigger = db.execute("SELECT trigger_kind FROM mymedia.scan WHERE id=%s", (scan,)).fetchone()
        assert trigger == ("manual",), trigger
        candidate = db.execute("""UPDATE mymedia.catalog SET added_at=now()-interval '3 minutes'
            WHERE library_id=%s AND path=%s AND NOT removed RETURNING id, note""",
            (private_id, str(loose))).fetchone()
        assert candidate and candidate[1] != "等待入库整理", candidate
        for _ in range(600):
            if organized.is_file() and db.execute("""SELECT c.provider, c.external_id, a.result
                FROM mymedia.catalog c JOIN mymedia.organize_attempt a ON a.item_id=c.id
                WHERE c.id=%s AND c.path=%s AND NOT c.removed""",
                (candidate[0], str(organized))).fetchone() == ("av", "ABC-123", "已完成"):
                break
            time.sleep(0.1)
        else:
            raise AssertionError(db.execute("""SELECT c.provider, c.note, c.problem, c.removed,
                c.held, c.claim IS NOT NULL, c.refresh_hold IS NOT NULL, a.result
                FROM mymedia.catalog c LEFT JOIN mymedia.organize_attempt a ON a.item_id=c.id
                WHERE c.id=%s""", (candidate[0],)).fetchall())
        assert not loose.exists()
        assert not any("example.test" in path or "4K" in path for path in calls)
    # Restart in the gap between collection and automatic export. Only text
    # exports can finish without the metadata service.
    db.execute("""UPDATE mymedia.harvest SET output='pending',due=now(),claim=NULL
                  WHERE batch=%s""", (auto,))
    db.execute("""UPDATE mymedia.harvest SET output='pending',due=now(),claim=NULL,
                  has_export=true, export_metadata=true WHERE id=%s""", (ready,))
    with server(root, 1, MYMEDIA_METADATA_URL="", MYMEDIA_METADATA_TOKEN="") as api:
        for _ in range(100):
            local = call("list", batch=again)[0]["output"]
            if local != "pending":
                break
            time.sleep(0.1)
        assert local.startswith("exports/"), local
        assert call("list", batch=auto)[0]["output"] == "pending"

    def assert_export_deferred(path, previous):
        for _ in range(100):
            if db.execute("""SELECT due>now() AND claim IS NULL FROM mymedia.harvest
                             WHERE batch=%s""", (auto,)).fetchone()[0]:
                break
            time.sleep(0.1)
        else:
            raise AssertionError("offline export was not rescheduled")
        assert call("list", batch=auto)[0]["output"] == "pending"
        assert (root / "1" / path).read_bytes() == previous

    # A configured but unreachable peer must not replace a good ZIP with a partial one.
    previous = (root / "1" / output).read_bytes()
    with socket.socket() as offline:
        offline.bind(("127.0.0.1", 0))
        address = f"http://127.0.0.1:{offline.getsockname()[1]}"
        with server(root, 1, MYMEDIA_METADATA_URL=address, MYMEDIA_METADATA_TOKEN="test-only-token-123") as api:
            assert_export_deferred(output, previous)
    db.execute("UPDATE mymedia.harvest SET due=now() WHERE batch=%s", (auto,))
    with server(root, 1, **env) as api:
        for _ in range(100):
            restored = call("list", batch=auto)[0]["output"]
            if restored != "pending":
                break
            time.sleep(0.1)
        assert restored.startswith("exports/"), restored
        with zipfile.ZipFile(root / "1" / restored) as archive:
            assert any(name.endswith(".png") for name in archive.namelist())
        # Transient upstream failures also preserve a previously published ZIP.
        src.image_error = 503
        previous = (root / "1" / restored).read_bytes()
        before = calls.count("/images/t/p/original/poster.png")
        db.execute("""UPDATE mymedia.harvest SET output='pending',due=now(),claim=NULL
                      WHERE batch=%s""", (auto,))
        assert_export_deferred(restored, previous)
        assert calls.count("/images/t/p/original/poster.png") > before
        # A real source miss should be listed in the manifest, without retrying forever.
        src.image_error = 404
        db.execute("""UPDATE mymedia.harvest SET output='pending',due=now(),claim=NULL
                      WHERE batch=%s""", (auto,))
        for _ in range(100):
            missing = call("list", batch=auto)[0]["output"]
            if missing != "pending":
                break
            time.sleep(0.1)
        assert missing.startswith("exports/"), missing
        with zipfile.ZipFile(root / "1" / missing) as archive:
            manifest = json.loads(archive.read(next(n for n in archive.namelist() if n.endswith("files.json"))))
            assert len(manifest["failed"]) == 1 and manifest["failed"][0].endswith("/poster.png"), manifest
    src.shutdown()
    print("Harvest OK")
