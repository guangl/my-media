"""Check local search scope, private rows, and browser-side CSV downloads."""

import csv
from urllib.parse import parse_qs, urlsplit

from playwright.sync_api import expect

from .fixtures import item, library
from .harness import Scenario


def library_search(ui: Scenario):
    page = ui.page
    query = page.get_by_role("textbox", name="搜索本地媒体库")
    target = dict(item, id="target", libraryId="a", libraryName="动画", episode="3",
                  thumbnail="/images/catalog/missing.webp", title="星河", path="剧集/星河第3集.mkv", season="1", videoResolution="4k")
    hidden = dict(target, id="hidden", title="私密记录", libraryId="b")
    libraries = [library, dict(library, id="b", roots=["/video/.private-video"])]
    rpc = dict(listLibraries=dict(libraries=libraries), catalog=dict(
        items=[target, hidden], literalSearch=True, next="rank:target"))
    ui.mount("LibrarySearch", rpc=rpc)
    expect(query).to_be_focused()
    query.fill("   ")
    assert not ui.calls("catalog")
    query.dispatch_event("compositionstart")
    query.fill("xinghe")
    query.press("Enter")
    assert not ui.calls("catalog")
    query.fill("  星河  ")
    query.dispatch_event("compositionend")
    ui.check("仅按原文匹配", "动画 · S01 E03 · 4K", "已显示 1 项")
    expect(page.get_by_text("私密记录")).to_have_count(0)
    link = page.locator(".libraryHits a")
    expect(link.locator("img")).to_be_hidden()
    url = urlsplit(link.get_attribute("href"))
    assert url.path == "/catalog"
    params = parse_qs(url.query)
    # TanStack quotes numeric strings to distinguish them from numbers.
    assert params.pop("files") in (["1"], ['"1"']), url
    assert params == dict(library=["a"], item=["target"]), url
    ui.click("加载更多结果")
    expect(page.get_by_text("加载更多结果")).to_have_count(0)
    expect(link).to_have_count(1)
    assert [r["after"] for r in ui.calls("catalog")] == ["", "rank:target"]
    ui.click("人物")
    ui.check("已显示 1 项")
    assert ui.calls("catalog")[-1] == dict(
        query="星河", allLibraries=True, searchGroup="person", after="", displayOnly=True)
    query.press("Enter")
    query.press("Escape")
    ui.click("人物 · 星河")
    expect(query).to_have_value("星河")
    ui.check("已显示 1 项")
    page.get_by_role("button", name="清空搜索内容").click()
    ui.click("清空搜索记录")
    ui.check("私密视频不在此处显示")
    ui.mount("LibrarySearch", rpc=dict(rpc, catalog=dict(items=[hidden])))
    query.fill("星河")
    ui.check("没有找到匹配的条目")
    ui.mount("LibrarySearch", rpc=dict(rpc, listLibraries=None))
    query.fill("星河")
    ui.check("搜索失败")
    ui.click("重试")
    page.wait_for_function("requests.filter(([m]) => m === 'listLibraries').length === 2")
    expect(page.locator(".libraryHits")).to_have_count(0)
    ui.mount("LibrarySearch", rpc=dict(rpc, catalog=None))
    query.fill("星河")
    ui.check("搜索失败")
    ui.click("重试")
    page.wait_for_function("requests.filter(([m]) => m === 'catalog').length === 2")


def inventory(ui: Scenario):
    page = ui.page
    options = page.get_by_role("button", name="更多操作", exact=True)
    dialog = page.get_by_role("dialog", name="导出清单")
    files = [dict(item, title="=demo", path="/video/a.mkv"),
             dict(item, id="b", title="隐藏", provider="av", path="/video/b.mp4")]
    rpc = dict(catalog=dict(items=files), scanRules={})
    props = dict(lib=library, files=True, season="")

    def show():
        options.click()
        page.get_by_role("menuitem", name="导出清单").click()

    def download(name):
        with page.expect_download() as result:
            dialog.get_by_role("button", name="下载 CSV").click()
        assert result.value.suggested_filename == "片屿-" + name + "清单.csv"
        with result.value.path().open(encoding="utf-8-sig", newline="") as table:
            rows = list(csv.reader(table))
        expect(dialog).to_contain_text("已生成 1 条记录。")
        dialog.get_by_role("button", name="关闭").click()
        return rows

    ui.mount("LibraryView", props, rpc)
    page.locator('[data-item-id="a"] input').check()
    show()
    expect(dialog.get_by_role("radio", name="已选文件（1 项）")).to_be_checked()
    rows = download("文件")
    assert len(rows) == 2 and rows[1][0] == "'=demo" and "/video/" not in str(rows)
    assert not any(req.get("displayOnly") for req in ui.calls("catalog"))
    page.get_by_label("查找", exact=True).fill("尚未查询")
    show()
    dialog.get_by_role("radio", name="当前筛选的全部文件").check()
    expect(dialog).to_contain_text("导出沿用上次查询条件")
    assert download("文件") == rows
    assert any(req.get("displayOnly") and not req["query"] for req in ui.calls("catalog"))
    # A repeated cursor must produce an error instead of a partial CSV.
    ui.mount("LibraryView", props, dict(rpc, catalog=dict(items=files, next="stale")))
    show()
    dialog.get_by_role("button", name="下载 CSV").click()
    expect(dialog.get_by_role("alert")).to_contain_text("清单生成失败")
    dialog.get_by_role("button", name="取消", exact=True).click()

    private = dict(library, roots=["/video/.private-video"])
    ui.mount("LibraryView", dict(props, lib=private), rpc)
    show()
    expect(dialog).to_contain_text("不支持导出")
    expect(dialog.get_by_role("button", name="下载 CSV")).to_have_count(0)
    dialog.get_by_role("button", name="关闭").click()

    work = dict(item, title="长夜", workKey="a/1", fields=[dict(key="missing", value="S01E03")])
    ui.mount("LibraryView", dict(props, files=False), dict(rpc, catalog=dict(items=[work])))
    show()
    rows = download("作品")
    assert rows[1][rows[0].index("缺集")] == "S01E03"
    assert [req["criteria"] for req in ui.calls("catalog") if req.get("displayOnly")] == [
        [dict(key="gaps", value="yes")], []]
