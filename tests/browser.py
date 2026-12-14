"""Run against a new disposable database after building the Web UI."""

from pathlib import Path
from tempfile import TemporaryDirectory

import psycopg
from harness import server, url, wait_for
from playwright.sync_api import sync_playwright
from psycopg.conninfo import conninfo_to_dict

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
    (a / "test.mp4").touch()
    with server(root, 1, MYMEDIA_DATABASE_URL="", MYMEDIA_SCAN_RETRIES="0") as api:
        browser = playwright.chromium.launch(channel="chrome", headless=True)
        page = browser.new_page(viewport={"width": 390, "height": 850})
        page.set_default_timeout(8000)
        requests = []
        errors = []
        page.on("request", lambda r: requests.append(r.url))
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(api.base + "/setup")
        config = conninfo_to_dict(url)
        host = page.get_by_label("主机地址", exact=True)
        host.wait_for()
        page.evaluate("""() => {
            window.keyDelays = []
            window.changes = 0
            new MutationObserver(records=>window.changes+=records.length)
             .observe(document.querySelector('fieldset'),{childList:true,subtree:true})
            addEventListener('input',()=>{const now=performance.now();requestAnimationFrame(()=>window.keyDelays.push(performance.now()-now))})
        }""")
        host.press_sequentially(config["host"], delay=12)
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
        page.get_by_text("系统设置与服务连接").click()
        page.get_by_label("服务器名称").fill("媒体中心")
        page.get_by_label("同时扫描的媒体库上限").select_option("2")
        page.get_by_text("保存系统设置").click()
        page.get_by_text("设置已保存").wait_for()
        assert api("GetStatus")["scanLimit"] == 2
        page.get_by_label("服务", exact=True).select_option("tmdb")
        page.get_by_label("访问令牌或 API Key").fill("test-only")
        page.get_by_text("保存连接", exact=True).click()
        page.get_by_text("配置已保存", exact=True).wait_for()
        page.get_by_label("采集来源").select_option("tmdb")
        page.get_by_label("媒体库名称").fill("电影样例")
        page.get_by_label("媒体目录", exact=True).fill(str(a))
        page.get_by_text("检查目录权限").click()
        page.get_by_text("· 可读", exact=False).wait_for()
        page.get_by_text("创建并扫描").click()
        task = wait_for(api, "completed")
        library = api("ListLibraries")["libraries"][0]["id"]
        assert api("Catalog", {"libraryId": library})["provider"] == "tmdb"
        page.get_by_text("扫描计划与命名").click()
        page.get_by_label("Cron（北京时间）").fill("0 3 * * *")
        page.get_by_text("保存计划", exact=True).click()
        page.get_by_text("计划和命名模板已保存").wait_for()
        assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
        page.goto(api.base + "/tasks?status=completed")
        page.get_by_role("link", name="电影样例").click()
        page.get_by_text("已统计 1 个视频文件").wait_for()
        assert sum(r.endswith("/WatchTasks") for r in requests) == 1
        assert task["id"] in page.url
        page.reload()
        page.get_by_text("返回列表").click()
        assert "status=completed" in page.url
        assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
        page.goto(api.base + "/tasks?status=bogus")
        page.get_by_role("link", name="电影样例").wait_for()
        assert page.get_by_label("任务状态").input_value() == "all"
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
        assert len(api("ListTasks")["tasks"]) == 2
        assert all(r.startswith(api.base + "/") for r in requests)
        assert not errors, errors
        browser.close()
        print(
            "Browser OK: settings, permissions, schedules, stream sharing, filters, mobile width"
        )
