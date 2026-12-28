"""Exercise person follows through the real gateway using synthetic credits."""

import os
from pathlib import Path

from playwright.sync_api import expect


def check_people_subscriptions(page, snapshot):
    def button(label, scope=page):
        return scope.get_by_role("button", name=label, exact=True)

    def capture(name):
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
            page.mouse.move(0, 0)
            page.evaluate("window.scrollTo(0, 0)")
            page.screenshot(path=Path(dest) / f"people-{name}.png", animations="disabled")

    def mutate(control):
        with page.expect_response("**/api/subscriptions/state"):
            control.click()

    def rule(media, role):
        return page.locator(".personRow").filter(has_text=media).filter(has_text=role)

    initial = snapshot()
    assert initial["people"] == []
    button("添加订阅").click()
    for media, role, title in [
        ("电影", "导演", "北岸来信"), ("电影", "演员", "北岸来信"),
        ("电视剧", "演员", "归途"), ("AV 番号", "女优", "DEMO-101"),
    ]:
        button(media).click()
        button("按" + role).click()
        name = "星岛" if role == "女优" else "林泽"
        field = page.get_by_label(role + "姓名", exact=True)
        expect(field).to_have_value("")
        field.fill(name)
        button("搜索").click()
        candidates = page.locator(".personRow").filter(has_text=name)
        expect(candidates).to_have_count(2)
        if role == "导演":
            capture("namesakes")
        if role == "女优":
            expect(candidates.locator("img")).to_have_count(0)
            assert field.get_attribute("autocomplete") == "off"
        # Select the second namesake by its credit, never by the display name alone.
        button("查看作品", candidates.filter(has_text=title)).click()
        if role == "女优":
            button("全部（含多人和合集）").click()
        subscribe = button("订阅 " + title)
        if role == "演员" and media == "电影":
            expect(button("取消订阅 " + title)).to_be_visible()
        else:
            expect(subscribe).to_be_visible()
        if role == "导演":
            capture("works")
            subscribe.click()
            expect(button("取消订阅 " + title)).to_be_visible()
        if role == "女优":
            expect(page.locator(".personRow img, .subVideoRow img")).to_have_count(0)
            assert "?" not in page.url and "#" not in page.url
        mutate(button("订阅新作"))
        expect(button("已订阅新作")).to_be_disabled()
        button("返回类型").click()
    button("返回订阅").click()
    page.reload()
    expect(page.locator(".personRow")).to_have_count(4)
    followed = snapshot()
    assert {(p["kind"], p["role"], p["ref"]) for p in followed["people"]} == {
        ("movie", "director", "wikidata:Q701"), ("movie", "actor", "wikidata:Q701"),
        ("series", "actor", "tvmaze:701"), ("av", "actress", "javdb:star2"),
    }
    # Following starts at today's credits. Only the explicitly saved film was added.
    assert len(followed["shows"]) == len(initial["shows"]) + 1
    director = rule("电影", "导演")
    mutate(button("暂停", director))
    expect(button("检查更新", director)).to_have_count(0)
    assert [p["role"] for p in snapshot()["people"] if not p["enabled"]] == ["director"]
    mutate(button("恢复", director))
    rules = snapshot()["people"]
    for person in [*rules, rules[0]]:
        assert page.request.post(page.url.split("/subscriptions")[0] + "/api/subscriptions/people",
                                 data={"op": "refresh", "key": person["key"]}).ok
    page.reload()
    updated = snapshot()
    assert all(p["enabled"] and not p["error"] for p in updated["people"])
    assert sum(p["added"] for p in updated["people"]) == 3
    added = [show for key, show in updated["shows"].items() if key not in initial["shows"]]
    assert len(added) == 4 and not updated["jobs"]
    assert {(s["kind"], s["ref"], s["season"]) for s in added} == {
        ("movie", "wikidata:Q801", 1), ("movie", "wikidata:Q802", 1),
        ("series", "tvmaze:801", 2), ("av", "av:DEMO-102", 1),
    }
    expect(page.get_by_text("归途 · 第 2 季", exact=True)).to_be_visible()
    expect(page.get_by_text("DEMO-102", exact=True)).to_be_visible()
    capture("rules-mobile")
    page.set_viewport_size({"width": 1366, "height": 900})
    capture("rules")
    button("取消人物订阅", director).click()
    mutate(button("确认取消"))
    expect(director).to_have_count(0)
    final = snapshot()
    assert len(final["people"]) == 3 and final["shows"] == updated["shows"]
