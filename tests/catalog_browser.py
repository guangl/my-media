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
        page.get_by_role("button", name="列表显示").click()
        region = page.get_by_role("region", name="媒体文件")
        rows = region.locator("[data-item-id]")
        rows.first.wait_for()
        region.scroll_into_view_if_needed()
        metrics = region.evaluate("""async el => {
          const tick = () => new Promise(requestAnimationFrame);
          const times = [];
          let peak = 0;
          let last = await tick();
          for(let i=0; i<120; ++i) {
            el.scrollTop = (el.scrollHeight-el.clientHeight-500) * Math.abs(i-60)/60;
            const now = await tick();
            times.push(now-last);
            last = now;
            peak = Math.max(peak, el.querySelectorAll('[data-item-id]').length);
          }
          el.scrollTop=0;
          await tick();
          return {peak, height: el.clientHeight, slow: times.filter(ms => ms>25).length,
                  maxMs: Math.round(Math.max(...times))};
        }""")
        print(count, metrics)
        assert 4 <= metrics["peak"] <= 11 and metrics["height"] == 512
        region.locator('[title="episode-1"]').wait_for()
        rows.first.get_by_role("checkbox").check()
        selected = {rows.first.get_attribute("data-item-id")}
        region.evaluate("el => el.scrollTop=el.scrollHeight")
        next_row = rows.filter(has=page.locator('[title="episode-51"]'))
        page.wait_for_function("document.querySelector('.mediaList').scrollHeight>10000")
        region.evaluate("el => el.scrollTop=50*128")
        next_row.get_by_role("checkbox").check()
        selected.add(next_row.get_attribute("data-item-id"))
        region.evaluate("el => el.scrollTop=0")
        assert len(selected) == 2
        choose(page.get_by_role("combobox", name="排序方式"), "path_desc")
        region.locator('[title="episode-' + str(count - 1) + '"]').wait_for()
        edit = page.get_by_text("已选 2 项",exact=True)
        edit.wait_for()
        if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
            page.screenshot(path=Path(dest) / f"rows-{count}.png")
        choose(page.get_by_role("combobox", name="排序方式"), "")
        region.locator('[title="episode-1"]').wait_for()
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
            page.get_by_role("button", name="选择已加载").click()
            page.get_by_text("已选 100 项",exact=True).wait_for()
            region.evaluate("el => el.scrollTop=el.scrollHeight")
            page.wait_for_function("document.querySelector('.mediaList').scrollHeight>15000")
            region.evaluate("el => el.scrollTop=100*128")
            extra = rows.filter(has=page.locator('[title="episode-101"]'))
            extra.get_by_role("checkbox").click()
            page.get_by_text("一次最多选择 100 项", exact=False).wait_for()
            assert not extra.get_by_role("checkbox").is_checked()
        if save:
            save()
        browser.close()
