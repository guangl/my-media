"""Read reconciled inventory only on demand, and verify the downloaded rows."""

import csv

from playwright.sync_api import expect

from .fixtures import library
from .harness import Scenario


def report_data():
    entry = dict(episode=1, title="灯塔以南", date="2026-02-03", summary="海雾散去，灯塔重新亮起。",
                 state="missing", action=None)
    season = dict(season=1, missing=2, present=10, uncertain=False, unknown=0, ignored=False,
                  upcoming=None, details=[entry, dict(entry, episode=5, title=None, action="expected",
                                                     date=None, summary=None),
                                          dict(entry, episode=6, action="ignore", state="ignored")])
    other = dict(season, season=2, present=3, missing=0, uncertain=True, unknown=1,
                 details=[], upcoming="2099-01-02")
    work = dict(series="潮汐来信", year="2025", muted=False, seasons=[season, other],
                present=13, missing=2, upcoming=other["upcoming"],
                related=[dict(title="潮汐之后", id="42", relation="续作")])
    return [work, dict(work, series="远山之外", year="2026", upcoming=None,
                       present=10, seasons=[season], related=[])]


def report_csv(ui, label):
    with ui.page.expect_download() as download:
        ui.click("导出" + label + " CSV")
    assert download.value.suggested_filename == "片屿-" + label + ".csv"
    with download.value.path().open(encoding="utf-8-sig", newline="") as data:
        return list(csv.reader(data))[1:]


def episode_report(ui: Scenario):
    page = ui.page
    path = "/manage/episodes/a"
    ui.mount("EpisodeReport", dict(library=library))
    ui.click("分集核对")
    ui.check("分集核对读取失败")
    ui.responses[path] = []
    ui.click("刷新")
    ui.check("当前库还没有可核对的分集或关联资料")
    first, last = report_data()
    ui.responses[path] = [first] + [dict(last, series="远山" + str(n)) for n in range(20)]
    ui.click("刷新")
    ui.check("21 部作品 · 缺 42 集", "S01E01", "灯塔以南", "S01E05", "手动标记应收录", "季集映射待核实")
    rows = report_csv(ui, "缺集")
    assert len(rows) == 42 and rows[-1][1] == "远山19"
    ui.click("下一页")
    ui.check("当前 21–21 部")
    search = page.get_by_role("textbox", name="搜索核对作品")
    search.fill("潮汐")
    ui.check("1 部作品 · 缺 2 集")
    assert report_csv(ui, "缺集") == [
        ["动画", "潮汐来信", "2025", "S01E01", "灯塔以南", "2026-02-03", "分集表", "海雾散去，灯塔重新亮起。"],
        ["动画", "潮汐来信", "2025", "S01E05", "", "", "手动标记应收录", ""],
    ]
    search.fill("没有结果")
    ui.check("当前条件下没有匹配的作品")
    expect(page.get_by_role("button", name="导出缺集 CSV")).to_be_disabled()
    search.press("Escape")
    ui.click("待核实")
    ui.check("1 部作品 · 待核实 1 集")
    ui.click("待播")
    ui.check("下次播出 2099-01-02")
    ui.click("关联作品")
    ui.check("1 部作品 · 1 项关联", "潮汐之后")
    assert report_csv(ui, "关联作品") == [["动画", "潮汐来信", "2025", "续作", "潮汐之后", "42"]]
    ui.click("全部")
    ui.click("潮汐来信")
    expect(page.get_by_text("灯塔以南", exact=True)).to_have_count(0)
    # Individual seasons paginate separately. A refresh can shrink the results.
    many = dict(first["seasons"][0], missing=21,
                details=[dict(first["seasons"][0]["details"][0], episode=n) for n in range(1, 22)])
    ui.responses[path] = [
        dict(last, series="长篇", missing=21, seasons=[many]),
        dict(last, series="沿岸", muted=True, present=0, missing=0, seasons=[]),
        dict(last, series="远帆", present=0, missing=0, seasons=[], related=first["related"]),
    ]
    ui.click("刷新")
    ui.check("3 部作品 · 缺 21 集")
    ui.click("下一页")
    ui.check("S01E21")
    assert len(report_csv(ui, "缺集")) == 21
    ui.click("沿岸")
    ui.click("远帆")
    ui.check("已从分集核对中排除", "无法判断分集收录情况")
    ui.responses[path] = [dict(last, series="长篇")]
    ui.click("刷新")
    ui.check("S01E05")
    expect(page.get_by_text("S01E21", exact=True)).to_have_count(0)
    page.get_by_role("button", name="关闭分集核对").click()
    expect(page.get_by_role("dialog")).to_have_count(0)
    assert not ui.posts
