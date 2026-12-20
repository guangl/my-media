"""Run against a new disposable database after building the Web UI."""

import os
import subprocess
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from pathlib import Path
from tempfile import TemporaryDirectory

import psycopg
from harness import choose, collect_coverage, server, url, wait_for
from playwright.sync_api import sync_playwright
from psycopg.conninfo import conninfo_to_dict


class DownloadFixture(BaseHTTPRequestHandler):
    def do_GET(self):
        assert self.path == "/api/v2/torrents/info?filter=incomplete"
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"<html>login</html>" if self.server.login_page else b"[]")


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
    actions = []

    def background(route):
        if route.request.method == "POST":
            actions.append(route.request.post_data_json)
        route.fulfill(json={"limits": [], "recent": rows})

    pattern = "**/manage/background*"
    page.route(pattern, background)
    page.goto(address + "/tasks?status=bogus")
    panel = page.locator("section.panel").filter(has=page.get_by_role("heading", name="后台任务"))
    panel.get_by_text("20% · 2.00 段/秒 · 预计还需 40 秒").wait_for()
    panel.get_by_text("已执行 10 秒").wait_for()
    assert panel.get_by_label("选择 正片").count() == 0
    assert not panel.locator(".jobGroup.done strong").is_visible()
    panel.locator(".jobGroup.done > summary").click()
    panel.locator(".jobGroup.done strong").wait_for()
    select_all = panel.get_by_text("全选未完成")
    select_all.click()
    assert panel.get_by_text("设定优先级").is_disabled()
    panel.get_by_text("清空选择 (3)").click()
    panel.get_by_label("选择 片头").check()
    panel.get_by_label("选择 片头").uncheck()
    panel.get_by_label("选择 预告").check()
    choose(panel.get_by_role("combobox", name="优先级", exact=True), "4")
    panel.get_by_text("设定优先级").click()
    select_all.wait_for()
    assert actions == [dict(kind="subtitle", tokens=["trailer"], action="priority", priority=4)]
    select_all.click()
    panel.get_by_role("button", name="暂停", exact=True).click()
    select_all.wait_for()
    assert actions[1] == dict(kind="subtitle", tokens=["opening", "ending", "trailer"], action="pause")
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
    with server(root, 1, MYMEDIA_DATABASE_URL="", MYMEDIA_SCAN_RETRIES="0") as api:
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
        page.get_by_label("服务器名称").fill("媒体中心")
        assert not page.get_by_label("同时扫描的媒体库上限").count()
        page.get_by_label("缓存上限（GiB）").fill("12")
        page.get_by_text("保存系统设置").click()
        page.get_by_text("设置已保存").wait_for()
        assert 1 <= api("GetStatus")["scanLimit"] <= 4
        assert api("GetStatus")["cacheGib"] == 12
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
        page.get_by_label("Cron（北京时间）").fill("0 3 * * *")
        page.get_by_label("定时任务仅在没有其他扫描时启动").click()
        page.get_by_text("保存计划", exact=True).click()
        page.get_by_text("扫描计划已保存").wait_for()
        assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
        page.goto(api.base + "/tasks?status=completed")
        page.get_by_text("暂无字幕处理记录").wait_for()
        choose(page.get_by_role("combobox", name="后台类型"), "deep")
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
        assert sum(r.endswith("/WatchTasks") for r in requests) == 1
        assert task["id"] in page.url
        page.reload()
        page.get_by_text("返回列表").click()
        assert "status=completed" in page.url
        assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
        check_job_controls(page, api.base)
        page.get_by_role("link", name="电影样例").wait_for()
        assert page.get_by_role("combobox",name="任务状态").input_value() == "全部状态"
        choose(page.get_by_role("combobox", name="任务状态"), "completed")
        page.get_by_label("选择 电影样例").check()
        page.get_by_text("批量重试").click()
        page.get_by_role("alert").wait_for()
        page.get_by_label("全选当前列表").uncheck()
        assert not page.get_by_text("批量重试").is_visible()
        a.rename(root / "gone")
        library = api("ListLibraries")["libraries"][0]["id"]
        failed = api("ManageTask", {"action": "scan", "id": library})["id"]
        wait_for(api, "failed", failed)
        page.goto(api.base + "/tasks?status=failed")
        page.get_by_role("link", name="电影样例").click()
        page.reload()
        page.get_by_text("返回列表").click()
        assert "status=failed" in page.url
        page.get_by_role("link", name="电影样例").click()
        page.get_by_text("重试", exact=True).wait_for()
        (root / "gone").rename(a)
        # Drop the subscription while the server completes the retry.
        page.context.set_offline(True)
        api("ManageTask", {"action": "retry", "id": failed})
        wait_for(api, "completed", failed)
        page.context.set_offline(False)
        page.get_by_text("电影样例 · 已完成").wait_for()
        tasks = api("ListTasks")["tasks"]
        # A mount check during the outage may enqueue an extra recovery scan.
        assert {row["id"] for row in tasks if row.get("trigger") != "recovery"} == {task["id"], failed}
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
        assert download.value.suggested_filename == "MyMedia-诊断.json"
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
        page.get_by_role("button", name="管理本库").click()
        assert page.get_by_label("库名称").input_value()=="电影样例"
        assert page.locator(".shelfFields input:visible").evaluate_all("els=>new Set(els.map(e=>Math.round(e.getBoundingClientRect().left))).size") == 1
        page.set_viewport_size({"width":1280,"height":900})
        assert page.locator(".shelfFields input:visible").evaluate_all("els=>new Set(els.map(e=>Math.round(e.getBoundingClientRect().top))).size") == 1
        page.set_viewport_size({"width":390,"height":850})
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
        assert not page.get_by_role("button",name="文件查重").count()
        selected=page.locator('[aria-label^="选择 "][type=checkbox]').first
        selected.check()
        page.get_by_role("button", name="文件操作").click()
        findings = [
            dict(kind="解码异常", byteOffset=2048), dict(kind="冻结", at=3.25),
            dict(kind="不同步", offsetMs=-150), dict(kind="不同步", offsetMs=80),
        ]
        page.route("**/manage/deep/" + library, lambda route: route.fulfill(json=[
            dict(id="checked", path="test.mp4", status="done", stale=False,
                 due="2026-01-01T00:00:00Z", findings=findings)
        ]), times=1)
        page.get_by_text("全片深检",exact=True).click()
        for label in ["字节偏移 2048", "冻结 3.3 秒", "音轨提前150 毫秒", "音轨延后80 毫秒"]:
            page.get_by_text(label, exact=False).wait_for()
        choose(page.get_by_role("combobox", name="全库深检周期"), "cron")
        page.get_by_role("button", name="保存深检计划").click()
        page.get_by_text("请输入 Cron 表达式。").wait_for()
        choose(page.get_by_role("combobox", name="全库深检周期"), "7")
        choose(page.get_by_role("combobox", name="全库解码速率上限"), "1")
        page.get_by_role("button",name="保存深检计划").click()
        page.get_by_text("下次检查",exact=False).first.wait_for()
        choose(page.get_by_role("combobox", name="深检时间"), "60")
        page.get_by_role("button",name="提交深检").click()
        page.get_by_text("已加入深检队列。").wait_for()
        page.get_by_text("全片深检",exact=True).click()
        choose(page.get_by_role("combobox", name="操作范围"), "work")
        choose(page.get_by_role("combobox", name="操作方式"), "delete")
        page.get_by_role("button", name="预览文件清单").click()
        page.get_by_text("永久删除 · 1 个文件").wait_for()
        assert page.get_by_role("button",name="执行永久删除").is_disabled()
        page.get_by_role("button",name="取消预览").click()
        choose(page.get_by_role("combobox", name="操作范围"), "version")
        choose(page.get_by_role("combobox", name="操作方式"), "copy")
        page.get_by_role("button",name="预览文件清单").click()
        page.get_by_label("请输入“确认执行”").fill("确认执行")
        # Complete the real copy but lose its response. Only the journal
        # can tell the UI whether the server committed the operation.
        def lose_response(route):
            assert route.fetch().ok
            route.abort("connectionreset")

        page.route("**/manage/files/*/execute", lose_response, times=1)
        page.get_by_role("button",name="执行复制").click()
        page.get_by_text("未收到服务器响应。", exact=True).wait_for()
        page.get_by_text("近期操作显示本次已完成，共处理 1 个文件，无需重试。").wait_for()
        assert not selected.is_checked()
        assert sum(r.endswith("/execute") for r in requests) == 1
        if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
            page.screenshot(path=Path(dest) / "file-recovery.png")
        # Copy schedules a rescan. A running scan intentionally blocks undo.
        with psycopg.connect(url, autocommit=True) as db:
            for _ in range(150):
                if db.execute(
                    """SELECT dirty_at IS NULL AND NOT EXISTS (
                       SELECT FROM mymedia.scan WHERE library_id=l.id
                       AND status IN ('queued','running'))
                       FROM mymedia.library l WHERE id=%s""", (library,)
                ).fetchone()[0]:
                    break
                time.sleep(0.1)
            else:
                raise AssertionError("Copy rescan did not finish")
        page.get_by_text("复制 · 已完成",exact=False).click()
        page.get_by_role("button",name="预览撤销").click()
        page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
        page.get_by_role("button",name="执行永久删除").click()
        page.get_by_text("永久删除 · 已完成",exact=False).wait_for()
        assert list(a.rglob("*.mp4")) == [a / "test.mp4"]
        page.keyboard.press("Escape")
        page.get_by_role("button", name="重新扫描").click()
        page.get_by_text("扫描已提交，可在任务页查看。").wait_for()
        wait_for(api, "completed")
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
        page.get_by_text("扫描计划").click()
        page.get_by_label("优先级（-10 至 10）").fill("3")
        page.get_by_text("按条件扫描").click()
        page.get_by_text("任务已提交").wait_for()
        wait_for(api, "completed")
        page.get_by_role("button", name="扫描", exact=True).click()
        page.get_by_text("扫描已提交，可在任务页查看进度。").wait_for()
        assert not errors, errors
        if save:
            save()
        browser.close()
        print(
            "Browser OK: settings, permissions, schedules, stream sharing, filters, mobile width"
        )
