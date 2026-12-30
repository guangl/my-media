"""Drive the subscription settings page without a remote service or an RSS account."""

import json

from playwright.sync_api import expect


def check_subscription_settings(page, address):
    state = dict(items=[], shows={}, jobs={}, events=[], kinds=["anime", "movie", "series", "av"],
                 preview=True, live=False, interval=60, avSource="multi")
    writes = []
    panel = page.locator("#subscriptions")

    def button(name):
        return panel.get_by_role("button", name=name, exact=True)

    def fixture(route):
        action = route.request.url.rsplit("/", 1)[-1]
        payload = route.request.post_data_json
        if action == "state":
            return route.fulfill(json=state)
        writes.append((action, payload))
        if action == "interval" and "avSource" in payload:
            state.update(avSource=payload["avSource"])
        elif action == "interval":
            if len(writes) == 1:
                return route.fulfill(status=409, json={"detail": "保存间隔失败，请重试"})
            state.update(interval=payload["minutes"], preview=False, anibt={"connected": False})
        elif action in ("pause", "start"):
            state["live"] = action == "start"
        elif action == "import":
            state["shows"] = {str(i): row for i, row in enumerate(payload["rows"])}
            state["items"] = payload["rows"]
        elif action == "anibt":
            if payload.get("disconnect"):
                state["anibt"] = {"connected": False}
            elif not state["anibt"]["connected"]:
                state["anibt"] = {"connected": True}
            else:
                state["anibt"] = dict(connected=True, at=1, matched=3, added=1,
                                      skipped=0 if "link" in payload else 2)
                if "link" not in payload:
                    state["anibt"]["error"] = "测试订阅部分条目不可用"
        route.fulfill(content_type="application/json", body="{}")

    pattern = "**/api/subscriptions/*"
    page.route(pattern, fixture)
    page.route("**/api/subscriptions/state",
               lambda route: route.fulfill(status=503, json={"detail": "测试订阅服务离线"}),
               times=1)
    page.goto(address + "/settings#subscriptions")
    panel.get_by_text("测试订阅服务离线").wait_for()
    button("重新连接").click()
    panel.get_by_text("验收模式下仅模拟匹配。", exact=False).wait_for()
    assert not button("启动调度").count()
    assert not panel.get_by_label("个人 RSS 链接").count()
    minutes = panel.get_by_label("检查间隔（分钟）")
    for value in ("60", "", "0", "1441"):
        minutes.fill(value)
        expect(button("保存")).to_be_disabled()
    minutes.fill("120")
    button("保存").click()
    panel.get_by_text("保存间隔失败，请重试").wait_for()
    button("保存").click()
    panel.get_by_text("每 120 分钟检查一次", exact=False).wait_for()
    expect(button("保存")).to_be_disabled()
    assert writes == [("interval", {"minutes": 120})] * 2

    dialog = page.get_by_role("dialog", name="启动调度")
    button("启动调度").click()
    dialog.get_by_role("button", name="取消").click()
    dialog.wait_for(state="hidden")
    button("启动调度").click()
    dialog.wait_for()
    page.keyboard.press("Escape")
    dialog.wait_for(state="hidden")
    assert len(writes) == 2
    button("启动调度").click()
    dialog.get_by_role("button", name="启动调度").click()
    button("暂停调度").click()
    button("启动调度").wait_for()
    assert writes[-2:] == [("start", {"stopped": True}), ("pause", {})]

    def upload(data):
        with page.expect_file_chooser() as chooser:
            button("导入订阅").click()
        if data is None:
            chooser.value.set_files([])
            return
        chooser.value.set_files({"name": "subscriptions.json", "mimeType": "application/json",
                                 "buffer": json.dumps(data).encode()})

    upload(None)
    assert not panel.get_by_text("无法读取订阅文件", exact=False).count()
    upload({"invalid": True})
    panel.get_by_text("无法读取订阅文件", exact=False).wait_for()
    assert len(writes) == 4
    rows = [
        dict(kind="anime", title="候鸟", enabled=True, bgm=42, day=1),
        dict(kind="av", title="ABC-123", enabled=False, ref="av:ABC-123", bgm=0, day=0),
    ]
    upload(rows)
    panel.get_by_text("导出的文件包含 AV 番号", exact=False).wait_for()
    assert not panel.get_by_text("无法读取订阅文件", exact=False).count()
    assert writes[-1] == ("import", {"rows": rows})
    with page.expect_download() as exported:
        button("导出订阅").click()
    download = exported.value
    assert download.suggested_filename == "subscriptions.json"
    assert json.loads(download.path().read_bytes()) == rows
    download.delete()

    link = panel.get_by_label("个人 RSS 链接")
    assert link.get_attribute("type") == "password"
    assert link.get_attribute("autocomplete") == "off"
    expect(button("连接并同步")).to_be_disabled()
    feed = "https://feed.invalid/test"
    link.fill(" " + feed + " ")
    button("连接并同步").click()
    panel.get_by_text("已连接", exact=True).wait_for()
    expect(link).to_have_value("")
    assert writes[-1] == ("anibt", {"link": feed})
    button("立即同步").click()
    panel.get_by_text("匹配 3 部 · 新增 1 部 · 跳过 2 条", exact=False).wait_for()
    panel.get_by_text("测试订阅部分条目不可用").wait_for()
    assert writes[-1] == ("anibt", {})
    link.fill(feed + "-updated")
    button("更新并同步").click()
    panel.get_by_text("测试订阅部分条目不可用").wait_for(state="hidden")
    assert not panel.get_by_text("跳过 2 条", exact=False).count()
    assert writes[-1] == ("anibt", {"link": feed + "-updated"})
    link.fill("unsent")
    button("断开").click()
    expect(button("连接并同步")).to_be_disabled()
    expect(link).to_have_value("")
    assert writes[-1] == ("anibt", {"disconnect": True})
    assert panel.evaluate("el => el.scrollWidth <= el.clientWidth")
    panel.get_by_role("combobox", name="AV 资源来源").click()
    page.get_by_role("option", name="仅 Torrents.csv").click()
    expect(panel.get_by_role("combobox", name="AV 资源来源")).to_have_value("仅 Torrents.csv")
    assert writes[-1] == ("interval", {"avSource": "torrents-csv"})
    assert state["interval"] == 120
    page.unroute(pattern, fixture)
