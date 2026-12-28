import json

from .fixtures import item, library
from .harness import Scenario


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
    results = [
        dict(id="a", stale=True),
        dict(id="b", status="done", findings=[dict(kind="音轨", at=0, offsetMs=140)] * 500),
    ]
    plan = dict(revision=2, cron="0 3 * * *", rate=1, mibPerSecond=20)
    ui.mount("DeepChecks", props, http={base: results, base + "/schedule": plan})
    ui.click("全片深检")
    ui.check("文件已变化", "延后140 毫秒", "仅保留前 500 个时间点")
    ui.responses[base + "/schedule"] = 409
    ui.click("保存深检计划")
    ui.check("未保存")
    assert json.loads(ui.posts[-1][1])["cron"] == plan["cron"]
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
    ui.click("采集完成后自动保存到服务端数据目录")
    ui.check("导出内容与命名")
    draft = "电影：星河\n电影：远山"
    page.get_by_label("每行一部作品").fill(draft)
    ui.click("预览清单")
    ui.check("已选 2 / 2 部")
    page.get_by_role("checkbox", name="远山").uncheck()
    ui.check("已选 1 / 2 部")
    ui.click("批次与历史")
    ui.check("读取任务失败")
    ui.click("新增采集")
    ui.check("已选 1 / 2 部", "导出内容与命名")
    assert page.get_by_label("每行一部作品").input_value() == draft
    assert not page.get_by_role("checkbox", name="远山").is_checked()
    page.get_by_role("checkbox", name="远山").check()
    ui.check("已选 2 / 2 部")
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
