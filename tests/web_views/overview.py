import json
from datetime import datetime, timedelta
from urllib.parse import parse_qs, urlsplit

from playwright.sync_api import expect

from .fixtures import cover, item, library
from .harness import Scenario


def server_states(ui: Scenario):
    page = ui.page
    ui.mount("Overview", rpc=dict(getStatus=None))
    ui.check("无法连接服务器")
    ui.mount("Overview", rpc=dict(getStatus=dict(initialized=False)))
    ui.check("设置你的媒体服务器", "开始配置")
    ui.click("重新检测")
    assert all(method == "getStatus" for method, _ in page.evaluate("requests"))
    rpc = dict(getStatus=dict(initialized=True, database="unavailable"), listTasks=None, listLibraries=None)
    ui.mount("Overview", rpc=rpc)
    ui.check("读取媒体库失败", "无法读取任务", "暂时无法读取磁盘容量")
    ui.click("重新检测")
    tasks = [
        dict(id=status, status=status, library="电影", files=0, updated="2026-01-01")
        for status in ("failed", "running", "custom")
    ]
    ui.mount(
        "Overview",
        rpc=dict(rpc, listLibraries=dict(libraries=[]), listTasks=dict(tasks=tasks)),
        http={"/manage/runtime": dict(disk=dict(total=100, free=2))},
    )
    ui.check("添加第一个媒体库", "custom", "当前内存", "未知")
    ui.mount("Libraries", rpc=dict(listLibraries=None))
    ui.check("读取媒体库失败")
    ui.mount("Libraries", rpc=dict(listLibraries=dict(libraries=[])))
    ui.check("创建媒体库", "创建并扫描")
    ui.mount("SettingsPage", rpc=dict(getStatus=None))
    ui.check("重新连接")
    ui.mount("SettingsPage", rpc=dict(getStatus=dict(initialized=False)))
    ui.check("前往媒体库完成首次配置")


def library_artwork(ui: Scenario):
    page = ui.page
    libraries = [
        dict(library, roots=["/media/.private-video"], name="私密"),
        dict(library, id="b", unavailable=[], name="电影", kind="movie"),
        dict(library, id="c", unavailable=[], name="剧集", kind="series"),
    ]
    rpc = dict(
        getStatus=dict(initialized=True, database="busy"),
        listTasks=dict(tasks=[]),
        listLibraries=dict(libraries=libraries),
        catalog=dict(
            items=[
                dict(item, provider="av", thumbnail="/images/excluded.webp"),
                dict(item, path="/media/.private-video/file", thumbnail="/images/private.webp"),
                dict(item, thumbnail="/images/ok.webp"),
            ]
        ),
    )
    ui.mount("Overview", rpc=rpc, http={"/manage/cover/b": cover, "/manage/cover/c": "not an image"})
    ui.check("私密 有目录不可用", "暂无扫描任务", "繁忙")
    shelves = page.locator(".shelfArt")
    shelves.nth(1).locator('img[src^="blob:"]').wait_for()
    shelves.nth(2).locator('img[src="/images/ok.webp"]').wait_for()
    shelves.first.locator('img[src="/images/private.webp"]').wait_for()
    assert shelves.nth(2).locator("img").count() == 3
    assert {v["libraryId"] for v in ui.calls("catalog")} == {library["id"], "c"}


def event_log(ui: Scenario):
    page = ui.page
    ui.mount("EventLog")
    ui.click("运行日志")
    ui.check("无法读取日志")
    ui.click("运行日志")
    entry = dict(id=1, subject="a", created="2026-01-01", category="unknown", level="info", message="running")
    ui.responses["/manage/events"] = dict(days=15, mib=20, events=[entry])
    ui.responses[("POST", "/manage/events")] = 503
    ui.click("运行日志")
    ui.check("unknown · 进行中")
    ui.select("日志类别", "扫描")
    ui.select("日志级别", "信息")
    search = page.get_by_label("按事件或编号搜索")
    search.fill("旧记录")
    search.press("Escape")
    expect(search).to_have_value("")
    expect(search).to_be_focused()
    search.fill(" 进行中 ")
    days = page.get_by_role("spinbutton", name="日志保留天数")
    expect(days).to_have_value("15")
    page.get_by_role("button", name="减少日志保留天数").click()
    expect(days).to_have_value("14")
    page.get_by_role("button", name="增加日志容量上限 (MiB)").click()
    assert not ui.posts
    ui.click("保存并清理超限日志")
    expect(page.get_by_role("alert")).to_have_text("保存失败，请检查保留天数和容量。")
    assert json.loads(ui.posts[-1][1]) == dict(days=14, mib=21)
    ui.click("运行日志")
    page.locator('[aria-label="日志列表"]').wait_for(state="detached")
    ui.click("运行日志")
    ui.check("每 3 秒刷新")
    assert search.input_value() == " 进行中 "
    url = page.get_by_text("导出全部筛选结果").get_attribute("href")
    assert "q=running&category=scan&level=info" in url

    ui.click("暂停刷新")
    ui.check("已暂停刷新")
    ui.responses["/manage/events"] = dict(days=15, mib=20, events=[
        dict(entry, id=i, message=f"快照 {i}") for i in range(200, 100, -1)
    ])
    ui.click("最近 15 分钟")
    ui.check("快照 200", "已暂停刷新")
    export = page.get_by_role("link", name="导出全部筛选结果")
    scope = parse_qs(urlsplit(export.get_attribute("href")).query)
    start, end = [datetime.fromisoformat(scope[key][0].replace("Z", "+00:00")) for key in ("from", "until")]
    assert end - start == timedelta(minutes=15)
    assert scope["q"] == ["running"] and "before" not in scope

    def turn(label, cursor):
        with page.expect_request("**/manage/events?*") as request:
            ui.click(label)
        assert parse_qs(urlsplit(request.value.url).query) == dict(scope, before=[str(cursor)])

    ui.responses["/manage/events"] = dict(days=15, mib=20, events=[])
    turn("更早日志", 101)
    ui.check("第 2 页", "没有更早的日志。")
    expect(page.get_by_role("button", name="更早日志")).to_be_disabled()
    assert parse_qs(urlsplit(export.get_attribute("href")).query) == scope
    ui.responses["/manage/events"] = dict(days=15, mib=20, events=[entry])
    turn("较新日志", 201)
    ui.check("第 1 页", "unknown · 进行中")
    expect(page.get_by_role("button", name="较新日志")).to_be_disabled()
    ui.click("最新日志")
    ui.check("每 3 秒刷新")
    ui.click("暂停刷新")
    ui.click("恢复刷新")
    ui.check("每 3 秒刷新")

    ui.click("自定义时间")
    page.get_by_label("起始时间").fill("2027-01-01T00:00")
    expect(page.get_by_role("button", name="最近 15 分钟")).to_have_attribute("aria-pressed", "false")
    page.get_by_label("结束时间（不含）").fill("2026-12-30T12:00")
    ui.check("结束时间需晚于起始时间。")
    ui.click("重置筛选")
    expect(search).to_have_value("")
    assert not parse_qs(urlsplit(export.get_attribute("href")).query)


def diagnostics(ui: Scenario):
    page = ui.page
    for health, data, label in [
        (500, {}, "诊断未完成"),
        ("bad", {}, "诊断未完成"),
        ("ok", 500, "诊断未完成"),
        ("ok", dict(database="connected", version="a"), "目录检查失败"),
        ("ok", dict(database="connected", version="b", directories=[], services=[]), "尚未添加媒体目录"),
        (
            "ok",
            dict(
                database="connected",
                services=[dict(provider="A", ok=True, ms=2), dict(provider="B", ok=False, ms=3)],
            ),
            "连接成功",
        ),
    ]:
        ui.mount(
            "DiagnosticReport",
            http={
                "/healthz": health,
                "/manage/diagnostics": data,
                "/manage/release": dict(built="a", running="a", state="current", api=99),
            },
        )
        page.locator("summary").click()
        ui.click("生成诊断报告")
        ui.check(label)
    ui.mount("Summary")
    page.locator("summary").click()
    ui.check("暂时无法获取运行统计")
    data = dict(
        runtime=dict(cpuSeconds=1, cacheBytes=0, peakBytes=1, mediaBytes=0),
        latest=[],
        libraries=[dict(id="a", kind="movie", name="电影", duplicates=0, files=1)],
        providers=[],
        upgrades=[],
        alerts=[],
        background={},
        databaseBytes=0,
        release=dict(running="a", state="current", built="a"),
    )
    ui.mount("Summary", dict(showRelease=True), http={"/manage/summary": data})
    page.locator("summary").first.click()
    ui.check("暂无告警", "暂时无法读取磁盘容量", "未匹配资料 0")
    data["alerts"] = [dict(id=9, category="other", created="2026-01-01", message="诊断建议")]
    data["libraries"].extend([
        dict(id="b", kind="anime", name="番剧", duplicates=0, files=2, no_chinese=1, gaps=3),
        dict(id="c", kind="music", name="音乐", duplicates=0, files=4, no_chinese=4),
    ])
    ui.mount("Summary", http={"/manage/summary": data})
    page.locator("summary").first.click()
    ui.check("other · 诊断建议")
    captions = page.get_by_role("link", name="缺中文字幕 1 个文件")
    gaps = page.get_by_role("link", name="缺 3 集")
    for link, review in [(captions, "captions"), (gaps, "gaps")]:
        target = urlsplit(link.get_attribute("href"))
        assert target.path == "/catalog"
        params = parse_qs(target.query)
        if review == "captions":
            assert params.pop("files") in (["1"], ['"1"'])
        assert params == dict(library=["b"], review=[review])
    expect(page.get_by_role("link", name="缺中文字幕 4 个文件")).to_have_count(0)


def playback(ui: Scenario):
    page = ui.page
    ui.mount("Playing")
    ui.check("播放状态不可用")
    stream = dict(
        id="a",
        title="测试",
        episode="2",
        season="1",
        idle=60,
        mode="other",
        buffer=None,
        rate=0,
        bytes=0,
        duration=0,
        position=0,
    )
    base = "/manage/playback"
    ui.mount("Playing", http={base: [stream]})
    ui.check("S1 E2", "未命名设备", "客户端版本未上报", "空闲 60 秒", "缓冲 未上报")
    page.once("dialog", lambda dialog: dialog.dismiss())
    ui.click("终止播放")
    assert not ui.posts
    page.once("dialog", lambda dialog: dialog.accept())
    ui.click("终止播放")
    ui.check("终止操作失败")
    ui.responses[base + "/a/stop"] = 404
    ui.responses[base] = []
    page.once("dialog", lambda dialog: dialog.accept())
    ui.click("终止播放")
    ui.check("暂无播放会话")
    assert len(ui.posts) == 2 and not page.get_by_role("alert").count()
    ui.mount("Playing", http={base: [dict(stream, buffer=15, diagnosis="播放停滞", drops=4)]})
    ui.check("缓冲 15 秒")
    expect(page.get_by_role("status")).to_have_text("播放停滞 · 累计丢帧 4")


def log_history(ui: Scenario):
    page = ui.page
    region = page.get_by_role("region", name="日志列表")
    export = page.get_by_role("link", name="导出全部筛选结果")
    newest = 230
    requests = []

    def respond(route):
        params = parse_qs(urlsplit(route.request.url).query, keep_blank_values=True)
        requests.append(params)
        cursor = int(params["before"][0])
        first = cursor - 1 if cursor else newest
        entries = [
            dict(id=i, subject=f"记录 {i}", created="2026-01-01", category="scan",
                 level="info", message="running")
            for i in range(first, max(0, first - 100), -1)
        ]
        route.fulfill(json=dict(events=entries, days=14, mib=50))

    pattern = "**/manage/events?*"
    page.route(pattern, respond)
    viewport = page.viewport_size
    try:
        page.set_viewport_size(dict(width=360, height=750))
        ui.mount("EventLog")
        ui.click("运行日志")
        ui.check("每 3 秒刷新")
        ui.click("最近 7 天")
        ui.check("截至")
        week = parse_qs(urlsplit(export.get_attribute("href")).query)
        start, end = (datetime.fromisoformat(week[k][0].replace("Z", "+00:00")) for k in ("from", "until"))
        assert end - start == timedelta(days=7)
        ui.click("最近 1 小时")
        ui.click("暂停刷新")
        ui.check("已暂停刷新")
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        assert requests[-1]["before"] == ["0"]
        url = export.get_attribute("href")
        bounds = parse_qs(urlsplit(url).query)
        start, end = (datetime.fromisoformat(bounds[k][0].replace("Z", "+00:00")) for k in ("from", "until"))
        assert end - start == timedelta(hours=1)
        original = region.inner_text()
        newest = 250
        ui.click("恢复刷新")
        expect(region).to_contain_text("记录 250")
        assert original != region.inner_text()
        ui.click("暂停刷新")
        url = export.get_attribute("href")
        first = region.inner_text()
        newest = 270
        ui.click("更早日志")
        ui.check("第 2 页")
        expect(region).to_contain_text("记录 150")
        second = region.inner_text()
        ui.click("更早日志")
        ui.check("第 3 页")
        expect(page.get_by_role("button", name="更早日志")).to_be_disabled()
        for index, contents in [(2, second), (1, first)]:
            ui.click("较新日志")
            ui.check(f"第 {index} 页")
            assert contents == region.inner_text()
            assert export.get_attribute("href") == url
            assert all(requests[-1][key] == value for key, value in parse_qs(urlsplit(url).query).items())
        expect(page.get_by_role("button", name="较新日志")).to_be_disabled()
        ui.click("最新日志")
        expect(region).to_contain_text("记录 270")
        ui.click("更早日志")
        ui.check("第 2 页")
        search = page.get_by_label("按事件或编号搜索")
        search.fill("进行中")
        ui.check("每 3 秒刷新")
        assert requests[-1]["before"] == ["0"] and requests[-1]["q"] == ["running"]
        ui.click("自定义时间")
        page.get_by_label("起始时间").fill("2026-01-01T12:00")
        page.get_by_label("结束时间（不含）").fill("2026-01-01T11:00")
        ui.check("结束时间需晚于起始时间")
        ui.click("重置筛选")
        ui.check("每 3 秒刷新")
        assert all(requests[-1][key] == [""] for key in ("from", "until", "q", "category", "level"))
        expect(search).to_have_value("")
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    finally:
        page.unroute(pattern, respond)
        page.set_viewport_size(viewport)
