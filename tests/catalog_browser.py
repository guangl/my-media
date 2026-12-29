"""Exercise the production catalog UI with a real paged database."""

import os
from pathlib import Path

from harness import choose, collect_coverage
from playwright.sync_api import sync_playwright


def check_table(api, db, count):
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="chrome", headless=True)
        page = browser.new_page(viewport={"width": 1440, "height": 960})
        page.set_default_timeout(8000)
        save = collect_coverage(page, f"catalog-{count}")
        page.goto(api.base + "/catalog")
        page.goto(api.base+"/catalog?files=1")
        page.get_by_text(f"库内文件 · {count}").wait_for()
        region = page.get_by_role("region", name="媒体文件")
        rows = region.locator("[data-item-id]")
        rows.first.wait_for()
        assert not page.get_by_role("button", name="列表显示").count()
        assert region.evaluate("el => getComputedStyle(el).display") == "grid"
        region.locator('[title="episode-1"]').wait_for(state="attached")
        rows.first.get_by_role("checkbox").check()
        selected = {rows.first.get_attribute("data-item-id")}
        page.locator(".loadMore").scroll_into_view_if_needed()
        next_row = rows.filter(has=page.locator('[title="episode-51"]'))
        next_row.get_by_role("checkbox").check()
        selected.add(next_row.get_attribute("data-item-id"))
        assert len(selected) == 2
        with page.expect_response("**/Catalog", timeout=30000):
            choose(page.get_by_role("combobox", name="排序方式"), "pinyin_desc")
        region.locator('[title="episode-1"]').wait_for(state="detached")
        edit = page.get_by_text("已选 2 项",exact=True)
        edit.wait_for()
        if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
            page.screenshot(path=Path(dest) / f"rows-{count}.png")
        choose(page.get_by_role("combobox", name="排序方式"), "pinyin_asc")
        region.locator('[title="episode-1"]').wait_for(state="attached")
        assert rows.first.get_by_role("checkbox").is_checked()
        assert not page.get_by_role("dialog").count()
        page.get_by_text("已选 2 项").wait_for()
        assert not page.get_by_text("记录已更新，请重新选择后再提交。").count()
        if count == 100000:
            page.get_by_role("button", name="刷新所选资料").click()
            page.get_by_text("已安排刷新 2 项资料。").first.wait_for()
            changed = db.execute(
                "SELECT id::text FROM mymedia.catalog WHERE revision > 1"
            ).fetchall()
            assert {row[0] for row in changed} == selected
        else:
            page.keyboard.press("Escape")
            page.get_by_role("button", name="清空选择").click()
            region.locator('[title="episode-51"]').wait_for(state="attached")
            page.get_by_role("button", name="更多操作", exact=True).click()
            page.get_by_role("menuitem", name="选择已加载").click()
            page.get_by_text("已选 100 项",exact=True).wait_for()
            page.locator(".loadMore").scroll_into_view_if_needed()
            extra = rows.filter(has=page.locator('[title="episode-101"]'))
            extra.get_by_role("checkbox").click()
            page.get_by_text("一次最多选择 100 项", exact=False).wait_for()
            assert not extra.get_by_role("checkbox").is_checked()
        if save:
            save()
        browser.close()
