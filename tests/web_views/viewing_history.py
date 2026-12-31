"""Watch history, including server paging and explicit confirmation before hiding."""

from playwright.sync_api import expect

from .harness import Scenario


def history(ui: Scenario):
    page = ui.page
    entry = dict(
        itemId="video-a",
        session="session-a",
        title="海边的月亮",
        startedUnix=1720458000,
        duration=800,
        position=100.125,
        elapsed=60,
        speed=1.5,
        device="客厅",
        watched=False,
    )
    other = dict(entry, session="session-b", startedUnix=1720371600, device="", watched=True, speed=1)
    first = dict(count=2, elapsed=160, next="session-a", records=[entry])
    last = dict(count=2, elapsed=160, next="", records=[entry, other])
    empty = dict(count=0, elapsed=0, next="", records=[])

    def show(*replies):
        ui.mount(
            "Viewing",
            {"page": "history"},
            rpc={"getStatus": {"initialized": True}, "watchState": {"$queue": list(replies)}},
        )

    show(None, first, None, last, None, last, dict(affected=2), empty)
    ui.check("无法更新观看记录")
    ui.click("刷新")
    ui.check("播放 2 次", "累计观看 02:40", "1.5 倍速")
    boxes = page.locator(".historyEntry").get_by_role("checkbox")
    boxes.first.check()
    ui.click("加载更多")
    ui.click("加载失败，点击重试")
    ui.check("未知设备", "已看完")
    expect(boxes).to_have_count(2)
    expect(boxes.first).to_be_checked()
    assert [r["after"] for r in ui.calls("watchState")] == ["", "", "session-a", "session-a"]
    boxes.first.uncheck()
    ui.click("全选已加载")
    ui.click("隐藏所选（2）")
    ui.check("播放进度和已看状态不受影响")
    page.keyboard.press("Escape")
    expect(page.get_by_role("dialog")).not_to_be_visible()
    assert all(r["action"] == "history" for r in ui.calls("watchState"))
    ui.click("隐藏所选（2）")
    ui.click("确认隐藏")
    ui.check("请刷新后核对记录")
    ui.click("取消")
    ui.click("刷新")
    ui.click("隐藏所选（2）")
    ui.click("确认隐藏")
    ui.check("已隐藏 2 条观看记录", "所选日期内没有观看记录")
    assert ui.calls("watchState")[-2] == dict(action="remove", sessions=["session-a", "session-b"])
    assert ui.calls("watchState")[-1]["after"] == ""
    expect(boxes).to_have_count(0)
    ui.click("关闭")
    expect(page.get_by_text("已隐藏 2 条观看记录。")).to_have_count(0)

    show(last, dict(affected=1))
    ui.click("添加书签")
    expect(page.get_by_label("开始时间")).to_have_value("100.125")
    ui.click("保存书签")
    ui.check("已添加书签")
    saved = ui.calls("watchState")[-1]
    assert saved["action"] == "saveBookmark"
    assert saved["bookmark"]["start"] == entry["position"] and saved["bookmark"]["itemId"] == entry["itemId"]

    show(last)
    ui.click("全选已加载")
    ui.click("近 7 天")
    ui.check("全选已加载")
    expect(boxes.first).not_to_be_checked()
    ui.click("自定义")
    page.get_by_label("开始日期").fill("2024-03-10")
    page.get_by_label("结束日期（含）").fill("2024-03-09")
    ui.check("请选择有效日期")
    count = len(ui.calls("watchState"))
    page.get_by_label("结束日期（含）").fill("2024-03-10")
    ui.check("累计观看 02:40")
    assert len(ui.calls("watchState")) == count + 1
    assert ui.calls("watchState")[-1] == dict(
        action="history",
        after="",
        historyFrom=page.evaluate("new Date(2024, 2, 10).getTime() / 1000"),
        historyUntil=page.evaluate("new Date(2024, 2, 11).getTime() / 1000"),
    )

    many = [dict(entry, session=str(i), itemId="", duration=0, title="") for i in range(101)]
    show(
        dict(first, count=101, records=many[:50], next="49"),
        dict(first, count=101, records=many[50:100], next="99"),
        dict(first, count=101, records=many[100:], next=""),
        last,
    )
    ui.click("加载更多")
    ui.click("加载更多")
    ui.click("选择前 100 条")
    ui.check("每次最多选择 100 条记录")
    expect(boxes.last).to_be_disabled()
    ui.click("刷新")
    ui.check("观看记录已变更")
    expect(page.get_by_role("button", name="隐藏所选（100）")).to_be_disabled()
    ui.click("清空选择")
    ui.check("全选已加载")
