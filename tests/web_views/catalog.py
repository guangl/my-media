import json

from playwright.sync_api import expect

from .fixtures import cover, item, library
from .harness import Scenario


def catalog_filters(ui: Scenario):
    scan_rules(ui)
    initial_filters(ui)
    page = ui.page
    props = dict(lib=library, files=True, season="")
    rows = [
        dict(
            item,
            episode="1",
            season="1",
            locked=[],
            thumbnail="/images/catalog/thumb.webp",
            fields=[dict(key="still", value="/images/posters/missing.webp")],
        ),
        dict(item, id="b", episode="2", season="1", locked=[], path="second.mkv"),
    ]
    rpc = dict(catalog=dict(items=rows), scanRules=None, changeItems=dict(affected=2))
    path = "/manage/catalog-filters/a"
    ui.mount(
        "LibraryView",
        props,
        rpc,
        {path: [dict(caption="track"), dict(caption="hard")], "/images/catalog/thumb.webp": cover},
    )
    page.locator('img[src="/images/catalog/thumb.webp"]').wait_for()
    box = page.locator('[data-item-id="a"] input')
    box.check()
    search = page.get_by_role("textbox", name="查找", exact=True)
    clear = page.get_by_role("button", name="清空搜索内容", exact=True)
    expect(clear).to_have_count(0)
    search.fill("片名")
    clear.click()
    expect(search).to_be_focused()
    expect(search).to_have_value("")
    search.fill("候选词")
    search.press("Tab")
    expect(clear).to_be_focused()
    clear.press("Enter")
    expect(search).to_be_focused()
    expect(search).to_have_value("")
    search.fill("星河")
    for key in ("Enter", "Escape"):
        search.dispatch_event("keydown", dict(key=key, isComposing=True, bubbles=True))
    expect(search).to_have_value("星河")
    # Escape clears the draft first. Only a second Escape reaches an enclosing dialog.
    search.evaluate("""field => {
      window.addEventListener("keydown", () => field.dataset.bubbled = "yes", { once: true });
    }""")
    search.press("Escape")
    expect(search).to_have_value("")
    assert not search.get_attribute("data-bubbled")
    search.press("Escape")
    assert search.get_attribute("data-bubbled") == "yes"
    search.fill("  demo  ")
    assert box.is_checked() and all(request["query"] == "" for request in ui.calls("catalog"))
    search.press("Enter")
    page.wait_for_function("requests.some(([k,v])=>k==='catalog'&&v.query==='demo')")
    assert not box.is_checked()
    ui.select("排序方式", "拍摄时间 · 最新")
    ui.check("没有拍摄日期时按发行日期或年份排序")
    ui.select("中文字幕", "可切换中文")
    ui.responses[path] = [dict(caption="track")]
    search.fill("new")
    ui.click("查询")
    ui.click("清除筛选 · 可切换中文")
    box.check()
    page.locator('[data-item-id="b"] input').check()
    ui.click("重新读取文件信息")
    expect(page.get_by_role("status")).to_have_text("已安排重新读取文件信息。")
    (change,) = ui.calls("changeItems")
    assert change["ids"] == ["a", "b"] and change["revisions"] == ["2", "2"]
    assert [entry["path"] for entry in change["refreshIdentities"]] == ["demo.mkv", "second.mkv"]
    assert not box.is_checked()

    combined_filters(ui, props, rpc, path)
    saved_filters(ui, props, rpc, path)

    for tasks in ([], [dict(status="failed", reason="媒体目录离线")]):
        ui.mount("LibraryView", props, dict(rpc, manageTask=dict(id="scan"), listTasks=dict(tasks=tasks)))
        page.get_by_role("button", name="更多操作").click()
        ui.click("重新扫描")
        page.wait_for_function("requests.some(([k,v])=>k==='listTasks'&&v.id==='scan')")
        if tasks:
            expect(page.get_by_role("alert").filter(has_text="媒体目录离线")).to_be_visible()
        else:
            page.wait_for_function("requests.filter(([k])=>k==='catalog').length>=2")


def initial_filters(ui: Scenario):
    page = ui.page
    props = dict(lib=library, files=True, season="")
    rpc = dict(catalog=dict(items=[item]), scanRules=dict())
    http = {"/manage/catalog-filters/a": [dict(caption="track"), dict(caption="hard")]}
    initial = dict(query="  银河  ", caption="track", sort="added_desc", missingOnly=True)
    ui.mount("LibraryView", dict(props, initialFilters=initial), rpc, http)
    search = page.get_by_role("textbox", name="查找", exact=True)
    expect(search).to_have_value("银河")
    assert ui.calls("catalog")[0]["criteria"] == [dict(key="chinese", value="track")]

    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    open_views = button("常用筛选")
    dialog = page.get_by_role("dialog", name="常用筛选")
    name = dialog.get_by_label("筛选名称")
    search.fill("  星河  ")
    open_views.click()
    expect(dialog).to_contain_text("「星河」 · 可切换中文 · 入库时间 · 最新")
    name.fill(" ")
    expect(button("保存并查询")).to_be_disabled()
    name.fill("  观影  ")
    name.press("Enter")
    expect(dialog).not_to_be_visible()
    expect(search).to_have_value("星河")
    search.fill("星河再会")
    open_views.click()
    name.fill("观影")
    button("更新并应用").click()

    # Saved file filters never bleed into the grouped work list.
    ui.reload()
    ui.mount("LibraryView", dict(props, files=False, initialFilters=initial), rpc, http)
    request = ui.calls("catalog")[0]
    assert request["criteria"] == [dict(key="gaps", value="yes"), dict(key="chinese", value="track")]
    assert request["sort"] == ""
    open_views.click()
    expect(dialog).to_contain_text("已保存 · 0")
    expect(dialog).to_contain_text("「银河」 · 缺集 · 可切换中文")
    button("关闭").click()

    ui.mount("LibraryView", props, rpc, http)
    selected = page.locator('[data-item-id="a"] input[type=checkbox]')
    selected.check()
    open_views.click()
    button("应用“观影”").click()
    expect(search).to_have_value("星河再会")
    expect(selected).not_to_be_checked()
    request = ui.calls("catalog")[-1]
    assert request["query"] == "星河再会" and request["sort"] == "added_desc"
    assert request["criteria"] == [dict(key="chinese", value="track")]
    open_views.click()
    button("删除“观影”").click()
    button("取消").click()
    button("删除“观影”").click()
    button("确认删除").click()
    expect(dialog).to_contain_text("已保存 · 0")
    button("重置筛选").click()
    expect(search).to_have_value("")
    expect(page.get_by_role("combobox", name="排序方式")).to_have_value("名称 · 升序")

    # When a browser refuses writes, keep the dialog and its draft open for retry.
    page.evaluate("""() => { Storage.prototype.setItem = () => { throw new Error('quota'); }; }""")
    open_views.click()
    name.fill("未保存")
    button("保存").click()
    expect(dialog.get_by_role("alert")).to_contain_text("未能更新常用筛选")
    expect(name).to_have_value("未保存")
    ui.reload()

    # Blocking local storage must not prevent a normal search or resetting filters.
    page.evaluate("""() => {
        const get = Storage.prototype.getItem;
        Storage.prototype.getItem = function (key) {
            if (key.startsWith("mymedia:filters:")) throw new Error("blocked")
            return get.call(this, key);
        }
    }""")
    ui.mount("LibraryView", dict(props, initialFilters=initial), rpc, http)
    open_views.click()
    expect(dialog.get_by_role("alert")).to_contain_text("无法读写常用筛选")
    expect(name).to_have_count(0)
    button("重置筛选").click()
    expect(search).to_have_value("")
    ui.reload()


def combined_filters(ui: Scenario, props, rpc, path):
    page = ui.page
    ui.mount("LibraryView", props, rpc, {path: [dict(caption="track"), dict(caption="hard")]})
    box = page.locator('[data-item-id="a"] input')
    box.check()
    ui.click("组合筛选")
    ui.select("观看状态", "未观看")
    ui.select("分辨率", "4K 及以上")
    assert box.is_checked() and not ui.calls("catalog")[-1]["criteria"]
    ui.click("应用筛选")
    expect(box).not_to_be_checked()
    filters = [dict(key="watch", value="new"), dict(key="resolution", value="4k")]
    assert ui.calls("catalog")[-1]["criteria"] == filters
    page.get_by_role("button", name="常用筛选", exact=True).click()
    ui.check("未观看 · 4K 及以上")
    page.get_by_label("筛选名称").fill("周末电影")
    ui.click("保存")
    page.keyboard.press("Escape")
    page.get_by_role("button", name="移除条件“未观看”").click()
    assert ui.calls("catalog")[-1]["criteria"] == filters[1:]
    ui.click("组合筛选")
    ui.click("重置条件")
    ui.click("应用筛选")
    expect(page.get_by_role("group", name="已应用的组合筛选")).to_have_count(0)
    page.get_by_role("button", name="常用筛选", exact=True).click()
    page.get_by_role("button", name="应用“周末电影”").click()
    ui.click("片库盘点")
    ui.check("筛选范围 · 未观看 · 4K 及以上")
    ui.click("开始盘点")
    page.get_by_role("button", name="导出 CSV").wait_for()
    assert [r["criteria"] for r in ui.calls("catalog") if r.get("displayOnly")] == [filters]
    page.get_by_label("关闭盘点").click()
    # Quick exports and inventory reports must use identical active criteria.
    page.get_by_role("button", name="更多操作").click()
    page.get_by_role("menuitem", name="导出清单").click()
    with page.expect_download():
        ui.click("下载 CSV")
    assert [r["criteria"] for r in ui.calls("catalog") if r.get("displayOnly")] == [filters, filters]
    page.get_by_role("dialog", name="导出清单").get_by_role("button", name="关闭", exact=True).click()
    page.get_by_role("button", name="常用筛选", exact=True).click()
    page.get_by_role("button", name="删除“周末电影”").click()
    ui.click("确认删除")
    ui.check("已删除常用筛选。")


def saved_filters(ui: Scenario, props, rpc, path):
    page = ui.page
    http = {path: [dict(caption="track"), dict(caption="hard")]}
    ui.mount("LibraryView", props, rpc, http)
    search = page.get_by_role("textbox", name="查找", exact=True)
    open_filters = page.get_by_role("button", name="常用筛选", exact=True)
    dialog = page.get_by_role("dialog", name="常用筛选")
    name = dialog.get_by_label("筛选名称")
    box = page.locator('[data-item-id="a"] input')
    ui.select("中文字幕", "可切换中文")
    ui.select("排序方式", "文件最大")
    box.check()
    search.fill("  星河  ")
    open_filters.click()
    ui.check("「星河」 · 可切换中文 · 文件最大")
    name.fill("  大文件  ")
    assert box.is_checked() and all(request["query"] == "" for request in ui.calls("catalog"))
    ui.click("保存并查询")
    dialog.wait_for(state="detached")
    expect(search).to_have_value("星河")
    expect(box).not_to_be_checked()
    assert ui.calls("catalog")[-1]["query"] == "星河"

    # Scope presets to the library view, including after a full reload.
    ui.reload()
    ui.mount("LibraryView", dict(props, files=False), rpc, http)
    open_filters.click()
    expect(dialog.get_by_text("大文件", exact=True)).to_have_count(0)
    page.keyboard.press("Escape")
    dialog.wait_for(state="detached")
    ui.select("作品范围", "缺集")
    open_filters.click()
    name.fill("未齐")
    ui.click("保存")
    ui.check("已保存当前筛选。")
    page.keyboard.press("Escape")
    dialog.wait_for(state="detached")
    ui.select("作品范围", "全部作品")
    open_filters.click()
    dialog.get_by_role("button", name="应用“未齐”").click()
    expect(page.get_by_role("combobox", name="作品范围")).to_have_value("缺集")

    ui.mount("LibraryView", props, rpc, http)
    search.fill("草稿")
    box.check()
    open_filters.click()
    name.fill("大文件")
    expect(dialog.get_by_role("alert")).to_contain_text("已有同名筛选")
    dialog.get_by_role("button", name="应用“大文件”").click()
    expect(search).to_have_value("星河")
    expect(box).not_to_be_checked()
    request = ui.calls("catalog")[-1]
    assert (request["sort"], request["criteria"]) == ("size_desc", [dict(key="chinese", value="track")])
    open_filters.click()
    delete = dialog.get_by_role("button", name="删除“大文件”")
    delete.click()
    ui.click("取消")
    delete.click()
    ui.click("确认删除")
    expect(delete).to_have_count(0)
    ui.check("已删除常用筛选。")

    # A preset created elsewhere while this dialog was open must survive.
    key = "mymedia:filters:v1:a:anime:文件"
    entry = dict(name="共享", query="其他条件", caption="", missingOnly=False, sort="added_desc")
    page.evaluate("([key, value]) => localStorage.setItem(key, JSON.stringify([value]))", [key, entry])
    name.fill("共享")
    ui.click("保存")
    expect(dialog.get_by_role("alert")).to_contain_text("已有同名筛选")
    assert page.evaluate("key => JSON.parse(localStorage.getItem(key))", key) == [entry]
    name.fill("离线")
    page.evaluate("""() => {
      window.originalSet = Storage.prototype.setItem;
      Storage.prototype.setItem = () => { throw new DOMException("Full", "QuotaExceededError"); };
    }""")
    try:
        ui.click("保存")
        expect(dialog.get_by_role("alert")).to_contain_text("未能更新常用筛选")
    finally:
        page.evaluate("() => { Storage.prototype.setItem = window.originalSet; delete window.originalSet; }")
        page.evaluate("key => localStorage.removeItem(key)", key)


def scan_rules(ui: Scenario):
    page = ui.page
    rules = dict(libraryId="a", refreshDays=0, minKib=0, minSeconds=0, watch=True)
    props = dict(kind="anime", initial=rules)
    ui.mount("Rules", props, dict(scanRules=dict(included=1, excluded=2, preview=[], next="page2")))
    ui.click("实时监听与扫描规则")
    interval = page.get_by_label("资料刷新间隔")
    preview = page.get_by_role("button", name="预览规则")
    save = page.get_by_role("button", name="保存并核对")
    for invalid in ["", "1.5", "3651"]:
        interval.fill(invalid)
        expect(preview).to_be_disabled()
        expect(save).to_be_disabled()
    interval.fill("7")
    page.get_by_role("button", name="增加最小大小").click()
    page.get_by_label("最小时长").fill("10")
    page.get_by_role("button", name="减少最小时长").click()
    assert not ui.calls("scanRules")
    preview.click()
    ui.click("下一页")
    save.click()
    expect(page.get_by_role("status")).to_contain_text("已保存")
    expected = dict(rules, refreshDays=7, minKib=1, minSeconds=9)
    assert ui.calls("scanRules") == [
        dict(expected, action="preview", after=""),
        dict(expected, action="preview", after="page2"),
        dict(expected, action="save", after=""),
    ]
    interval.fill("8")
    expect(page.get_by_role("status")).to_have_count(0)
    preview.click()
    expect(page.get_by_text("下一页")).to_be_visible()
    page.get_by_role("button", name="增加最小大小").click()
    expect(page.get_by_text("下一页")).to_have_count(0)
    ui.mount("Rules", dict(props, kind="comic"), dict(scanRules=None))
    ui.click("实时监听与扫描规则")
    expect(interval).to_have_count(0)
    expect(page.get_by_role("button", name="增加最小时长")).to_be_disabled()
    save.click()
    expect(page.get_by_role("alert")).to_contain_text("请求失败")


def catalog_specials(ui: Scenario):
    page = ui.page
    work = dict(
        item,
        workKey="demo",
        thumbnail="/images/cover.webp",
        fields=[
            dict(key="seasons", value="2,0,1"),
            dict(key="episodes", value="10"),
            dict(key="pending", value="2"),
        ],
    )
    rpc = dict(catalog=dict(items=[work]), scanRules=None)
    ui.mount("LibraryView", dict(lib=library, files=False, season=""), rpc, {work["thumbnail"]: cover})
    ui.check("2 季 · 10 集 · 含特别篇")
    with page.expect_request("**/manage/prioritize/a") as priority:
        page.locator(".workCard").click()
    assert priority.value.post_data_json == "demo"
    ui.mount("LibraryView", dict(lib=library, files=False, work=work, season="0"), rpc)
    ui.select("选择季", "第 2 季")
    assert ui.calls("position") == [["a", "demo", "2"]]
    assert ui.calls("catalog")[0]["criteria"] == [
        dict(key="workKey", value="demo"),
        dict(key="season", value="0"),
    ]


def files_and_reloads(ui: Scenario):
    page = ui.page
    props = dict(lib=dict(library, kind="movie"), files=True, season="")
    ui.mount("LibraryView", props, dict(catalog=None, scanRules=None))
    ui.check("读取失败，请检查数据库连接。", "读取扫描规则失败")
    rows = [
        dict(item, reason="", provider="av", externalId="ABC", fields=[dict(key="date", value="2025")]),
        dict(item, id="b", path="/media/.private-video/movie.mp4", title="无编号"),
        dict(
            item,
            id="c",
            episode="2",
            state="queued",
            technical="旧摘要",
            videoResolution="1080p",
            measuredSeconds=120,
        ),
        dict(
            item,
            id="d",
            episode="3",
            state="running",
            thumbnail="/images/catalog/thumb.webp",
            fields=[dict(key="episodeSummary", value="分集简介"), dict(key="episodeTitle", value="重逢")],
        ),
    ]
    ui.mount("LibraryView", props, dict(catalog=dict(items=rows), scanRules=None))
    ui.check("ABC demo", "2025", "无编号", "S01 E02", "等待采集", "正在采集", "2 分钟", "分集简介", "重逢")

    # Keep the drawer mounted even after execution clears the catalog selection.
    base = "/manage/files/a"
    entry = dict(path="demo.mkv", target="/backup/demo.mkv", bytes=100, links=1)
    plan = dict(action="copy", files=[entry], token="catalog-copy", bytes=100)
    props["lib"]["roots"] = ["/video", "/backup"]
    ui.mount(
        "LibraryView",
        props,
        dict(catalog=dict(items=rows), scanRules=None),
        {base: [], ("POST", base): plan, base + "/execute": None},
    )
    selected = page.locator('[data-item-id="a"] input[type=checkbox]')
    selected.check()
    ui.click("文件操作")
    ui.select("目标目录", "/backup")
    ui.click("预览文件清单")
    ui.check("demo.mkv → /backup/demo.mkv")
    payload = json.loads(ui.posts[-1][1])
    assert payload["action"] == "copy" and payload["root"] == 1
    assert payload["items"] == [dict(id="a", revision=2)]
    page.get_by_label("请输入“确认执行”").fill("确认执行")
    ui.click("执行复制")
    ui.check("未收到服务器响应", "在库内勾选文件后", "切勿直接重试")
    assert not selected.is_checked()
    page.keyboard.press("Escape")
    page.get_by_role("dialog", name="文件操作").wait_for(state="detached")
    ui.click("文件操作")
    ui.check("切勿直接重试")
    assert len([p for p, _ in ui.posts if p.endswith("/execute")]) == 1

    # Reload the whole application, not just the drawer. Keep Istanbul counters
    # from both documents and use a fresh preview token for the same file.
    ui.reload()
    rpc = dict(catalog=dict(items=rows), scanRules=None)
    ui.mount("LibraryView", props, rpc, {base: [], ("POST", base): dict(plan, token="retry")})
    selected.check()
    ui.click("文件操作")
    ui.check("切勿直接重试")
    ui.click("预览文件清单")
    page.get_by_label("请输入“确认执行”").fill("确认执行")
    assert page.get_by_role("button", name="执行复制").is_disabled()
    assert not any(p.endswith("/execute") for p, _ in ui.posts)
    ui.click("取消预览")
    ui.responses[base] = [dict(id="catalog-copy", action="copy", status="done", count=1, files=[entry])]
    ui.click("刷新记录")
    ui.check("共处理 1 个文件，无需重试")
    ui.click("预览文件清单")
    page.get_by_label("请输入“确认执行”").fill("确认执行")
    assert page.get_by_role("button", name="执行复制").is_enabled()
    assert not any(p.endswith("/execute") for p, _ in ui.posts)


def details(ui: Scenario):
    for kind, changes, label in [
        ("movie", dict(provider="av", externalId="XYZ"), "XYZ"),
        ("movie", dict(path="/media/.private-video/clip.mp4"), "demo"),
        ("anime", dict(episode="3", series=""), "第 3 集"),
    ]:
        row = dict(
            item,
            refreshFailed=True,
            reason="来源暂时不可用",
            state="queued",
            season="",
            locked=[],
            playable=True,
            fields=[dict(key=key, value="测试简介") for key in ("summary", "episodeSummary")],
            **changes,
        )
        props = dict(lib=dict(library, kind=kind), initial=row, files=True, season="")
        ui.mount("LibraryView", props, dict(catalog=dict(items=[row]), scanRules=None))
        ui.check("正在更新资料", "来源暂时不可用", label, "测试简介")
        ui.page.get_by_role("tab", name="匹配", exact=True).click()
        ui.page.get_by_role("button", name="AI 补全").wait_for()


def catalog_edit(ui: Scenario):
    page = ui.page
    row = dict(
        item,
        reason="文件暂时离线",
        state="offline",
        locked=["title"],
        season="",
        playable=False,
        fields=[dict(key="title", value="手动标题")],
    )
    props = dict(lib=dict(library, kind="documentary"), initial=row, files=True, season="")
    rpc = dict(catalog=dict(items=[row]), scanRules=None)
    ui.mount("LibraryView", props, dict(rpc, candidates=dict(matches=[])))
    page.get_by_role("dialog").get_by_text("文件暂时离线", exact=True).wait_for()
    page.get_by_role("tab", name="资料", exact=True).click()
    lock = page.get_by_role("checkbox", name="解除锁定")
    lock.check()
    title = page.get_by_label("显示名称", exact=True)
    assert title.input_value() == "手动标题" and title.is_disabled()
    lock.uncheck()
    assert page.get_by_role("button", name="保存修改").is_disabled()
    sections = page.get_by_role("group", name="资料分组")
    title.fill("暂存标题")
    people = sections.get_by_role("button", name="演职人员")
    people.press("Space")
    expect(people).to_have_attribute("aria-pressed", "true")
    expect(page.get_by_label("演员", exact=True)).to_be_visible()
    sections.get_by_role("button", name="基本资料").click()
    expect(title).to_have_value("暂存标题")
    assert not ui.calls("changeItems")
    page.get_by_role("tab", name="匹配", exact=True).click()
    candidate = page.get_by_label("中文名或原名")
    candidate.press("Escape")
    expect(candidate).to_have_value("")
    expect(candidate).to_be_focused()
    assert not ui.calls("candidates")
    candidate.fill("测试原名")
    ui.click("搜索候选")
    ui.check("未找到候选，可直接填写来源 ID。")
    assert ui.calls("candidates")[0]["mediaType"] == "movie"
    assert ui.calls("candidates")[0]["title"] == "测试原名"
    page.get_by_role("dialog").get_by_role("button", name="清空搜索内容").click()
    expect(candidate).to_be_focused()
    expect(page.get_by_text("未找到候选", exact=False)).to_have_count(0)

    rpc.update(candidates=None, catalog=dict(items=[row, dict(row, id="b", path="second.mkv")]))
    ui.mount("LibraryView", dict(props, initial=None), rpc)
    page.locator('[data-item-id="a"] input').check()
    page.locator('[data-item-id="b"] input').check()
    ui.click("批量匹配")
    ui.click("搜索候选")
    ui.check("批量匹配 · 已选 2 项")
    expect(page.get_by_role("dialog").get_by_role("alert")).to_have_text("请求失败，检查服务连接后重试。")


def catalog_detail_actions(ui: Scenario):
    page = ui.page
    row = dict(item, reason="", state="indexed", locked=[], playable=True, season="")
    props = dict(lib=dict(library, kind="movie"), initial=row, files=True, season="")
    ui.mount(
        "LibraryView", props, dict(catalog=dict(items=[row]), scanRules=None, changeItems=dict(affected=1))
    )
    ui.click("刷新影片资料")
    changes = ui.calls("changeItems")
    assert changes == [
        dict(
            libraryId=library["id"],
            action="refresh",
            ids=[row["id"]],
            revisions=[row["revision"]],
            refreshIdentities=[dict(path=row["path"], workKey=row["workKey"], season="", episode="")],
        )
    ]

    props["lib"] = dict(library, kind="novel")
    contents = dict(items=[row], contents=[dict(title="序章", line=12)], total=101)
    ui.mount("LibraryView", props, dict(catalog=contents, scanRules=None))
    ui.check("章节 · 101", "序章", "第 12 行")
    pager = page.get_by_role("group", name="目录分页")
    expect(pager.get_by_role("button", name="上 100 项")).to_be_disabled()
    ui.click("下 100 项")
    expect(pager.get_by_role("button", name="下 100 项")).to_be_disabled()
    page.get_by_text("上 100 项", exact=True).first.click()
    requests = [
        args
        for method, args in page.evaluate("window.requests")
        if method == "catalog" and "contentsId" in args
    ]
    assert [args["offset"] for args in requests][:2] == [0, 100]
    assert all(args["contentsId"] == row["id"] and args["libraryId"] == library["id"] for args in requests)

    props = dict(lib=dict(library, kind="music"), item=item)
    ui.mount("Contents", props, rpc=dict(catalog=None))
    ui.check("目录读取失败，请重新打开")
    tracks = [dict(group="第一碟", title="曲目一", startMs="3200")]
    ui.mount("Contents", props, rpc=dict(catalog=dict(contents=tracks, total=1)))
    ui.check("第一碟 · 曲目一 · 3.20 秒")

    base = "/manage/duplicates/a"
    pair = dict(kind="work", files=[item, dict(item, id="b", path="backup.mkv")])
    report = dict(total=31, failed=0, ignored=[], groups=[pair])
    ui.mount("Duplicates", dict(lib=library), http={base: report})
    ui.click("轨道与版本对比")
    page.get_by_role("checkbox", name="demo.mkv").check()
    ui.check("已勾选 1 个文件")
    with page.expect_request("**/manage/duplicates/a?offset=30"):
        ui.click("下一组结果")
    expect(page.get_by_role("button", name="下一组结果")).to_be_disabled()
    expect(page.get_by_role("checkbox", name="demo.mkv")).not_to_be_checked()
    ui.click("上一组结果")
    expect(page.get_by_role("button", name="上一组结果")).to_be_disabled()

    base = "/manage/deep/a"
    plan = dict(revision=2, days=1, cron="", rate=2, mibPerSecond=15, cpuPercent=99)
    ui.mount("DeepChecks", dict(library="a"), http={base: [], base + "/schedule": plan})
    ui.click("全片深检")
    page.get_by_role("button", name="增加每项深检 CPU").click()
    expect(page.get_by_role("slider", name="调节深检 CPU 上限")).to_have_value("100")
    page.get_by_role("button", name="减少全库读取上限").click()
    assert not ui.posts
    ui.click("保存深检计划")
    expect(page.get_by_role("status")).to_have_text("已保存深检计划。")
    (path, body), = ui.posts
    assert path == base + "/schedule"
    assert json.loads(body) == dict(plan, delay=60, mibPerSecond=14, cpuPercent=100)


def unavailable(ui: Scenario):
    page = ui.page
    ui.mount("Catalog", rpc=dict(listLibraries=None))
    ui.check("无法读取媒体库")
    ui.mount("Catalog", rpc=dict(listLibraries=dict(libraries=[])))
    ui.check("请先创建媒体库。")
    rpc = dict(listLibraries=dict(libraries=[library]), catalog=dict(items=[]), scanRules=None)
    ui.mount("Catalog", dict(lib="a", item="removed", work="old", files=True, season=""), rpc)
    ui.check("当前条目已不可用。")
    calls = page.evaluate("window.requests")
    assert any(args.get("itemIds") == ["removed"] for method, args in calls if method == "catalog")
    assert any(
        args.get("criteria") == [dict(key="workKey", value="old")]
        for method, args in calls
        if method == "catalog"
    )
    for result, label in [(dict(items=[]), "没有符合条件的记录。"), (None, "读取失败，请检查数据库连接。")]:
        ui.mount("LibraryView", dict(lib=library, files=True, season=""), dict(rpc, catalog=result))
        search = page.get_by_role("textbox", name="查找", exact=True)
        search.fill("空目录")
        search.press("Enter")
        page.wait_for_function("requests.some(([method, args]) => method === 'catalog' && args.query === '空目录')")
        ui.check(label)
