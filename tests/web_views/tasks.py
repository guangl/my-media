import json

from playwright.sync_api import expect

from .harness import Scenario


def scan_tasks(ui: Scenario):
    ui.mount("Tasks", dict(id="a"), rpc=dict(watchTasks=None))
    ui.check("无法获取最新状态，正在重连")
    running = dict(
        id="a",
        library="动画",
        trigger="custom",
        status="running",
        files=2,
        attempts=1,
        speed=5,
        updated="2026-01-01T12:00:00Z",
    )
    failed = dict(running, library="电影", id="b", status="failed")
    rpc = dict(watchTasks=[running, failed], manageTask={})
    ui.mount("Tasks", dict(id="a"), rpc)
    ui.check("custom", "动画 · 扫描中")
    ui.click("暂停")
    assert ui.calls("manageTask") == [dict(action="pause", id="a", ids=[])]
    ui.mount("Tasks", dict(id="b"), rpc)
    ui.click("重试")
    assert ui.calls("manageTask") == [dict(action="retry", id="b", ids=[])]
    ui.mount("Tasks", dict(id="gone"), rpc)
    ui.check("最近任务中未找到此记录")


def queue_paging(ui: Scenario):
    page = ui.page
    path = "/manage/background"
    next_page = path + "?kind=subtitle&bucket=running&offset=100"
    task = dict(kind="subtitle", status="running", available=101, updated="2026-01-01")
    rows = [dict(task, control=str(i), source=f"clip-{i}") for i in range(101)]
    ui.mount("BackgroundJobs", http={path: dict(limits=[], recent=rows[:100]), next_page: 503})
    selected = page.get_by_role("checkbox", name="选择 clip-0", exact=True)
    selected.check()
    page.locator(".jobEntry").last.scroll_into_view_if_needed()
    ui.check("加载失败，点击重试")

    # Retry the same page. An overlapping row must not reset the user's selection.
    ui.responses[next_page] = dict(limits=[], recent=rows[99:])
    ui.click("加载失败，点击重试")
    ui.check("clip-100")
    assert page.locator(".jobEntry").count() == 101 and selected.is_checked()

    # A reason counts only loaded failures, even when a queued retry has the same detail.
    next_page = path + "?kind=subtitle&bucket=attention&offset=100"
    failed = dict(task, status="failed", detail="画面核查 1/6 · 服务超时")
    retry = dict(failed, status="queued", source="waiting", control="wait", available=1)
    first = dict(failed, source="first", control="a")
    last = dict(failed, source="last", control="b", detail="画面核查 4/6 · 服务超时")
    rows = [retry, first, dict(failed, source="read-only", control=None)]
    rows.extend(
        dict(failed, source=f"error-{i}", control=str(i), detail=f"错误 {i % 4}")
        for i in range(98)
    )
    ui.mount("BackgroundJobs", http={path: dict(limits=[], recent=rows), next_page: 503})
    ui.check("仅统计已加载的 100 项失败任务")
    page.get_by_role("checkbox", name="选择 waiting").check()
    ui.click("全部原因 (5)")
    ui.click("2 项 · 画面核查 · 服务超时")
    ui.click("收起原因")
    ui.check("选择可重试项 (1)")
    assert page.locator(".jobEntry").count() == 2 and not ui.posts
    ui.click("加载更多需要处理的任务")
    ui.check("加载失败，点击重试")
    ui.responses[next_page] = dict(limits=[], recent=[first, last])
    ui.click("加载失败，点击重试")
    ui.check("3 项 · 画面核查 · 服务超时", "选择可重试项 (2)")
    ui.click("选择可重试项 (2)")
    ui.check("清空选择 (2)")
    assert not ui.posts
    ui.responses[path] = dict(limits=[], recent=[retry])
    ui.click("重试")
    ui.check("已加载的任务中没有此类失败")
    assert len(ui.posts) == 1
    assert json.loads(ui.posts[0][1]) == dict(action="retry", kind="subtitle", tokens=["a", "b"])
    ui.click("全部任务")
    ui.check("waiting")
    assert not page.get_by_role("group", name="按失败原因筛选").count()


def jobs(ui: Scenario):
    page = ui.page
    base = "/manage/background"
    ui.mount("BackgroundJobs")
    ui.check("无法刷新后台任务")
    limit = dict(kind="subtitle", slots=1, idle=True, cooldown=10, retries=2, delay=30)

    def show(rows, **extra):
        data = dict(limits=[limit], recent=rows, pending=4, **extra)
        ui.mount("BackgroundJobs", http={base: data})

    show([], playing=True)
    ui.check("等待播放结束")
    show([], windows=[dict(kind="subtitle", cron="0 1 * * *", open=False, due="2026-01-01")])
    ui.check("等待接单时段")
    ui.responses[("POST", base)] = 503
    ui.click("调度设置")
    page.get_by_label("Cron 表达式").fill("  0 2 * * *  ")
    minutes = page.get_by_role("spinbutton", name="持续时间（分钟）")
    minutes.fill("")
    ui.click("保存时段")
    assert not ui.posts
    minutes.fill("89")
    page.get_by_role("button", name="增加持续时间（分钟）").click()
    expect(minutes).to_have_value("90")
    assert not ui.posts
    ui.click("保存时段")
    expect(page.get_by_role("alert")).to_have_text("更改未完成。")
    assert json.loads(ui.posts[-1][1]) == dict(kind="subtitle", cron="0 2 * * *", minutes=90)
    show([], cooldownLeft=60)
    ui.check("任务间隔中")
    show([])
    ui.check("等待调度")
    task = dict(kind="subtitle", status="running", detail="", updated="2026-01-01")
    rows = [
        dict(task, source="clip", phase="frame_review", progress=2, total=8, elapsed=2, control="a"),
        dict(task, source="old", control="a"),
        dict(task, source="pending", elapsed=5, typical=25, blocked=True, scanning=True),
        dict(task, source="new"),
        dict(task, source="used", elapsed=20),
        dict(task, source="retry", status="queued", retry_at="2026-01-01", control="b"),
        dict(task, source="finished", status="completed"),
        dict(task, source="failed", status="unexpected"),
        dict(task, source="other", kind="deep"),
    ]
    show(rows)
    ui.check(
        "画面核查",
        "2 / 8",
        "预计剩余 6 秒",
        "按历史估算剩余 20 秒",
        "已用 20 秒",
        "等待前置任务完成",
        "扫描结束后核查画面",
        "自动重试",
        "unexpected",
        "已完成",
    )
    assert page.locator(".jobEntry").count() == 7
    box = page.get_by_role("checkbox", name="选择 clip")
    box.check()
    box.uncheck()
    ui.check("全选")
    show([dict(task, control=str(i), source=str(i)) for i in range(101)])
    ui.click("选择前 100 项")
    ui.check("清空选择 (100)")
    assert page.locator(".jobEntry input:disabled").count() == 1

    waiting = dict(
        task,
        kind="metadata",
        detail="稍后重试",
        source="",
        status="queued",
        retry_at="2026-01-01",
        control="metadata",
    )
    ui.mount(
        "BackgroundJobs",
        http={
            base: dict(
                limits=[dict(limit, kind="metadata", idle=False)],
                recent=[waiting],
                pending=1,
            )
        },
    )
    ui.select("后台类型", "元数据刷新")
    ui.check("播放时降至一项", "自动重试")
    assert page.locator(".jobEntry strong").inner_text() == "元数据刷新"
    assert page.get_by_text("稍后重试", exact=True).count() == 1

    for eta, label in [(0, "暂无剩余时间估计"), (5, "预计剩余 5 秒")]:
        ui.mount(
            "StackDetail",
            {
                "task": dict(
                    task,
                    updated="2026-01-01",
                    speed=3,
                    etaSeconds=eta,
                    trigger="fixture",
                    dependsOn="x",
                    retryAt="2026-01-01",
                )
            },
        )
        ui.check(label, "查看前置任务", "最早重试时间", "fixture")
