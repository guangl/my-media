"""Run the real React views with controlled API responses in isolated Chrome."""

import json
import os
from pathlib import Path
from urllib.parse import urlsplit
from uuid import uuid4

from playwright.sync_api import sync_playwright

directory = Path(os.environ["MYMEDIA_WEB_COVERAGE"])
assets = Path(os.environ["MYMEDIA_WEB_DIR"]).resolve()
origin = "http://127.0.0.1:8787"
responses = {}
posts = []
errors = []
coverage_runs = []


def serve(route):
    request = route.request
    path = urlsplit(request.url).path
    if not request.url.startswith(origin + "/"):
        return route.abort()
    if path == "/scenarios.html" or path.startswith("/assets/"):
        target = (assets / path[1:]).resolve()
        assert target.is_relative_to(assets)
        return route.fulfill(path=target)
    if request.method != "GET":
        posts.append((path, request.post_data))
    data = responses.get((request.method, path), responses.get(path, 503))
    if data is None:
        return route.abort()
    if path == "/manage/harvest" and isinstance(data, dict):
        data = data.get(json.loads(request.post_data)["action"], 503)
    if isinstance(data, int):
        return route.fulfill(status=data, body="")
    if isinstance(data, str):
        return route.fulfill(body=data)
    return route.fulfill(json=data)


def mount(name, props=None, rpc=None, http=None):
    responses.clear()
    responses.update(http or {})
    posts.clear()
    page.evaluate("args => window.mount(...args)", [name, props or {}, rpc or {}])
    page.evaluate("() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))")
    assert not errors, errors


def check(*labels):
    for label in labels:
        try:
            page.wait_for_function("s => document.body.textContent.includes(s)", arg=label)
        except Exception:
            if page.get_by_text("Show Error", exact=True).count():
                click("Show Error")
            raise AssertionError((label, page.locator("body").inner_text()[:600], errors)) from None


def click(label):
    page.get_by_text(label, exact=True).first.click()


def select(label, option):
    page.get_by_role("combobox", name=label, exact=True).click()
    page.get_by_role("option", name=option, exact=True).click()


def playback():
    mount("Playing")
    check("播放状态不可用")
    stream = dict(
        id="a",
        title="测试",
        episode="2",
        season="1",
        idle=60,
        mode="other",
        buffer=None,
        rate=0,
        bytes=0,
        duration=0,
        position=0,
    )
    base = "/manage/playback"
    mount("Playing", http={base: [stream]})
    check("S1 E2", "未命名设备", "客户端版本未上报", "空闲 60 秒", "缓冲 未上报")
    page.once("dialog", lambda dialog: dialog.dismiss())
    click("终止播放")
    assert not posts
    page.once("dialog", lambda dialog: dialog.accept())
    click("终止播放")
    check("终止操作失败")
    responses[base + "/a/stop"] = 404
    responses[base] = []
    page.once("dialog", lambda dialog: dialog.accept())
    click("终止播放")
    check("暂无播放会话")
    assert len(posts) == 2 and not page.get_by_role("alert").count()


def jobs():
    base = "/manage/background"
    mount("BackgroundJobs")
    check("无法刷新后台任务")
    limit = dict(kind="subtitle", slots=1, idle=True, cooldown=10, retries=2, delay=30)

    def show(rows, **extra):
        data = dict(limits=[limit], recent=rows, pending=4, **extra)
        mount("BackgroundJobs", http={base: data})

    show([], playing=True)
    check("等待播放结束")
    show([], windows=[dict(kind="subtitle", cron="0 1 * * *", open=False, due="2026-01-01")])
    check("等待接单时段")
    show([], cooldownLeft=60)
    check("任务间隔中")
    show([])
    check("等待调度")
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
    check(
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
    check("全选")
    show([dict(task, control=str(i), source=str(i)) for i in range(101)])
    click("选择前 100 项")
    check("清空选择 (100)")
    assert page.locator(".jobEntry input:disabled").count() == 1

    for eta, label in [(0, "暂无剩余时间估计"), (5, "预计剩余 5 秒")]:
        mount(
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
        check(label, "查看前置任务", "最早重试时间", "fixture")


def snapshots():
    episodes = [dict(season=n, number=1, title=f"ep{n}", description="原文") for n in (0, 1, None)]
    record = dict(
        fields=dict(
            episodes=episodes,
            cover_url="https://example.invalid/art",
            score=dict(value=8, scale=10, count=4),
            tags=["中文"],
            more=dict(note="说明"),
            url="https://example.invalid/",
        ),
        sources=[dict(status="custom", provider="fixture")],
        field_sources={},
        localized_metadata={"zh": {"episodes/0/title": "译名", "episodes/0/description": "译文"}},
    )
    mount("SnapshotView", {"record": record})
    check("特别篇", "第 1 季", "ep0", "custom", "4 人")
    assert page.get_by_alt_text("作品封面").count() == 1
    select("查看语言", "zh")
    check("译名", "译文", "ep1")


def diagnostics():
    for health, data, label in [
        (500, {}, "诊断未完成"),
        ("bad", {}, "诊断未完成"),
        ("ok", 500, "诊断未完成"),
        ("ok", dict(database="connected", version="a"), "目录检查失败"),
        ("ok", dict(database="connected", version="b", directories=[], services=[]), "尚未添加媒体目录"),
        (
            "ok",
            dict(
                database="connected",
                services=[dict(provider="A", ok=True, ms=2), dict(provider="B", ok=False, ms=3)],
            ),
            "连接成功",
        ),
    ]:
        mount(
            "DiagnosticReport",
            http={
                "/healthz": health,
                "/manage/diagnostics": data,
                "/manage/release": dict(built="a", running="a", state="current", api=99),
            },
        )
        page.locator("summary").click()
        click("生成诊断报告")
        check(label)
    mount("Summary")
    page.locator("summary").click()
    check("暂时无法获取运行统计")
    data = dict(
        runtime=dict(cpuSeconds=1, cacheBytes=0, peakBytes=1, mediaBytes=0),
        latest=[],
        libraries=[dict(id="a", kind="movie", name="电影", duplicates=0, files=1)],
        providers=[],
        upgrades=[],
        alerts=[],
        background={},
        databaseBytes=0,
        release=dict(running="a", state="current", built="a"),
    )
    mount("Summary", dict(showRelease=True), http={"/manage/summary": data})
    page.locator("summary").first.click()
    check("暂无告警", "暂时无法读取磁盘容量", "未匹配资料 0")


library = dict(
    id="a",
    name="动画",
    kind="anime",
    roots=["/video"],
    language="zh-CN",
    unavailable=["/video"],
    cron="",
    naming="",
    idleOnly=False,
)
item = dict(
    id="a",
    revision="2",
    path="demo.mkv",
    title="demo",
    workKey="a",
    fields=[],
    series="demo",
    externalId="",
    provider="local",
    episode="",
    technical="",
    thumbnail="",
)


def setup():
    mount("Libraries", rpc=dict(listLibraries=None))
    check("读取媒体库失败")
    mount("Libraries", rpc=dict(listLibraries=dict(libraries=[library])))
    check("目录不可用")
    mount("Services", rpc=dict(services=None))
    check("读取服务配置失败", "检测失败")
    mount("DirectoryPicker", dict(value=[]))
    click("选择目录")
    check("无法读取 媒体根目录")
    tasks = [dict(id="p", library="电影", status="running"), dict(library="动画", status="failed")]
    rpc = dict(listTasks=dict(tasks=tasks), listLibraries=dict(libraries=[]), manageTask={})
    for cron, text in [
        ("10 4 * * *", "每天 04:10"),
        ("30 1 * * MON", "每周一 01:30"),
        ("*/5 * * * *", "自定义"),
    ]:
        mount("Schedule", dict(library=dict(library, cron=cron)), rpc)
        check(text)
        page.locator(".scheduleToggle").click()
        if "MON" in cron:
            select("星期", "周五")
            select("手动扫描的前置任务", "电影")
            click("按条件扫描")
            check("任务已提交")
            assert page.evaluate("requests.some(([k,v])=>k==='manageTask' && v.dependsOn==='p')")
        if cron.startswith("*"):
            check("Cron（北京时间）")
            click("保存计划")
            check("媒体库不存在")
    props = dict(data=dict(diagnostics="未检测到", missingTools=["FFmpeg"]), libraries=[library])
    mount("Review", props, dict(services=None))
    check("读取服务配置失败", "1 个库有目录不可用")
    for provider, label in [
        (None, "无法读取采集来源"),
        ("tmdb", "缺少 TMDB 凭据"),
        ("auto", "按字段自动补全"),
        ("custom", "custom"),
    ]:
        rules = dict(rules=dict(provider=provider)) if provider else None
        mount("Review", props, dict(rpc, services=dict(services=[]), checkPaths=None, scanRules=rules))
        click("核对媒体库配置")
        check(label, "请在任务页查看失败原因")
    mount("Review", props, dict(services=dict(services=[]), listTasks=None))
    click("核对媒体库配置")
    check("无法核对配置")


def overview():
    mount("Overview", rpc=dict(getStatus=None))
    check("无法连接服务器")
    mount("Overview", rpc=dict(getStatus=dict(initialized=False)))
    check("设置你的媒体服务器", "开始配置")
    rpc = dict(getStatus=dict(initialized=True, database="unavailable"), listTasks=None, listLibraries=None)
    mount("Overview", rpc=rpc)
    check("读取媒体库失败", "无法读取任务", "暂时无法读取磁盘容量")
    click("重新检测")
    tasks = [
        dict(id=status, status=status, library="电影", files=0, updated="2026-01-01")
        for status in ("failed", "running", "custom")
    ]
    mount(
        "Overview",
        rpc=dict(rpc, listLibraries=dict(libraries=[]), listTasks=dict(tasks=tasks)),
        http={"/manage/runtime": dict(disk=dict(total=100, free=2))},
    )
    check("添加第一个媒体库", "custom", "当前内存", "未知")
    mount("Completion", rpc=dict(listLibraries=None))
    check("读取媒体库失败")
    mount("Completion", rpc=dict(listLibraries=dict(libraries=[])))
    check("请先添加视频媒体库")
    mount("SettingsPage", rpc=dict(getStatus=None))
    check("重新连接")
    mount("SettingsPage", rpc=dict(getStatus=dict(initialized=False)))
    check("前往媒体库完成首次配置")


def captions():
    path = "/manage/subtitles/a"
    props = dict(library="a", item=item)
    mount("CaptionEvidence", props)
    check("无法读取画面核查结果")
    for automatic, detail, text in [
        (True, "3661.2 秒", "1:01:01"),
        (False, "12 秒", "未识别到足够"),
        (False, "未找到", "未找到"),
    ]:
        job = dict(review=True, status="done", automatic=automatic, detail=detail)
        mount("CaptionEvidence", props, http={path: dict(jobs=[job])})
        check(text)
    props = dict(library="a", work=item, selection=[], season="0")
    mount("SubtitleJobs", props)
    check("特别篇", "无法读取字幕任务")
    mount("SubtitleJobs", dict(props, season=""), http={path: dict(jobs=[], queued=3)})
    check("全部季", "暂无任务")
    click("重新检测本作品未检出项")
    check("已加入 3 个画面核查任务")
    mount("SubtitleJobs", dict(props, season="2", selection=[item]), http={path: dict(jobs=[], queued=1)})
    check("第 2 季")
    click("补全所选（1）")
    check("已加入 1 个任务")


def media():
    base = "/manage/deep/a"
    props = dict(library="a", item=item)
    mount("DeepChecks", props)
    click("全片深检")
    check("读取深检计划失败", "读取深检结果失败")
    select("深检时间", "1 小时后")
    click("提交深检")
    check("Error")
    assert json.loads(posts[-1][1])["delay"] == 60
    results = [
        dict(id="a", stale=True),
        dict(id="b", status="done", findings=[dict(kind="音轨", at=0, offsetMs=140)] * 500),
    ]
    plan = dict(revision=2, cron="0 3 * * *", rate=1, mibPerSecond=20)
    mount("DeepChecks", props, http={base: results, base + "/schedule": plan})
    click("全片深检")
    check("文件已变化", "延后140 毫秒", "仅保留前 500 个时间点")
    responses[base + "/schedule"] = 409
    click("保存深检计划")
    check("未保存")
    assert json.loads(posts[-1][1])["cron"] == plan["cron"]
    mount("Duplicates", dict(lib=library))
    click("轨道与版本对比")
    check("无法读取查重结果")
    mount("Versions", dict(library="a", selection=[item]))
    click("管理版本")
    check("无法读取版本")
    versions = [
        dict(item, manual=True, playable=False, info=dict(hdr="yes", resolution="720p")),
        dict(item, id="b", playable=True, info=dict(hdr="no")),
        dict(item, id="c", technical="未知格式"),
    ]
    path = "/manage/versions/a"
    mount("Versions", dict(library="a", selection=[item]), http={path: dict(versions=versions)})
    click("管理版本")
    check("没有符合条件的版本", "暂不可播放", "超出条件或参数不足", "HDR", "SDR", "未知格式")
    responses[path] = 409
    page.get_by_role("button", name="设为首选").nth(1).click()
    check("未保存")


def validation():
    cases = [
        ("<input required>", "valueMissing"),
        ("<textarea required></textarea>", "valueMissing"),
        ("<select required><option></option></select>", "valueMissing"),
        ("<input type=number min=2 value=1>", "rangeUnderflow"),
        ("<input type=number max=1 value=2>", "rangeOverflow"),
        ("<input type=number step=2 value=1 min=0>", "stepMismatch"),
        ("<input type=email value=no>", "typeMismatch"),
        ("<input type=url value=no>", "typeMismatch"),
        ("<input pattern='[0-9]' value=x>", "patternMismatch"),
    ]
    for html, key in cases:
        assert page.evaluate(
            """([html,key]) => {
              const form = document.createElement('form');
              document.body.append(form);
              form.innerHTML = html;
              const field = form.firstChild;
              let submitted = false;
              form.onsubmit = event => {event.preventDefault(); submitted = true};
              form.requestSubmit();
              const blocked = !submitted && field.validity[key] && !!field.validationMessage;
              form.remove();
              return blocked;
            }""",
            [html, key],
        ), html


def catalog():
    props = dict(lib=dict(library, kind="movie"), files=True, season="")
    mount("LibraryView", props, dict(catalog=None, scanRules=None))
    check("读取失败，请检查数据库连接。", "读取扫描规则失败")
    rows = [
        dict(item, reason="", provider="av", externalId="ABC", fields=[dict(key="date", value="2025")]),
        dict(item, id="b", path="/media/.private-video/movie.mp4", title="无编号"),
        dict(item, id="c", episode="2", state="queued", technical="旧摘要", videoResolution="1080p", measuredSeconds=120),
        dict(
            item,
            id="d",
            episode="3",
            state="running",
            thumbnail="/images/catalog/thumb.webp",
            fields=[dict(key="episodeSummary", value="分集简介"), dict(key="episodeTitle", value="重逢")],
        ),
    ]
    mount("LibraryView", props, dict(catalog=dict(items=rows), scanRules=None))
    check("ABC demo", "2025", "暂无封面", "S01 E02", "等待采集", "正在采集", "2 分钟", "分集简介", "重逢")

    # Keep the drawer mounted even after execution clears the catalog selection.
    base = "/manage/files/a"
    entry = dict(path="demo.mkv", target="/backup/demo.mkv", bytes=100, links=1)
    plan = dict(action="copy", files=[entry], token="catalog-copy", bytes=100)
    props["lib"]["roots"] = ["/video", "/backup"]
    mount("LibraryView", props, dict(catalog=dict(items=rows), scanRules=None),
          {base: [], ("POST", base): plan, base + "/execute": None})
    selected = page.locator('[data-item-id="a"] input[type=checkbox]')
    selected.check()
    click("文件操作")
    select("目标目录", "/backup")
    click("预览文件清单")
    check("demo.mkv → /backup/demo.mkv")
    payload = json.loads(posts[-1][1])
    assert payload["action"] == "copy" and payload["root"] == 1
    assert payload["items"] == [dict(id="a", revision=2)]
    page.get_by_label("请输入“确认执行”").fill("确认执行")
    click("执行复制")
    check("未收到服务器响应", "在库内勾选文件后", "切勿直接重试")
    assert not selected.is_checked()
    page.keyboard.press("Escape")
    page.get_by_role("dialog", name="文件操作").wait_for(state="detached")
    click("文件操作")
    check("切勿直接重试")
    assert len([p for p, _ in posts if p.endswith("/execute")]) == 1

    # Reload the whole application, not just the drawer. Keep Istanbul counters
    # from both documents and use a fresh preview token for the same file.
    coverage_runs.append(page.evaluate("window.__coverage__"))
    page.reload()
    page.wait_for_function("() => !!window.mount")
    rpc = dict(catalog=dict(items=rows), scanRules=None)
    mount("LibraryView", props, rpc, {base: [], ("POST", base): dict(plan, token="retry")})
    selected.check()
    click("文件操作")
    check("切勿直接重试")
    click("预览文件清单")
    page.get_by_label("请输入“确认执行”").fill("确认执行")
    assert page.get_by_role("button", name="执行复制").is_disabled()
    assert not any(p.endswith("/execute") for p, _ in posts)
    click("取消预览")
    responses[base] = [dict(id="catalog-copy", action="copy", status="done", count=1, files=[entry])]
    click("刷新记录")
    check("共处理 1 个文件，无需重试")
    click("预览文件清单")
    page.get_by_label("请输入“确认执行”").fill("确认执行")
    assert page.get_by_role("button", name="执行复制").is_enabled()
    assert not any(p.endswith("/execute") for p, _ in posts)


def pending_file_operation():
    base = "/manage/files/a"
    props = dict(lib=library, selection=[item])
    entry = dict(item=item["id"], path=item["path"], bytes=100, links=1)
    plan = dict(token=str(uuid4()), action="delete", files=[entry], bytes=100, reclaimable=100)

    def preview():
        click("文件操作")
        select("操作方式", "永久删除")
        click("预览文件清单")
        page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
        return page.get_by_role("button", name="执行永久删除")

    mount("FileActions", props, http={base: [], ("POST", base): plan})
    execute = preview()
    page.evaluate("""() => {
        window.saveItem = Storage.prototype.setItem;
        Storage.prototype.setItem = () => { throw new DOMException('QuotaExceededError') };
    }""")
    execute.click()
    check("无法保存操作编号，未提交")
    assert not any(path.endswith("/execute") for path, _ in posts)
    page.evaluate("() => { Storage.prototype.setItem = window.saveItem }")

    # Leave fetch pending: no error handler has had a chance to save the token.
    endpoint = origin + base + "/execute"
    held = []
    page.route(endpoint, lambda route: held.append(route))
    with page.expect_request(endpoint):
        execute.click()
    coverage_runs.append(page.evaluate("window.__coverage__"))
    assert len(held) == 1
    page.reload()
    page.unroute(endpoint)
    page.wait_for_function("() => !!window.mount")
    mount("FileActions", dict(lib=dict(library, id="b"), selection=[item]),
          http={"/manage/files/b": [], ("POST", "/manage/files/b"): dict(plan, token=str(uuid4()))})
    assert preview().is_enabled()
    mount("FileActions", props, http={base: [], ("POST", base): dict(plan, token=str(uuid4()))})
    assert preview().is_disabled()
    check("切勿直接重试")
    click("取消预览")
    responses[base] = [dict(id=plan["token"], action="delete", status="interrupted", count=0, files=[entry])]
    click("刷新记录")
    check("请逐项核对磁盘")
    click("已核对磁盘，解除本次操作的重试限制")
    mount("FileActions", props, http={base: [], ("POST", base): dict(plan, token=str(uuid4()))})
    assert preview().is_enabled()
    assert not any(path.endswith("/execute") for path, _ in posts)


def harvest():
    props = dict(lib=dict(library, roots=["/media/.private-video"], language=""), selection=[item])
    mount("HarvestDesk", props)
    click("采集完成后自动保存到服务端数据目录")
    check("导出内容与命名")
    draft = "电影：星河\n电影：远山"
    page.get_by_label("每行一部作品").fill(draft)
    click("预览清单")
    check("已选 2 / 2 部")
    page.get_by_role("checkbox", name="远山").uncheck()
    check("已选 1 / 2 部")
    click("批次与历史")
    check("读取任务失败")
    click("新增采集")
    check("已选 1 / 2 部", "导出内容与命名")
    assert page.get_by_label("每行一部作品").input_value() == draft
    assert not page.get_by_role("checkbox", name="远山").is_checked()
    jobs = [
        dict(
            id=str(i),
            status="failed",
            output=status,
            note="匹配异常",
            candidates=[],
            request=dict(kind="movie", query="影片" + str(i), targets=[dict(id="a")]),
            total=3,
        )
        for i, status in enumerate(["pending", "failed", "out.zip"])
    ]
    mount("HarvestDesk", props, http={"/manage/harvest": dict(list=jobs, settings=dict(ai=False))})
    click("批次与历史")
    check("正在导出", "导出失败", "已导出")
    for i, label in enumerate(["等待生成", "自动导出失败，请手动下载", "out.zip"]):
        page.get_by_text("纠正匹配", exact=True).nth(i).click()
        check("影片" + str(i), "1 个文件", label, "匹配异常")
        click("返回列表")


def preferences():
    rpc = dict(
        getStatus=dict(initialized=True, diagnostics="", cacheMib=0, cacheGib=1, serverName="demo"),
        listLibraries=None,
        services=None,
    )
    mount("SettingsPage", rpc=rpc)
    check("无法读取媒体库配置")
    for lib, label in [
        (dict(library, naming="{flat}{title}", roots=["/media/.private-video"]), "保留原文件名"),
        (dict(library, naming="{title}{clean}{custom}", kind="movie"), "自动创建片名目录。"),
        (dict(library, naming="{title}"), "自动创建片名和季目录。"),
    ]:
        rpc["listLibraries"] = dict(libraries=[lib])
        mount("SettingsPage", rpc=rpc)
        check(label)


def file_actions():
    base = "/manage/files/a"
    props = dict(lib=dict(library, roots=["/video", "/backup"]), selection=[item])
    mount("FileActions", props)
    click("文件操作")
    check("无法读取操作记录")
    click("预览文件清单")
    check("操作失败")
    entry = dict(item=item["id"], path=item["path"], bytes=100, links=1)
    plan = dict(action="delete", files=[entry], token=str(uuid4()), bytes=100, reclaimable=100, exclusive=True)
    history = [dict(id="move", action="move", status="done", count=1, files=[entry], reversible=True)]
    mount("FileActions", props, http={base: history, ("POST", base): plan, base + "/execute": None,
                                      "/manage/versions/a": dict(versions=[item])})
    click("文件操作")
    click("移动 · 已完成 · 已处理 1 个")
    click("预览撤销")
    check("操作失败")
    select("目标目录", "/backup")
    select("目标目录", "/backup")
    assert page.get_by_role("combobox", name="目标目录", exact=True).input_value() == "/backup"
    select("操作范围", "本集所有版本")
    select("操作方式", "永久删除")
    click("预览文件清单")
    check("按独占空间估算", "永久删除无法恢复")
    assert json.loads(posts[-1][1])["scope"] == "episode"
    button = page.get_by_role("button", name="执行永久删除")
    assert button.is_disabled()
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    # Deliver two activations in the same turn, then reconcile the lost reply
    # against the exact preview token instead of resubmitting the operation.
    button.evaluate("button => {button.click(); button.click()}")
    check("未收到服务器响应", "切勿直接重试")
    responses[("POST", base)] = 503
    click("预览文件清单")
    check("操作失败", "切勿直接重试")
    click("移动 · 已完成 · 已处理 1 个")
    click("预览撤销")
    check("操作失败", "切勿直接重试")
    progress = dict(id=plan["token"], action="delete", status="running", count=0, files=[])
    responses[base] = [progress, *history]
    click("刷新记录")
    check("本次操作仍在执行")
    responses[("POST", base)] = dict(plan, token=str(uuid4()))
    click("预览文件清单")
    check("永久删除无法恢复", "勿重复提交")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    click("取消预览")
    progress.update(status="done", count=1)
    click("刷新记录")
    check("未核实删除回执")
    click("已核对磁盘，解除本次操作的重试限制")
    assert len([p for p, _ in posts if p.endswith("/execute")]) == 1

    # The next operation may proceed only after the history check succeeds.
    responses[base] = 503
    click("预览文件清单")
    check("无法读取操作记录")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    click("取消预览")
    responses[base] = [dict(progress, id="other", status="running"), progress]
    click("预览文件清单")
    check("另有文件操作正在执行")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    click("取消预览")
    responses[base] = [progress]
    click("预览文件清单")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    click("执行永久删除")
    check("切勿直接重试")
    assert [json.loads(body)["token"] for path, body in posts if path.endswith("/execute")] == [plan["token"], responses[("POST", base)]["token"]]
    responses[base] = 503
    click("刷新记录")
    check("无法读取操作记录")
    release = page.get_by_role("button", name="已核对磁盘，解除本次操作的重试限制")
    assert not release.count()
    responses[base] = [progress]
    click("刷新记录")
    release.click()
    responses[("POST", base)] = dict(plan, token=str(uuid4()))
    responses[base + "/execute"] = dict(completed=1, verifiedDelete=responses[("POST", base)]["token"])
    click("预览文件清单")
    assert button.is_disabled()
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    click("执行永久删除")
    check("已处理 1 个文件，媒体库将重新扫描。")
    assert not release.count()

    # Exercise the nested cleanup drawer. The parent must stay mounted until
    # the user has seen the outcome, then clear the stale selection on close.
    group = dict(kind="exact", files=[item, dict(item, id="b", path="backup.mkv")])
    mount("Duplicates", dict(lib=library), http={
        "/manage/duplicates/a": dict(total=1, failed=0, ignored=[], groups=[group]),
        base: [], ("POST", base): plan, base + "/execute": None,
    })
    click("轨道与版本对比")
    selected = page.get_by_role("checkbox", name="demo.mkv")
    selected.check()
    click("核对清理清单")
    click("预览文件清单")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    click("执行永久删除")
    check("切勿直接重试")
    responses[("POST", base)] = 503
    click("预览文件清单")
    check("操作失败", "切勿直接重试")
    responses[("POST", base)] = dict(plan, token=str(uuid4()))
    click("预览文件清单")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    click("取消预览")
    responses[base] = [dict(progress, status="running", count=0)]
    click("刷新记录")
    check("本次操作仍在执行")
    click("预览文件清单")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    click("取消预览")
    responses[base] = [progress]
    click("刷新记录")
    check("未核实删除回执")
    click("已核对磁盘，解除本次操作的重试限制")
    page.keyboard.press("Escape")
    page.get_by_text("核对清理清单", exact=True).wait_for(state="hidden")
    assert selected.is_visible() and not selected.is_checked()
    assert len([p for p, _ in posts if p.endswith("/execute")]) == 1

    props.update(stream=2, selection=[item, dict(item, id="b", path="backup.mp4")])
    plan.update(action="extract", files=[dict(entry, target="demo.srt", track=dict(convert_text=True))])
    mount("FileActions", props, http={base: [], ("POST", base): plan})
    click("预览提取轨道")
    check("提取第 3 条", "backup.mp4")
    click("预览文件清单")
    check("文本字幕将转为 SRT", "demo.mkv → demo.srt")
    assert json.loads(posts[-1][1])["track"] == 2
    click("取消预览")
    check("预览文件清单")
    page.keyboard.press("Escape")
    page.get_by_text("预览文件清单").wait_for(state="hidden")


def details():
    for kind, changes, label in [
        ("movie", dict(provider="av", externalId="XYZ"), "XYZ"),
        ("movie", dict(path="/media/.private-video/clip.mp4"), "clip.mp4"),
        ("anime", dict(episode="3", series=""), "第 3 集"),
    ]:
        row = dict(
            item,
            refreshFailed=True, reason="来源暂时不可用",
            state="queued",
            season="",
            locked=[],
            playable=True,
            fields=[dict(key=key, value="测试简介") for key in ("summary", "episodeSummary")],
            **changes,
        )
        props = dict(lib=dict(library, kind=kind), initial=row, files=True, season="")
        mount("LibraryView", props, dict(catalog=dict(items=[row]), scanRules=None))
        check("正在更新资料", "来源暂时不可用", label, "测试简介")


def catalog_detail_actions():
    row = dict(item, reason="", state="indexed", locked=[], playable=True, season="")
    props = dict(lib=dict(library, kind="movie"), initial=row, files=True, season="")
    mount("LibraryView", props, dict(catalog=dict(items=[row]), scanRules=None, changeItems=dict(affected=1)))
    click("刷新影片资料")
    changes = [args for method, args in page.evaluate("window.requests") if method == "changeItems"]
    assert changes == [dict(libraryId=library["id"], action="refresh", ids=[row["id"]], revisions=[row["revision"]],
                            refreshIdentities=[dict(path=row["path"],workKey=row["workKey"],season="",episode="")])]

    props["lib"] = dict(library, kind="novel")
    contents = dict(items=[row], contents=[dict(title="序章", line=12)], total=101)
    mount("LibraryView", props, dict(catalog=contents, scanRules=None))
    check("章节 · 101", "序章", "第 12 行")
    click("下 100 项")
    page.get_by_text("上 100 项", exact=True).first.click()
    requests = [args for method, args in page.evaluate("window.requests") if method == "catalog" and "contentsId" in args]
    assert [args["offset"] for args in requests][:2] == [0, 100]
    assert all(args["contentsId"] == row["id"] and args["libraryId"] == library["id"] for args in requests)


def unavailable():
    mount("Catalog", rpc=dict(listLibraries=None))
    check("无法读取媒体库")
    mount("Catalog", rpc=dict(listLibraries=dict(libraries=[])))
    check("请先创建媒体库。")
    rpc = dict(listLibraries=dict(libraries=[library]), catalog=dict(items=[]), scanRules=None)
    mount("Catalog", dict(lib="a", item="removed", work="old", files=True, season=""), rpc)
    check("当前条目已不可用。")
    calls = page.evaluate("window.requests")
    assert any(args.get("itemIds") == ["removed"] for method, args in calls if method == "catalog")
    assert any(
        args.get("criteria") == [dict(key="workKey", value="old")]
        for method, args in calls
        if method == "catalog"
    )
    for result, label in [(dict(items=[]), "没有匹配的条目"), (None, "查询失败，请重试。")]:
        mount("Completion", rpc=dict(rpc, catalog=result))
        select("处理范围", "指定文件")
        page.get_by_label("搜索补全对象").fill("空目录")
        click("查找")
        check(label)


def managed():
    rows = [dict(provider="tmdb", endpoint="", hasSecret=True), dict(provider="redis", endpoint="")]
    for enabled, label in [(True, "候选缓存已启用"), (False, "候选缓存未启用")]:
        pg = dict(
            redisManaged=True, redisEnabled=enabled, host="localhost", port=5432, user="demo", database="test"
        )
        mount("Services", rpc=dict(services=dict(services=rows)), http={"/manage/connections": pg})
        check("由 MYMEDIA_REDIS_URL 管理", label, "由 Docker Compose 环境变量")


with sync_playwright() as pw:
    browser = pw.chromium.launch(channel="chrome", headless=True)
    page = browser.new_page()
    page.set_default_timeout(10000)
    page.on("pageerror", lambda err: errors.append(str(err)))
    page.route("**/*", serve)
    page.goto(origin + "/scenarios.html")
    page.wait_for_function("() => !!window.mount")
    for case in (
        unavailable,
        managed,
        file_actions,
        details,
        catalog_detail_actions,
        catalog,
        pending_file_operation,
        harvest,
        preferences,
        setup,
        overview,
        captions,
        media,
        validation,
        playback,
        jobs,
        snapshots,
        diagnostics,
    ):
        case()
        assert not errors, errors
        print(case.__name__, "OK", flush=True)
    coverage_runs.append(page.evaluate("window.__coverage__"))
    (directory / "scenarios.json").write_text(json.dumps(coverage_runs))
    browser.close()
