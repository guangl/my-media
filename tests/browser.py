"""Run against a new disposable database after building the Web UI."""

import json
import os
import subprocess
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from urllib.parse import parse_qs, urlsplit
from pathlib import Path
from tempfile import TemporaryDirectory

import psycopg
from harness import choose, collect_coverage, server, url, wait_for
from playwright.sync_api import sync_playwright
from psycopg.conninfo import conninfo_to_dict
from subscriptions_browser import check_subscriptions


class NotificationFixture(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/notify/local-test"
        self.server.messages.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        self.send_response(200)
        self.end_headers()


class DownloadFixture(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/api/v2/auth/login"
        fields = parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode())
        assert fields == {"username": ["fixture-user"], "password": [" fixture-password "]}
        self.server.logged_in = True
        self.send_response(200)
        self.send_header("Content-Length", "3")
        self.end_headers()
        self.wfile.write(b"Ok.")

    def do_GET(self):
        assert self.path == "/api/v2/torrents/info?filter=incomplete"
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"<html>login</html>" if self.server.login_page else b"[]")


def check_task_tabs(page):
    tabs = page.get_by_role("main").get_by_role("group", name="任务页面")
    for label, heading in (("信息补全", "信息补全"), ("任务进度", "后台任务")):
        tabs.get_by_role("button", name=label).click()
        tabs.get_by_role("button", name=label, pressed=True).wait_for()
        panel = page.locator("section.panel").filter(has=page.get_by_role("heading", name=heading))
        panel.wait_for()
        for width in (1440, 390):
            page.set_viewport_size({"width": width, "height": 850})
            header = page.get_by_role("banner").bounding_box()
            row = tabs.bounding_box()
            content = panel.bounding_box()
            assert row["y"] >= header["y"] + header["height"] + 12, (header, row)
            assert content["y"] >= row["y"] + row["height"] + 12, (row, content)
            assert row["x"] > 0 and abs(row["x"] - content["x"]) < 1, (row, content)
            assert abs(row["width"] - content["width"]) < 1, (row, content)
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    assert "status=completed" in page.url


def check_job_controls(page, address):
    # Freeze task progress while checking selection eligibility and mutation payloads.
    rows = [
        dict(kind="subtitle", source=title, control=token, status=status, detail="字幕翻译",
             updated="2026-01-01T00:00:00Z", elapsed=10, progress=progress, total=100,
             priority=0, retry_at=None, failures=0)
        for title, token, status, progress in [
            ("片头", "opening", "running", 20), ("片尾", "ending", "running", None),
            ("预告", "trailer", "queued", None), ("正片", "feature", "done", 100),
        ]
    ]
    rows.append(dict(rows[0], source="/media/失败样例.mkv", control=None,
                     status="failed",detail="画面核查 2/6 · 数据库暂不可用"))
    actions = []

    def background(route):
        if route.request.method == "POST":
            actions.append(route.request.post_data_json)
        route.fulfill(json={"limits": [], "recent": rows})

    pattern = "**/manage/background*"
    page.route(pattern, background)
    page.goto(address + "/tasks?status=bogus")
    panel = page.locator("section.panel").filter(has=page.get_by_role("heading", name="后台任务"))
    panel.get_by_text("20%",exact=True).wait_for()
    assert panel.get_by_text("已用 10 秒").count() == 1
    assert panel.get_by_text("预计剩余 40 秒").count() == 1
    assert panel.get_by_label("选择 正片").count() == 0
    assert not panel.locator(".jobGroup.done strong").is_visible()
    panel.locator(".jobGroup.done > summary").click()
    panel.locator(".jobGroup.done strong").wait_for()
    opening = panel.locator(".jobEntry").filter(has_text="片头").first
    opening.locator("summary").click()
    assert opening.inner_text().count("字幕翻译") == 1
    failed = panel.locator(".jobGroup.attention .jobEntry").first
    failed.locator("summary").click()
    assert failed.inner_text().count("数据库暂不可用") == 1
    assert "/media/失败样例.mkv" in failed.inner_text()
    select_all = panel.get_by_text("全选未完成")
    select_all.click()
    assert not panel.get_by_text("设定优先级").count()
    panel.get_by_text("清空选择 (3)").click()
    panel.get_by_label("选择 片头").check()
    panel.get_by_label("选择 片头").uncheck()
    panel.get_by_label("选择 预告").check()
    panel.get_by_label("选择 预告").uncheck()
    select_all.click()
    panel.get_by_role("button", name="暂停", exact=True).click()
    select_all.wait_for()
    assert actions[0] == dict(kind="subtitle", tokens=["opening", "ending", "trailer"], action="pause")
    page.unroute(pattern, background)


def check_live_logs(page):
    # Replace the complete live page while a reader is partway down it.
    sequence = 0

    def respond(route):
        nonlocal sequence
        sequence += 1
        route.fulfill(json=dict(days=10, mib=20, events=[
            dict(id=sequence * 100 - i, subject="测试", message=f"批次 {sequence} 日志 {i}",
                 level="info", category="scan", created="2026-12-15T00:00:00Z")
            for i in range(100)
        ]))

    pattern = "**/manage/events?*"
    page.route(pattern, respond)
    toggle = page.get_by_text("运行日志", exact=True)
    toggle.click()
    region = page.get_by_role("region", name="日志列表")
    region.evaluate("el => el.scrollTop = 720")
    before = region.inner_text()
    page.get_by_text("有更新，回到顶部查看", exact=False).wait_for()
    assert sequence >= 2 and region.inner_text() == before
    assert region.evaluate("el => el.scrollTop") == 720
    page.get_by_role("button", name="最新日志").click()
    page.get_by_text("每 3 秒刷新", exact=False).wait_for()
    assert region.inner_text() != before
    toggle.click()
    region.wait_for(state="detached")
    closed_at = sequence
    page.wait_for_timeout(3500)
    assert sequence == closed_at
    page.unroute(pattern, respond)


with psycopg.connect(url) as db:
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError("Requires empty mymedia_test database")

with TemporaryDirectory() as tmp, sync_playwright() as playwright:
    root = Path(tmp).resolve()
    a = root / "media/video"
    a.mkdir(parents=True)
    subprocess.run([
        "ffmpeg","-v","error","-f","lavfi","-i","color=s=160x90:d=3",
        "-f","lavfi","-i","sine=duration=3","-c:v","libx264","-c:a","aac",
        str(a / "test.mp4")
    ], check=True)
    notifications = ThreadingHTTPServer(("127.0.0.1", 0), NotificationFixture)
    notifications.messages = []
    Thread(target=notifications.serve_forever, daemon=True).start()
    # Exercise the editable Redis form even when CI supplies a managed cache.
    with server(root, 1, MYMEDIA_REDIS_URL="", MYMEDIA_APPRISE_URL=f"http://127.0.0.1:{notifications.server_port}", MYMEDIA_DATABASE_URL="", MYMEDIA_SCAN_RETRIES="0") as api:
        browser = playwright.chromium.launch(channel="chrome", headless=True)
        page = browser.new_page(viewport={"width": 390, "height": 850})
        page.set_default_timeout(8000)
        save = collect_coverage(page, "browser")
        requests = []
        errors = []
        page.on("request", lambda r: requests.append(r.url))
        page.on("pageerror", lambda e: errors.append(str(e)))
        api("ListLibraries", {}, 400)
        api("Configure", {"apply": True, "port": 70000}, 400)
        # GetStatusResponse field 2 is the database status.
        page.route("**/GetStatus", lambda r: r.fulfill(
            content_type="application/proto", body=b"\x12\x0cincompatible"
        ), times=1)
        page.goto(api.base + "/setup")
        page.get_by_text("PostgreSQL 不兼容", exact=False).wait_for()
        assert not page.get_by_label("主机地址", exact=True).count()
        page.get_by_role("button", name="重新检测").click()
        config = conninfo_to_dict(url)
        host = page.get_by_label("主机地址", exact=True)
        host.wait_for()
        host.evaluate("""field => {
            window.keyDelays = []
            window.changes = 0
            new MutationObserver(records=>window.changes+=records.length)
             .observe(document.querySelector('fieldset'),{childList:true,subtree:true})
            field.addEventListener("input", () => {
                const now = performance.now()
                requestAnimationFrame(() => window.keyDelays.push(performance.now() - now))
            }, {capture: true})
        }""")
        host.press_sequentially(config["host"], delay=12)
        assert host.input_value() == config["host"]
        page.wait_for_function("n => window.keyDelays.length >= n", arg=len(config["host"]))
        assert not any(r.endswith("/Configure") for r in requests)
        print(
            "input to frame ms, child-list changes",
            page.evaluate("[Math.max(...keyDelays),changes]"),
        )
        port = page.get_by_label("端口", exact=True)
        port.fill("70000")
        page.get_by_label("数据库名", exact=True).fill(config["dbname"])
        page.get_by_label("用户名", exact=True).fill(config["user"])
        page.get_by_label("密码", exact=True).fill(config.get("password", ""))
        assert page.locator("header .brand").inner_text().strip() == "片屿"
        assert page.get_by_label("服务器名称").input_value() == "片屿"
        button = page.get_by_text("测试连接", exact=True)
        button.click()
        page.get_by_text("请输入 1 至 65535 的端口", exact=True).wait_for()
        assert not any(r.endswith("/Configure") for r in requests)
        port.fill("1")
        button.click()
        page.get_by_role("alert").wait_for()
        port.fill(str(config["port"]))
        pending = []
        page.route("**/Configure", lambda route: pending.append(route), times=1)
        button.click()
        for _ in range(30):
            if pending:
                break
            page.wait_for_timeout(50)
        host.fill("localhost")
        pending[0].continue_()
        page.wait_for_timeout(400)
        assert not page.get_by_text("初始化专用库", exact=True).is_visible()
        host.fill(config["host"])
        button.click()
        page.get_by_text("初始化专用库", exact=True).click()
        review = page.get_by_role("region", name="配置汇总")
        page.get_by_role("button",name="选择目录").wait_for()
        assert not page.get_by_label("服务器名称").count()
        assert not review.get_by_role("button", name="核对媒体库配置").count()
        # Form fields under the fixed mobile navigation must not intercept its taps.
        page.get_by_role("combobox", name="媒体类型", exact=True).evaluate(
            "field => field.scrollIntoView({block: 'end'})"
        )
        page.get_by_role("link", name="任务", exact=True).click(trial=True)
        page.get_by_role("link",name="设置",exact=True).click()
        page.get_by_text("深色",exact=True).click()
        page.reload()
        page.locator('html[data-mantine-color-scheme="dark"]').wait_for()
        page.get_by_text("浅色",exact=True).click()
        page.locator('html[data-mantine-color-scheme="light"]').wait_for()
        page.get_by_text("跟随系统",exact=True).click()
        page.emulate_media(color_scheme="dark")
        page.locator('html[data-mantine-color-scheme="dark"]').wait_for()
        # Exercise native validity, focus and accessible feedback on the settings page.
        page.evaluate("""() => {
            const form = document.createElement('form');
            form.id = 'constraints';
            form.innerHTML = '<label for="size">容量</label><input id="size" type="number" required min="2" max="10" step="2" aria-describedby="unit"><span id="unit">GB</span>';
            document.body.append(form);
        }""")
        field = page.locator("#size")
        assert not field.evaluate("el => el.reportValidity()")
        assert field.evaluate("el => el.validity.valueMissing && !!el.validationMessage && el === document.activeElement")
        for value, expected in [("1", "rangeUnderflow"), ("12", "rangeOverflow"), ("3", "stepMismatch")]:
            field.fill(value)
            assert field.evaluate("(el, key) => el.validity[key] && !el.checkValidity()", expected)
        field.fill("4")
        assert field.evaluate("el => el.checkValidity() && !el.validationMessage")
        assert field.get_attribute("aria-describedby") == "unit"
        field.evaluate("el => {el.type='email'; el.value='bad'}")
        assert field.evaluate("el => el.validity.typeMismatch && !el.checkValidity()")
        field.evaluate("el => el.form.reset()")
        assert field.input_value() == ""
        page.locator("#constraints").evaluate("el => el.remove()")
        page.get_by_label("服务器名称").fill("媒体中心")
        assert not page.get_by_label("同时扫描的媒体库上限").count()
        page.get_by_label("缓存上限（GiB）").fill("12")
        budget = page.get_by_label("每路播放缓存预算（MiB）")
        budget.fill("15")
        assert page.get_by_text("保存系统设置").is_disabled()
        budget.fill("320")
        page.get_by_role("combobox", name="播放缓存模式").click()
        page.get_by_role("option", name="混合（保留回退缓存）").click()
        page.get_by_text("保存系统设置").click()
        page.get_by_text("设置已保存").wait_for()
        assert 1 <= api("GetStatus")["scanLimit"] <= 4
        assert api("GetStatus")["cacheGib"] == 12
        assert api("GetStatus")["playbackCacheMib"] == 320
        assert api("GetStatus")["playbackCacheMode"] == "hybrid"
        page.once("dialog", lambda dialog: dialog.accept())
        page.get_by_text("清空缓存", exact=True).click()
        page.get_by_text("缓存已清空").wait_for()
        assert not page.get_by_text("ANI-RSS",exact=False).count()
        assert not page.get_by_text("Sublarr",exact=False).count()
        page.get_by_text("PostgreSQL · 主数据库").click()
        assert page.get_by_label("数据库名称").input_value()==config["dbname"]
        page.get_by_text("测试数据库连接").click()
        page.get_by_text("PostgreSQL 查询成功").wait_for()
        page.get_by_text("Redis · 搜索缓存").click()
        redis_card=page.locator("details").filter(has_text="Redis · 搜索缓存")
        redis_card.get_by_label("Redis 地址").fill("redis://127.0.0.1:1/0")
        redis_card.get_by_text("验证并保存").click()
        redis_card.get_by_text("本次未保存",exact=False).wait_for()
        page.get_by_text("qBittorrent · 下载保护").click()
        page.get_by_label("服务根地址").fill("http://127.0.0.1:1")
        page.get_by_label("用户名", exact=True).fill("probe")
        card=page.locator("details").filter(has_text="qBittorrent · 下载保护")
        with page.expect_response("**/Services") as response:
            card.get_by_text("测试接口").click()
        assert not response.value.ok
        card.locator(".serviceDescription").click()
        assert not page.get_by_label("服务根地址").is_visible()
        card.locator("summary").click()
        assert page.get_by_label("用户名",exact=True).input_value()=="probe"
        assert redis_card.get_by_label("Redis 地址").is_visible()
        with ThreadingHTTPServer(("127.0.0.1",0),DownloadFixture) as qb:
            qb.login_page=False
            Thread(target=qb.serve_forever,daemon=True).start()
            address=f"http://127.0.0.1:{qb.server_port}"
            page.get_by_label("服务根地址").fill(address)
            page.get_by_label("用户名",exact=True).fill("")
            card.get_by_label("密码",exact=True).fill("test-only")
            card.get_by_text("验证并保存").click()
            card.get_by_text("可读取下载列表，配置已保存",exact=False).wait_for()
            review.get_by_text("已保存服务 · qbittorrent").wait_for()
            assert "test-only" not in review.inner_text()
            qb.login_page=True
            card.get_by_label("密码",exact=True).fill("replacement")
            card.get_by_text("验证并保存").click()
            card.get_by_text("未收到有效的下载列表",exact=False).wait_for()
            with psycopg.connect(url) as check_db:
                assert check_db.execute("SELECT secret FROM mymedia.services WHERE provider='qbittorrent'").fetchone()==("test-only",)
            page.once("dialog", lambda dialog: dialog.accept())
            card.get_by_text("移除配置").click()
            card.get_by_text("配置已移除").wait_for()
            qb.shutdown()
        page.get_by_role("link",name="媒体库",exact=True).click()
        lang = page.get_by_role("combobox",name="元数据语言")
        assert lang.input_value()=="简体中文（中国大陆）"
        choose(lang, "ja-JP")
        assert lang.input_value()=="日语"
        assert not page.get_by_label("采集来源").count()
        title = page.get_by_label("媒体库标题", exact=True)
        assert title.get_attribute("autocomplete") == "off"
        assert title.get_attribute("name") == "media-library-title"
        title.fill("电影样例")
        assert not page.get_by_text("检查目录权限").count()
        (a.parent / "escape").symlink_to(root)
        (a.parent / "extra").mkdir()
        (a.parent / ".private-video").mkdir()
        assert page.request.get(api.base+"/manage/directories", params={"path": str(root)}).status == 403
        assert page.request.get(api.base+"/manage/directories", params={"path": str(a.parent/"escape")}).status == 403
        page.get_by_role("button",name="选择目录").click()
        hidden = page.get_by_label("选择 .private-video", exact=True)
        hidden.check()
        hidden.uncheck()
        page.get_by_label("选择 extra").check()
        page.get_by_label("选择 video").check()
        assert not page.get_by_label("选择 escape").count()
        assert page.get_by_label("选择 当前目录").is_disabled()
        page.get_by_role("button",name="确认选择").click()
        page.get_by_label("移除 "+str(a.parent/"extra")).click()
        page.get_by_role("button",name="选择目录").click()
        page.get_by_role("button",name="video",exact=True).click()
        page.get_by_text("没有子目录",exact=False).wait_for()
        page.get_by_role("button",name="取消",exact=True).click()
        page.get_by_text("创建并扫描").click()
        task = wait_for(api, "completed")
        library = api("ListLibraries")["libraries"][0]["id"]
        assert api("Catalog", {"libraryId": library})["provider"] == "auto"
        assert api("ListLibraries")["libraries"][0]["language"]=="ja-JP"
        page.goto(api.base + "/settings")
        notices=page.locator("#notifications")
        notices.get_by_label("配置密钥").fill("local-test")
        notices.get_by_label("通知标签（可选）").fill("test")
        notices.get_by_role("switch",name="启用通知").check()
        notices.get_by_text("扫描完成",exact=True).click()
        notices.get_by_text("扫描失败",exact=True).click()
        notices.get_by_text("元数据采集失败",exact=True).click()
        notices.get_by_text("发送测试通知").click()
        notices.get_by_text("Apprise 已接受测试通知").wait_for()
        assert notifications.messages[-1]["tag"]=="test"
        notices.get_by_text("保存通知设置").click()
        notices.get_by_text("通知设置已保存").wait_for()
        page.emulate_media(color_scheme="light")
        notices.get_by_text("移除通知配置").wait_for()
        for width in (1440, 390):
            page.set_viewport_size({"width": width, "height": 850})
            assert notices.evaluate("el => el.scrollWidth <= el.clientWidth")
            if width == 1440:
                tops = notices.get_by_role("checkbox").evaluate_all(
                    "boxes => boxes.map(box => box.getBoundingClientRect().top)"
                )
                assert len(tops) == 3 and max(tops) - min(tops) < 1, tops
            if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                notices.screenshot(animations="disabled", path=Path(dest) / f"notifications-{width}.png")
        assert "local-test" not in page.request.get(api.base+"/manage/apprise").text()
        review.get_by_role("heading", name="媒体中心", exact=True).wait_for()
        review.get_by_text("PostgreSQL 已连接").wait_for()
        review.get_by_text("缓存上限 12 GiB").wait_for()
        check = review.get_by_role("button", name="核对媒体库配置")
        page.route("**/CheckPaths", lambda r: r.fulfill(status=503), times=1)
        check.click()
        review.get_by_text("目录检查失败", exact=False).wait_for()
        check.click()
        review.get_by_text("具备写权限", exact=False).wait_for()
        review.get_by_title("上次核对时的扫描状态").filter(has_text="已完成").wait_for()
        review.get_by_text("按字段自动补全", exact=False).wait_for()
        assert "目录检查失败" not in review.inner_text()
        assert len(api("ListTasks")["tasks"]) == 1
        if dest := os.getenv("MYMEDIA_SETUP_SCREENSHOT"):
            review.screenshot(path=dest)
        page.get_by_role("link",name="媒体库",exact=True).click()
        page.get_by_text("扫描计划").click()
        page.get_by_text("每周",exact=True).click()
        page.get_by_role("combobox",name="星期",exact=True).wait_for()
        assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
        page.get_by_text("每天",exact=True).click()
        page.get_by_label("北京时间").fill("03:00")
        page.get_by_label("仅在没有其他扫描任务时启动").click()
        page.get_by_text("保存计划", exact=True).click()
        page.get_by_text("扫描计划已保存").wait_for()
        assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
        page.goto(api.base + "/tasks?status=completed")
        page.get_by_text("暂无画面核查与字幕处理记录").wait_for()
        kind = page.get_by_role("combobox", name="后台类型")
        assert kind.input_value() == "画面核查与字幕处理"
        choose(kind, "file")
        page.get_by_text("暂无文件整理记录", exact=False).wait_for()
        page.get_by_text("暂停新操作").click()
        page.get_by_text("允许新操作").wait_for()
        with psycopg.connect(url) as check_db:
            assert not check_db.execute("SELECT mymedia.work_ready('file')").fetchone()[0]
        page.get_by_text("允许新操作").click()
        page.get_by_text("暂停新操作").wait_for()
        choose(page.get_by_role("combobox", name="后台类型"), "deep")
        page.get_by_text("全片解码", exact=False).wait_for()
        settings = page.get_by_role("button", name="调度设置")
        assert settings.get_attribute("aria-expanded") == "false"
        settings.click()
        assert page.get_by_role("combobox", name="任务间隔").is_visible()
        for label, value in [("播放期间", "slow"), ("失败重试", "1"), ("重试间隔","30")]:
            with page.expect_response(lambda r: r.url.endswith("/manage/background") and r.request.method=="POST") as updated:
                choose(page.get_by_role("combobox", name=label, exact=True), value)
            assert updated.value.ok
        page.get_by_text("暂停接单", exact=True).click()
        page.get_by_text("恢复接单", exact=True).click()
        page.get_by_text("暂停接单", exact=True).wait_for()
        assert not page.get_by_label("并发数量").count()
        assert not page.get_by_text("自动并发",exact=False).count()
        choose(page.get_by_role("combobox", name="任务间隔"), "30")
        page.wait_for_function("() => [...document.querySelectorAll('input')].some(i=>i.value==='间隔 30 秒')")
        if dest := os.getenv("MYMEDIA_TASK_SCREENSHOT"):
            page.screenshot(path=dest, full_page=True)
        page.get_by_role("link", name="电影样例").click()
        page.get_by_text("已统计 1 个视频文件").wait_for()
        assert not page.get_by_role("group", name="任务页面").count()
        assert sum(r.endswith("/WatchTasks") for r in requests) == 1
        assert task["id"] in page.url
        page.reload()
        page.get_by_text("返回列表").click()
        assert "status=completed" in page.url
        assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
        check_task_tabs(page)
        check_job_controls(page, api.base)
        page.get_by_role("link", name="电影样例").wait_for()
        assert page.get_by_role("combobox",name="任务状态").input_value() == "全部状态"
        choose(page.get_by_role("combobox", name="任务状态"), "running")
        page.get_by_text("当前没有「扫描中」",exact=False).wait_for()
        page.get_by_role("button",name="查看全部扫描").click()
        page.get_by_role("link",name="电影样例").wait_for()
        choose(page.get_by_role("combobox", name="任务状态"), "completed")
        assert not page.get_by_label("选择 电影样例").count()
        assert not page.get_by_text("批量重试").count()
        # A watcher scan triggered by the rename would supersede the manual
        # failure while we exercise the retry controls on its detail page.
        library = api("ListLibraries")["libraries"][0]["id"]
        with psycopg.connect(url) as db:
            rules, = db.execute("SELECT rules::text FROM mymedia.library WHERE id=%s", (library,)).fetchone()
            db.execute("""UPDATE mymedia.library SET rules=rules || '{"watch":false}'::jsonb,
                          dirty_at=NULL WHERE id=%s""", (library,))
        a.rename(root / "gone")
        failed = api("ManageTask", {"action": "scan", "id": library})["id"]
        wait_for(api, "failed", failed)
        manual_failure = failed
        failed_check = page.get_by_label("选择 电影样例", exact=True)
        failed_link = page.locator(".line").filter(has=failed_check).get_by_role("link", name="电影样例")
        page.goto(api.base + "/tasks?status=failed")
        failed_link.click()
        page.reload()
        page.get_by_text("返回列表").click()
        assert "status=failed" in page.url
        failed_link.click()
        page.get_by_text("重试", exact=True).wait_for()
        page.route("**/ManageTask", lambda route: route.fulfill(status=409), times=2)
        page.get_by_text("重试", exact=True).click()
        page.get_by_text("任务状态已变化或连接中断", exact=False).wait_for()
        page.get_by_text("返回列表").click()
        failed_check.check()
        with page.expect_response("**/ManageTask") as rejected:
            page.get_by_role("button", name="批量重试").click()
        assert rejected.value.status == 409
        all_tasks = page.get_by_label("全选可操作任务", exact=False)
        all_tasks.check()
        all_tasks.uncheck()
        assert not failed_check.is_checked()
        failed_link.click()
        page.get_by_text("重试", exact=True).wait_for()
        failed = parse_qs(urlsplit(page.url).query)["id"][0]
        (root / "gone").rename(a)
        # Drop the subscription while the server completes the retry.
        page.context.set_offline(True)
        api("ManageTask", {"action": "retry", "id": failed})
        wait_for(api, "completed", failed)
        page.context.set_offline(False)
        page.get_by_text("电影样例 · 已完成").wait_for()
        tasks = api("ListTasks")["tasks"]
        with psycopg.connect(url) as db:
            db.execute("UPDATE mymedia.library SET rules=%s::jsonb WHERE id=%s", (rules, library))
        # Restoring the root may trigger mount recovery.
        # Retrying must update the original task, never add another manual scan.
        expected = {task["id"], manual_failure, failed}
        assert expected <= {row["id"] for row in tasks}, tasks
        assert all(row["id"] in expected or row.get("trigger") in ("event", "recovery", "reconcile", "cron")
                   for row in tasks), tasks
        assert all(r.startswith(api.base + "/") for r in requests)
        page.get_by_role("link", name="概览").click()
        page.get_by_text("我的媒体库").wait_for()
        page.get_by_role("heading", name="存储空间").wait_for()
        page.get_by_role("heading", name="播放会话").wait_for()
        page.get_by_text("运行日志", exact=True).wait_for()
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        page.get_by_text("未配置更新来源").wait_for()
        assert not any(r.endswith("/manage/summary") for r in requests)
        release = {"api": 2, "state": "available", "running": "0.1.0",
                   "built": "1797292800", "tag": "v2.0.0", "notes": "<b>更新说明</b>"}
        page.route("**/manage/release", lambda route: route.fulfill(json=release))
        refresh = page.get_by_role("button", name="重新检测", exact=True)
        refresh.click()
        page.get_by_text("与服务端 API v2 不兼容", exact=False).wait_for()
        page.get_by_text("发现新版本 v2.0.0", exact=False).wait_for()
        page.get_by_text("更新日志", exact=True).click()
        page.get_by_text("<b>更新说明</b>", exact=True).wait_for()
        release.update(api=1, state="failed", notes="")
        refresh.click()
        page.get_by_text("更新检查失败", exact=False).wait_for()
        page.unroute("**/manage/release")
        refresh.click()
        page.get_by_text("未配置更新来源").wait_for()
        # Root availability is refreshed every 30 seconds, independently of scan completion.
        deadline = time.monotonic() + 45
        while True:
            item = api("Catalog", {"libraryId": library})["items"][0]
            if item.get("playable"):
                break
            assert time.monotonic() < deadline, item
            time.sleep(0.5)
        sessions = [api("Playback", dict(itemId=item["id"], player="apple", device=device))
                    for device in ("客厅", "书房")]
        page.get_by_text("运行统计与数据库升级记录").click()
        page.once("dialog", lambda dialog: dialog.accept())
        living = page.locator("article").filter(has_text="客厅")
        living.get_by_role("button", name="终止播放").click()
        living.wait_for(state="detached")
        page.locator("article").filter(has_text="书房").get_by_role("button",name="终止播放").wait_for()
        api("WatchState", dict(action="close",session=sessions[1]["session"]))
        page.get_by_text("暂无播放会话").wait_for()
        migrations = Path(__file__).resolve().parents[1] / "server/migrations"
        latest = max(int(path.name.split("_")[0]) for path in migrations.glob("*.sql"))
        with psycopg.connect(url) as db:
            assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (latest,)
        page.get_by_text(f"数据库 v{latest}", exact=True).wait_for()
        page.get_by_text("导出诊断摘要").wait_for()
        page.get_by_text("连接与目录诊断", exact=True).click()
        page.get_by_role("button", name="生成诊断报告").click()
        page.get_by_text("浏览器往返", exact=False).wait_for()
        with page.expect_download() as download:
            page.get_by_role("button", name="下载报告").click()
        assert download.value.suggested_filename == "片屿-诊断.json"
        check_live_logs(page)
        page.get_by_text("运行日志",exact=True).click()
        choose(page.get_by_role("combobox", name="日志类别"), "scan")
        page.get_by_label("按事件或编号搜索").fill("失败")
        choose(page.get_by_role("combobox", name="日志级别"), "error")
        page.get_by_label("起始时间").fill("2000-01-01T00:00")
        page.get_by_label("结束时间（不含）").fill("1999-01-01T00:00")
        page.get_by_text("结束时间需晚于起始时间。").wait_for()
        page.get_by_label("结束时间（不含）").fill("")
        page.get_by_role("link",name="导出全部筛选结果").wait_for()
        page.get_by_text("扫描 · 失败",exact=False).first.wait_for()
        if dest := os.getenv("MYMEDIA_DIAG_SCREENSHOT"):
            page.get_by_text("运行日志",exact=True).locator("..").screenshot(path=dest)
        page.get_by_label("日志保留天数").fill("10")
        page.get_by_role("button",name="保存并清理超限日志").click()
        page.get_by_text("已保存并清理过期日志。").wait_for()
        page.get_by_role("button", name="重新检测").click()
        page.get_by_role("link", name="电影样例").first.click()
        page.get_by_label("查找").wait_for()
        assert not page.get_by_role("button", name="管理本库").count()
        page.goto(api.base + "/setup")
        page.get_by_role("button", name="管理本库").click()
        assert page.get_by_label("库名称").input_value()=="电影样例"
        assert page.locator(".shelfFields input:visible").evaluate_all("els=>new Set(els.map(e=>Math.round(e.getBoundingClientRect().left))).size") == 1
        page.set_viewport_size({"width":1280,"height":900})
        assert page.locator(".shelfFields input:visible").evaluate_all("els=>new Set(els.map(e=>Math.round(e.getBoundingClientRect().top))).size") == 1
        page.set_viewport_size({"width":390,"height":850})
        page.keyboard.press("Escape")
        assert page.get_by_role("dialog").is_visible()
        assert page.get_by_role("button", name="移除媒体库").is_enabled()
        assert not page.get_by_label("输入库名", exact=False).count()
        page.locator('input[type=file]').first.set_input_files({
            "name": "oversized.png", "mimeType": "image/png", "buffer": bytes(900 * 1024 + 1)
        })
        page.get_by_role("button", name="保存媒体库设置").click()
        page.get_by_text("封面不能超过 900 KiB。").wait_for()
        page.locator('input[type=file]').first.set_input_files({"name":"bad.png","mimeType":"image/png","buffer":b"bad"})
        page.get_by_role("button",name="保存媒体库设置").click()
        page.get_by_text("请使用 900 KiB",exact=False).wait_for()
        page.get_by_role("button",name="恢复默认封面").click()
        with page.expect_navigation():
            page.get_by_role("button",name="保存媒体库设置").click()
        page.get_by_role("link", name="电影样例").first.click()
        assert not page.get_by_role("button",name="文件查重").count()
        selected=page.locator('[aria-label^="选择 "][type=checkbox]').first
        selected.check()
        page.get_by_role("button", name="文件操作", exact=True).click()
        drawer = page.get_by_role("dialog", name="文件操作")
        drawer.get_by_text("已选 1 项", exact=True).wait_for()
        drawer.locator('button:enabled').filter(has_text="预览文件清单").focus()
        page.keyboard.press("Escape")
        drawer.wait_for(state="detached")
        selected.uncheck()
        with page.expect_response("**/mymedia.v1.SystemService/ManageTask") as submitted:
            page.get_by_role("button", name="更多操作", exact=True).click()
            page.get_by_role("menuitem", name="重新扫描").click()
        assert submitted.value.ok
        page.get_by_role("tooltip").get_by_text("扫描已提交，可在任务页查看。").wait_for()
        assert not page.locator(".results .warn").filter(has_text="扫描已提交").count()
        wait_for(api, "completed")
        page.get_by_text("扫描已提交，可在任务页查看。").wait_for(state="hidden")
        assert library in page.url
        page.get_by_text("实时监听与扫描规则").click()
        page.get_by_label("通配符").fill("*.tmp")
        page.get_by_label("最小大小").fill("1")
        page.get_by_label("最小时长").fill("1")
        page.get_by_label("资料刷新间隔").fill("7")
        page.get_by_label("监听目录变化").click()
        assert not page.get_by_label("默认采集来源").count()
        page.get_by_text("保存并核对").click()
        page.get_by_text("已保存，系统将按新规则核对目录。").wait_for()
        page.goto(api.base + "/setup")
        with page.expect_response("**/mymedia.v1.SystemService/ListTasks") as response:
            page.get_by_text("扫描计划").click()
        response.value.finished()
        assert not page.get_by_text("优先级",exact=False).count()
        assert not page.get_by_text("手动扫描的前置任务").count()
        assert not page.get_by_text("按条件扫描").count()
        page.get_by_role("button", name="扫描", exact=True).click()
        page.get_by_text("扫描已提交，可在任务页查看进度。").wait_for()
        assert {"success","failure"} <= {m["type"] for m in notifications.messages}, notifications.messages
        assert all(str(a) not in m["body"] for m in notifications.messages)
        check_subscriptions(page, api.base)
        notifications.shutdown()
        notifications.server_close()
        assert not errors, errors
        if save:
            save()
        browser.close()
        print(
            "Browser OK: settings, permissions, schedules, stream sharing, filters, subscriptions, mobile width"
        )

        api("Services", dict(action="save", provider="bangumi", secret="saved-token"))

    with ThreadingHTTPServer(("127.0.0.1", 0), DownloadFixture) as qb:
        qb.login_page = qb.logged_in = False
        Thread(target=qb.serve_forever, daemon=True).start()
        with server(root, 2, MYMEDIA_TMDB_API_KEY="  fixture-managed  ",
                    MYMEDIA_BANGUMI_TOKEN="fixture-token",
                    MYMEDIA_QBITTORRENT_URL=f"http://127.0.0.1:{qb.server_port}/",
                    MYMEDIA_QBITTORRENT_USERNAME="fixture-user",
                    MYMEDIA_QBITTORRENT_PASSWORD=" fixture-password ") as api:
            services = api("Services", {"action":"list"})["services"]
            for provider in ("tmdb", "bangumi", "qbittorrent"):
                entries = [s for s in services if s["provider"] == provider]
                assert len(entries) == 1 and entries[0]["hasSecret"] and not entries[0].get("endpoint")
                for action in ("remove","save","verify_save"):
                    api("Services", dict(action=action,provider=provider,secret="override"),400)
            assert "fixture-" not in str(services)
            api("Services", dict(action="test", provider="qbittorrent",
                                 endpoint="http://127.0.0.1:1", username="override", secret="wrong"))
            assert qb.logged_in
            browser = playwright.chromium.launch(channel="chrome", headless=True)
            page = browser.new_page(viewport={"width": 390, "height": 850})
            page.set_default_timeout(8000)
            page.goto(api.base + "/setup")
            page.get_by_role("link",name="设置",exact=True).click()
            for title in ("Bangumi", "qBittorrent"):
                card = page.locator("details.serviceCard").filter(has_text=title)
                card.locator("summary").click()
                card.get_by_text("环境变量", exact=True).wait_for()
                assert not card.locator("input").count()
                assert card.get_by_text("测试接口").is_visible()
            card.get_by_text("测试接口").click()
            card.get_by_text("可读取下载列表", exact=False).wait_for()
            assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
            browser.close()
        qb.shutdown()
    with server(root, 3, MYMEDIA_TMDB_API_KEY=" ", MYMEDIA_BANGUMI_TOKEN=" ",
                MYMEDIA_QBITTORRENT_URL=" ", MYMEDIA_QBITTORRENT_PASSWORD="unused") as api:
        services = api("Services", {"action":"list"}).get("services",[])
        assert not any(s["provider"] in ("tmdb", "qbittorrent") for s in services)
        assert any(s["provider"] == "bangumi" and s.get("endpoint") for s in services)
        with psycopg.connect(url) as check_db:
            assert check_db.execute("SELECT secret FROM mymedia.services WHERE provider='bangumi'").fetchone() == ("saved-token",)
        print("Service environment overrides and fallback OK")
