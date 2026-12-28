"""Exercise subscription controls without contacting providers or changing a downloader."""

from base64 import b64encode

from harness import choose
from playwright.sync_api import expect
from subscriptions_settings import check_subscription_settings
from subscriptions_video import check_video_subscriptions


def check_subscriptions(page, address):
    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    def menu(name):
        button("更多操作").click()
        page.get_by_role("menuitem", name=name).click()

    def item(key, title, kind, category):
        return dict(id=key, title=title, image="", bgm=42, kind=kind, typeName=category,
                    enabled=True, status="订阅中", updated=0, progress="1 / 4", day=1)

    movie = item("film", "夜航", "movie", "电影")
    anime = item("series", "秋日列车", "anime", "番剧")
    shows = {row["id"]: row for row in [movie, anime]}
    jobs = dict(first=dict(tag="episode", title="秋日列车 第一集", at=1, progress=0.5, state="下载中"))
    state = dict(items=list(shows.values()), shows=shows, jobs=jobs, events=[],
                 live=False, preview=True, kinds=["anime", "movie"], interval=60)
    day = page.evaluate("new Date(Date.now() + 8 * 3600000).getUTCDay() || 7")
    poster = "https://lain.bgm.tv/missing-poster.jpg"
    cover = "https://r2.anibt.net/fixture-cover.jpg"
    current = dict(anime, day=day, airTime="20:00", episode=2, poster=poster, image=cover)
    upcoming = dict(anime, day=day, bgm=43, title="候鸟", airTime="21:00", image=poster, total=8)
    tomorrow = dict(anime, day=day % 7 + 1, bgm=44, title="静海")
    writes = []
    sample = b"local test payload"

    def fixture(route):
        action = route.request.url.rsplit("/", 1)[-1]
        payload = route.request.post_data_json
        if action == "state":
            route.fulfill(json=state)
        elif action == "discover":
            route.fulfill(json=[upcoming] if payload["q"] else [upcoming, current, tomorrow])
        else:
            writes.append((action, payload))
            if action == "torrent":
                if payload["source"] == "missing":
                    return route.fulfill(status=404, json={"detail": "测试发布不存在"})
                return route.fulfill(json=dict(name="sample.torrent", content=b64encode(sample).decode()))
            route.fulfill(json={})

    pattern = "**/api/subscriptions/*"
    page.route(pattern, fixture)
    page.route(poster, lambda route: route.fulfill(status=404))
    page.route(cover, lambda route: route.fulfill(
        content_type="image/svg+xml",
        body='<svg xmlns="http://www.w3.org/2000/svg" width="2" height="3"/>'))
    page.goto(address + "/subscriptions")
    page.get_by_text("夜航", exact=True).click()
    button("暂停订阅").wait_for()
    page.keyboard.press("Escape")
    page.get_by_role("dialog").wait_for(state="hidden")
    menu("批量管理")
    for count in [1, 0]:
        page.get_by_text("夜航", exact=True).click()
        page.get_by_role("checkbox", name=f"已选择 {count} 项").wait_for()
    page.get_by_role("checkbox").check()
    page.get_by_role("checkbox").uncheck()
    button("取消").click()
    page.get_by_role("checkbox").wait_for(state="hidden")
    menu("批量管理")
    page.get_by_role("checkbox", name="已选择 0 项").check()
    page.get_by_text("已选择 2 项").wait_for()
    choose(page.get_by_role("combobox", name="媒体类型"), "番剧")
    page.get_by_text("已选择 1 项").wait_for()
    button("暂停").click()
    page.get_by_role("checkbox").wait_for(state="hidden")
    assert writes == [("toggle", dict(keys=["series"], enabled=False))], writes

    button("添加订阅").click()
    button("番剧").click()
    tile = button("取消订阅 秋日列车")
    assert tile.get_attribute("aria-pressed") == "true"
    assert page.locator(".calendarTile strong").all_text_contents() == ["秋日列车", "候鸟"]
    expect(tile.locator("img")).to_have_attribute("src", cover)
    expect(tile.locator("img")).to_have_js_property("naturalWidth", 2)
    days = page.locator(".subDays button")
    days.nth(1).click()
    button("订阅 静海").wait_for()
    page.get_by_text("播出时间待公布", exact=True).wait_for()
    days.nth(2).click()
    page.get_by_text("当天暂无放送安排").wait_for()
    days.first.click()
    with page.expect_response("**/api/subscriptions/delete"):
        tile.click()
    assert writes[-1] == ("delete", {"key": "series"}), writes
    page.locator("label").filter(has_text="海报墙").click()
    page.get_by_text("季度新番", exact=True).wait_for()
    button("下一季").click()
    assert button("下一季").is_disabled()
    page.get_by_label("作品名称").fill("候鸟")
    button("搜索").click()
    page.get_by_text("搜索结果", exact=True).wait_for()
    with page.expect_response("**/api/subscriptions/save"):
        button("订阅 候鸟").click()
    assert writes[-1] == ("save", {"show": upcoming}), writes
    button("返回日历").click()
    page.get_by_text("季度新番", exact=True).wait_for()
    button("返回类型").click()
    button("番剧").wait_for()
    assert not button("AV 番号").count()
    page.unroute(poster)
    page.unroute(cover)
    button("返回订阅").click()
    menu("下载任务")
    button("取消并跳过").click()
    page.get_by_role("dialog").wait_for()
    page.keyboard.press("Escape")
    page.get_by_role("dialog").wait_for(state="hidden")
    button("取消并跳过").click()
    page.get_by_role("dialog").get_by_role("button", name="返回").click()
    page.get_by_role("dialog").wait_for(state="hidden")
    assert len(writes) == 3
    button("取消并跳过").click()
    with page.expect_response("**/api/subscriptions/deleteTask"):
        page.get_by_role("dialog").get_by_role("button", name="取消并跳过").click()
    assert writes[-1] == ("deleteTask", {"tag": "episode"})
    button("返回订阅").click()
    page.get_by_text("夜航", exact=True).wait_for()

    # Simulate a restarted, active service. Both the downloader and the file
    # are fixtures intercepted above, even while the screen reports live mode.
    state.update(preview=False, live=True, jobs={}, downloader=dict(connected=False),
                 events=[dict(at=1, text="本地检查完成")])
    page.reload()
    menu("下载任务")
    page.get_by_text("连接失败", exact=True).wait_for()
    page.get_by_text("暂无片屿订阅任务").wait_for()
    source = page.get_by_label("资源链接")
    assert button("下载种子").is_disabled()
    source.fill("missing")
    button("下载种子").click()
    page.get_by_text("测试发布不存在", exact=False).wait_for()
    source.fill(" 123 ")
    with page.expect_download() as received:
        button("下载种子").click()
    assert received.value.suggested_filename == "sample.torrent"
    assert received.value.path().read_bytes() == sample
    received.value.delete()
    assert writes[-1] == ("torrent", {"source": "123"})
    button("返回订阅").click()
    state.update(
        downloader=dict(connected=True, version="test", total=2, downloading=1),
        jobs=dict(jobs, done=dict(tag="finished", title="已完成的任务", at=0, progress=1, state="完成")),
    )
    with page.expect_response("**/api/subscriptions/state"):
        menu("检查更新")
    assert writes[-1] == ("refresh", {})
    menu("运行记录")
    page.get_by_text("本地检查完成", exact=False).wait_for()
    button("返回订阅").click()
    menu("下载任务")
    page.get_by_text("共 2 个任务 · 下载中 1 个").wait_for()
    page.get_by_text("已完成的任务").wait_for()
    for label, action in [("暂停", "stop"), ("继续", "startTask"), ("重试整理", "retry")]:
        with page.expect_response("**/api/subscriptions/state"):
            button(label).click()
        assert writes[-1] == (action, {"tag": "episode"})
    button("返回订阅").click()
    page.unroute(pattern, fixture)
    check_video_subscriptions(page, address)
    check_subscription_settings(page, address)
