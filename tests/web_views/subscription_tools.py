"""Exercise the subscription calendar and download filters with local responses."""

import json
import re

from playwright.sync_api import expect

from .harness import Scenario


def schedule(ui: Scenario):
    page = ui.page
    state = "/api/subscriptions/state"
    discover = "/api/subscriptions/discover"
    anime = dict(kind="anime", typeName="番剧", image="", updated=0, enabled=True,
                 status="订阅中", progress="2 / 12 集")
    warning = "蜜柑 · 来源 HTTP 503"
    failure = "第 3 集 · qBittorrent · 下载文件缺失"
    items = [
        dict(anime, id="a", title="星海航线", warnings=[warning]),
        dict(anime, id="b", title="夏夜远行", status="异常", progress="—", hint=failure),
        dict(anime, id="c", title="北岸", enabled=False, status="已暂停"),
        dict(anime, id="d", title="冬日", status="已完成"),
    ]
    shows = {item["id"]: dict(item, bgm=n, day=2) for n, item in enumerate(items, 1)}
    snapshot = dict(items=items, shows=shows, kinds=["anime"], jobs={}, preview=True, live=False,
                    events=[dict(at=1, text="星海航线 · 已送往下载器")])
    # The current calendar uses a different title and weekday than the saved subscription.
    feed = [dict(kind="anime", bgm=n, day=1, airTime="20:30", title=title)
            for n, title in [(1, "航线"), (3, "北岸"), (4, "冬日"), (5, "未订阅")]]
    ui.mount("Subscriptions", http={state: snapshot, discover: feed})
    card = page.get_by_role("button", name=re.compile("星海航线")).filter(has_text="番剧")
    expect(card).to_contain_text("订阅中")
    expect(card).to_contain_text("已入库 2 / 12 集")
    expect(card).to_contain_text(warning)
    expect(page.get_by_text(failure, exact=True)).to_be_visible()
    search = page.get_by_role("textbox", name="搜索订阅")
    search.fill("星海")
    assert [path for path, _ in ui.posts] == [state]
    ui.click("我的追番周历")
    monday = page.get_by_role("group", name=re.compile("周一"))
    expect(monday).to_contain_text("星海航线")
    expect(monday).to_contain_text("20:30")
    expect(monday).to_contain_text("2 / 12 集")
    expect(monday).to_contain_text(warning)
    expect(page.get_by_role("group", name="档期待确认")).to_contain_text(failure)
    expect(page.get_by_role("group", name="档期待确认")).to_contain_text("夏夜远行")
    for title in ("北岸", "冬日", "未订阅"):
        expect(page.get_by_text(title, exact=True)).to_have_count(0)
    assert [(path, json.loads(body)) for path, body in ui.posts if path != state] == [
        (discover, dict(kind="anime", q=""))
    ]
    viewport = page.viewport_size
    try:
        page.set_viewport_size(dict(width=390, height=850))
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        monday.get_by_text("星海航线", exact=True).click()
        dialog = page.get_by_role("dialog", name="管理订阅")
        expect(dialog).to_contain_text("星海航线")
        expect(dialog).to_contain_text("已入库 2 / 12 集")
        expect(dialog).to_contain_text(warning)
        dialog.get_by_text("同名运行记录").click()
        expect(dialog.get_by_text("已送往下载器")).to_be_visible()
        dialog.get_by_role("button", name="关闭").click()
        expect(dialog).to_be_hidden()
    finally:
        page.set_viewport_size(viewport)
    ui.click("返回列表")
    expect(search).to_have_value("星海")

    # A failed calendar lookup must not discard subscriptions or mutate them when retried.
    ui.mount("Subscriptions", http={state: snapshot, discover: 503})
    ui.click("我的追番周历")
    ui.check("周历加载失败")
    ui.responses[discover] = []
    ui.click("重试")
    pending = page.get_by_role("group", name="档期待确认")
    expect(pending).to_contain_text("星海航线")
    expect(pending).to_contain_text("夏夜远行")
    expect(page.get_by_text("周历加载失败", exact=False)).to_have_count(0)
    assert [path for path, _ in ui.posts] == [state, discover, discover]


def download_filters(ui: Scenario):
    page = ui.page
    state = "/api/subscriptions/state"
    # Build dates with the browser's own timezone. The two failures straddle local midnight.
    midnight = page.evaluate("new Date(2026, 0, 10).getTime() / 1000")
    jobs = {
        str(n): dict(tag=f"transfer-{n}", title=f"影片 {n}", state="downloading",
                     progress=n / 100, speed=(22 - n) * 1024, at=midnight + n)
        for n in range(1, 22)
    }
    history = dict(state="下载失败，保留原版", transferDetail="拒绝任务", downloader="迅雷",
                   monthly=True, failed=True, version=dict(title="BDRemux"), progress=0, at=midnight)
    upgrades = [
        dict(history, tag="result-a", title="春分"),
        dict(history, tag="result-b", title="夏至", at=midnight - 1),
        dict(history, tag="result-c", title="秋分", downloader="qBittorrent"),
        dict(history, tag="result-d", title="冬至", monthly=False),
    ]
    ui.mount("Downloads", http={state: dict(items=[], jobs=jobs, upgrades=upgrades, interval=30)})
    more = page.get_by_role("button", name="更多筛选", exact=True)
    expect(more).to_have_attribute("aria-expanded", "false")
    rows = page.get_by_role("article")
    pager = page.get_by_role("group", name="下载任务分页")
    pager.get_by_role("button", name="下一页").click()
    expect(rows).to_have_count(5)
    more.click()
    ui.select("下载排序", "速度优先")
    expect(rows).to_have_count(20)
    expect(rows.first).to_have_accessible_name("影片 1")
    ui.select("下载排序", "进度最高")
    expect(rows.first).to_have_accessible_name("影片 21")
    search = page.get_by_role("textbox", name="搜索下载任务")
    search.fill("拒绝任务")
    expect(rows).to_have_count(4)
    ui.select("任务来源", "月检")
    expect(rows).to_have_count(3)
    ui.select("下载器", "迅雷")
    expect(rows).to_have_count(2)
    page.get_by_label("开始日期").fill("2026-01-10")
    page.get_by_label("结束日期").fill("2026-01-09")
    expect(page.get_by_role("alert")).to_contain_text("结束日期不能早于开始日期")
    expect(rows).to_have_count(0)
    page.get_by_label("结束日期").fill("2026-01-10")
    expect(rows).to_have_count(1)
    expect(rows).to_have_accessible_name("春分")
    page.get_by_role("button", name="历史失败 1").click()
    ui.select("具体状态", "历史 · 下载失败 1")
    viewport = page.viewport_size
    try:
        page.set_viewport_size(dict(width=390, height=850))
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        more.click()
        expect(more).to_have_attribute("aria-expanded", "false")
        expect(rows).to_have_count(1)
        expect(page.get_by_role("status")).to_contain_text("月检 · 下载器 · 迅雷")
        more.click()
        ui.click("清除筛选")
        expect(search).to_have_value("")
        expect(rows).to_have_count(20)
        expect(rows.first).to_have_accessible_name("影片 21")
        expect(pager.get_by_role("button", name="上一页")).to_be_disabled()
    finally:
        page.set_viewport_size(viewport)
    assert all(path == state for path, _ in ui.posts)
