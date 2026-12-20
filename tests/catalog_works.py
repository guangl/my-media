"""Check work pagination, alternate files and numeric episode ordering."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from urllib.parse import urlencode
from urllib.request import urlopen

import psycopg
from playwright.sync_api import sync_playwright
from harness import server, url, wait_for

with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.library')"
    ).fetchone()[0]:
        raise RuntimeError("Expected an empty disposable database")
    root = Path(tmp).resolve()
    area = root / "media" / "anime"
    area.mkdir(parents=True)
    with server(root, 1) as api:
        api("Configure", dict(apply=True, serverName="测试", cacheGib=1))
        lib = api("CreateLibrary", dict(name="番剧", kind="anime", roots=[str(area)],
                                         provider="local", language="zh-CN"))["id"]
        wait_for(api, "completed")
        db.execute("""INSERT INTO mymedia.catalog
          (library_id,root,path,fingerprint,series,season,episode,year,technical,
           problem,provider,external_id,fields)
          SELECT %s,%s,'show-'||i||'-'||n,'fixture','系列'||i,
            CASE WHEN n=4 THEN '2' ELSE '1' END,
            CASE WHEN n=1 THEN '10' ELSE '2' END,'2025','','','local','','{}'
          FROM generate_series(1,65) i,generate_series(1,4) n""", (lib, str(area)))
        db.execute("""UPDATE mymedia.catalog SET thumbnail='/art/anime.svg',
                   fields=jsonb_build_object('still','/images/posters/'||id::text)""")
        # Two translated names with the same explicit folder ID are a single work.
        db.execute("""UPDATE mymedia.catalog SET path='[tmdbid=123]/'||path,
            series=CASE WHEN season='2' THEN 'Translated' ELSE series END,
            provider='tvmaze',external_id='42' WHERE series='系列1'""")
        guide = [dict(season=season, episode=episode, air="2020-01-01")
                 for season, episode in [(1, 2), (1, 10), (2, 2), (2, 3)]]
        db.execute("INSERT INTO mymedia.guide(provider,external_id,language,mapping,entries) VALUES('tvmaze','42','zh-CN','',%s)", (json.dumps(guide),))
        with urlopen(api.base + "/manage/episodes/" + lib) as response:
            inventory = json.load(response)
            assert len(inventory) == 1 and inventory[0]["present"] == 3 and inventory[0]["missing"] == 1, inventory
        db.execute("INSERT INTO mymedia.subtitle_job(item_id,version,status) SELECT id,'test','done' FROM mymedia.catalog")
        with urlopen(api.base + "/manage/background?kind=subtitle&bucket=done&offset=100") as response:
            batch=json.load(response)["recent"]
            assert len(batch)==100 and batch[0]["available"]==260 and batch[0]["pos"]==101
        query = dict(libraryId=lib, searchGroup="series")
        first = api("Catalog", query)
        second = api("Catalog", dict(query, after=first["next"]))
        assert len(first["items"]) == 50 and len(second["items"]) == 15
        assert len({w["workKey"] for w in first["items"]+second["items"]}) == 65
        work = next(w for w in first["items"] if w["workKey"].endswith("/tmdb-123"))
        scope = urlencode(dict(work=work["workKey"],season="1"))
        with urlopen(api.base + "/manage/subtitles/" + lib + "?" + scope) as response:
            assert len(json.load(response)["jobs"]) == 3
        assert next(f["value"] for f in work["fields"] if f["key"] == "episodes") == "3"
        episodes = api("Catalog", dict(libraryId=lib, sort="episode_asc", criteria=[
            dict(key="workKey", value=work["workKey"]), dict(key="season", value="1")]))
        assert [e["episode"] for e in episodes["items"]] == ["2","2","10"]
        with sync_playwright() as pw:
            browser = pw.chromium.launch(channel="chrome")
            page = browser.new_page()
            page.set_default_timeout(6000)
            page.route("**/images/posters/*", lambda route: route.fulfill(
                content_type="image/svg+xml", body='<svg xmlns="http://www.w3.org/2000/svg" width="32" height="18"/>'))
            page.goto(api.base + "/options?library=" + lib)
            page.wait_for_url("**/catalog?library=" + lib)
            cards = page.locator(".workCard")
            cards.first.wait_for()
            cards.nth(49).scroll_into_view_if_needed()
            cards.nth(64).wait_for()
            assert cards.first.locator("img").get_attribute("src") == "/art/anime.svg"
            assert cards.first.locator("img").evaluate("""img => {
                const {width, height} = img.getBoundingClientRect();
                return getComputedStyle(img).objectFit === 'contain' && Math.abs(height - width * 1.5) < 1;
            }""")
            cards.first.click()
            row = page.locator("[data-item-id]").first
            row.wait_for()
            for n in (0,1):
                card = page.locator("[data-item-id]").nth(n)
                assert card.locator("img").get_attribute("src") == "/images/posters/" + card.get_attribute("data-item-id")
            # The caption is below the cover. Hover must not shrink the clickable overlay.
            caption = row.locator("p:not([title])").first
            caption.hover(force=True)  # The button overlay receives the pointer.
            assert row.evaluate("""async card => {
                const button = card.querySelector('.itemName');
                const cover = card.querySelector('.thumb');
                for (let frame = 0; frame < 8; frame++) {
                    await new Promise(requestAnimationFrame);
                    if (!button.matches(':hover') || getComputedStyle(cover).boxShadow === 'none')
                        return false;
                }
                return true;
            }""")
            y = row.bounding_box()["y"]
            row.get_by_role("checkbox").check()
            assert row.bounding_box()["y"] == y
            assert not page.get_by_text("管理版本").count()
            page.get_by_role("button", name="缺集", exact=True).click()
            page.locator(".inventoryPage").wait_for()
            assert not page.get_by_text("分集表读取失败。").count()
            entry = page.locator(".episodeEntry").first
            entry.wait_for(state="attached")
            entry.locator("xpath=ancestor::details").evaluate_all("(nodes)=>nodes.forEach(d=>d.open=true)")
            entry.get_by_role("button").click()
            entry.get_by_text("请填写集号",exact=True).wait_for(timeout=3000)
            episode = entry.get_by_label("集号",exact=False)
            assert episode.get_attribute("aria-invalid")=="true"
            episode.fill("4")
            assert entry.locator(".fieldFeedback").count()==0
            page.goto(api.base+"/tasks")
            page.locator(".jobGroup.done > summary").filter(has_text="260").click()
            page.locator(".jobGroup.done .jobEntry").nth(99).scroll_into_view_if_needed()
            page.locator(".jobGroup.done .jobEntry").nth(100).wait_for()
            page.goto(api.base+"/settings")
            page.get_by_role("link",name="文件命名").click()
            page.get_by_role("button", name="简洁", exact=True).click()
            preview = page.locator(".namePreview")
            preview.get_by_text("星际漫游.S01E02.mkv").wait_for()
            page.get_by_text("可用字段", exact=True).click()
            template = page.get_by_label("命名模板", exact=True)
            page.get_by_role("button", name="画质 {quality}").click()
            assert template.input_value() == "{title}{quality}"
            preview.get_by_text("星际漫游1080p.S01E02.mkv").wait_for()
            template.evaluate("el => el.setSelectionRange(7, 16)")
            page.get_by_role("button", name="年份 {year}").click()
            assert template.input_value() == "{title}{year}"
            page.get_by_role("button",name="按季归档").click()
            page.get_by_role("button",name="保存命名模板").click()
            page.get_by_text("命名模板已保存").wait_for()
            assert "Season {season}" in api("ListLibraries")["libraries"][0]["naming"]
            browser.close()
        print("work pagination and selection passed")
