"""Review filtered inventory snapshots and verify the downloaded CSV contents."""

import csv
from urllib.parse import parse_qs, urlsplit

from playwright.sync_api import expect

from .fixtures import item, library
from .harness import Scenario


def catalog_inventory(ui: Scenario):
    page = ui.page
    props = dict(lib=library, files=True, season="")
    rows = [
        dict(item, id=f"00000000-0000-0000-0000-{i:012}", title="星河", season="1", episode=str(i),
             path=f"/video/星河/{i}.mkv", videoResolution="4k" if i < 4 else "1080p",
             measuredSeconds=1800, state="review" if i == 1 else "ready",
             chineseSubtitles="missing" if i % 2 else "track", refreshFailed=i == 1)
        for i in range(1, 13)
    ]
    ui.mount("LibraryView", props, dict(catalog=dict(items=rows, total=300), scanRules={}),
             {"/manage/catalog-filters/a": [dict(caption="track"), dict(caption="missing")]})
    search = page.get_by_role("textbox", name="查找", exact=True)
    search.fill("星河")
    search.press("Enter")
    ui.click("片库盘点")
    ui.check("筛选范围 · “星河”")
    ui.click("开始盘点")
    dialog = page.get_by_role("dialog")
    expect(dialog).to_contain_text("12 个文件 · 已知时长 6.0 小时")
    requests = [r for r in ui.calls("catalog") if r.get("displayOnly")]
    assert requests == [dict(libraryId="a", after="", sort="path_asc", query="星河",
                             skipStats=True, displayOnly=True, criteria=[])]
    links = dialog.get_by_role("link")
    expect(links).to_have_count(10)
    target = urlsplit(links.first.get_attribute("href"))
    assert target.path == "/catalog"
    assert parse_qs(target.query)["item"] == [rows[0]["id"]]
    dialog.get_by_role("button", name="下一页").click()
    expect(links).to_have_count(2)

    def export():
        with page.expect_download() as download:
            ui.click("导出 CSV")
        with download.value.path().open(encoding="utf-8-sig", newline="") as stream:
            return list(csv.DictReader(stream))

    entries = export()
    assert len(entries) == 12 and "文件路径" not in entries[0]
    ui.click("缺中文字幕 6")
    expect(links).to_have_count(6)
    quality = dialog.get_by_role("button", name="4K 2 个")
    quality.click()
    expect(links).to_have_count(2)
    dialog.get_by_label("包含文件路径").check()
    assert [r["文件路径"] for r in export()] == [rows[0]["path"], rows[2]["path"]]
    quality.click()
    ui.click("文件异常 0")
    ui.check("这个项目下没有文件")
    expect(dialog.get_by_role("button", name="导出 CSV")).to_have_count(0)
    ui.click("刷新失败 1")
    expect(links).to_have_count(1)
    dialog.get_by_label("关闭盘点").click()

    page.locator(".mediaGrid input").first.check()
    ui.click("盘点已选")
    expect(dialog).to_contain_text("按勾选时的文件信息盘点")
    expect(links).to_have_count(1)
    expect(dialog.get_by_label("包含文件路径")).not_to_be_checked()
    assert [r for r in ui.calls("catalog") if r.get("displayOnly")] == requests
    dialog.get_by_label("关闭盘点").click()
    expect(page.locator(".mediaGrid input").first).to_be_checked()

    ui.mount("LibraryView", props, dict(catalog=dict(items=rows, holdInventory=True), scanRules={}))
    ui.click("片库盘点")
    ui.click("开始盘点")
    ui.click("取消盘点")
    expect(dialog.get_by_text("开始盘点")).to_be_visible()
    assert len(ui.calls("inventoryAborted")) == 1
    expect(dialog.get_by_role("button", name="导出 CSV")).to_have_count(0)
    ui.click("开始盘点")
    dialog.get_by_label("关闭盘点").click()
    expect(dialog).to_have_count(0)
    assert len(ui.calls("inventoryAborted")) == 2

    private = dict(item, provider="av", state="review", title="", episode="3")
    ui.mount("LibraryView", props, dict(catalog=dict(items=[private]), scanRules={}))
    ui.click("片库盘点")
    ui.click("开始盘点")
    expect(dialog).to_contain_text("导出时跳过私密记录，可导出 0 个文件")
    expect(dialog).to_contain_text("时长未知")
    expect(links).to_contain_text("未命名 · S01 E03")
    expect(dialog.get_by_role("button", name="导出 CSV")).to_have_count(0)

    # Explicitly enabling path export must still exclude private rows.
    ui.mount("LibraryView", props, dict(catalog=dict(items=[private, rows[0]]), scanRules={}))
    ui.click("片库盘点")
    ui.click("开始盘点")
    expect(dialog).to_contain_text("导出时跳过私密记录，可导出 1 个文件")
    dialog.get_by_label("包含文件路径").check()
    assert [row["文件路径"] for row in export()] == [rows[0]["path"]]

    blocked = dict(props, lib=dict(library, roots=["/video/.private-video"]))
    ui.mount("LibraryView", blocked, dict(catalog=dict(items=rows), scanRules={}))
    ui.click("片库盘点")
    ui.click("开始盘点")
    expect(dialog).to_contain_text("含私密目录的媒体库不支持导出")
    expect(dialog.get_by_role("button", name="导出 CSV")).to_have_count(0)

    ui.mount("LibraryView", props, dict(catalog=dict(items=[], next=""), scanRules={}))
    ui.click("片库盘点")
    ui.click("开始盘点")
    expect(dialog).to_contain_text("没有符合条件的文件")
    ui.mount("LibraryView", props, dict(catalog=None, scanRules={}))
    ui.click("片库盘点")
    ui.click("开始盘点")
    expect(dialog.get_by_role("alert")).to_contain_text("盘点未完成")
    ui.click("重新盘点")
    expect(dialog.get_by_role("alert")).to_be_visible()
