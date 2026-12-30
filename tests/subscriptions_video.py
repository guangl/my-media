"""Check explicit discovery, season identity and private artwork with an in-memory service."""

import json
import os
import re
from pathlib import Path

from harness import choose
from playwright.sync_api import expect


def check_video_subscriptions(page, address):
    labels = {"movie": "电影", "series": "电视剧", "av": "AV 番号"}
    tmdb = "https://image.tmdb.org/t/p/w342/example01.jpg"
    tvmaze = "https://static.tvmaze.com/uploads/images/medium_portrait/123/456.jpg"
    movie = dict(kind="movie", title="夜航", ref="test:7", season=0, enabled=True, image=tmdb,
                 bgm=0, day=0, total=0, year=2026, source="测试片库")
    series = dict(movie, kind="series", season=1, total=6, image=tvmaze)
    # Even a URL from an otherwise allowed artwork host must be ignored for AV.
    private = dict(movie, kind="av", title="ABC-123", ref="av:ABC-123", year=0,
                   image="https://lain.bgm.tv/test-private.png", source="")
    shows = {}
    searches, writes, images = [], [], []
    state = dict(shows=shows, jobs={}, events=[], preview=False, live=False, interval=60,
                 kinds=list(labels), sources={"av": "仅检查指定的测试源"})
    poster = "/images/posters/" + "a" * 64 + "-480-q82-v1.webp"
    person = dict(name="星岛", ref="javdb:star2", hint="ABC-123")

    def item(key, show):
        title = show["title"]
        if show["kind"] == "movie":
            title += f" ({show['year']})"
        if show["kind"] == "series":
            title += f" 第 {show['season']} 季"
        return dict(id=key, title=title, kind=show["kind"], typeName=labels[show["kind"]],
                    enabled=show["enabled"], status=("异常" if show["kind"] == "av" else "订阅中") if show["enabled"] else "已暂停",
                    progress="待检查", updated=1735689600, image=show.get("image", ""),
                    hint="JavDB 要求登录或验证" if show["kind"] == "av" else "已播 4 集，待补第 2、4 集" if show["kind"] == "series" else None)

    def fixture(route):
        action = route.request.url.rsplit("/", 1)[-1]
        payload = route.request.post_data_json
        if action == "state":
            assert payload == {"compact": True}
            return route.fulfill(json=dict(state, items=[item(k, v) for k, v in shows.items()]))
        if action == "details":
            assert payload["kind"] == "av"
            if payload["ref"] == "av:FC2-PPV-1234567":
                return route.fulfill(body="null", content_type="application/json")
            if payload["ref"] == "av:ABC-124":
                return route.fulfill(json=dict(title="测试合集", solo=False, performerCount=14,
                                               upcoming=True, date="2099-01-26"))
            assert payload["ref"] == private["ref"]
            return route.fulfill(json=dict(title="测试作品", actors="星岛", solo=True,
                                           performerCount=1, date="2025-12-24", upcoming=False, poster=poster))
        if action == "discover":
            searches.append(payload)
            if payload["q"] == "错误":
                return route.fulfill(status=502, json={"detail": "测试来源不可用"})
            if payload["q"] == "空列表":
                return route.fulfill(content_type="application/json", body="[]")
            if payload["kind"] == "series":
                return route.fulfill(json=[movie, series, dict(series, season=2)])
            result = private if payload["kind"] == "av" else movie
            return route.fulfill(json=[result, result])
        writes.append((action, payload))
        if action == "people":
            op = payload["op"]
            if op == "search":
                matches = [person] if payload["q"] == person["name"] else []
                return route.fulfill(content_type="application/json", body=json.dumps(matches))
            if op == "works":
                works = [movie, private]
                if state.get("canPrepare"):
                    works.append(dict(private, title="ABC-124", ref="av:ABC-124"))
                if payload.get("includeFC2"):
                    works.append(dict(private, title="FC2-PPV-1234567", ref="av:FC2-PPV-1234567"))
                return route.fulfill(content_type="application/json", body=json.dumps(works))
            if op == "follow":
                state["people"] = [dict(payload, key="rule", enabled=True, added=0, at=1, error="")]
            elif op == "toggle":
                state["people"][0]["enabled"] = payload["enabled"]
            elif op == "refresh":
                state["people"][0]["error"] = "私密人物来源暂不可用"
            elif op == "unfollow":
                state["people"] = []
        elif action == "save":
            show = payload["show"]
            shows[show["kind"] + str(show["season"])] = show
        elif action == "toggle":
            for key in payload["keys"]:
                shows[key]["enabled"] = payload["enabled"]
        elif action == "delete":
            del shows[payload["key"]]
            if payload["key"] == "series1":
                # The source was disabled by the server while discovery was open.
                state["kinds"].remove("series")
        route.fulfill(content_type="application/json", body="{}")

    def artwork(route):
        images.append((route.request.url, route.request.headers.get("referer")))
        if route.request.url.endswith(poster):
            return route.fulfill(content_type="image/svg+xml", body=(
                '<svg xmlns="http://www.w3.org/2000/svg" width="128" height="180">'
                '<rect width="128" height="180" fill="#183557"/><circle cx="77" cy="61" r="31" fill="#ffdd97"/>'
                '<path fill="#4686a6" d="M0 121L77 76L128 114V180H0Z"/>'
                '<path fill="#265477" d="M0 104L98 144L128 117V180H0Z"/></svg>'))
        route.fulfill(content_type="image/svg+xml",
                      body='<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>')

    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    def search(title, expected):
        page.get_by_label("作品名称", exact=True).fill(title)
        with page.expect_response("**/api/subscriptions/discover"):
            button("搜索").click()
        assert searches[-1] == expected, searches

    def subscribe(show):
        image = page.locator(".subVideoRow img")
        if show["kind"] == "av":
            button("订阅 " + show["title"]).wait_for()
            assert not image.count()
        else:
            expect(image).to_have_attribute("src", show["image"])
            expect(image).to_have_js_property("naturalWidth", 1)
        button("订阅 " + show["title"]).click()
        button("取消订阅 " + show["title"]).wait_for()
        assert writes[-1] == ("save", {"show": show}), writes

    pattern = "**/api/subscriptions/*"
    https = re.compile(r"^https://")
    page.route(pattern, fixture)
    page.route(https, artwork)
    page.route("**/api/subscriptions/state",
               lambda route: route.fulfill(status=503, json={"detail": "订阅连接中断"}),
               times=1)
    page.goto(address + "/subscriptions")
    page.get_by_text("订阅连接中断").wait_for()
    button("重新连接").click()
    page.get_by_text("暂无订阅").wait_for()
    button("添加订阅").click()
    button("AV 番号").click()
    page.get_by_text("仅检查指定的测试源").wait_for()
    expect(button("按女优")).to_have_count(0)  # Older services omit people.
    number = page.get_by_label("番号", exact=True)
    expect(button("搜索")).to_be_disabled()
    assert number.get_attribute("autocomplete") == "off"
    number.fill(" abc-123 ")
    assert not searches
    button("搜索").click()
    expect(button("订阅 ABC-123")).to_have_count(1)
    assert searches == [{"kind": "av", "q": "abc-123"}]
    assert "abc-123" not in page.url.lower()
    subscribe(private)
    button("电影").click()
    expect(page.get_by_label("作品名称")).to_have_value("")
    search("错误", {"kind": "movie", "q": "错误"})
    page.get_by_text("测试来源不可用").wait_for()
    search("空列表", {"kind": "movie", "q": "空列表"})
    page.get_by_text("没有匹配的作品").wait_for()
    search("夜航", {"kind": "movie", "q": "夜航"})
    subscribe(movie)
    button("电视剧").click()
    season = page.get_by_label("季号", exact=True)
    expect(season).to_have_value("1")
    page.get_by_label("作品名称").fill("夜航")
    for invalid in ("", "0", "1.5", "1000"):
        season.fill(invalid)
        expect(button("搜索")).to_be_disabled()
    page.get_by_text("季号须为 1 到 999 的整数。").wait_for()
    for n in (2, 1):
        season.fill(str(n))
        search("夜航", {"kind": "series", "q": "夜航", "season": n})
        page.get_by_text(f"第 {n} 季 · 共 6 集", exact=False).wait_for()
        subscribe(dict(series, season=n))
    button("取消订阅 夜航").click()
    page.get_by_text("订阅服务已停用此类型", exact=False).wait_for()
    assert writes[-1] == ("delete", {"key": "series1"})
    assert len(searches) == 6, searches
    button("返回订阅").click()
    page.get_by_text("夜航 第 2 季", exact=True).click()
    page.get_by_role("dialog").get_by_text("已播 4 集，待补第 2、4 集").wait_for()
    page.keyboard.press("Escape")
    expect(page.get_by_role("dialog")).to_have_count(0)
    page.get_by_text("夜航 (2026)", exact=True).wait_for()
    choose(page.get_by_role("combobox", name="订阅状态"), "订阅中")
    choose(page.get_by_role("combobox", name="订阅状态"), "")
    choose(page.get_by_role("combobox", name="媒体类型"), "AV 番号")
    page.get_by_label("搜索订阅").fill("不存在")
    page.get_by_text("没有符合条件的订阅").wait_for()
    page.get_by_label("搜索订阅").fill("abc")
    expect(page.locator(".subRow:enabled")).to_have_count(1)
    expect(page.locator(".subRow")).to_contain_text("JavDB 要求登录或验证")
    expect(page.locator(".subRow")).not_to_contain_text("待检查")
    page.route("**/api/subscriptions/toggle",
               lambda route: route.fulfill(status=409, json={"detail": "暂时无法更改订阅"}),
               times=1)
    for action, enabled in [("暂停订阅", False), ("恢复订阅", True)]:
        page.get_by_text("ABC-123", exact=True).click()
        if not enabled:
            button(action).click()
            page.get_by_role("dialog").get_by_text("暂时无法更改订阅", exact=False).wait_for()
            assert shows["av0"]["enabled"]
        button(action).click()
        page.get_by_role("dialog").wait_for(state="hidden")
        assert writes[-1] == ("toggle", {"keys": ["av0"], "enabled": enabled})
    page.get_by_text("ABC-123", exact=True).click()
    button("取消订阅").click()
    assert "av0" in shows
    button("确认取消").click()
    page.get_by_role("dialog").wait_for(state="hidden")
    assert writes[-1] == ("delete", {"key": "av0"})
    assert set(shows) == {"movie0", "series2"}

    state["people"] = []
    page.reload()
    button("添加订阅").click()
    button("AV 番号").click()
    button("按女优").click()
    field = page.get_by_label("女优姓名", exact=True)
    field.fill("未匹配")
    button("搜索").click()
    page.get_by_text("没有匹配的女优").wait_for()
    field.fill(person["name"])
    button("搜索").click()
    button("查看作品").click()
    expect(button("订阅 ABC-123")).to_have_count(0)
    button("全部（含多人和合集）").click()
    expect(button("订阅 ABC-123")).to_be_visible()
    context = dict(kind="av", role="actress")
    assert writes[-2] == ("people", dict(context, op="search", q=person["name"]))
    assert writes[-1] == ("people", dict(context, op="works", ref=person["ref"]))
    expect(page.locator(".subVideoRow")).to_have_count(1)
    expect(page.locator(".subVideoRow img")).to_have_count(0)
    button("返回人物列表").click()
    button("查看作品").click()
    button("全部（含多人和合集）").click()
    button("订阅新作").click()
    expect(button("已订阅新作")).to_be_disabled()
    assert writes[-1] == ("people", dict(context, op="follow", ref=person["ref"], name=person["name"]))
    button("返回订阅").click()
    button("暂停").click()
    button("恢复").click()
    expect(button("检查更新")).to_have_count(0)
    state["people"][0]["error"] = "私密人物来源暂不可用"
    page.reload()
    page.get_by_text("私密人物来源暂不可用").wait_for()
    button("取消人物订阅").click()
    button("保留订阅").click()
    button("取消人物订阅").click()
    button("确认取消").click()
    expect(page.locator(".personRow")).to_have_count(0)
    assert writes[-1] == ("people", dict(op="unfollow", key="rule"))
    assert set(shows) == {"movie0", "series2"}
    assert set(images) == {(tmdb, None), (tvmaze, None)}, images
    state["canPrepare"] = True
    page.route("**" + poster, artwork)
    page.reload()
    button("添加订阅").click()
    button("AV 番号").click()
    button("按女优").click()
    field.fill(person["name"])
    button("搜索").click()
    button("查看作品").click()
    rows = page.locator(".subVideoRow")
    expect(rows).to_have_count(1)
    expect(rows).to_contain_text("测试作品")
    expect(rows).to_contain_text("2025-12-24 · 1 人出演")
    expect(rows.locator("img")).to_have_attribute("src", poster)
    expect(page.get_by_role("dialog")).to_have_count(0)
    button("全部（含多人和合集）").click()
    expect(rows).to_have_count(2)
    expect(rows.last).to_contain_text("待发行 · 2099-01-26 · 14 人出演")
    fc2 = page.get_by_role("checkbox", name="包含 FC2")
    expect(fc2).not_to_be_checked()
    fc2.check()
    expect(rows).to_have_count(3)
    expect(rows.last).to_contain_text("出演关联待核实")
    fc2.uncheck()
    expect(rows).to_have_count(2)
    fc2.check()
    expect(rows).to_have_count(3)
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
        page.screenshot(path=Path(dest) / "credit-filter.png", animations="disabled")
    button("单体").click()
    expect(rows).to_have_count(1)
    button("订阅新作").click()
    expect(button("已订阅新作")).to_be_disabled()
    assert writes[-1][1]["creditFilter"] == "solo" and writes[-1][1]["includeFC2"] is True
    state["people"] = []
    before = len(writes)
    page.reload()
    button("添加订阅").click()
    button("AV 番号").click()
    number.fill("abc-123")
    page.route("**/api/subscriptions/details", lambda route: route.fulfill(
        status=503, json={"detail": "暂时不可用"}), times=1)
    button("搜索").click()
    expect(button("确认订阅")).to_be_disabled()
    button("重新获取").click()
    dialog = page.get_by_role("dialog")
    expect(dialog).to_contain_text("测试作品")
    expect(dialog).to_contain_text("星岛")
    assert len(writes) == before
    button("确认订阅").click()
    expect(button("取消订阅 ABC-123")).to_be_visible()
    assert len(writes) == before + 1 and writes[-1][0] == "save"
    page.unroute("**" + poster, artwork)
    page.unroute(https, artwork)
    page.unroute(pattern, fixture)
