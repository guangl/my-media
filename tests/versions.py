"""Manual cut membership, LAN version selection and playback continuity."""
import json
import os
from pathlib import Path
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import Request, urlopen

import psycopg
from coverage_suites import run_swift_tests
from harness import insert_guide
from harness import collect_coverage, server, url, wait_for, wait_for_idle_library

with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.library')"
    ).fetchone()[0]:
        raise RuntimeError("Expected an empty disposable database")
    root = Path(tmp).resolve()
    area = root / "media" / "movies"
    area.mkdir(parents=True)
    for label, size in [("Alpha", "160x90"), ("Beta", "640x360")]:
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"testsrc2=s={size}:d=5",
            "-f", "lavfi", "-i", "sine=duration=5", "-c:v", "libx264", "-c:a", "aac",
            str(area / (label + ".mp4")),
        ], check=True)
    with server(root, 1) as api:
        with urlopen(api.base + "/api/network-sample", timeout=3) as sample:
            assert sample.headers["Content-Encoding"] == "identity"
            assert "no-store" in sample.headers["Cache-Control"]
            assert sample.read() == bytes(1 << 20)
        api("Configure", dict(apply=True, serverName="版本", cacheGib=1))
        lib = api("CreateLibrary", dict(name="电影", kind="movie", roots=[str(area)],
                                         provider="local", language="zh-CN"))["id"]
        wait_for(api, "completed")
        # Local metadata finalization also increments revision. Start the edit
        # race only once there is no unrelated writer in the fixture.
        for _ in range(200):
            if not db.execute(
                "SELECT EXISTS(SELECT FROM mymedia.catalog WHERE library_id=%s AND refresh_at IS NOT NULL)",
                (lib,),
            ).fetchone()[0]:
                break
            time.sleep(0.1)
        else:
            raise AssertionError("metadata finalization timed out")
        route = "/manage/versions/" + lib

        def files():
            rows = api("Catalog", dict(libraryId=lib))["items"]
            return [dict(id=i["id"], revision=i["revision"]) for i in sorted(rows,key=lambda i:i["path"])]

        original = files()
        low, high = [r["id"] for r in original]

        def read(item=low, device="Air", **kwargs):
            query = urlencode(dict(item=item, device=device, **kwargs))
            return json.load(urlopen(api.base + route + "?" + query, timeout=5))

        def change(action, items, expected=200):
            data = json.dumps(dict(action=action, items=items, device="Air")).encode()
            try:
                req = Request(api.base + route, data, {"Content-Type": "application/json"})
                assert json.load(urlopen(req, timeout=5))["affected"] == len(items)
                assert expected == 200
            except HTTPError as e:
                assert e.code == expected, (e.code, e.read())

        def watch(item, position):
            info = api("Playback", dict(player="apple", mode="direct", itemId=item))
            assert api("WatchState", dict(action="progress", session=info["session"],
                                           sequence=1, position=position, elapsed=1))["affected"] == 1

        def resume(item):
            return api("WatchState", dict(action="resume", itemId=item))["records"][0]["position"]

        assert len(read()["versions"]) == 1
        watch(low, 1)
        watch(high, 2)
        change("merge", original * 2, 400)
        def merge_once(_):
            data = json.dumps(dict(action="merge",items=original)).encode()
            req = Request(api.base + route, data, {"Content-Type":"application/json"})
            try:
                with urlopen(req,timeout=8) as response:
                    return response.status
            except HTTPError as error:
                return error.code

        with ThreadPoolExecutor(6) as pool:
            assert sorted(pool.map(merge_once, range(6))) == [200] + [400]*5
        change("split", original, 400)
        assert resume(high) == resume(low) == 2
        assert len(api("Shelf",dict(action="home"))["continuing"]) == 1
        assert len(read()["versions"]) == 2 and read()["recommended"] == high
        assert read(maxHeight=180)["recommended"] == low
        assert read(codecs="hevc")["recommended"] is None
        assert read(codecs="h264", maxMbps=100)["recommended"] == high
        assert all(v["mbps"] > 0 for v in read()["versions"])
        change("prefer", files()[:1])
        assert read(high)["recommended"] == low and read(device="Mac")["recommended"] == high
        change("clear", files()[:1])
        assert not read()["preferred"]
        change("prefer", files()[1:])
        assert read(maxHeight=100)["recommended"] == low
        watch(low, 3)
        assert resume(high) == 3
        change("split", files()[:1])
        assert resume(low) == resume(high) == 3
        assert len(read()["versions"]) == 1 and read(high)["preferred"] == high
        watch(low, 4)
        assert resume(high) == 3 and resume(low) == 4
        assert len(api("WatchState",dict(action="history",itemId=high))["records"]) == 1
    (area / ".media-subscriptions-root").touch()
    with server(root, 1, MYMEDIA_AUTO_CAPTION_REVIEW="1") as api:
        assert read(high)["preferred"] == high and resume(low) == 4 and resume(high) == 3
        assert len(list(area.glob("*.mp4"))) == 2
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1360, "height": 940})
                page.set_default_timeout(6500)
                save = collect_coverage(page, "versions")
                page.on("dialog", lambda dialog: dialog.accept())
                page.goto(api.base + "/catalog")

                page.get_by_role("button", name="查询", exact=True).wait_for()
                assert not page.get_by_role("button", name="元数据采集").count()
                page.get_by_role("button", name="更多操作", exact=True).click()
                page.get_by_role("menuitem", name="选择已加载").click()
                page.get_by_text("已选 2 项",exact=True).wait_for()
                assert not page.get_by_role("button", name="管理版本").count()
                if save:
                    def button(name):
                        return page.get_by_role("button", name=name, exact=True).first

                    def select(label, option):
                        control = page.get_by_role("combobox", name=label)
                        control.press("ArrowDown")
                        page.get_by_role("option", name=option, exact=True).click()

                    components = api.base + "/tests/component-test.html?library=" + lib
                    page.goto(components + "&versions")
                    button("管理版本").click()
                    with page.expect_event("load"):
                        button("合并为同一剪辑").click()
                    before = read(device="Mac")
                    assert len(before["versions"]) == 2 and before["recommended"] == high
                    # The production file tab can compare the two versions without changing them.
                    page.goto(api.base + "/catalog?" + urlencode(dict(library=lib, item=low)))
                    page.get_by_role("tab", name="文件", exact=True).click()
                    page.get_by_text("同一剪辑版本对比", exact=True).click()
                    table = page.get_by_role("table", name="版本参数对比")
                    for size in ("160 × 90", "640 × 360"):
                        table.get_by_text(size, exact=True).wait_for()
                    assert table.get_by_text("H264", exact=True).count() == 2
                    page.get_by_role("switch", name="只看差异").click()
                    assert not table.get_by_text("H264", exact=True).count()
                    after = read(device="Mac")
                    assert after["preferred"] == before["preferred"]
                    assert after["recommended"] == high and len(after["versions"]) == 2
                    page.goto(components + "&versions&item=" + low)
                    button("管理版本").click()
                    button("拆出此版本").wait_for()
                    select("可用带宽", "25 Mbps")
                    select("最高分辨率", "720p")
                    select("支持编码", "H.264")
                    select("播放设备", "iPhone")
                    button("设为首选").click()
                    button("取消首选").wait_for()
                    assert read(device="iPhone")["preferred"]
                    button("取消首选").click()
                    button("取消首选").wait_for(state="hidden")
                    with page.expect_event("load"):
                        button("拆出此版本").click()
                    assert len(read()["versions"]) == 1

                    page.goto(components + "&files&item=" + low)
                    button("文件操作").click()
                    page.get_by_text("全片深检", exact=True).click()
                    select("全库深检周期", "自定义 Cron")
                    button("保存深检计划").click()
                    page.get_by_text("请输入 Cron 表达式。").wait_for()
                    select("全库深检周期", "每周")
                    page.get_by_label("全库读取上限", exact=False).fill("4")
                    button("保存深检计划").click()
                    page.get_by_text("已保存深检计划。").wait_for()
                    select("深检时间", "1 小时后")
                    button("提交深检").click()
                    page.get_by_text("已加入深检队列。").wait_for()
                    save()
                browser.close()
        # Same-path upgrades preserve both an unfinished session and a manual mark.
        api("WatchState", dict(action="mark", scope="item", itemId=high, watched=True))
        db.execute("""UPDATE mymedia.catalog SET meta_title='手工片名', locked='{title}',
            thumbnail='custom-cover', note='已确认', refreshed_at=now(),
            refresh_at=now()+interval '7 days' WHERE library_id=%s""", (lib,))
        db.execute("""UPDATE mymedia.catalog SET refresh_hold='paused',
            refresh_failures=2 WHERE id=%s""", (low,))

        def continuity():
            return db.execute("""SELECT c.id, c.path, f.id, c.manual_cut, c.meta_title, c.locked,
                c.thumbnail, c.provider, c.external_id, c.note, c.refresh_at, c.refreshed_at,
                c.refresh_hold, c.refresh_failures, c.added_at, r::text,
                (SELECT array_agg(p::text ORDER BY p.id) FROM mymedia.play_session p
                 WHERE p.item_id=c.id)
                FROM mymedia.catalog c JOIN mymedia.edition e ON e.media_id=c.id
                JOIN mymedia.media_file f ON f.edition_id=e.id
                JOIN mymedia.resume r ON r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)
                WHERE c.library_id=%s ORDER BY c.id""", (lib,)).fetchall()

        before = continuity()
        assert len(before) == 2
        for index, name in enumerate(("Alpha", "Beta")):
            target = area / (name + ".mp4")
            backup = area / f".quality-upgrade-{index:032x}.bak"
            backup.hardlink_to(target)
            staged = area / ".delivery-swap.part"
            staged.write_bytes((area / "Beta.mp4").read_bytes())
            staged.replace(target)
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=lib))["id"])
        assert continuity() == before
        assert db.execute("""SELECT count(*) FROM mymedia.subtitle_job j
            JOIN mymedia.catalog c ON c.id=j.item_id AND c.fingerprint=j.version
            WHERE c.library_id=%s AND j.auto_fill""", (lib,)).fetchone()[0] == 2
        rows = api("Catalog", dict(libraryId=lib, includeProgress=True))["items"]
        updated = {row["id"]: row for row in rows}
        assert updated[low]["videoWidth"] == 640 and updated[low]["progress"]["position"] == 4
        assert updated[high]["progress"]["watched"] and resume(low) == 4
        print("Versions OK")

        # A single page of poster badges and the editable cross-library order.
        # Keep the synthetic entries intact while SwiftPM waits for the
        # shared profile lock. The preceding real-file checks are complete.
        db.execute("UPDATE mymedia.library SET watch=false WHERE id=%s", (lib,))
        wait_for_idle_library(db, lib)
        anime = db.execute("""
            INSERT INTO mymedia.library(name,kind,language,roots,watch)
            VALUES('番剧','anime','zh-CN',ARRAY[%s],false) RETURNING id::text
            """, (str(area),)).fetchone()[0]

        def insert_episode(filename, season, episode, title="星河", library=anime, held=False):
            return db.execute("""
                INSERT INTO mymedia.catalog(library_id,root,path,fingerprint,series,season,episode,
                  year,technical,problem,provider,external_id,meta_title,held)
                VALUES(%s,%s,%s,'source',%s,%s,%s,'2026','','','tmdb','777',%s,%s) RETURNING id::text
                """, (library, str(area), str(area / filename), title if episode else "",
                      season, episode, title, held)).fetchone()[0]

        first = insert_episode("星河.S01E01.1080p.mp4", "1", "1")
        insert_episode("星河.S01E01.720p.mp4", "1", "1")
        special = insert_episode("星河.OVA.mp4", "0", "1")
        film = insert_episode("星河.剧场版.mp4", "", "", "星河 剧场版", lib)
        insert_episode("星河.S01E02.mp4", "1", "2", held=True)
        insert_guide(db,"tmdb","777",[{"season": 1, "episode": 2, "air": "2000-01-01"},
                              {"season": 0, "episode": 2, "air": "2098-01-01"},
                              {"season": 1, "episode": 3, "air": "2099-01-01"}])
        with urlopen(api.base + "/api/watch-order/" + first, timeout=5) as response:
            order = json.load(response)
            assert {item["id"] for item in order} == {first, special, film}, order
            plans = {item["id"]: item["plan"] for item in order}
            assert plans[first]["relation"] == "main" and plans[film]["relation"] == "movie", plans
            assert plans[special]["special"] and plans[special]["relation"] == "ova", plans
            for rank in ("story_rank", "air_rank"):
                assert sorted(plan[rank] for plan in plans.values()) == [0, 1, 2]
            assert len(order) == 3 and not next(i for i in order if i["id"] == film)["primary_work"]
        other = insert_episode("Distant.S01E01.mp4", "1", "1", "异名新篇")
        db.execute("UPDATE mymedia.catalog SET provider='bangumi',external_id='42' WHERE library_id=%s AND series='星河'",(anime,))
        db.execute("UPDATE mymedia.catalog SET provider='bangumi',external_id='43' WHERE id=%s",(other,))
        db.execute("INSERT INTO mymedia.bangumi_relations(subject) VALUES ('42')")
        db.execute("INSERT INTO mymedia.anime_relation(subject,position,id,title,relation) VALUES ('42',1,'43','异名新篇','续作')")
        with urlopen(api.base + "/api/watch-order/" + first) as response:
            assert other in {item["id"] for item in json.load(response)}
        with urlopen(api.base + "/manage/episodes/" + anime) as response:
            assert not any(w["related"] for w in json.load(response))
        db.execute("UPDATE mymedia.catalog SET provider='tmdb',external_id='901',meta_bangumi_id='43' WHERE id=%s",(other,))
        for anchor, target, rel in [(first,other,"续作"),(other,first,"前传")]:
            with urlopen(api.base + "/api/watch-order/" + anchor) as response:
                linked = next(item for item in json.load(response) if item["id"] == target)
                assert linked["linked_relation"] == rel
                assert linked["plan"]["relation"] == {"前传": "prequel", "续作": "sequel"}[rel]
        with urlopen(api.base + "/manage/episodes/" + anime) as response:
            assert not any(w["related"] for w in json.load(response))
        db.execute("UPDATE mymedia.catalog SET meta_bangumi_id='44' WHERE id=%s",(film,))
        db.execute("INSERT INTO mymedia.anime_relation VALUES('42',2,'44','星河 剧场版','剧场版')")
        request = Request(api.base + "/api/work-summary/" + anime, json.dumps([first]).encode(), {"Content-Type": "application/json"})
        with urlopen(request) as response:
            assert json.load(response)[first]["films"] == 1
        db.execute("UPDATE mymedia.catalog SET removed=true WHERE id=%s",(other,))
        with urlopen(api.base + "/manage/episodes/" + anime) as response:
            assert json.load(response)[0]["related"][0]["id"] == "43"
        db.execute("UPDATE mymedia.catalog SET provider='tmdb',external_id='777' WHERE library_id=%s AND series='星河'",(anime,))
        endpoint = api.base + "/api/work-summary/" + anime
        for body in [[first, film], [first, first], [], ["bad"]]:
            request = Request(endpoint, json.dumps(body).encode(), {"Content-Type": "application/json"})
            try:
                with urlopen(request, timeout=5) as response:
                    result = json.load(response)
                    assert body == [first, film] and set(result) == {first}
                    assert result[first] == dict(seasons=1, episodes=1, specials=1, watched=0,
                                                 missing=1, upcoming="2099-01-01", fresh=True, versions=2), result
            except HTTPError as error:
                assert body != [first, film] and error.code == 400, error.read()
        date = db.execute("SELECT (now() AT TIME ZONE 'Asia/Shanghai')::date").fetchone()[0]
        db.execute("INSERT INTO mymedia.guide_episode VALUES('tmdb','777','zh-CN','',100,1,1,%s,NULL,NULL)", (date,))
        db.execute("UPDATE mymedia.catalog SET episode_air_date=%s WHERE held", (date,))
        home = api("Shelf", dict(action="home"))
        assert len(home["today"]) == 1 and first in {r["id"] for r in json.load(
            urlopen(api.base + route.replace(lib, anime) + "?" + urlencode(dict(item=home["today"][0]))))["versions"]}
        moment = time.time() - 60
        mark = dict(action="mark", scope="item", watched=True, itemId=first, offlineStarted=moment)
        assert api("WatchState", mark)["affected"] == 1
        assert not api("WatchState", mark).get("affected")
        assert not api("WatchState", dict(mark, offlineStarted=moment-1, watched=False)).get("affected")
        assert api("WatchState", dict(action="resume", itemId=first))["records"][0]["watched"]
        assert not api("Shelf", dict(action="home")).get("nextUp")
        api("WatchState", dict(mark, scope="series"), 400)
        assert api("WatchState", dict(mark, offlineStarted=0, watched=False))["affected"] == 1
        assert not api("WatchState", mark).get("affected")
        db.execute("UPDATE mymedia.resume SET position=12 WHERE item_id=%s", (first,))
        request = Request(endpoint, json.dumps([first]).encode(), {"Content-Type": "application/json"})
        with urlopen(request) as response:
            summary = json.load(response)[first]
            assert summary["watched"] == 0 and summary["inProgress"]
        db.execute("UPDATE mymedia.resume SET position=0 WHERE item_id=%s", (first,))
        if os.getenv("MYMEDIA_TEST_APPLE_ORDER"):
            run_swift_tests(
                "order",
                ["xcrun", "swift", "test", "--disable-automatic-resolution",
                 *(["--enable-code-coverage", "--skip-build"] if os.getenv("MYMEDIA_APPLE_COVERAGE") else []),
                 "--filter", "watchOrderAndThemesAgainstIsolatedNASFixture"],
                cwd="apple", check=True,
                env=dict(os.environ, MYMEDIA_WATCH_BASE=api.base, MYMEDIA_WATCH_ID=first),
            )
        print("Watch order and work summaries OK")
