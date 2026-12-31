import csv
import json

from playwright.sync_api import expect

from .fixtures import item, library
from .harness import Scenario


def video_search(ui: Scenario):
    page = ui.page
    props = dict(data=dict(kinds=["movie"], people=[], shows={}), kind="movie", busy=True)
    ui.mount("VideoSearch", props)
    modes = page.get_by_role("group", name="搜索方式")
    title = page.get_by_role("textbox", name="作品名称")
    clear = page.get_by_role("button", name="清空搜索内容")
    expect(title).to_be_disabled()
    for label in ("按片名", "按导演", "按演员"):
        expect(modes.get_by_role("button", name=label)).to_be_disabled()

    discover = "/api/subscriptions/discover"
    people = "/api/subscriptions/people"
    ui.mount("VideoSearch", dict(props, busy=False), http={discover: [], people: []})
    title.fill("  夜航  ")
    title.press("Enter")
    ui.check("没有匹配的作品")
    clear.click()
    expect(title).to_be_focused()
    expect(title).to_have_value("")
    expect(page.get_by_text("没有匹配的作品")).to_have_count(0)

    for label in ("导演", "演员"):
        button = modes.get_by_role("button", name="按" + label)
        button.click()
        expect(button).to_have_attribute("aria-pressed", "true")
        expect(modes.get_by_role("button", pressed=True)).to_have_count(1)
        name = page.get_by_role("textbox", name=label + "姓名")
        expect(name).to_have_value("")
        name.fill("  林泽  ")
        name.press("Enter")
        ui.check("没有匹配的" + label)
    name.press("Escape")
    expect(name).to_have_value("")
    expect(page.get_by_text("没有匹配的演员")).to_have_count(0)
    expect(page.get_by_role("button", name="搜索", exact=True)).to_be_disabled()
    assert [(path, json.loads(body)) for path, body in ui.posts] == [
        (discover, dict(kind="movie", q="夜航")),
        (people, dict(op="search", kind="movie", role="director", q="林泽")),
        (people, dict(op="search", kind="movie", role="actor", q="林泽")),
    ]


def captions(ui: Scenario):
    path = "/manage/subtitles/a"
    props = dict(library="a", item=item)
    ui.mount("CaptionEvidence", props)
    ui.check("无法读取画面核查结果")
    for automatic, detail, text in [
        (True, "3661.2 秒", "1:01:01"),
        (False, "12 秒", "未识别到足够"),
        (False, "未找到", "未找到"),
    ]:
        job = dict(review=True, status="done", automatic=automatic, detail=detail)
        ui.mount("CaptionEvidence", props, http={path: dict(jobs=[job])})
        ui.check(text)
    props = dict(library="a", work=item, selection=[], season="0")
    ui.mount("SubtitleJobs", props)
    ui.check("特别篇", "无法读取字幕任务")
    ui.mount("SubtitleJobs", dict(props, season=""), http={path: dict(jobs=[], queued=3)})
    ui.check("全部季", "暂无任务")
    ui.click("重新检测本作品未检出项")
    ui.check("已加入 3 个画面核查任务")
    ui.mount("SubtitleJobs", dict(props, season="2", selection=[item]), http={path: dict(jobs=[], queued=1)})
    ui.check("第 2 季")
    ui.click("补全所选（1）")
    ui.check("已加入 1 个任务")


def probe_and_versions(ui: Scenario):
    page = ui.page
    base = "/manage/deep/a"
    props = dict(library="a", item=item)
    ui.mount("DeepChecks", props)
    ui.click("全片深检")
    ui.check("读取深检计划失败", "读取深检结果失败")
    ui.select("深检时间", "1 小时后")
    ui.click("提交深检")
    ui.check("Error")
    assert json.loads(ui.posts[-1][1])["delay"] == 60
    due = "2026-11-20T00:00:00Z"
    result = dict(status="done", due=due, stale=False, findings=[])
    results = [
        dict(result, id="a", path="/剧/旧.mkv", stale=True, findings=[dict(kind="冻结", at=10)]),
        dict(result, id="b", path="/剧/ABC.mkv", findings=[dict(kind="音轨", at=0, offsetMs=140)] * 500),
        dict(result, id="c", path="/剧/正常.mkv"),
        dict(result, id="d", path="/剧/失败.mkv", status="failed"),
        dict(result, id="e", path='/剧/abc,"新".mkv',
             findings=[dict(kind="黑屏", at=1), dict(kind="静音", at=2)]),
    ]
    plan = dict(revision=2, cron="0 3 * * *", rate=1, mibPerSecond=20)
    ui.mount("DeepChecks", props, http={base: results, base + "/schedule": plan})
    ui.click("全片深检")
    ui.check("文件已变化", "延后140 毫秒", "仅保留前 500 个时间点", "待排查 4 个")
    ui.click("展开其余 497 个片段")
    ui.click("收起片段")
    search = page.get_by_role("textbox", name="按文件路径搜索")
    search.fill("正常")
    export = page.get_by_role("button", name="导出异常 CSV")
    expect(export).to_be_disabled()
    search.fill("ABC")
    ui.check("符合筛选 2 个")
    ui.select("深检结果", "可疑片段 · 黑屏")
    ui.check("符合筛选 1 个")
    expect(page.get_by_text("静音 2.0 秒")).to_have_count(0)
    with page.expect_download() as download:
        export.click()
    assert download.value.suggested_filename == "片屿-近期深检异常.csv"
    with download.value.path().open(encoding="utf-8-sig", newline="") as data:
        assert list(csv.reader(data))[1:] == [['/剧/abc,"新".mkv', "已检查", due, "黑屏", "1.0 秒", ""]]
    search.fill("无匹配")
    ui.check("没有符合筛选条件的深检记录")
    expect(export).to_be_disabled()
    cpu = page.get_by_role("slider", name="调节深检 CPU 上限")
    precise = page.get_by_label("每项深检 CPU 上限（%）")
    expect(cpu).to_have_value("100")
    cpu.press("ArrowLeft")
    expect(precise).to_have_value("99")
    precise.fill("65")
    expect(cpu).to_have_value("65")
    assert not ui.posts
    ui.responses[base + "/schedule"] = 409
    ui.click("保存深检计划")
    ui.check("未保存")
    assert json.loads(ui.posts[-1][1])["cron"] == plan["cron"]
    assert json.loads(ui.posts[-1][1])["cpuPercent"] == 65
    ui.mount("Duplicates", dict(lib=library))
    ui.click("轨道与版本对比")
    ui.check("无法读取查重结果")
    candidate = dict(item, edition="加长版", info=dict(hdr="yes", sidecar="yes"))
    pair = dict(kind="work", files=[candidate, dict(item, id="b", path="backup.mkv")])
    ui.mount(
        "Duplicates",
        dict(lib=library),
        http={
            "/manage/duplicates/a": dict(total=1, failed=2, ignored=[], groups=[pair]),
        },
    )
    ui.click("轨道与版本对比")
    ui.check("取样失败 2 个", "加长版", " · HDR", " · 外挂字幕")
    ui.mount("Versions", dict(library="a", selection=[item]))
    ui.click("管理版本")
    ui.check("无法读取版本")
    versions = [
        dict(item, manual=True, playable=False, info=dict(hdr="yes", resolution="720p")),
        dict(item, id="b", playable=True, info=dict(hdr="no")),
        dict(item, id="c", technical="未知格式"),
    ]
    path = "/manage/versions/a"
    ui.mount("Versions", dict(library="a", selection=[item]), http={path: dict(versions=versions)})
    ui.click("管理版本")
    ui.check("没有符合条件的版本", "暂不可播放", "超出条件或参数不足", "HDR", "SDR", "未知格式")
    ui.responses[path] = 409
    page.get_by_role("button", name="设为首选").nth(1).click()
    ui.check("未保存")


def harvest(ui: Scenario):
    page = ui.page
    props = dict(lib=dict(library, roots=["/media/.private-video"], language=""), selection=[item])
    ui.mount("HarvestDesk", props)
    folder = page.locator("input[type=file][webkitdirectory][multiple]")
    expect(folder).to_have_count(1)
    with page.expect_file_chooser() as chooser:
        page.get_by_role("button", name="选择文件夹").click()
    assert chooser.value.is_multiple()
    ui.click("采集完成后自动保存到服务端数据目录")
    ui.click("导出内容与命名")
    parts = page.get_by_role("group", name="导出内容", exact=True)
    all_parts = parts.get_by_role("checkbox", name="全选")
    expect(all_parts).to_have_js_property("indeterminate", True)
    expect(parts).to_contain_text("已选 7 / 10")
    all_parts.click()
    expect(all_parts).to_be_checked()
    expect(parts).to_contain_text("已选 10 / 10")
    all_parts.uncheck()
    expect(parts).to_contain_text("已选 0 / 10")
    for label in ("作品 JSON", "海报"):
        parts.get_by_role("checkbox", name=label).check()
    expect(all_parts).to_have_js_property("indeterminate", True)

    portraits = page.get_by_role("combobox", name="人物头像")
    for label in ("演员", "导演", "配音"):
        portraits.fill(label[0])
        expect(portraits).to_have_attribute("aria-expanded", "true")
        expect(page.get_by_role("option", name="其他幕后", exact=True)).to_have_count(0)
        page.get_by_role("option", name=label, exact=True).click()
        expect(page.get_by_role("button", name="移除" + label)).to_be_visible()
        expect(portraits).to_have_value("")
    portraits.press("Escape")
    viewport = page.viewport_size
    try:
        page.set_viewport_size(dict(width=320, height=740))
        for control in [parts, page.locator(".mantine-MultiSelect-input")]:
            assert control.evaluate("el => el.scrollWidth <= el.clientWidth + 1 && el.getBoundingClientRect().right <= innerWidth + 1")
    finally:
        page.set_viewport_size(viewport)
    page.get_by_role("button", name="移除演员").click()
    expect(page.get_by_role("button", name="移除演员")).to_have_count(0)
    draft = "电影：星河\n电影：远山"
    page.get_by_label("每行一部作品").fill(draft)
    ui.click("预览清单")
    ui.check("已选 2 / 2 部")
    page.get_by_role("checkbox", name="远山").uncheck()
    ui.check("已选 1 / 2 部")
    ui.click("批次与历史")
    expect(page.get_by_role("alert")).to_contain_text("读取任务失败")
    ui.click("新增采集")
    ui.check("已选 1 / 2 部", "导出内容与命名")
    assert page.get_by_label("每行一部作品").input_value() == draft
    assert not page.get_by_role("checkbox", name="远山").is_checked()
    page.get_by_role("checkbox", name="远山").check()
    ui.check("已选 2 / 2 部")
    ui.responses["/manage/harvest"] = dict(submit=dict(batch="batch", count=2), list=[])
    ui.click("开始采集")
    ui.check("已提交 2 部作品")
    requests = [json.loads(body) for path, body in ui.posts if path == "/manage/harvest"]
    submitted = next(body["items"] for body in requests if body["action"] == "submit")
    options = dict(
        metadata=True, poster=True, portraits=["director", "voice"], directory="{title} ({year})", prefix=""
    )
    assert [entry["export"] for entry in submitted] == [options, options]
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
    ui.mount("HarvestDesk", props, http={"/manage/harvest": dict(list=jobs, settings=dict(ai=False))})
    ui.click("批次与历史")
    ui.check("正在导出", "导出失败", "已导出")
    pager = page.get_by_role("group", name="采集历史分页")
    expect(pager.get_by_role("button", name="上一页")).to_be_disabled()
    expect(pager.get_by_role("button", name="下一页")).to_be_disabled()
    search = page.get_by_role("textbox", name="搜索历史")
    search.fill("影片")
    search.press("Escape")
    expect(search).to_be_focused()
    expect(search).to_have_value("")
    for i, label in enumerate(["等待生成", "自动导出失败，请手动下载", "out.zip"]):
        page.get_by_text("纠正匹配", exact=True).nth(i).click()
        ui.check("影片" + str(i), "1 个文件", label, "匹配异常")
        ui.click("返回列表")


def snapshots(ui: Scenario):
    page = ui.page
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
    ui.mount("SnapshotView", {"record": record})
    ui.check("特别篇", "第 1 季", "ep0", "custom", "4 人")
    assert page.get_by_alt_text("作品封面").count() == 1
    ui.select("查看语言", "zh")
    ui.check("译名", "译文", "ep1")
