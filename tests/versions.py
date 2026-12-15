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
from harness import collect_coverage, server, url, wait_for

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
    with server(root, 1) as api:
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

                def button(name):
                    return page.get_by_role("button", name=name, exact=True).first

                button("选择本页").click()
                button("管理版本").click()
                button("合并为同一剪辑").click()
                button("管理版本").wait_for(state="hidden")
                page.locator('[aria-label^="选择 "][type=checkbox]').first.check()
                button("管理版本").click()
                button("拆出此版本").wait_for()
                page.get_by_label("可用带宽").select_option("25")
                page.get_by_label("最高分辨率").select_option("720")
                page.get_by_label("支持编码").select_option("h264")
                page.get_by_label("播放设备").select_option("iPhone")
                button("设为首选").click()
                button("取消首选").wait_for()
                assert read(device="iPhone")["preferred"]
                button("取消首选").click()
                button("取消首选").wait_for(state="hidden")
                button("拆出此版本").click()
                button("管理版本").wait_for(state="hidden")
                assert len(read()["versions"]) == 1
                if save:
                    save()
                browser.close()
        print("Versions OK")
