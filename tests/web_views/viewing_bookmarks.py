"""Web bookmarks use a paged read and versioned, replayable changes."""

from uuid import UUID

from playwright.sync_api import expect

from .fixtures import item
from .harness import Scenario


def bookmarks(ui: Scenario):
    page = ui.page
    video = dict(
        item,
        title="星河",
        series="星河",
        libraryId="library",
        libraryKind="movie",
        libraryName="电影",
        season="",
        playable=True,
        measuredSeconds=600,
    )
    point = dict(
        id="point",
        itemId=video["id"],
        title=video["title"],
        start=65.25,
        end=0,
        name="钟声",
        note="片头",
        revision=2,
    )
    clip = dict(point, id="clip", name="", start=80, end=82.5, note="海岸")
    one = dict(bookmarks=[point], next="")
    empty = dict(bookmarks=[], next="")
    changed = dict(affected=1)
    conflict = {"$error": "failed_precondition"}

    def show(*replies):
        ui.mount(
            "Viewing",
            dict(page="bookmarks"),
            rpc=dict(
                getStatus=dict(initialized=True),
                watchState={"$queue": list(replies)},
                catalog=dict(items=[video], next=""),
            ),
        )

    def changes():
        return [call for call in ui.calls("watchState") if call["action"] != "bookmarks"]

    show(None, dict(one, next="point"), None, dict(bookmarks=[clip], next=""), empty)
    ui.check("书签读取失败")
    ui.click("重新读取")
    ui.check("仅筛选已加载的 1 条")
    page.get_by_label("搜索书签").fill("海岸")
    ui.check("已加载的书签中没有匹配项")
    ui.click("加载更多书签")
    ui.click("加载失败，点击重试")
    ui.check("匹配 1 条", "01:20 – 01:22.500")
    assert [call["after"] for call in ui.calls("watchState")] == ["", "", "point", "point"]
    page.get_by_role("button", name="清空搜索内容").click()
    ui.click("时间点")
    ui.check("钟声")
    expect(page.get_by_text("海岸", exact=True)).to_have_count(0)
    ui.click("片段")
    ui.check("海岸")
    expect(page.get_by_text("钟声", exact=True)).to_have_count(0)
    ui.click("刷新")
    ui.check("还没有书签")

    # A lost response must not create a second bookmark when saving again.
    show(empty, None, dict(affected=0), one)
    ui.click("添加书签")
    page.get_by_label("搜索本地视频").fill("星河")
    page.get_by_role("button", name="选择 星河").click()
    start = page.get_by_label("开始时间")
    end = page.get_by_label("结束时间")
    name = page.get_by_label("书签名称")
    note = page.get_by_label("备注")
    save = page.get_by_role("button", name="保存书签", exact=True)
    expect(start).to_be_focused()
    start.fill("01:05.25")
    end.fill("65")
    ui.check("结束时间须晚于开始时间")
    expect(save).to_be_disabled()
    end.fill("")
    name.fill("钟声")
    note.fill("片头")
    save.click()
    ui.check("无法连接服务，请重试")
    expect(name).to_have_value("钟声")
    save.click()
    ui.check("已保存书签", "钟声")
    first, replay = changes()
    assert first == replay and first["action"] == "saveBookmark"
    bookmark = first["bookmark"]
    assert UUID(bookmark["id"]).version == 4
    assert bookmark == dict(point, id=bookmark["id"], revision=0)

    show(one, changed, dict(bookmarks=[clip], next=""))
    ui.click("编辑")
    expect(start).to_be_focused()
    expect(start).to_have_value("65.25")
    start.fill("80")
    end.fill("1:22.5")
    name.fill("")
    note.fill("海岸")
    save.click()
    ui.check("已保存书签", "海岸")
    assert changes() == [dict(action="saveBookmark", bookmark=dict(clip, id=point["id"]))]

    # Refreshing a stale revision must keep the draft and require a separate save as a copy.
    updated = dict(one, bookmarks=[dict(point, note="远端备注", revision=3)])
    show(one, conflict, updated, changed, updated)
    ui.click("编辑")
    # The dialog moves focus to the start time after mounting.
    expect(start).to_be_focused()
    note.fill("本地备注")
    expect(start).to_have_value("65.25")
    expect(note).to_have_value("本地备注")
    save.click()
    ui.check("已保留本次编辑", "远端备注")
    expect(note).to_have_value("本地备注")
    ui.click("另存为新书签")
    ui.check("已保存书签")
    original, copy = [request["bookmark"] for request in changes()]
    assert original == dict(point, note="本地备注")
    assert copy == dict(original, id=copy["id"], revision=0)
    assert copy["id"] != point["id"]

    show(one, conflict, updated, changed, empty)
    ui.click("删除")
    ui.click("取消")
    assert not changes()
    ui.click("删除")
    ui.click("确认删除")
    ui.check("核对最新内容后再删除", "远端备注")
    expect(page.get_by_role("button", name="确认删除")).to_be_disabled()
    ui.click("取消")
    ui.click("删除")
    ui.click("确认删除")
    ui.check("已删除书签", "还没有书签")
    assert changes() == [
        dict(action="deleteBookmark", bookmark=mark) for mark in [point, updated["bookmarks"][0]]
    ]
