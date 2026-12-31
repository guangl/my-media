"""Read-only version comparisons from the catalog file tab."""

from playwright.sync_api import expect

from .fixtures import item, library
from .harness import Scenario


def compare_versions(ui: Scenario):
    page = ui.page
    path = "/manage/versions/a"
    original = dict(item, path="原版/星河.mkv", season="", locked=[], playable=True)
    props = dict(lib=library, item=original, selection=[original], opened=True)
    ui.mount("CatalogDialog", props)
    page.get_by_role("tab", name="文件").click()
    with page.expect_request("**/manage/versions/a?*") as request:
        ui.click("同一剪辑版本对比")
    assert request.value.method == "GET" and "item=a&device=Mac" in request.value.url
    ui.check("无法读取版本")
    info = dict(width=3840, height=2160, video="hevc", hdr="yes", audio=["aac", "ac3"])
    high = dict(original, info=info, eligible=True, bytes=4 * 2**30, mbps=28)
    low = dict(high, id="b", path="常用/星河.mkv", info=dict(info, width=1920, height=1080), mbps=8)
    other = dict(original, id="c", path="备用/" + "long" * 16 + ".mkv", info=None, eligible=True)
    ui.responses[path] = dict(versions=[low, high, other], preferred="b", recommended="b")
    ui.click("重试")
    table = page.get_by_role("table", name="版本参数对比")
    expect(table).to_contain_text("设备首选 · 推荐")
    expect(table).to_contain_text("3840 × 2160")
    expect(table).to_contain_text("1920 × 1080")
    expect(table).to_contain_text("AAC / AC3")
    ui.select("版本 A", other["path"])
    expect(table).to_contain_text("未知")
    ui.select("版本 B", original["path"])
    page.get_by_role("switch", name="只看差异").click()
    expect(table).to_contain_text("已知参数没有差异")
    ui.responses[path] = dict(versions=[dict(high, eligible=False), low, other], preferred="a", recommended="b")
    with page.expect_request("**/manage/versions/a?*") as request:
        ui.select("可用带宽", "10 Mbps")
    assert "maxMbps=10" in request.value.url
    expect(table).to_contain_text("超出条件或参数不足")
    expect(table).not_to_contain_text("未知")
    expect(table.get_by_role("columnheader").nth(1)).to_contain_text(other["path"])
    expect(table.get_by_role("columnheader").nth(2)).to_contain_text(original["path"])
    viewport = page.viewport_size
    try:
        page.set_viewport_size(dict(width=320, height=740))
        page.get_by_role("switch", name="只看差异").click()
        expect(table).to_contain_text("未知")
        for element in (table, page.locator(".versionComparison")):
            assert element.evaluate("""el => el.scrollWidth <= el.clientWidth + 1
                && el.getBoundingClientRect().right <= innerWidth + 1""")
    finally:
        page.set_viewport_size(viewport)
    ui.responses[path] = dict(versions=[dict(high, eligible=False), dict(low, eligible=False)], recommended=None)
    ui.select("播放设备", "iPhone")
    ui.check("没有符合当前条件的版本")
    expect(page.get_by_role("combobox", name="版本 A")).to_have_count(0)
    ui.responses[path] = dict(versions=[high])
    ui.select("最高分辨率", "720p")
    ui.check("同一剪辑下暂无其他版本")
    expect(table).to_have_count(0)
    assert not ui.posts
