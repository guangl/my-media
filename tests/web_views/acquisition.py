"""Exercise local subscription preferences and download filtering on compact snapshots."""

import json

from playwright.sync_api import expect

from .harness import Scenario

STATE = "/api/subscriptions/state"


def subscription_pins(ui: Scenario):
    page = ui.page
    movie = dict(id="film", title="夜航", kind="movie", typeName="电影", status="订阅中",
                 updated=10, enabled=True, image="", progress="")
    anime = dict(movie, id="anime", title="秋日列车", kind="anime", typeName="番剧",
                 status="待补齐", updated=20, progress="1 / 4 集")
    state = dict(items=[movie, anime, dict(movie, id="coast", title="海岸", updated=30)],
                 kinds=["movie", "anime"], jobs={}, live=True, preview=False)
    toggle = "/api/subscriptions/toggle"
    replies = {STATE: state, toggle: {}}
    titles = page.locator(".subGrid .subInfo strong")
    pinned = page.get_by_role("button", name="只看置顶", exact=True)
    storage = "mymedia:subscription-pins:v1"
    ui.mount("Subscriptions", http=replies)
    expect(titles).to_have_text(["夜航", "秋日列车", "海岸"])
    # A second tab updates preferences on the same isolated origin.
    other = page.context.new_page()
    try:
        other.route("**/*", lambda route: route.fulfill(content_type="text/html", body="<title>prefs</title>"))
        other.goto(ui.origin)
        other.evaluate("key => localStorage.setItem(key, JSON.stringify(['coast']))", storage)
        expect(titles.first).to_have_text("海岸")
        other.evaluate("key => localStorage.removeItem(key)", storage)
        expect(titles.first).to_have_text("夜航")
    finally:
        other.close()
    page.get_by_role("button", name="置顶 秋日列车", exact=True).press("Enter")
    expect(titles).to_have_text(["秋日列车", "夜航", "海岸"])
    expect(page.get_by_role("dialog")).to_have_count(0)
    assert page.evaluate("key => JSON.parse(localStorage.getItem(key))", storage) == ["anime"]
    assert all(path == STATE for path, _ in ui.posts)

    ui.reload()
    ui.mount("Subscriptions", http=replies)
    expect(titles).to_have_text(["秋日列车", "夜航", "海岸"])
    ui.select("订阅排序", "最近更新")
    expect(titles).to_have_text(["秋日列车", "海岸", "夜航"])
    pinned.click()
    expect(pinned).to_have_attribute("aria-pressed", "true")
    expect(titles).to_have_text(["秋日列车"])
    expect(page.get_by_role("button", name="补齐全部（1）")).to_have_count(0)
    ui.select("媒体类型", "电影")
    expect(titles).to_have_count(0)
    ui.click("清除筛选")
    expect(titles).to_have_count(3)
    expect(pinned).to_have_attribute("aria-pressed", "false")
    expect(page.get_by_role("button", name="补齐全部（1）")).to_be_visible()

    # The bulk action must only include pinned works when that filter is active.
    pinned.click()
    ui.click("批量管理")
    page.get_by_role("checkbox", name="已选择 0 项").check()
    ui.click("暂停")
    expect(page.get_by_role("button", name="批量管理")).to_be_visible()
    assert [(path, json.loads(body)) for path, body in ui.posts if path != STATE] == [
        (toggle, dict(keys=["anime"], enabled=False))
    ]
    page.get_by_role("button", name="取消置顶 秋日列车", exact=True).click()
    ui.check("还没有置顶作品")
    ui.mount("Subscriptions", http=replies)
    expect(titles).to_have_text(["夜航", "秋日列车", "海岸"])


def download_filters(ui: Scenario):
    page = ui.page
    anime = dict(id="anime", title="静海", kind="anime", typeName="番剧", status="下载中")
    movie = dict(anime, id="movie", title="夜航", kind="movie", typeName="电影")
    waiting = dict(movie, id="waiting", title="晴空", status="订阅中")
    mib = 1048576
    first = dict(tag="first", key="anime", title="静海", at=10, state="downloading",
                 speed=mib, progress=0.9)
    jobs = dict(first=first, second=dict(first, tag="second", key="movie", title="夜航",
                                         at=20, speed=2 * mib, progress=0.4))
    stalled = dict(first, tag="stuck", key="stuck", title="月光", at=30,
                   state="stalledDL", progress=0.2, speed=0)
    jobs["stuck"] = stalled
    # Completed rows retain their last speed but must not count towards the total.
    jobs.update({f"done-{i}": dict(first, tag=f"done-{i}", title=f"归档 {i}", key="",
                                   at=i, state="完成", progress=1) for i in range(20)})
    upgrade = dict(tag="monthly", title="黎明", state="下载中", monthly=True, at=5,
                   speed=4 * mib, progress=0.3, version=dict(title="4K"))
    history = dict(upgrade, tag="result-old", title="旧版", failed=True, state="下载失败")
    state = dict(items=[anime, movie, waiting, dict(anime, id="stuck", title="月光")],
                 kinds=["movie", "anime"], jobs=jobs, upgrades=[upgrade, history],
                 downloader=dict(connected=True), live=True, preview=False, interval=60)
    ui.mount("Downloads", http={STATE: state})
    titles = page.locator(".downloadInfo strong")
    summary = page.get_by_role("group", name="筛选结果传输概况")
    expect(summary).to_contain_text("共 26 项")
    expect(summary).to_contain_text("下载中 3")
    expect(summary).to_contain_text("总速率 7.00 MiB/s")
    expect(summary).to_contain_text("停滞 1")
    expect(titles).to_have_count(20)
    ui.click("下一页")
    expect(titles).to_have_count(6)
    expect(summary).to_contain_text("总速率 7.00 MiB/s")
    ui.select("下载排序", "速度优先")
    expect(titles.first).to_have_text("黎明")
    expect(page.get_by_role("button", name="上一页")).to_be_disabled()
    ui.select("下载排序", "进度最高")
    expect(titles.first).to_have_text("静海")
    ui.select("任务类型", "订阅 · 番剧")
    expect(titles).to_have_text(["静海", "月光"])
    expect(summary).to_contain_text("总速率 1.00 MiB/s")
    ui.select("具体状态", "下载停滞 1")
    expect(titles).to_have_text(["月光"])
    ui.select("任务类型", "画质升级")
    ui.select("任务来源", "月检")
    expect(page.get_by_role("combobox", name="具体状态")).to_have_value("全部状态")
    expect(titles).to_have_text(["黎明", "旧版"])
    expect(summary).to_contain_text("总速率 4.00 MiB/s")
    # A refresh with no monthly jobs must preserve the user's selection.
    ui.responses[STATE] = dict(state, upgrades=[])
    page.get_by_role("button", name="刷新状态").click()
    ui.check("没有符合条件的下载任务")
    expect(page.get_by_role("combobox", name="任务类型")).to_have_value("画质升级")
    expect(page.get_by_role("combobox", name="任务来源")).to_have_value("月检")
    expect(summary).to_have_count(0)
    ui.responses[STATE] = state
    page.get_by_role("button", name="刷新状态").click()
    expect(titles).to_have_text(["黎明", "旧版"])
    page.get_by_label("搜索下载任务").fill("静海")
    ui.check("没有符合条件的下载任务")
    expect(summary).to_have_count(0)
    ui.click("清除筛选")
    expect(titles.first).to_have_text("月光")
    expect(summary).to_contain_text("总速率 7.00 MiB/s")
    assert all(path == STATE for path, _ in ui.posts)
