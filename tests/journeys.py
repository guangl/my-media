"""User journeys through a real server, PostgreSQL, FFmpeg and the Web admin."""

import shutil
import subprocess
import time
import unittest
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import Request, urlopen
from uuid import uuid4

import psycopg
from harness import collect_coverage, server, url, wait_for, wait_for_idle_library
from playwright.sync_api import expect, sync_playwright


class Journeys(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.db = psycopg.connect(url, autocommit=True)
        cls.addClassCleanup(cls.db.close)
        if not __debug__ or not cls.db.info.dbname.startswith("mymedia_test") or cls.db.execute(
            "SELECT to_regnamespace('mymedia')"
        ).fetchone()[0]:
            raise RuntimeError("Use a fresh disposable mymedia_test database")
        cls.root = Path(cls.enterClassContext(TemporaryDirectory())).resolve()
        (cls.root / "media").mkdir()
        cls.sample = cls.root / "sample.mp4"
        subprocess.run([
            "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=5",
            "-f", "lavfi", "-i", "anullsrc", "-t", "60", "-c:v", "libx264", "-c:a", "aac",
            str(cls.sample),
        ], check=True, timeout=30)
        with server(cls.root, 1) as api:
            api("Configure", dict(apply=True, serverName="端到端", cacheGib=1))

    def library(self, api, name, *files, kind="movie"):
        folder = self.root / "media" / name
        folder.mkdir()
        for filename in files:
            shutil.copyfile(self.sample, folder / filename)
        library = api("CreateLibrary", dict(
            name=name, roots=[str(folder)], kind=kind, provider="local", language="zh-CN",
        ))["id"]
        wait_for_idle_library(self.db, library)
        rows = api("Catalog", dict(libraryId=library))["items"]
        ids = {Path(row["path"]).name: row["id"] for row in rows}
        self.assertCountEqual(ids, files)
        return library, [ids[f] for f in files]

    @contextmanager
    def browser(self, name):
        with sync_playwright() as pw:
            browser = pw.chromium.launch(channel="chrome")
            page = browser.new_page()
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            save = collect_coverage(page, "journeys-" + name)
            try:
                yield page
                self.assertFalse(errors)
                if save:
                    save()
            finally:
                browser.close()

    def test_web_edit_rescan_search(self):
        with server(self.root, 1) as api, self.browser("edit") as page:
            library, (item, other) = self.library(api, "纠错", "Lantern.mp4", "Wind.mp4")
            # Local metadata completion advances the revision after the scan.
            # Open the editor only after that writer has committed.
            for _ in range(300):
                if self.db.execute(
                    "SELECT refreshed_at IS NOT NULL FROM mymedia.catalog WHERE id=%s",
                    (item,),
                ).fetchone()[0]:
                    break
                time.sleep(0.1)
            else:
                self.fail("Local metadata did not finish before editing Lantern")
            page.goto(api.base + f"/catalog?library={library}&files=1")
            row = page.locator(f'[data-item-id="{item}"]')
            row.get_by_role("button", name="Lantern").click()
            page.get_by_role("tab", name="资料").click()
            page.get_by_label("别名", exact=True).fill("雨夜灯塔")
            page.get_by_role("button", name="保存修改").click()
            page.get_by_text("已更新 1 条记录。").wait_for()
            task = api("ManageTask", dict(action="scan", id=library))
            wait_for(api, "completed", task["id"])
            page.reload()
            expect(page.locator(f'[data-item-id="{other}"]')).to_be_visible()
            page.get_by_label("查找", exact=True).fill("雨夜灯塔")
            page.get_by_role("button", name="查询", exact=True).click()
            result = api("Catalog", dict(libraryId=library, query="雨夜灯塔"))["items"]
            self.assertEqual([r["id"] for r in result], [item])
            self.assertIn("aliases", result[0]["locked"])
            expect(row).to_be_visible()
            expect(page.locator(f'[data-item-id="{other}"]')).to_have_count(0)

    def test_web_create_library_and_play(self):
        folder = self.root / "media" / "Inbox"
        folder.mkdir()
        video = folder / "Harbor.mp4"
        shutil.copyfile(self.sample, video)
        with server(self.root, 1) as api, self.browser("library") as page:
            page.goto(api.base + "/settings")
            page.get_by_role("link", name="媒体库", exact=True).click()
            page.get_by_label("媒体库标题", exact=True).fill("港湾")
            page.get_by_role("button", name="选择目录").click()
            page.get_by_label("选择 Inbox", exact=True).check()
            page.get_by_role("button", name="确认选择").click()
            with page.expect_response("**/CreateLibrary") as response:
                page.get_by_text("创建并扫描").click()
            self.assertTrue(response.value.ok)
            library, = [r["id"] for r in api("ListLibraries")["libraries"] if r["name"] == "港湾"]
            wait_for_idle_library(self.db, library)
            row, = api("Catalog", dict(libraryId=library))["items"]
            self.assertEqual(row["path"], str(video))
            play = api("Playback", dict(itemId=row["id"], player="apple", mode="direct"))
            with urlopen(api.base + play["url"], timeout=5) as stream:
                self.assertEqual(stream.read(), video.read_bytes())

    def test_web_cache_settings_reach_player(self):
        with server(self.root, 1) as api, self.browser("settings") as page:
            _, (item,) = self.library(api, "缓存", "Island.mp4")
            page.goto(api.base + "/settings")
            budget = page.get_by_label("每路播放缓存预算（MiB）")
            budget.fill("15")
            save = page.get_by_text("保存系统设置")
            expect(save).to_be_disabled()
            budget.fill("320")
            page.get_by_role("combobox", name="播放缓存模式").click()
            page.get_by_role("option", name="混合（保留回退缓存）").click()
            save.click()
            page.get_by_text("设置已保存").wait_for()
        with server(self.root, 1) as api:
            play = api("Playback", dict(itemId=item, player="apple"))
            self.assertEqual((play["playbackCacheMode"], play["playbackCacheMib"]), ("hybrid", 320))

    def test_web_viewing(self):
        with server(self.root, 1) as api, self.browser("viewing") as page:
            _, (item,) = self.library(api, "观看", "Lagoon.S01E03.mp4", kind="series")
            play = api("Playback", dict(itemId=item, player="apple", device="Mac"))
            api("WatchState", dict(action="progress", session=play["session"], sequence=1,
                                   position=19.25, elapsed=18))
            page.goto(api.base + "/viewing")
            tabs = page.get_by_role("group", name="观看管理", exact=True)
            card = page.locator(".continuingCard").filter(has_text="Lagoon")
            expect(card).to_contain_text("00:19")
            card.get_by_text("添加书签").click()
            expect(page.get_by_label("开始时间")).to_have_value("19.25")
            page.get_by_label("书签名称").fill("灯塔初现")
            page.get_by_text("保存书签", exact=True).click()
            expect(card).to_contain_text("已添加书签")
            tabs.get_by_text("书签").click()
            page.wait_for_url("**/viewing?page=bookmarks")
            page.reload()
            mark = page.locator(".bookmarkRow").filter(has_text="灯塔初现")
            expect(mark).to_contain_text("S1E3")
            self.assertEqual(api("WatchState", dict(action="bookmarks", itemId=item))["bookmarks"][0]["start"], 19.25)

            tabs.get_by_text("片单").click()
            page.get_by_text("新建片单", exact=True).click()
            page.get_by_label("片单名称").fill("周日放映")
            page.get_by_label("搜索本地视频").fill("Lagoon")
            page.get_by_role("button", name="选择 Lagoon").click()
            page.get_by_text("保存片单", exact=True).click()
            page.get_by_role("button", name="编辑片单 周日放映").wait_for()
            lists = api("Shelf", dict(action="list"))["playlists"]
            self.assertEqual([p["items"] for p in lists if p["title"] == "周日放映"], [[item]])

            tabs.get_by_text("收藏").click()
            page.get_by_role("button", name="收藏作品").click()
            page.get_by_label("搜索本地视频").fill("Lagoon")
            page.get_by_role("button", name="选择 Lagoon").click()
            page.get_by_text("确认收藏").click()
            page.get_by_text("已收藏作品").wait_for()
            self.assertIn(item, [f.get("itemId") for f in api("Shelf", dict(action="list"))["favorites"]])

            tabs.get_by_text("记录").click()
            row = page.locator(".historyEntry").filter(has_text="Lagoon")
            row.get_by_role("checkbox").check()
            page.get_by_text("隐藏所选（1）").click()
            page.get_by_text("确认隐藏").click()
            page.get_by_text("已隐藏 1 条观看记录。").wait_for()
            self.assertFalse(api("WatchState", dict(action="history", itemId=item)).get("records"))
            tabs.get_by_text("进度").click()
            card.get_by_text("移出续播").click()
            page.get_by_text("确认移出").click()
            expect(card).to_have_count(0)
            self.assertNotIn(item, api("Shelf", dict(action="home")).get("continuing", []))
            self.assertEqual(api("WatchState", dict(action="resume", itemId=item))["records"][0]["position"], 19.25)

    def test_move_preserves_watch_state(self):
        with server(self.root, 1) as api:
            library, (item,) = self.library(api, "整理", "Rain.mp4")
            play = api("Playback", dict(itemId=item, player="apple"))
            api("WatchState", dict(action="progress", session=play["session"], sequence=1,
                                   position=18, elapsed=18))
        source = self.root / "media" / "整理" / "Rain.mp4"
        destination = source.parent / "归档" / source.name
        destination.parent.mkdir()
        source.rename(destination)
        with server(self.root, 1) as api:
            wait_for_idle_library(self.db, library)
            task = api("ManageTask", dict(action="scan", id=library))
            wait_for(api, "completed", task["id"])
            row, = api("Catalog", dict(libraryId=library))["items"]
            self.assertEqual((row["id"], row["path"]), (item, str(destination)))
            resumed = api("Playback", dict(itemId=item, player="apple"))
            self.assertEqual(resumed["position"], 18)
            with urlopen(api.base + resumed["url"], timeout=5) as stream:
                self.assertEqual(stream.read(), self.sample.read_bytes())

    def test_download_range_and_offline_retry(self):
        with server(self.root, 1) as api:
            _, (item,) = self.library(api, "下载", "Lake.mp4")
            copy = api("Playback", dict(itemId=item, player="apple", mode="direct", download=True))
            parts = []
            for interval in ("0-4095", "4096-"):
                req = Request(api.base + copy["url"], headers={"Range": "bytes=" + interval})
                with urlopen(req, timeout=5) as stream:
                    self.assertEqual(stream.status, 206)
                    parts.append(stream.read())
            self.assertEqual(b"".join(parts), self.sample.read_bytes())
            event = dict(action="progress", itemId=item, session=str(uuid4()), offlineSource=copy["session"],
                         offlineStarted=api("WatchState", dict(action="clock"))["latestUnix"] - 60,
                         elapsed=23, position=23, sequence=1)
        with server(self.root, 1) as api:
            self.assertEqual(api("WatchState", event)["affected"], 1)
            self.assertFalse(api("WatchState", event).get("affected"))
            self.assertEqual(api("Playback", dict(itemId=item, player="apple"))["position"], 23)
            self.assertEqual(api("WatchState", dict(action="history", itemId=item))["count"], 1)
            api("WatchState", dict(event, offlineStarted=0), 400)
            api("WatchState", dict(event, session=copy["session"]), 400)
            api("WatchState", dict(action="bookmarks", after="invalid"), 400)
            api("WatchState", dict(action="saveBookmark"), 400)
            mark = dict(id=str(uuid4()), itemId=str(uuid4()), start=1, end=3, name="missing")
            api("WatchState", dict(action="saveBookmark", bookmark=mark), 400)
            sessions = {event["session"]}
            bookmarks = set()
            # Equal timestamps exercise the UUID tie-break at the page boundary.
            for i in range(51):
                session, key = str(uuid4()), str(uuid4())
                sessions.add(session)
                bookmarks.add(key)
                api("WatchState", dict(event, session=session))
                api("WatchState", dict(action="saveBookmark",
                                       bookmark=dict(mark, id=key, itemId=item, name=f"Scene {i}")))
            for action, field, key, expected in [
                ("history", "records", "session", sessions),
                ("bookmarks", "bookmarks", "id", bookmarks),
            ]:
                first = api("WatchState", dict(action=action, itemId=item))
                self.assertEqual(len(first[field]), 50)
                self.assertEqual(first["next"], first[field][-1][key])
                last = api("WatchState", dict(action=action, itemId=item, after=first["next"]))
                self.assertFalse(last.get("next"))
                values = [row[key] for row in first[field] + last[field]]
                self.assertCountEqual(values, expected)

    def test_resume_on_another_device_after_restart(self):
        with server(self.root, 1) as api:
            _, (item,) = self.library(api, "续播", "Comet.mp4")
            request = dict(itemId=item, player="apple", mode="direct")
            play = api("Playback", dict(request, device="Mac"))
            with urlopen(Request(api.base + play["url"], headers={"Range": "bytes=256-511"}), timeout=5) as r:
                self.assertEqual(r.status, 206)
                self.assertEqual(r.read(), self.sample.read_bytes()[256:512])
            progress = dict(action="progress", session=play["session"], sequence=1, position=24, elapsed=20)
            api("WatchState", progress)
            api("WatchState", progress)
        with server(self.root, 1) as api:
            self.assertIn(item, api("Shelf", dict(action="home"))["continuing"])
            history = api("WatchState", dict(action="history", itemId=item))
            self.assertEqual((history["count"], history["elapsed"]), (1, 20))
            resumed = api("Playback", dict(request, device="iPhone"))
            self.assertNotEqual(resumed["session"], play["session"])
            self.assertEqual(resumed["position"], 24)

    def test_same_title_in_two_libraries(self):
        with server(self.root, 1) as api:
            first, (a,) = self.library(api, "甲库", "Horizon.mp4")
            second, (b,) = self.library(api, "乙库", "Horizon.mp4")
            self.assertNotEqual(a, b)
            api("Shelf", dict(action="favorite", favorite=dict(kind="work", itemId=a)))
            api("WatchState", dict(action="mark", scope="item", itemId=a, watched=True))
        with server(self.root, 1) as api:
            for library, item, expected in [(first, a, True), (second, b, False)]:
                rows = api("Catalog", dict(libraryId=library, query="Horizon", includeProgress=True))["items"]
                self.assertEqual([r["id"] for r in rows], [item])
                self.assertEqual(bool(rows[0].get("favorite")), expected)
                self.assertEqual(bool(rows[0].get("progress", {}).get("watched")), expected)

    def test_season_completion_and_undo(self):
        with server(self.root, 1) as api:
            _, (one, two, next_season) = self.library(
                api, "追剧", "Voyage.S01E01.mp4", "Voyage.S01E02.mp4", "Voyage.S02E01.mp4",
                kind="series",
            )
            mark = dict(action="mark", scope="season", itemId=one)
            self.assertEqual(api("WatchState", dict(mark, watched=True))["affected"], 2)
            self.assertIn(next_season, api("Shelf", dict(action="home"))["nextUp"])
        with server(self.root, 1) as api:
            self.assertTrue(api("WatchState", dict(action="resume", itemId=two))["records"][0]["watched"])
            api("WatchState", dict(mark, watched=False))
            self.assertNotIn(next_season, api("Shelf", dict(action="home")).get("nextUp", []))
            for item in (one, two, next_season):
                records = api("WatchState", dict(action="resume", itemId=item)).get("records", [])
                self.assertFalse(any(r.get("watched") for r in records))

    def test_playlist_stale_edit_and_delete(self):
        with server(self.root, 1) as api:
            _, (a, b) = self.library(api, "片单", "North.mp4", "South.mp4")
            original = dict(id=str(uuid4()), title="周末", items=[a, b], pinned=True)
            created = api("Shelf", dict(action="save", playlist=original))["playlists"][0]
            api("Shelf", dict(action="play", playlist=created, itemId=b))
            api("Shelf", dict(action="save", playlist=dict(created, items=[b, a])))
        with server(self.root, 1) as api:
            api("Shelf", dict(action="save", playlist=dict(created, title="过期")), 409)
            api("Shelf", dict(action="delete", playlist=created), 409)
            current, = api("Shelf", dict(action="home"))["playlists"]
            self.assertEqual((current["title"], current["items"], current["currentId"]), ("周末", [b, a], b))
            api("Shelf", dict(action="delete", playlist=current))
            self.assertFalse(api("Shelf", dict(action="list")).get("playlists"))
            self.assertEqual(len(api("Catalog", dict(itemIds=[a, b]))["items"]), 2)


if __name__ == "__main__":
    unittest.main(verbosity=2)
