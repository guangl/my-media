"""Exercise subscription controls without contacting providers or changing a downloader."""

from harness import choose
from novels_browser import check_novels
from playwright.sync_api import expect
from subscriptions_settings import check_subscription_settings
from subscriptions_video import check_video_subscriptions


def check_attention(page):
    titles = page.locator(".subGrid .subInfo strong")
    expect(titles).to_have_text(["夜航", "秋日列车"])
    order = page.get_by_role("combobox", name="订阅排序")
    choose(order, "最近更新")
    expect(titles).to_have_text(["秋日列车", "夜航"])
    attention = page.get_by_role("button", name="需要关注 1")
    attention.click()
    expect(attention).to_have_attribute("aria-pressed", "true")
    expect(titles).to_have_text(["秋日列车"])
    expect(page.get_by_role("button", name="补齐全部（1）")).to_have_count(0)
    page.get_by_label("搜索订阅").fill("夜航")
    expect(page.get_by_text("没有符合条件的订阅")).to_be_visible()
    page.get_by_role("button", name="清除筛选").click()
    expect(order).to_have_value("最近更新")
    expect(titles).to_have_text(["秋日列车", "夜航"])
    expect(attention).to_have_attribute("aria-pressed", "false")
    choose(order, "默认排序")
    expect(titles).to_have_text(["夜航", "秋日列车"])
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")


def check_download_filters(page, state, upgrade, history):
    timeout = dict(upgrade, tag="result-timeout", movieId="movie-2", title="归途",
                   state="下载超时", failed=True, monthly=False, downloader="qBittorrent")
    state.update(upgrades=[history, timeout, upgrade],
                 qualityScan=dict(month="2026-01", total=8, checked=5, pending=1, failed=3, upgraded=1,
                                  recheckTotal=6, recheckRemaining=4, recheckPending=1))
    page.get_by_role("button", name="刷新状态").click()
    expect(page.get_by_text("历史复查已结算 2 / 6 · 待检查 3 · 待升级 1")).to_be_visible()
    reasons = page.get_by_role("group", name="失败原因")
    reasons.get_by_role("button", name="全部原因 2").wait_for()
    reasons.get_by_role("button", name="版权限制 1").click()
    titles = page.locator(".downloadRow strong")
    expect(titles).to_have_text(["暮色"])
    reasons.get_by_role("button", name="下载超时 1").click()
    expect(titles).to_have_text(["归途"])
    reasons.get_by_role("button", name="全部原因 2").click()
    choose(page.get_by_role("combobox", name="任务类型"), "upgrades")
    choose(page.get_by_role("combobox", name="任务来源"), "月检")
    expect(titles).to_have_text(["暮色"])
    choose(page.get_by_role("combobox", name="下载器", exact=True), "qBittorrent")
    expect(page.get_by_text("没有符合条件的下载任务")).to_be_visible()
    page.get_by_role("button", name="清除筛选").click()
    expect(titles).to_have_count(5)
    search = page.get_by_label("搜索下载任务")
    search.fill("版权方")
    expect(titles).to_have_text(["暮色"])
    search.press("Escape")
    page.get_by_role("button", name="历史失败 2").click()
    viewport = page.viewport_size
    page.set_viewport_size(dict(width=390, height=850))
    reason = page.get_by_role("combobox", name="失败原因")
    choose(reason, "下载超时")
    expect(titles).to_have_text(["归途"])
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    choose(reason, "")
    expect(titles).to_have_count(2)
    page.set_viewport_size(viewport)
    page.get_by_role("button", name="全部 5", exact=True).click()
    expect(titles).to_have_count(5)
    page.get_by_role("button", name="月检失败 3 项，查看说明").click()
    page.get_by_role("button", name="查看月检失败记录").click()
    expect(page.get_by_role("combobox", name="任务来源")).to_have_value("月检")
    expect(titles).to_have_text(["暮色"])
    choose(page.get_by_role("combobox", name="任务来源"), "")
    # Settling the current month must not remove retained failure records.
    state.update(live=True, preview=False)
    for checked, pending, label in [(5, 1, "检查中"), (8, 1, "等待升级完成"), (8, 0, "本月检查完成")]:
        state["qualityScan"].update(checked=checked, pending=pending)
        page.get_by_role("button", name="刷新状态").click()
        expect(page.locator(".scanStatus")).to_have_text(label)
        expect(titles).to_have_count(2)
    state.update(live=False, preview=True)
    del state["qualityScan"]


def check_history(page, state):
    # Use the browser's local time so the inclusive/exclusive boundaries also work in UTC CI.
    start = page.evaluate("new Date('2026-01-02T10:00:00').getTime() / 1000")
    state["events"] = [dict(at=start + i * 60, text=f"列车 · 检查第 {i} 集")
                       for i in range(22, 0, -1)] + [dict(at=start + 60, text="其他作品")]
    page.reload()
    page.get_by_text("列车 · 检查第 22 集").wait_for()
    page.get_by_role("button", name="暂停刷新").click()
    state["events"] = [dict(at=start, text="新一轮检查完成")]
    page.get_by_label("搜索运行记录").fill("列车")
    page.get_by_label("起始时间").fill("2026-01-02T10:01")
    end = page.get_by_label("结束时间（不含）")
    end.fill("2026-01-02T10:01")
    export = page.get_by_role("button", name="导出筛选结果")
    expect(export).to_be_disabled()
    end.fill("2026-01-02T10:22")
    pager = page.get_by_role("group", name="运行记录分页")
    pager.get_by_role("button", name="下一页").click()
    expect(page.get_by_text("列车 · 检查第 1 集", exact=True)).to_be_visible()
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    with page.expect_download() as result:
        export.click()
    download = result.value
    assert download.suggested_filename == "片屿-订阅运行记录.txt"
    report = download.path().read_text(encoding="utf-8-sig")
    download.delete()
    assert report.count("列车 · 检查第") == 21
    assert "第 1 集" in report and "第 21 集" in report and "第 22 集" not in report
    assert "其他作品" not in report and "新一轮检查完成" not in report
    page.get_by_role("button", name="清除筛选").click()
    expect(page.get_by_text("列车 · 检查第 22 集")).to_be_visible()
    page.get_by_label("搜索运行记录").fill("尚未发生的事件")
    expect(page.get_by_text("未找到符合条件的运行记录")).to_be_visible()
    expect(export).to_be_disabled()
    page.get_by_role("button", name="清除筛选").click()
    page.route("**/api/subscriptions/state",
               lambda route: route.fulfill(status=503, json={"detail": "临时离线"}), times=1)
    page.get_by_role("button", name="恢复刷新").click()
    expect(page.get_by_role("alert")).to_contain_text("当前显示上次读取的记录")
    expect(page.get_by_text("列车 · 检查第 22 集")).to_be_visible()
    with page.expect_response("**/api/subscriptions/state"):
        page.get_by_role("button", name="重新连接").click()
    expect(page.get_by_text("新一轮检查完成")).to_be_visible()
    expect(pager).to_have_count(0)


def check_subscriptions(page, address):
    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    def item(key, title, kind, category):
        return dict(id=key, title=title, image="", bgm=42, kind=kind, typeName=category,
                    enabled=True, status="订阅中", updated=0, progress="1 / 4", day=1)

    movie = item("film", "夜航", "movie", "电影")
    anime = item("series", "秋日列车", "anime", "番剧")
    movie.update(updated=2)
    anime.update(updated=1)
    shows = {row["id"]: row for row in [movie, anime]}
    jobs = dict(first=dict(tag="episode", key="series", title="秋日列车 第一集", at=1,
                           progress=0.5, speed=2097152, state="downloading", downloader="迅雷"))
    state = dict(items=list(shows.values()), shows=shows, jobs=jobs, events=[],
                 live=False, preview=True, kinds=["anime", "movie"], interval=60)
    day = page.evaluate("new Date(Date.now() + 8 * 3600000).getUTCDay() || 7")
    poster = "https://lain.bgm.tv/missing-poster.jpg"
    cover = "https://r2.anibt.net/fixture-cover.jpg"
    current = dict(anime, day=day, airTime="20:00", episode=2, poster=poster, image=cover)
    upcoming = dict(anime, day=day, bgm=43, title="候鸟", airTime="21:00", image=poster, total=8)
    tomorrow = dict(anime, day=day % 7 + 1, bgm=44, title="静海")
    writes = []

    def fixture(route):
        action = route.request.url.rsplit("/", 1)[-1]
        payload = route.request.post_data_json
        if action == "state":
            route.fulfill(json=state)
        elif action == "quality" and payload["op"] == "status":
            route.fulfill(json={"current": {"height": 1080, "codec": "HEVC", "subtitles": "zho"},
                                 "restore": "saved-1", "mapped": True, "reason": "已升级"})
        elif action == "discover":
            route.fulfill(json=[upcoming] if payload["q"] else [upcoming, current, tomorrow])
        else:
            writes.append((action, payload))
            if action in ("stop", "startTask", "retry"):
                jobs["first"]["state"] = {
                    "stop": "stoppedDL", "startTask": "异常", "retry": "downloading"
                }[action]
            route.fulfill(content_type="application/json", body="{}")

    pattern = "**/api/subscriptions/*"
    page.route(pattern, fixture)
    page.route(poster, lambda route: route.fulfill(status=404))
    page.route(cover, lambda route: route.fulfill(
        content_type="image/svg+xml",
        body='<svg xmlns="http://www.w3.org/2000/svg" width="2" height="3"/>'))
    page.goto(address + "/subscriptions")
    order = page.get_by_role("combobox", name="订阅排序")
    titles = page.locator(".subRow strong")
    if page.viewport_size["width"] <= 760:
        assert order.bounding_box()["width"] == page.get_by_label("搜索订阅", exact=True).bounding_box()["width"]
    choose(order, "作品名称")
    expect(titles).to_have_text(["秋日列车", "夜航"])
    choose(order, "最近更新")
    expect(titles).to_have_text(["夜航", "秋日列车"])
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    page.get_by_text("夜航", exact=True).click()
    button("暂停订阅").wait_for()
    page.keyboard.press("Escape")
    page.get_by_role("dialog").wait_for(state="hidden")
    button("批量管理").click()
    for count in [1, 0]:
        page.get_by_text("夜航", exact=True).click()
        page.get_by_role("checkbox", name=f"已选择 {count} 项").wait_for()
    page.get_by_role("checkbox").check()
    page.get_by_role("checkbox").uncheck()
    button("取消").click()
    page.get_by_role("checkbox").wait_for(state="hidden")
    button("批量管理").click()
    page.get_by_role("checkbox", name="已选择 0 项").check()
    page.get_by_text("已选择 2 项").wait_for()
    choose(order, "作品名称")
    expect(titles).to_have_text(["秋日列车", "夜航"])
    choose(page.get_by_role("combobox", name="媒体类型"), "番剧")
    page.get_by_text("已选择 1 项").wait_for()
    button("暂停").click()
    page.get_by_role("checkbox").wait_for(state="hidden")
    assert writes == [("toggle", dict(keys=["series"], enabled=False))], writes

    button("添加订阅").click()
    expect(button("番剧")).to_have_attribute("aria-pressed", "true")
    tile = button("取消订阅 秋日列车")
    assert tile.get_attribute("aria-pressed") == "true"
    calendar = page.locator(".airCalendar")
    expect(calendar).to_have_css("border-top-width", "0px")
    assert calendar.locator("form").bounding_box()["x"] == calendar.locator(".subDays").bounding_box()["x"]
    today = page.locator(".airGrid").first
    assert today.locator(".calendarTile strong").all_text_contents() == ["秋日列车", "候鸟"]
    assert today.locator(".airSticker").all_text_contents() == ["20:00", "21:00"]
    expect(page.locator(".airGrid")).to_have_count(1)
    expect(button("订阅 静海")).to_have_count(0)
    expect(tile.locator(".airStatus")).to_have_text("已订阅")
    expect(tile.locator("img")).to_have_attribute("src", cover)
    expect(tile.locator("img")).to_have_js_property("naturalWidth", 2)
    days = page.locator(".subDays button")
    days.nth(1).click()
    button("订阅 静海").wait_for()
    expect(tile).to_have_count(0)
    page.get_by_text("播出时间待公布", exact=True).wait_for()
    days.nth(2).click()
    page.get_by_text("当天暂无放送安排").wait_for()
    days.first.click()
    with page.expect_response("**/api/subscriptions/delete"):
        tile.click()
    assert writes[-1] == ("delete", {"key": "series"}), writes
    page.locator("label").filter(has_text="海报墙").click()
    page.get_by_text("季度新番", exact=True).wait_for()
    # The narrow layout only exposes the season picker.
    season = page.get_by_role("combobox", name="选择季度")
    choose(season, "2")
    assert "下一季" in season.input_value()
    page.get_by_label("作品名称").fill("候鸟")
    button("搜索").click()
    page.get_by_text("搜索结果", exact=True).wait_for()
    with page.expect_response("**/api/subscriptions/save"):
        button("订阅 候鸟").click()
    assert writes[-1] == ("save", {"show": upcoming}), writes
    button("返回日历").click()
    page.get_by_text("季度新番", exact=True).wait_for()
    button("电影").click()
    expect(page.get_by_label("作品名称")).to_have_value("")
    expect(page.locator(".subDays")).to_have_count(0)
    button("番剧").click()
    expect(tile).to_be_visible()
    assert not button("AV 番号").count()
    page.unroute(poster)
    page.unroute(cover)
    button("返回订阅").click()
    expect(button("添加订阅")).to_be_visible()
    expect(button("下载任务")).to_have_count(0)
    expect(button("运行记录")).to_have_count(0)
    page.get_by_role("link", name="任务", exact=True).click()
    button("运行记录").click()
    page.get_by_text("暂无订阅运行记录").wait_for()
    movie.update(hint="尚未找到符合条件的资源。")
    upgrade = dict(tag="upgrade-1", movieId="movie-1", title="暮色", state="待核验",
                   at=2, progress=1, downloader="qBittorrent", version=dict(title="BDRemux"))
    state.update(events=[dict(at=1, text="本地检查完成")], downloader=dict(connected=True),
                 upgrades=[upgrade])
    page.goto(address + "/tasks?page=downloads")
    expect(button("下载任务")).to_have_attribute("aria-pressed", "true")
    expect(button("下载种子")).to_have_count(0)
    expect(button("暂停")).to_be_disabled()
    expect(button("检查资源")).to_be_disabled()
    expect(page.get_by_text("50.0% · 2.00 MiB/s")).to_be_visible()
    expect(page.get_by_text("100.0%", exact=True)).to_be_visible()
    viewport = page.viewport_size
    for width in (1280, 390):
        page.set_viewport_size(dict(width=width, height=850))
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        bars = page.locator(".downloadProgress").evaluate_all(
            "els => els.map(el => { const { x, width } = el.getBoundingClientRect(); return [x, width] })"
        )
        assert len(bars) == 2 and bars[0] == bars[1] and bars[0][1] > 0, bars
    jobs["first"]["movieId"] = "episode-1"
    page.reload()
    button("版本与恢复").click()
    dialog = page.get_by_role("dialog")
    expect(dialog).to_contain_text("已核对跨剪辑对白")
    expect(dialog).to_contain_text("内封字幕 · 中文")
    button("恢复上一版").click()
    button("取消").click()
    assert not any(action == "quality" for action, _ in writes)
    button("恢复上一版").click()
    button("确认恢复").click()
    expect(dialog).to_contain_text("已恢复上一版")
    assert writes.pop() == ("quality", dict(op="restore", itemId="episode-1", tag="saved-1"))
    page.keyboard.press("Escape")
    expect(dialog).to_have_count(0)
    del jobs["first"]["movieId"]
    page.set_viewport_size(dict(width=1440, height=850))
    history = dict(upgrade, tag="result-old", state="下载失败，保留原版", at=1, failed=True,
                   monthly=True, downloader="迅雷", transferDetail="迅雷 · 根据版权方要求，无法帮您下载")
    state.update(upgrades=[history, upgrade])
    button("刷新状态").click()
    source = page.get_by_role("combobox", name="任务来源")
    engine = page.get_by_role("combobox", name="下载器", exact=True)
    choose(engine, "迅雷")
    expect(button("全部 2")).to_be_visible()
    choose(source, "画质升级")
    expect(button("全部 1")).to_be_visible()
    choose(source, "月检")
    button("版权限制 1").click()
    expect(page.locator(".downloadRow")).to_have_count(1)
    expect(button("版权限制 1")).to_have_attribute("aria-pressed", "true")
    choose(engine, "qBittorrent")
    expect(button("版权限制 0")).to_be_visible()
    expect(page.get_by_text("没有符合条件的下载任务")).to_be_visible()
    button("清除筛选").click()
    expect(button("全部 4")).to_have_attribute("aria-pressed", "true")
    button("历史失败 1").click()
    expect(button("异常 0")).to_be_visible()
    expect(page.get_by_text("历史 · 下载失败", exact=True)).to_be_visible()
    expect(page.get_by_text("当前待核验 · 保留原版 · 迅雷 · 根据版权方要求，无法帮您下载 · BDRemux")).to_be_visible()
    check_download_filters(page, state, upgrade, history)
    extra = [dict(history, tag=f"result-extra-{i}", movieId=f"extra-{i}",
                  title=f"月色 {i}", state="下载超时", transferDetail="") for i in range(21)]
    state.update(upgrades=[history, upgrade, *extra])
    button("刷新状态").click()
    expect(button("下载超时 21")).to_be_visible()
    button("下一页").click()
    expect(page.locator(".downloadRow")).to_have_count(2)
    button("下载超时 21").click()
    expect(page.locator(".downloadRow")).to_have_count(20)
    state.update(upgrades=[upgrade])
    button("刷新状态").click()
    expect(button("历史失败 0")).to_be_visible()
    expect(button("下载超时 0")).to_have_attribute("aria-pressed", "true")
    button("进行中 2").click()
    status = page.get_by_role("combobox", name="具体状态")
    choose(status, "待核验")
    expect(page.locator(".downloadRow")).to_have_count(1)
    expect(page.get_by_text("暮色", exact=True)).to_be_visible()
    button("未提交 1").click()
    expect(status).to_have_value("全部状态")
    expect(page.get_by_text("尚未找到符合条件的资源。")).to_be_visible()
    expect(button("暂停")).to_have_count(0)
    page.set_viewport_size(dict(width=390, height=850))
    page.get_by_role("combobox", name="任务分组").click()
    page.get_by_role("option", name="全部 3", exact=True).click()
    choose(status, "下载中")
    expect(page.locator(".downloadRow")).to_have_count(1)
    choose(status, "")
    choose(source, "订阅下载")
    choose(engine, "迅雷")
    expect(page.locator(".downloadRow")).to_have_count(1)
    expect(page.get_by_text("秋日列车", exact=True)).to_be_visible()
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    button("清除筛选").click()
    page.set_viewport_size(viewport)
    search = page.get_by_label("搜索下载任务")
    search.fill("秋日")
    expect(button("检查资源")).to_have_count(0)
    search.press("Escape")
    state.update(live=True, preview=False)
    button("刷新状态").click()
    expect(button("检查资源")).to_be_enabled()
    for label, command, payload in [
        ("检查资源", "refresh", {"key": "film"}),
        ("暂停", "stop", {"tag": "episode"}),
        ("继续", "startTask", {"tag": "episode"}),
        ("重试", "retry", {"tag": "episode"}),
    ]:
        with page.expect_response("**/api/subscriptions/state"):
            button(label).click()
        assert writes[-1] == (command, payload), writes
    button("运行记录").click()
    page.get_by_text("本地检查完成", exact=False).wait_for()
    assert len(writes) == 7
    state.update(live=False, preview=True, events=[
        dict(at=3, text="秋日列车之旅 · 新资源发布"),
        dict(at=2, text="秋日列车 · 待核验第 2 集"),
        dict(at=1, text="本地检查完成"),
    ])
    anime.update(status="待补齐", hint="缺少第 2 集", updated=1767225600)
    page.goto(address + "/subscriptions")
    page.get_by_text("秋日列车", exact=True).click()
    dialog = page.get_by_role("dialog")
    dialog.get_by_text("同名运行记录").click()
    expect(dialog.get_by_text("待核验第 2 集")).to_be_visible()
    expect(dialog.get_by_text("新资源发布")).to_have_count(0)
    button("取消订阅").click()
    expect(dialog.get_by_text("同名运行记录")).to_have_count(0)
    button("保留订阅").click()
    expect(dialog.get_by_text("同名运行记录")).to_be_visible()
    expect(button("立即补齐")).to_be_disabled()
    state.update(live=True, preview=False)
    page.reload()
    check_attention(page)
    page.get_by_text("秋日列车", exact=True).click()
    page.get_by_text("缺少第 2 集", exact=True).wait_for()
    button("立即补齐").click()
    page.get_by_text("已提交 1 部作品的补齐任务", exact=False).wait_for()
    assert writes[-1] == ("backfill", {"key": "series"})
    with page.expect_response("**/api/subscriptions/backfill"):
        button("补齐全部（1）").click()
    assert writes[-1] == ("backfill", {"all": True})
    page.get_by_role("link", name="查看运行记录").click()
    expect(button("运行记录")).to_have_attribute("aria-pressed", "true")
    page.get_by_text("本地检查完成", exact=False).wait_for()
    check_history(page, state)
    page.unroute(pattern, fixture)
    check_video_subscriptions(page, address)
    check_subscription_settings(page, address)
    check_novels(page, address)
