"""Movie collection integration with a loopback-only TMDB fixture."""

import json
import os
import shutil
import subprocess
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import parse_qs, urlparse
from urllib.request import Request, urlopen
from urllib.error import HTTPError
import psycopg
import subscriptions_rpc
from coverage_suites import run_swift_tests
from harness import choose, collect_coverage, server, url, wait_for


class Catalog(BaseHTTPRequestHandler):
    profile_requests = 0
    artwork_requests = {}
    subscriptions = {}
    reject = set()

    def do_POST(self):
        if self.path == subscriptions_rpc.EXECUTE:
            assert self.headers["Authorization"] == "Bearer movie-set-test-token"
            action, body = subscriptions_rpc.request(self)
            if action == "quality" and body["op"] == "plan":
                return subscriptions_rpc.reply(self, {})
            assert action == "collection", action
            states = {}
            added = 0
            failed = []
            for key, show in body["movies"].items():
                assert key.startswith("tmdb:") and show["title"] and show["year"]
                if key in body["keys"] and key not in self.subscriptions:
                    if key in self.reject:
                        failed.append(key)
                    else:
                        self.subscriptions[key] = show
                        added += 1
                states[key] = "已订阅" if key in self.subscriptions else "缺失"
                if self.subscriptions.get(key, {}).get("enabled") is False:
                    states[key] = "已暂停"
            return subscriptions_rpc.reply(
                self, dict(states=states, added=added, failed=failed, live=True, preview=False)
            )
        assert urlparse(self.path).path == "/bangumi/search/characters"
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert body["keyword"] == "Pilot"
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(dict(data=[
            dict(id=81, name="Pilot"), dict(id=82, name="Pilot"), dict(id=81, name="Pilot")
        ])).encode())

    def do_GET(self):
        req = urlparse(self.path)
        if req.path.startswith("/images/"):
            if req.path.split("/")[-1] not in ("p.jpg", "b.jpg", "portrait.jpg"):
                self.send_error(404)
                return
            self.artwork_requests[req.path] = self.artwork_requests.get(req.path, 0) + 1
        if req.path.startswith("/images/") or req.path in ("/tmdb/photo/portrait.jpg", "/bangumi/pic/crt/p.jpg"):
            self.send_response(200)
            self.send_header("Content-Type", "image/jpeg")
            self.end_headers()
            self.wfile.write(portrait)
            return
        if req.path.startswith("/tmdb/"):
            assert parse_qs(req.query)["language"] == ["zh-CN"]
        if req.path == "/bangumi/characters/81":
            data = dict(id=81, name="Pilot", summary="飞行员",
                        infobox=[dict(key="简体中文名", value="小叶"),
                                 dict(key="别名", value=[dict(v="叶子")])],
                        images=dict(medium="https://lain.bgm.tv/pic/crt/p.jpg"))
        elif req.path == "/bangumi/characters/81/subjects":
            data = [dict(id=1, name="North", eps="1,3", staff="主角")]
        elif req.path == "/bangumi/characters/81/persons":
            data = [dict(id=54, name="叶", subject_id=1, subject_name="North", staff="普通话配音"),
                    dict(id=56, name="杨", subject_id=1, subject_name="North", staff="粤语配音")]
        elif req.path == "/bangumi/subjects/1/characters":
            data = [dict(id=81, name="Pilot", relation="主角", actors=[dict(id=54, name="叶")]),
                    dict(id=82, name="Co-pilot", relation="配角")]
        elif req.path == "/tmdb/search/person":
            assert parse_qs(req.query)["query"] == ["Alex"]
            data = dict(results=[
                dict(id=51, name="Alex", known_for=[dict(title="North")]),
                dict(id=52, name="Alex", known_for=[dict(name="East")]),
                dict(id=51, name="Alex"), dict(id=0, name="Alex"),
            ])
        elif req.path.startswith("/tmdb/person/"):
            Catalog.profile_requests += 1
            assert parse_qs(req.query)["append_to_response"] == ["combined_credits"]
            movie = dict(id=1, media_type="movie", title="North",
                         character="Pilot", release_date="2010-01-01", vote_average=8.5)
            data = dict(id=51, name="Alex", birthday=None, also_known_as=["阿历克斯"],
                        profile_path="/portrait.jpg", combined_credits=dict(
                            cast=[movie, movie, dict(id=1, media_type="tv", name="North")],
                            crew=[dict(id=1, media_type="movie", title="North", job="Director")]))
        elif req.path == "/tmdb/collection/9":
            data = dict(
                id=9,
                name="航行",
                overview="海与天空",
                poster_path="/p.jpg",
                backdrop_path="/b.jpg",
                parts=[
                    dict(id=5,title="Unknown",release_date="invalid"),
                    dict(id=4, title="Future", release_date="2099-01-01"),
                    dict(id=2, title="South", release_date="2020-01-01"),
                    dict(id=1, title="North", release_date="2010-01-01"),
                    dict(id=3, title="Lost", release_date="2015-01-01"),
                    dict(id=3, title="重复"),
                ],
            )
        elif req.path == "/tmdb/search/movie":
            title = parse_qs(req.query)["query"][0]
            data = dict(results=[dict(id=1 if title == "North" else 2, title=title)])
        else:
            n = int(req.path.split("/")[-1])
            data = dict(
                id=n,
                title="North" if n == 1 else "South",
                credits=dict(cast=[dict(id=50+n, name="Alex", character="Pilot")]),
                belongs_to_collection=dict(id=9),
            )
        raw = json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(raw)


with (
    psycopg.connect(url, autocommit=True) as db,
    TemporaryDirectory() as tmp,
    ThreadingHTTPServer(("127.0.0.1", 0), Catalog) as mock,
):
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError("Expected empty temporary database")
    Thread(target=mock.serve_forever, daemon=True).start()
    root = Path(tmp).resolve()
    area = root / "media" / "movies"
    area.mkdir(parents=True)
    origin = area / "North.mp4"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=160x90:d=2",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=2",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            str(origin),
        ],
        check=True,
    )
    portrait = subprocess.check_output([
        "ffmpeg", "-v", "error", "-i", str(origin), "-frames:v", "1",
        "-c:v", "mjpeg", "-f", "image2pipe", "-"
    ])
    (area / "second").mkdir()
    shutil.copyfile(origin, area / "second" / "North.mp4")
    shutil.copyfile(origin, area / "South.mp4")
    options = dict(MYMEDIA_TMDB_API_KEY="dummy", MYMEDIA_FIXTURE_PORT=str(mock.server_port),
                   MYMEDIA_SUBSCRIPTIONS_URL=f"http://127.0.0.1:{mock.server_port}",
                   MYMEDIA_SUBSCRIPTIONS_TOKEN="movie-set-test-token",
                   MYMEDIA_SUBSCRIPTION_PREFETCH="0")
    with server(root, 1, **options) as api:
        api("Configure", dict(apply=True, serverName="合集", cacheGib=1))
        lib = api(
            "CreateLibrary",
            dict(
                name="电影",
                kind="movie",
                roots=[str(area)],
                provider="tmdb",
                language="zh-CN",
            ),
        )["id"]
        wait_for(api, "completed")
        address = "/manage/collections/" + lib

        def report():
            return json.load(urlopen(api.base + address, timeout=5))

        def change(action, expected=204, **fields):
            req = Request(
                api.base + address,
                json.dumps(
                    {"action": action, "revision": report()["revision"], **fields}
                ).encode(),
                {"Content-Type": "application/json"},
            )
            try:
                assert urlopen(req, timeout=5).status == expected
            except HTTPError as e:
                assert e.code == expected, (e.code, e.read())

        for _ in range(80):
            groups = report()["groups"]
            if groups and sum(len(i["versions"]) for i in groups[0]["items"]) == 3:
                break
            time.sleep(0.15)
        assert len(groups) == 1, groups
        g = groups[0]
        assert (
            g["owned"] == 2
            and g["missing"] == 1
            and g["summary"] == "海与天空"
            and g["poster"].endswith("/p.jpg")
            and g["backdrop"].endswith("/b.jpg")
        ), g
        # These images can already be warm from the background artwork worker.
        for filename in ("p.jpg", "b.jpg"):
            for _ in range(2):
                with urlopen(api.base + "/images/tmdb/w500/" + filename, timeout=5) as image:
                    assert image.headers["Content-Type"] == "image/jpeg"
                    assert "immutable" in image.headers["Cache-Control"]
                    assert image.read() == portrait
            assert Catalog.artwork_requests["/images/w500/" + filename] == 1
        assert len(g["queue"]) == 2 and len(g["items"][0]["versions"]) == 2
        assert g["items"][-2]["future"] and not g["items"][-1]["date"]
        keys = [i["key"] for i in g["items"]]
        assert keys == ["tmdb:1", "tmdb:3", "tmdb:2", "tmdb:4","tmdb:5"]
        assert g["libraryId"] == lib
        # The same provider ID can occupy two positions. Each gets its own versions.
        db.execute("""INSERT INTO mymedia.collection_part(external_id,language,position,part,title,
            original_title,released,poster)
            SELECT external_id,language,987,part,title,original_title,released,poster
            FROM mymedia.collection_part WHERE external_id='9' AND part='tmdb:1'""")
        try:
            repeated = [i for i in report()["groups"][0]["items"] if i["key"] == "tmdb:1"]
            assert [i["versions"] for i in repeated] == [g["items"][0]["versions"]] * 2
        finally:
            db.execute("DELETE FROM mymedia.collection_part WHERE external_id='9' AND position=987")

        def fill(selected):
            req = Request(api.base + "/api/subscriptions/collection",
                          json.dumps(dict(libraryId=lib, groupId=g["id"], keys=selected)).encode(),
                          {"Content-Type": "application/json"})
            return json.load(urlopen(req, timeout=8))

        assert fill([])["states"] == {"tmdb:3": "缺失"} and not Catalog.subscriptions
        assert fill(keys + ["tmdb:999"])["added"] == 1
        assert list(Catalog.subscriptions) == ["tmdb:3"]
        assert Catalog.subscriptions["tmdb:3"]["title"] == "Lost"
        assert Catalog.subscriptions["tmdb:3"]["year"] == 2015
        Catalog.subscriptions["tmdb:3"]["enabled"] = False
        repeat = fill(["tmdb:3"])
        assert repeat["added"] == 0 and repeat["states"]["tmdb:3"] == "已暂停"
        Catalog.subscriptions.clear()
        Catalog.reject.add("tmdb:3")
        # A partial failure must not discard successful additions or re-add them on retry.
        extra = [dict(key="tmdb:6", title="Ocean", originalTitle="海", date="2020-07-01", poster="")]
        db.execute("INSERT INTO mymedia.collection_part SELECT s.external_id,s.language,1000,%s,%s,%s,%s,%s FROM mymedia.collection_source s WHERE s.external_id='9'",
                   tuple(extra[0][k] for k in ("key", "title", "originalTitle", "date", "poster")))
        partial = fill(["tmdb:3", "tmdb:6", "tmdb:6"])
        assert partial["added"] == 1 and partial["failed"] == ["tmdb:3"]
        assert Catalog.subscriptions["tmdb:6"]["originalTitle"] == "海"
        Catalog.reject.clear()
        assert fill(["tmdb:3", "tmdb:6"])["added"] == 1
        assert set(Catalog.subscriptions) == {"tmdb:3", "tmdb:6"}
        Catalog.subscriptions.clear()
        db.execute("DELETE FROM mymedia.collection_part WHERE external_id='9' AND position=1000")
        characters = api.base + "/api/characters"
        assert [c["id"] for c in json.load(urlopen(characters + "?name=Pilot", timeout=5))] == ["81", "82"]
        role = json.load(urlopen(characters + "/81", timeout=8))
        assert role["aliases"] == ["小叶", "叶子"] and role["photo"].startswith("/images/posters/")
        assert role["works"][0]["episodes"] == "1,3" and not role["works"][0]["itemId"]
        assert [a["role"] for a in role["people"]] == ["普通话配音", "粤语配音"]
        cast = json.load(urlopen(characters + "/subject/1", timeout=5))
        assert cast[0]["actors"][0]["name"] == "叶" and cast[1]["role"] == "配角"
        for item in api("Catalog", dict(libraryId=lib))["items"]:
            fields = {f["key"]: f["value"] for f in item["fields"] if f.get("value")}
            assert json.loads(fields["_credits"])[0]["id"] == str(50 + int(item["externalId"]))
        people = api.base + "/api/people"
        for path, expected in [("?name=%20", 400), ("/0", 400), ("/abc", 400), ("/52", 502)]:
            try:
                urlopen(people + path, timeout=5)
                raise AssertionError(path)
            except HTTPError as error:
                assert error.code == expected
        candidates = json.load(urlopen(people + "?name=Alex", timeout=5))
        assert [(p["id"], p["knownFor"]) for p in candidates] == [("51", "North"), ("52", "East")]
        # Name-only favorites coexist with separate TMDB identities.
        for identity in ["", "51", "52"]:
            fav = dict(kind="person", name="Alex", tmdbPersonId=identity)
            result = api("Shelf", dict(action="favorite", favorite=fav))
        assert {f.get("tmdbPersonId", "") for f in result["favorites"]} == {"", "51", "52"}
        api("Shelf", dict(action="favorite", favorite=dict(fav, tmdbPersonId="../51")), 400)
        api("Shelf", dict(action="favorite", favorite=dict(fav, kind="character")), 400)
        result = api("Shelf", dict(action="unfavorite", favorite=fav))
        assert {f.get("tmdbPersonId", "") for f in result["favorites"]} == {"", "51"}
        for entry in result["favorites"]:
            api("Shelf", dict(action="unfavorite", favorite=entry))
        person = json.load(urlopen(people + "/51", timeout=10))
        assert person["aliases"] == ["阿历克斯"] and person["birthday"] == ""
        assert person["photo"].startswith("/images/posters/")
        assert urlopen(api.base + person["photo"], timeout=5).read()[8:12] == b"WEBP"
        requests = Catalog.profile_requests
        assert json.load(urlopen(people + "/51", timeout=5)) == person
        assert Catalog.profile_requests == requests
        actor, tv, director = person["works"]
        assert actor["year"] == "2010" and actor["rating"] == "8.5"
        assert actor["character"] == "Pilot" and actor["itemId"] and not actor["favorite"]
        assert not tv["itemId"] and director["role"] == "导演"
        target = dict(kind="work", itemId=actor["itemId"])
        api("Shelf", dict(action="favorite", favorite=target))
        marked = json.load(urlopen(people + "/51", timeout=5))
        assert [w["favorite"] for w in marked["works"]] == [True, False, True]
        if os.getenv("MYMEDIA_TEST_APPLE_PEOPLE"):
            run_swift_tests(
                "people",
                ["xcrun", "swift", "test", "--disable-automatic-resolution",
                 *(["--enable-code-coverage", "--skip-build"] if os.getenv("MYMEDIA_APPLE_COVERAGE") else []),
                 "--filter", "livePersonDirectory"],
                cwd=Path(__file__).resolve().parents[1] / "apple",
                env=dict(os.environ, MYMEDIA_PEOPLE_URL=api.base),
                check=True,
            )
        api("Shelf", dict(action="unfavorite", favorite=target))
        for item, position in zip(g["queue"], [0.5, 1.25], strict=True):
            session = api("Playback", dict(itemId=item, mode="direct", player="apple"))["session"]
            api("WatchState", dict(action="progress", session=session, sequence=1,
                                   elapsed=position, position=position))
            api("WatchState", dict(action="close", session=session))
        gid = g["id"]
        change("order", 400, id=gid, keys=keys[:2])
        change("order", id=gid, keys=keys[::-1])
        assert report()["groups"][0]["queue"] == g["queue"][::-1]
        change("rename", id=gid, title="远航")
        change("display", collapsed=False)
        change("display", 400, collapsed=True, revision=0)
        change("remove", id=gid, key=keys[1])
        assert report()["groups"][0]["missing"] == 0
        assert fill(keys)["added"] == 0 and not Catalog.subscriptions
        change("split", id=gid)
        assert report()["groups"][0]["hidden"] and not report()["groups"][0]["queue"]
        change("reset", id=gid)
        assert report()["groups"][0] == g
        change("create", 400, title=" ", items=g["queue"])
        change("create", 400, title="其他", items=[lib])
        change("create", title="自选", items=g["queue"][:1])

        def manual():
            return next(m for m in report()["groups"] if m["id"].startswith("manual:"))

        mid = manual()["id"]
        change("add", id=mid, items=g["queue"])
        assert manual()["owned"] == 2
        change("remove", id=mid, key="tmdb:1")
        assert manual()["owned"] == 1
        saved = report()
        assert not saved["collapsed"]
    with server(root, 1, **options) as api:
        assert report() == saved
        assert [api("WatchState", dict(action="resume", itemId=item))["records"][0]["position"]
                for item in g["queue"]] == [0.5, 1.25]
        change("split", id=mid)
        assert report()["groups"] == [g]
        assert len(api("Catalog", dict(libraryId=lib))["items"]) == 3
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1280, "height": 900})
                page.set_default_timeout(6000)
                save = collect_coverage(page, "movie-sets")
                page.route("https://image.tmdb.org/**", lambda route: route.abort())
                change("display", collapsed=True)
                db.execute("INSERT INTO mymedia.collection_part SELECT s.external_id,s.language,1000,%s,%s,%s,%s,%s FROM mymedia.collection_source s WHERE s.external_id='9'",
                           tuple(extra[0][k] for k in ("key", "title", "originalTitle", "date", "poster")))
                page.goto(api.base + "/catalog")
                card = page.locator(".setCard")
                card.get_by_text("已收录 2 部 · 缺失 2 部").wait_for()
                assert not page.locator(".mediaGrid [data-item-id]").count()
                page.get_by_role("button", name="显示单片").click()
                assert page.locator(".mediaGrid [data-item-id]").count() == 3
                page.get_by_role("button", name="合并显示系列").click()
                card.get_by_text("航行", exact=True).click()
                drawer = page.get_by_role("dialog")
                drawer.get_by_role("button", name="一键补齐缺失作品（2）").wait_for()
                assert not drawer.locator(".setFilms button").count()
                tools = drawer.get_by_role("group", name="合集操作")
                assert tools.get_by_role("button", name="按当前顺序保存播放列表").is_visible()
                assert tools.evaluate("""bar => {
                    const buttons = [...bar.querySelectorAll('button')];
                    const boxes = buttons.map(button => button.getBoundingClientRect());
                    return boxes.length === 4 && boxes.every(b =>
                        Math.abs(b.top - boxes[0].top) < 1 && b.height === boxes[0].height);
                }""")
                drawer.get_by_role("button", name="选择单片订阅").click()
                page.get_by_role("menuitem", name="订阅 Lost").wait_for()
                assert page.locator(".setPicker").get_by_role("menuitem").count() == 2
                page.get_by_role("menuitem", name="订阅 Lost").click()
                drawer.get_by_text("已订阅", exact=True).wait_for()
                assert list(Catalog.subscriptions) == ["tmdb:3"]
                drawer.get_by_role("button", name="选择单片订阅").click()
                page.get_by_role("menuitem", name="订阅 Ocean").wait_for()
                assert not page.get_by_role("menuitem", name="订阅 Lost").count()
                page.locator(".setPicker :focus").wait_for(state="attached")
                page.keyboard.press("Escape")
                page.locator(".setPicker").wait_for(state="hidden")
                drawer.get_by_role("button", name="一键补齐缺失作品（1）").click()
                drawer.get_by_text("暂无可新增的订阅").wait_for()
                assert set(Catalog.subscriptions) == {"tmdb:3", "tmdb:6"}
                db.execute("DELETE FROM mymedia.collection_part WHERE external_id='9' AND position=1000")
                page.keyboard.press("Escape")
                drawer.wait_for(state="hidden")
                change("display", collapsed=False)
                page.reload()
                page.locator('[aria-label^="选择 "][type=checkbox]').first.check()

                def click(label, index=0):
                    page.get_by_role("button", name=label, exact=True).nth(index).click()

                assert page.locator(".mediaGrid .posterFrame img").first.evaluate("""img => {
                    const box = img.getBoundingClientRect();
                    return getComputedStyle(img).objectFit === "contain" && Math.abs(box.height - 1.5 * box.width) < 1;
                }""")
                def manage_set(label):
                    click("管理合集")
                    page.get_by_role("menuitem", name=label, exact=True).click()

                click("电影合集")
                drawer.get_by_text("已收录 2 部 · 缺失 1 部").wait_for()
                click("合并展示系列")
                click("展开各部影片")
                choose(page.get_by_role("combobox", name="North 播放版本"), index=1)
                click("下移")
                manage_set("按上映时间")
                click("按当前顺序保存播放列表")
                page.get_by_text("已保存播放列表", exact=False).wait_for()
                playlist = api("Shelf", dict(action="list"))["playlists"][0]
                assert playlist["items"] == [g["items"][0]["versions"][1]["id"], g["queue"][1]]
                click("移出", 1)
                page.get_by_text("已收录 2 部 · 缺失 0 部").wait_for()
                page.on("dialog", lambda dialog: dialog.accept("改名") if dialog.type=="prompt" else dialog.accept())
                manage_set("恢复自动合集")
                drawer.get_by_text("已收录 2 部 · 缺失 1 部").wait_for()
                manage_set("重命名")
                page.get_by_text("改名", exact=True).wait_for()
                manage_set("拆分合集")
                page.get_by_text("已拆分", exact=True).wait_for()
                click("恢复自动合集")
                page.get_by_text("航行", exact=True).wait_for()
                page.get_by_label("新合集名称").fill("手选")
                click("用所选影片创建 (1)")
                page.get_by_text("手选", exact=True).wait_for()
                click("加入所选影片")
                if save:
                    save()
                browser.close()
            change("split", id=manual()["id"])
        assert origin.exists()

        # Reuse the three fixture files with private-provider metadata.
        ids = [row[0] for row in db.execute(
            "SELECT id FROM mymedia.catalog WHERE library_id=%s AND NOT removed ORDER BY path", (lib,)
        )]

        def series(index, label, source=None):
            db.execute("UPDATE mymedia.catalog SET provider='av',meta_movie_series=%s WHERE id=%s",(label,ids[index]))
            db.execute("DELETE FROM mymedia.catalog_translation WHERE item_id=%s AND field='movieSeries'",(ids[index],))
            if source:
                db.execute("""INSERT INTO mymedia.catalog_translation(item_id,field,source_text,translated)
                    VALUES(%s,'movieSeries',%s,%s)""",(ids[index],source,label))

        series(0, "新人NO.1 STYLE")
        series(1, "新人ＮＯ．１　style")
        series(2, "新面孔", "New Face NO.1 STYLE")
        group, = report()["groups"]
        assert group["owned"] == 3 and "legacy" not in group
        gid = group["id"]
        db.execute("""INSERT INTO mymedia.collection_edit(library_id,group_id,title,hidden,custom)
            SELECT library_id,'av:'||md5('新面孔'),'旧名称',false,false FROM mymedia.collection_settings WHERE library_id=%s""", (lib,))
        assert report()["groups"][0]["title"] == "旧名称"
        change("rename", id=gid, title="自定")
        series(2, "另一个译名", "New Face NO.1 STYLE")
        group, = report()["groups"]
        assert group["id"] == gid and group["title"] == "自定"
        change("reset", id=gid)
        series(2, "新面孔", "New Face NO.1 STYLE")
        assert report()["groups"][0]["title"] not in ("旧名称", "自定")
        series(0, "同名", "First Impression")
        series(1, "同名", "FIRST　impression")
        series(2, "同名", "Second Impression")
        groups = report()["groups"]
        assert sorted(g["owned"] for g in groups) == [1, 2]
        assert all(g["title"] == "同名" for g in groups)
    mock.shutdown()
    print("Movie sets OK")
