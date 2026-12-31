"""End-to-end preview with the main service and offline discovery fixtures."""

import argparse
import json
import os
import subprocess
import tempfile
from pathlib import Path
from urllib.request import Request, urlopen

from coverage_suites import require_swift_cases
import psycopg
from harness import repo, server, url
from playwright.sync_api import expect, sync_playwright
from subscriptions_people import check_people_subscriptions


def state(address, **options):
    request = Request(address + "/api/subscriptions/state", json.dumps(options).encode(),
                      {"Content-Type": "application/json"})
    with urlopen(request, timeout=10) as response:
        assert response.headers["cache-control"] == "no-store"
        return json.load(response)


def browser_test(address):
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="chrome", headless=True)
        page = browser.new_page(viewport={"width": 390, "height": 844})
        page.set_default_timeout(8000)
        outside = []

        def local_only(route):
            if route.request.url.startswith(address + "/"):
                return route.continue_()
            outside.append(route.request.resource_type)
            route.abort()

        def button(title):
            return page.get_by_role("button", name=title, exact=True)

        page.route("**/*", local_only)
        page.goto(address + "/subscriptions")
        button("添加订阅").click()
        expect(button("AV 番号")).to_have_count(0)
        for kind, title, season in [
            ("电影", "海岸测试", None), ("电视剧", "海岸测试", 1),
            ("电视剧", "海岸测试", 2),
        ]:
            button(kind).click()
            page.get_by_label("作品名称", exact=True).fill(title)
            if season:
                page.get_by_label("季号", exact=True).fill(str(season))
            button("搜索").click()
            button("订阅 " + title).click()
            expect(button("取消订阅 " + title)).to_be_visible()
        button("返回订阅").click()
        expect(page.get_by_text("海岸测试 (2025)", exact=True)).to_be_visible()
        expect(button("更多操作")).to_have_count(0)
        assert page.request.post(address + "/api/subscriptions/refresh", data={}).ok
        page.reload()
        checked = state(address)
        compact = state(address, compact=True)
        assert "status" not in compact and "history" not in compact
        assert compact["items"] == checked["items"] and compact["shows"] == checked["shows"]
        for key, show in checked["shows"].items():
            status = checked["status"][key]
            assert status["matches"] == ([1, 2] if show["kind"] == "series" else [1])
            assert show["kind"] in {"movie", "series"}
        page.get_by_text("海岸测试 · 第 2 季", exact=True).click()
        expect(page.get_by_role("dialog")).to_contain_text("模拟匹配到 2 集，未提交下载。")
        button("暂停订阅").click()
        expect(page.locator(".subRow .subState", has_text="已暂停")).to_have_count(1)
        result = state(address)
        assert len(result["items"]) == 3 and not result["jobs"]
        paused = [(s["kind"], s["season"]) for s in result["shows"].values() if not s["enabled"]]
        assert paused == [("series", 2)]
        check_people_subscriptions(page, lambda: state(address, compact=True))
        assert not outside
        browser.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path, nargs="?", help=argparse.SUPPRESS)
    parser.add_argument("--apple", action="store_true", help="also test the Swift service client")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        (root / "media").mkdir()
        with psycopg.connect(url) as db:
            if not db.info.dbname.startswith("mymedia_test") or db.execute("SELECT to_regnamespace('mymedia')").fetchone()[0]:
                raise RuntimeError("Use a fresh mymedia_test database")
        with server(root, 1) as setup:
            setup("Configure", dict(apply=True, serverName="Preview", cacheGib=1))
        with server(root, 1, MYMEDIA_VALKEY_URL="", MYMEDIA_TEST_GATEWAY="1",
                    MYMEDIA_SUBSCRIPTIONS_STATE=str(root / "fixture.json"),
                    LIBRARY=str(root / "library"), STAGE=str(root / "downloads")) as api:
            initial = state(api.base)
            assert initial["preview"] and not initial["live"] and not initial["shows"]
            assert set(initial["kinds"]) == {"anime", "series", "movie"}
            if args.apple:
                report = root / "subscriptions.xml"
                case = "subscriptionGatewayRoundTripOnEmptyLocalPreview"
                subprocess.run(
                    ["xcrun", "swift", "test", "--disable-automatic-resolution", "--filter",
                     case, "--xunit-output", str(report)],
                    cwd=repo / "apple", check=True,
                    env=dict(os.environ, MYMEDIA_SUBSCRIPTION_TEST_URL=api.base),
                )
                require_swift_cases(report, [case])
                assert not state(api.base)["shows"]
            browser_test(api.base)
    print("Subscriptions stack OK")


if __name__ == "__main__":
    main()
