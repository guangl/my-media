"""Run with Chrome and Playwright after bun install in web/. No database required."""

from collections import Counter
from pathlib import Path
from subprocess import PIPE, Popen

from playwright.sync_api import expect, sync_playwright


def exercise(page, base):
    requests = Counter()
    page.on("request", lambda r: requests.update([r.url.rsplit("/", 1)[-1]]))
    page.add_init_script("window.commits = []")

    def counters():
        return Counter(page.evaluate("commits.splice(0).map(([id]) => id)"))

    page.goto(base + "setup")
    host = page.get_by_label("主机地址", exact=True)
    # Allow Vite to transform the initial dependency graph on a cold runner.
    host.focus(timeout=30000)
    print("mount", start := counters())
    assert start["Setup"] and start["Connection"]
    host.press_sequentially("mini.local", delay=25)
    expect(host).to_have_value("mini.local")
    print("typing", typing := counters())
    assert typing["Connection.render"] < len("mini.local")
    assert not typing["Setup.render"] and not requests["Configure"]
    page.get_by_label("端口", exact=True).fill("99999")
    page.get_by_text("测试连接", exact=True).click()
    page.get_by_text("请输入 1 至 65535 的端口").wait_for()
    print("validation", validation := counters())
    assert (
        validation["Connection"]
        and not validation["Setup.render"]
        and not requests["Configure"]
    )

    def send(path):
        assert page.request.post(base + "fixture/" + path).ok

    with page.expect_response("**/WatchTasks"):
        page.goto(base + "tasks?id=a")
    page.get_by_text("正在读取任务详情…").wait_for()
    detail = page.locator(".tasks .panel")

    def check(count, state):
        expect(detail).to_contain_text(f"已统计 {count} 个视频文件")
        expect(detail).to_contain_text(state)

    send("1/running/1")
    check(1, "扫描中")
    assert counters()["detail"]
    for count in range(2, 22):
        send(f"{count}/running/1")
        check(count, "扫描中")
    print("progress", progress := counters())
    assert progress == {
        "tasks": 20,
        "tasks.render": 20,
        "detail": 20,
        "detail.render": 20,
    }
    send("21/running/2")
    page.wait_for_function("commits.some(([id]) => id === 'tasks')")
    print("unrelated", unrelated := counters())
    assert unrelated == {"tasks": 1, "tasks.render": 1}
    assert requests["WatchTasks"] == 1
    with page.expect_response("**/WatchTasks", timeout=15000):
        send("disconnect")
        page.get_by_text("正在重连", exact=False).wait_for()
        expect(page.get_by_role("button", name="暂停")).to_be_disabled()
    send("22/completed/2")
    check(22, "已完成")
    counters()
    # Advance the other task to ensure the late snapshot reached React.
    send("20/running/3")
    page.wait_for_function("commits.some(([id]) => id === 'tasks')")
    check(22, "已完成")
    assert (
        requests["WatchTasks"] == 2
        and not requests["ListTasks"]
        and not requests["ManageTask"]
    )
    print("reconnected", requests["WatchTasks"], "list requests", requests["ListTasks"])


if not __debug__:
    raise RuntimeError("Assertions required")

with (
    Popen(
        ["node", "tests/profile.mjs"],
        cwd=Path(__file__).resolve().parents[1] / "web",
        stdout=PIPE,
        text=True,
    ) as server,
    sync_playwright() as playwright,
):
    try:
        base = next(
            line.strip()
            for line in server.stdout
            if line.startswith("http://127.0.0.1:")
        )
        browser = playwright.chromium.launch(channel="chrome")
        page = browser.new_page()
        page.set_default_timeout(8000)
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        exercise(page, base)
        assert not errors, errors
        browser.close()
    finally:
        server.terminate()
