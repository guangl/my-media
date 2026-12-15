"""Explicit chapter boundaries, skip policies, version changes and locked overrides."""
import json
import os
import shutil
import subprocess
import time
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from harness import collect_coverage, server, url, wait_for


with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.library')"
    ).fetchone()[0]:
        raise RuntimeError("Expected an empty disposable database")
    root = Path(tmp).resolve()
    area = root / "media" / "series"
    area.mkdir(parents=True)
    meta = root / "episodes.txt"
    chapters = ["Recap", "OP", "剧情", "ED", "彩蛋", "次回予告"]
    meta.write_text(";FFMETADATA1\n" + "".join(
        f"[CHAPTER]\nTIMEBASE=1/1000\nSTART={i*2000}\nEND={i*2000+2000}\ntitle={name}\n"
        for i, name in enumerate(chapters)
    ))
    first = area / "Stars.S01E01.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:d=12",
        "-f", "lavfi", "-i", "sine=duration=12", "-i", str(meta), "-map_metadata", "2",
        "-map_chapters", "2", "-c:v", "libx264", "-c:a", "aac", str(first)
    ], check=True)
    shutil.copyfile(first, area / "Stars.S01E02.mp4")
    shutil.copyfile(first, area / "Stars.S02E01.mp4")
    with server(root, 1) as api:
        api("Configure", dict(apply=True, serverName="片段", cacheGib=1))
        lib = api("CreateLibrary", dict(name="剧集", kind="series", roots=[str(area)],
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
        items = sorted(api("Catalog", dict(libraryId=lib))["items"], key=lambda i: i["path"])

        def endpoint(i):
            return api.base + "/manage/segments/" + items[i]["id"]

        def read(i):
            return json.load(urlopen(endpoint(i), timeout=5))

        def mark(i, kind="op"):
            return next(s for s in read(i)["segments"] if s["kind"] == kind)

        def change(i, action, expected=200, **fields):
            row = read(i)
            data = json.dumps(dict({"revision": row["revision"], "generation": row["generation"]},
                                   action=action, **fields)).encode()
            try:
                req = Request(endpoint(i), data, {"Content-Type": "application/json"})
                value = json.load(urlopen(req, timeout=5))
                assert expected == 200
                return value
            except HTTPError as e:
                assert e.code == expected, (e.code, e.read())

        assert [s["kind"] for s in read(0)["segments"]] == ["recap","op","ed","preview"], read(0)
        assert mark(0)["action"] == "off" and mark(1)["action"] == "auto"
        assert mark(1,"ed")["end"] == 8 and mark(1,"preview")["action"] == "manual"
        change(0, "set", kind="op", start=2, end=3, locked=True)
        change(0, "import", 400, kind="op", start=2, end=4)
        change(0, "reset", 400, kind="op")
        change(0, "unlock", 400, kind="op", season=True)
        assert change(1, "set", kind="op", start=2, end=5, locked=False, season=True) == dict(applied=1,skipped=1)
        assert [mark(i)["end"] for i in range(3)] == [3,5,4]
        change(1, "policy", 400, opening="bad", ending="off")
        change(1, "policy", 400, opening="auto", ending="off", generation=0)
        change(1, "policy", opening="auto", ending="off")
        assert mark(0)["action"] == "auto" and mark(1,"ed")["action"] == "off"
        change(0, "unlock", kind="op")
        change(0, "import", kind="op", start=2, end=4.5)
        assert mark(0)["action"] == "manual"
        change(0, "set", 400, kind="op", start=2, end=7, locked=False, season=True)
        change(0, "set", 400, kind="op", start=2, end=13, locked=False)
        change(0, "disable", kind="op")
        assert len(read(0)["segments"]) == 3
        change(0, "reset", kind="op")
        assert mark(0)["source"] == "chapter"
        change(1, "set", kind="op", start=2, end=3, locked=True)
    with server(root, 1) as api:
        assert mark(1)["locked"] and mark(1)["end"] == 3
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1360, "height": 940})
                page.set_default_timeout(7000)
                save = collect_coverage(page, "segments")
                page.goto(api.base + "/catalog")
                page.locator('[aria-label^="选择 "][type=checkbox]').first.check()

                def click(name):
                    page.get_by_role("button", name=name, exact=True).click()

                click("片头片尾")
                page.get_by_label("片头模式").select_option("manual")
                click("保存作品设置")
                page.get_by_text("已保存作品设置").wait_for()
                page.get_by_label("编辑片段").select_option("ed")
                page.get_by_label("结束秒数").fill("7.5")
                page.get_by_label("锁定标记，防止覆盖").check()
                click("保存标记")
                click("解锁此标记")
                click("停用此标记")
                page.get_by_role("button",name="停用此标记").wait_for(state="hidden")
                click("恢复文件章节")
                page.get_by_role("button",name="停用此标记").wait_for()
                if save:
                    save()
                browser.close()
        target=area/"Stars.S01E02.mp4"
        replacement=root/"replacement.mp4"
        shutil.copyfile(first,replacement)
        replacement.replace(target)
        task=api("ManageTask",dict(action="scan",id=lib))["id"]
        wait_for(api,"completed",task)
        assert mark(1)["source"]=="chapter" and mark(1)["end"]==4 and not mark(1)["locked"],read(1)
        assert read(1)["ending"]=="off"
        print("Replaced file used new chapter marks and retained work-level preferences")
        print("Segments OK")
