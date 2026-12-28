import json

from playwright.sync_api import expect

from .harness import Scenario


def scan_tasks(ui: Scenario):
    page = ui.page
    props = dict(id="", status="all")
    ui.mount("Tasks", props, rpc=dict(watchTasks=None))
    ui.check("无法获取最新状态，正在重连")
    ui.mount("Tasks", props, rpc=dict(watchTasks=[]))
    ui.check("还没有扫描记录")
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
    ui.mount("Tasks", props, rpc)
    ui.check("custom", "全选可操作任务（2）")
    first = page.get_by_role("checkbox", name="选择 动画")
    first.check()
    first.uncheck()
    assert not page.get_by_text("批量暂停（1）").count()
    page.get_by_role("checkbox", name="全选可操作任务（2）").check()
    ui.click("批量重试（1）")
    page.get_by_text("批量重试（1）").wait_for(state="hidden")
    assert first.is_checked() and not page.get_by_role("checkbox", name="选择 电影").is_checked()
    assert ui.calls("manageTask") == [dict(action="retry", id="", ids=["b"])]
    ui.mount("Tasks", dict(props, id="b"), rpc)
    ui.click("重试")
    assert ui.calls("manageTask") == [dict(action="retry", id="b", ids=[])]
    ui.mount("Tasks", dict(props, id="gone"), rpc)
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
