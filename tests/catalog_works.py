"""Check work pagination, alternate files and numeric episode ordering."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from urllib.parse import urlencode
from urllib.request import Request, urlopen

import psycopg
from playwright.sync_api import sync_playwright
from harness import collect_coverage, server, url, wait_for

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
        query = dict(libraryId=lib, searchGroup="series")
        missing = dict(query, criteria=[dict(key="gaps", value="yes")])
        complete = dict(query, criteria=[dict(key="gaps", value="no")])
        assert not api("Catalog", missing).get("items")
        assert api("Catalog", complete)["total"] == 65
        with urlopen(api.base + "/manage/summary") as response:
            counts = json.load(response)["libraries"][0]
            assert (counts["files"], counts["works"], counts["seasons"], counts["episodes"]) == (
                260, 65, 130, 195
            ), counts
            assert counts["unmatched"] == 260 and counts["gaps"] == counts["bytes"] == 0
        # Overrides can create gaps even for libraries without external guides.
        for action, expected in [("expected", 1), ("reset", 0)]:
            correction = dict(series="系列2", year="2025", season=1, episode=3, action=action)
            with urlopen(Request(api.base + "/manage/episodes/" + lib,
                                 data=json.dumps(correction).encode(),
                                 headers={"Content-Type": "application/json"})) as response:
                assert response.status == 204
            filtered = api("Catalog", missing)
            assert filtered.get("total", 0) == expected, filtered
            with urlopen(api.base + "/manage/summary") as response:
                assert json.load(response)["libraries"][0]["gaps"] == expected
            if expected:
                assert filtered["items"][0]["series"] == "系列2"
        db.execute("""UPDATE mymedia.catalog SET thumbnail='/art/anime.svg',
                   fields=jsonb_build_object('still','/images/posters/'||id::text||'.webp')""")
        db.execute("""UPDATE mymedia.catalog SET fields=jsonb_build_object('still','https://image.tmdb.org/t/p/w500/episode.jpg')
                   WHERE series='系列1' AND episode='10'""")
        db.execute("""UPDATE mymedia.catalog SET fields=fields||'{"poster":"/images/posters/main.webp",
                   "seasonPoster":"/images/posters/season.webp","backdrop":"/images/posters/bg.webp"}'::jsonb
                   WHERE series='系列1' AND episode='10'""")
        # Two translated names with the same explicit folder ID are a single work.
        db.execute("""UPDATE mymedia.catalog SET path='[tmdbid=123]/'||path,
            series=CASE WHEN season='2' THEN 'Translated' ELSE series END,
            provider='tvmaze',external_id='42' WHERE series='系列1'""")
        guide = [dict(season=season, episode=episode, air="2020-01-01")
                 for season, episode in [(0, 8), (1, 2), (1, 10), (2, 2), (2, 3)]]
        db.execute("INSERT INTO mymedia.guide(provider,external_id,language,mapping,entries) VALUES('tvmaze','42','zh-CN','',%s)", (json.dumps(guide),))
        with urlopen(api.base + "/manage/episodes/" + lib) as response:
            inventory = json.load(response)
            assert len(inventory) == 1 and inventory[0]["present"] == 3 and inventory[0]["missing"] == 1, inventory
        db.execute("INSERT INTO mymedia.subtitle_job(item_id,version,status) SELECT id,'test','done' FROM mymedia.catalog")
        with urlopen(api.base + "/manage/background?kind=subtitle&bucket=done&offset=100") as response:
            batch=json.load(response)["recent"]
            assert len(batch)==100 and batch[0]["available"]==260 and batch[0]["pos"]==101
        first = api("Catalog", query)
        second = api("Catalog", dict(query, after=first["next"]))
        assert len(first["items"]) == 50 and len(second["items"]) == 15
        assert len({w["workKey"] for w in first["items"]+second["items"]}) == 65
        work = next(w for w in first["items"] if w["workKey"].endswith("/tmdb-123"))
        # The compact catalog filter must agree with the full report after
        # merging translated names, skipping specials and resolving duplicates.
        with_gaps = api("Catalog", missing)
        assert with_gaps["total"] == 1
        match = with_gaps["items"][0]
        assert match["workKey"] == work["workKey"]
        assert next(f["value"] for f in match["fields"] if f["key"] == "missing") == "S02E03"
        assert api("Catalog", complete)["total"] == 64
        # A deleted or stale cursor must keep the global totals but return no page.
        past = api("Catalog", dict(query, after=lib + "/absent"))
        assert past["total"] == 65 and not past.get("items") and not past.get("next")
        filters = api.base + "/manage/catalog-filters/" + lib
        with urlopen(filters) as response:
            assert {pair["state"] for pair in json.load(response)} == {"review", "ready"}
        with urlopen(filters + "?" + urlencode(dict(work=work["workKey"],season="1"))) as response:
            assert json.load(response) == [{"state":"ready","caption":"unknown"}]
        scope = urlencode(dict(work=work["workKey"],season="1"))
        with urlopen(api.base + "/manage/subtitles/" + lib + "?" + scope) as response:
            assert len(json.load(response)["jobs"]) == 3
        assert next(f["value"] for f in work["fields"] if f["key"] == "episodes") == "3"
        episodes = api("Catalog", dict(libraryId=lib, sort="episode_asc", criteria=[
            dict(key="workKey", value=work["workKey"]), dict(key="season", value="1")]))
        assert [e["episode"] for e in episodes["items"]] == ["2","2","10"]
        def preview(targets, kind="series"):
            body = json.dumps(dict(action="previewLibrary",library=lib,kind=kind,targets=targets)).encode()
            with urlopen(Request(api.base + "/manage/harvest",body,{"Content-Type":"application/json"})) as response:
                return json.load(response)
        rows = db.execute("""SELECT id::text,revision::text,path FROM mymedia.catalog
                             WHERE provider='tvmaze' ORDER BY season,path DESC""").fetchall()
        picks = [dict(id=i,revision=r) for i,r,_ in rows]
        draft = preview(picks)
        assert draft["count"] == 4 and len(draft["works"]) == 2, draft
        same = draft["works"][0]
        assert same["year"] == 2025 and same["external"] == "42" and same["provider"] == "tvmaze"
        assert same["targets"] == picks[:3] and same["source_files"] == [Path(p).name for _,_,p in rows[:3]]
        assert preview(picks[:1],"av")["works"][0]["query"] == "42"
        other = db.execute("""SELECT id::text,revision::text,path FROM mymedia.catalog
                              WHERE series='系列2' ORDER BY path""").fetchall()
        db.execute("UPDATE mymedia.catalog SET year='2026' WHERE id=%s", (other[1][0],))
        local = [dict(id=i,revision=r) for i,r,_ in other]
        grouped = preview(local)["works"]
        assert len(grouped) == 3 and [w["year"] for w in grouped] == [2025,2026,2025], grouped
        assert preview(local[:1],"av")["works"][0]["query"] == Path(other[0][2]).stem
        db.execute("UPDATE mymedia.catalog SET year='2025' WHERE id=%s", (other[1][0],))
        # A concurrent update may only be accepted for the same work and episode.
        targets = episodes["items"][:2]
        ids = [row["id"] for row in targets]
        guards = [{key: row[key] for key in ("path", "workKey", "season", "episode")} for row in targets]
        request = dict(libraryId=lib, action="refresh", ids=ids,
                       revisions=[row["revision"] for row in targets])
        db.execute("UPDATE mymedia.catalog SET revision=revision+1 WHERE id=%s", (ids[1],))
        def versions():
            return db.execute("SELECT id,revision FROM mymedia.catalog WHERE id IN (%s,%s) ORDER BY id", ids).fetchall()
        before = versions()
        api("ChangeItems", request, 400)
        guarded = dict(request, refreshIdentities=guards)
        for key in guards[1]:
            wrong = [guards[0], dict(guards[1], **{key: "changed"})]
            api("ChangeItems", dict(guarded, refreshIdentities=wrong), 400)
        for patch in (dict(action="edit"), dict(action="confirm"), dict(unlock=["title"]),
                      dict(fields=[dict(key="title",value="unexpected")]), dict(refreshIdentities=guards[:1])):
            api("ChangeItems", dict(guarded, **patch), 400)
        assert versions() == before
        assert api("ChangeItems", guarded)["affected"] == 2
        assert all(new[1] > old[1] for old, new in zip(before, versions()))
        db.execute("UPDATE mymedia.catalog SET refresh_at=NULL WHERE id IN (%s,%s)", ids)
        with sync_playwright() as pw:
            browser = pw.chromium.launch(channel="chrome")
            page = browser.new_page()
            save = collect_coverage(page, "catalog-works")
            page.set_default_timeout(10000)
            page.route("**/images/posters/*", lambda route: route.fulfill(
                content_type="image/svg+xml", body='<svg xmlns="http://www.w3.org/2000/svg" width="32" height="18"/>'))
            still = "/images/tmdb/w500/episode.jpg"
            page.route("**" + still, lambda route: route.fulfill(
                content_type="image/svg+xml", body='<svg xmlns="http://www.w3.org/2000/svg" width="500" height="281"/>'))
            page.goto(api.base + "/options?library=" + lib)
            page.wait_for_url("**/catalog?library=" + lib)
            cards = page.locator(".workCard")
            cards.first.wait_for()
            assert not page.get_by_role("combobox",name="处理状态").count()
            scope = page.get_by_role("combobox",name="作品范围")
            scope.click()
            page.get_by_role("option",name="缺集",exact=True).click()
            page.get_by_text("缺 S02E03", exact=True).wait_for()
            assert cards.count() == 1
            scope.click()
            page.get_by_role("option",name="全部作品").click()
            cards.nth(49).wait_for()
            assert not page.get_by_role("combobox",name="中文字幕",exact=True).count()
            cards.nth(49).scroll_into_view_if_needed()
            cards.nth(64).wait_for()
            assert cards.first.locator("img").get_attribute("src") == "/art/anime.svg"
            assert cards.first.locator("img").evaluate("""img => {
                const {width, height} = img.getBoundingClientRect();
                return getComputedStyle(img).objectFit === 'contain' && Math.abs(height - width * 1.5) < 1;
            }""")
            with page.expect_response("**/manage/catalog-filters/**") as option_response:
                cards.first.click()
            assert option_response.value.ok
            row = page.locator("[data-item-id]").first
            row.wait_for()
            assert not page.get_by_role("combobox", name="处理状态").count()
            assert not page.get_by_role("combobox", name="中文字幕",exact=True).count()
            for n in (0,1):
                card = page.locator("[data-item-id]").nth(n)
                assert card.locator("img").get_attribute("src") == "/images/posters/" + card.get_attribute("data-item-id") + ".webp"
            episode_card = page.locator("[data-item-id]").nth(2)
            assert episode_card.locator("img").get_attribute("src") == still
            episode_card.locator(".itemName").click()
            hero = page.locator(".mediaHero img.still")
            hero.wait_for()
            assert hero.get_attribute("src") == still
            for label, image in (("作品海报", "main"), ("季海报", "season"), ("背景图", "bg")):
                art = page.get_by_role("dialog").get_by_alt_text(label, exact=True)
                assert art.get_attribute("src") == f"/images/posters/{image}.webp"
            assert hero.get_attribute("referrerpolicy") == "no-referrer"
            page.get_by_role("dialog").get_by_role("button", name="关闭").click()
            hero.wait_for(state="hidden")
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
            db.execute("""UPDATE mymedia.subtitle_job SET version='fixture', review=true,
                       detail='疑似汉字，需人工核查硬字幕 · 601.7 秒、802.3 秒' WHERE item_id=%s""",
                       (row.get_attribute("data-item-id"),))
            row.locator(".itemName").click()
            detail = page.get_by_role("dialog")
            assert not page.get_by_role("button",name="文件",exact=True).count()
            detail.get_by_text("10:02", exact=True).wait_for()
            detail.get_by_text("13:22", exact=True).wait_for()
            assert not detail.get_by_text("本季重刮").is_visible()
            detail.get_by_role("tab", name="文件").click()
            detail.get_by_text(row.locator("p[title]").get_attribute("title"),exact=True).wait_for()
            page.wait_for_url("**item=*")
            page.reload()
            detail.get_by_role("tab",name="概览").wait_for()
            # Concurrent metadata writes may advance the revision between reading and submitting.
            submissions=[]
            def race(route):
                submissions.append(route.request.url)
                if len(submissions)==1:
                    db.execute("UPDATE mymedia.catalog SET revision=revision+1 WHERE id=%s",(episode_id,))
                route.continue_()
            episode_id=row.get_attribute("data-item-id")
            page.route("**/ChangeItems",race)
            with page.expect_response(lambda r:r.url.endswith("/ChangeItems") and r.ok):
                detail.get_by_role("button",name="刷新本集资料").click()
            assert len(submissions)==1
            db.execute("""UPDATE mymedia.catalog SET revision=revision+1,refresh_at=NULL,
                 fields=fields||'{"episodeTitle":"最新分集标题"}'::jsonb WHERE id=%s""",(episode_id,))
            detail.get_by_text("最新分集标题",exact=False).first.wait_for(timeout=10000)
            page.mouse.click(10,10)
            detail.wait_for(state="detached")
            page.get_by_role("button",name="返回作品").wait_for()
            assert "work=" in page.url and "item=" not in page.url
            for index in (1, 0):
                page.locator("[data-item-id]").nth(index).locator(".itemName").click()
                detail.get_by_role("tab", name="概览").wait_for()
                assert detail.get_by_role("tab").all_text_contents() == ["概览", "匹配", "资料", "文件"]
                assert detail.locator('[role="tabpanel"]').count() == 4
                assert detail.evaluate("el => Math.abs(el.getBoundingClientRect().left + el.offsetWidth/2 - innerWidth/2) < 12")
                page.keyboard.press("Escape")
                page.wait_for_timeout(300)
                assert detail.is_visible()
                detail.get_by_role("button",name="关闭").click()
                detail.wait_for(state="detached")
            row.get_by_role("checkbox").check()
            assert row.bounding_box()["y"] == y
            assert not page.get_by_text("管理版本").count()
            assert not page.get_by_role("button", name="缺集", exact=True).count()
            page.goto(api.base+"/tasks")
            page.locator(".jobGroup.done > summary").filter(has_text="260").click()
            page.locator(".jobGroup.done .jobEntry").nth(99).scroll_into_view_if_needed()
            page.locator(".jobGroup.done .jobEntry").nth(100).wait_for()
            page.get_by_role("button", name="信息补全").click()

            def choose_scope(label, option):
                page.get_by_role("combobox", name=label, exact=True).click()
                page.get_by_role("option", name=option, exact=True).click()

            choose_scope("补全内容", "字幕补全")
            choose_scope("处理范围", "指定作品或季")
            search = page.get_by_role("textbox", name="搜索补全对象")
            # Wait for the initial list before starting a second request. The
            # browser may cancel the first response when the query changes.
            other = page.get_by_role("checkbox", name="系列2", exact=True)
            other.wait_for()
            search.fill("  系列1  ")
            with page.expect_response(lambda r: r.url.endswith("/Catalog") and r.ok):
                search.press("Enter")
            other.wait_for(state="detached")
            page.get_by_role("checkbox", name="系列1", exact=True).check()
            choose_scope("季", "第 1 季")
            page.get_by_text("已选 1 项", exact=True).wait_for()
            choose_scope("处理范围", "指定文件")
            assert search.input_value() == ""
            page.get_by_text("已选 1 项", exact=True).wait_for(state="hidden")
            files = page.locator("main.tasks").get_by_role("checkbox")
            files.first.check()
            files.nth(1).check()
            page.get_by_text("已选 2 项", exact=True).wait_for()
            files.first.uncheck()
            page.get_by_text("已选 1 项", exact=True).wait_for()
            page.get_by_role("button", name="清空选择").click()
            page.get_by_text("已选 1 项", exact=True).wait_for(state="hidden")
            page.goto(api.base+"/settings")
            page.get_by_role("link",name="文件命名").click()
            page.get_by_role("button", name="平铺到库根目录").click()
            page.locator(".namePreview").get_by_text("星际漫游 (2025) [tmdbid=12345].S01E02.mkv").wait_for()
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
            if save:
                save()
            browser.close()
        print("work pagination and selection passed")
