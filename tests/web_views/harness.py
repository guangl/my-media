"""Mount production views against replies scoped to one browser page."""

import json
from pathlib import Path
from urllib.parse import urlsplit

from playwright.sync_api import Page, Route


class Scenario:
    origin = "http://127.0.0.1:8787"

    def __init__(self, page: Page, assets: Path):
        self.page = page
        self.assets = assets
        self.responses = {}
        self.posts = []
        self.errors = []
        self._runs = []
        page.set_default_timeout(10000)
        page.on("pageerror", lambda err: self.errors.append(str(err)))
        page.route("**/*", self._serve)
        page.goto(self.origin + "/tests/scenarios.html")
        page.wait_for_function("() => !!window.mount")

    def _serve(self, route: Route):
        request = route.request
        if not request.url.startswith(self.origin + "/"):
            return route.abort()
        url = urlsplit(request.url)
        path = url.path
        if path in ("/tests/scenarios.html", "/tests/ui.html", "/mark.svg") or path.startswith("/assets/"):
            target = (self.assets / path[1:]).resolve()
            assert target.is_relative_to(self.assets)
            return route.fulfill(path=target)
        if request.method != "GET":
            self.posts.append((path, request.post_data))
        data = self.responses.get((request.method, path), self.responses.get(path, 503))
        if request.method == "GET" and url.query:
            data = self.responses.get(path + "?" + url.query, data)
        if data is None:
            return route.abort()
        if path == "/manage/harvest" and isinstance(data, dict):
            data = data.get(json.loads(request.post_data)["action"], 503)
        if isinstance(data, int):
            return route.fulfill(status=data, body="")
        if isinstance(data, bytes):
            return route.fulfill(body=data, content_type="image/svg+xml")
        if isinstance(data, str):
            return route.fulfill(body=data)
        return route.fulfill(json=data)

    def mount(self, name, props=None, rpc=None, http=None):
        self.responses = dict(http or {})
        self.posts.clear()
        self.page.evaluate("args => window.mount(...args)", [name, props or {}, rpc or {}])
        self.page.evaluate("() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))")
        assert not self.errors, self.errors

    def check(self, *labels):
        for label in labels:
            try:
                self.page.wait_for_function("s => document.body.textContent.includes(s)", arg=label)
            except Exception:
                if self.page.get_by_text("Show Error", exact=True).count():
                    self.click("Show Error")
                body = self.page.locator("body").inner_text()[:600]
                raise AssertionError((label, body, self.errors)) from None

    def click(self, label):
        self.page.get_by_text(label, exact=True).first.click()

    def select(self, label, option):
        self.page.get_by_role("combobox", name=label, exact=True).click()
        self.page.get_by_role("option", name=option, exact=True).click()

    def calls(self, method):
        return [args for name, args in self.page.evaluate("window.requests") if name == method]

    def _capture(self):
        self._runs.append(self.page.evaluate("window.__coverage__"))

    def reload(self):
        # Remounts retain Istanbul counters, document reloads replace them.
        self._capture()
        self.page.reload()
        self.page.wait_for_function("() => !!window.mount")

    def open_gallery(self):
        self._capture()
        self.page.goto(self.origin + "/tests/ui.html")
        self.page.get_by_role("heading", name="片屿组件库").wait_for()

    def write_coverage(self, report: Path):
        self._capture()
        report.write_text(json.dumps(self._runs))
