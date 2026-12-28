from playwright.sync_api import expect

from .fixtures import library
from .harness import Scenario


def component_gallery(ui: Scenario):
    ui.open_gallery()
    page = ui.page
    save = page.get_by_role("button", name="保存示例")
    for theme, rgb in (("深色", "rgb(134, 181, 255)"), ("浅色", "rgb(36, 91, 212)")):
        page.get_by_text(theme, exact=True).click()
        expect(page.get_by_role("radio", name=theme)).to_be_checked()
        expect(save).to_have_css("background-color", rgb)
        expect(page.locator("#choices .mantine-Switch-track")).to_have_css("background-color", rgb)
        expect(page.locator(".choiceCards .choiceLabel").filter(has_text=theme)).to_have_css("color", rgb)
        expect(page.locator("#options input[type=radio]:checked")).to_have_css("background-color", rgb)
        expect(page.get_by_role("checkbox", name="片名")).to_have_css("background-color", rgb)
    gallery_controls(ui)
    gallery_options(ui)
    page.get_by_role("link", name="选择与开关").click()
    expect(page.get_by_role("link", name="选择与开关")).to_have_attribute("aria-current", "location")
    page.get_by_role("radio", name="海报墙").press("ArrowRight")
    expect(page.get_by_role("radio", name="列表")).to_be_checked()
    ui.select("排序方式", "片名")
    expect(page.get_by_role("combobox", name="排序方式")).to_have_value("片名")
    page.get_by_label("显示已看作品", exact=True).press("Space")
    ui.check("仅显示未看作品")
    ui.click("清空")
    ui.check("请输入文件名")
    expect(save).to_be_disabled()
    ui.click("还原")
    ui.click("添加画质")
    save.click()
    expect(page.locator("#form").get_by_role("status")).to_contain_text("4K.mkv · 已保存")


def gallery_controls(ui: Scenario):
    page = ui.page
    page.get_by_role("link", name="数值调节").click()
    slider = page.get_by_role("slider", name="背景不透明度")
    size = page.get_by_role("spinbutton", name="字幕字号")
    preview = page.get_by_text("海风吹过，灯塔亮了。", exact=True)
    slider.press("ArrowRight")
    expect(slider).to_have_value("56")
    expect(preview).to_have_css("background-color", "rgba(0, 0, 0, 0.56)")
    slider.press("Home")
    expect(slider).to_have_value("0")
    slider.press("End")
    expect(slider).to_have_value("100")
    larger = page.get_by_role("button", name="增加字幕字号")
    larger.click()
    expect(preview).to_have_css("font-size", "23px")
    size.fill("37")
    ui.check("请输入 12 至 36 的整数")
    expect(larger).to_be_disabled()
    size.fill("12")
    expect(page.get_by_role("button", name="减少字幕字号")).to_be_disabled()
    lock = page.get_by_label("禁用调节", exact=True)
    lock.press("Space")
    for control in (size, slider, larger, page.get_by_role("button", name="还原字幕")):
        expect(control).to_be_disabled()
    lock.press("Space")
    ui.click("还原字幕")
    expect(size).to_have_value("22")
    expect(slider).to_have_value("55")

    page.get_by_role("link", name="搜索与筛选").click()
    search = page.get_by_role("textbox", name="搜索示例片名")
    results = page.get_by_role("list", name="筛选结果").get_by_role("listitem")
    chips = page.get_by_role("group", name="筛选作品类型")
    expect(results).to_have_count(3)
    search.fill(" 海 ")
    expect(results).to_have_count(2)
    chips.get_by_role("button", name="电影").press("Space")
    expect(results).to_have_count(0)
    ui.click("重置筛选")
    expect(search).to_have_value("")
    expect(results).to_have_count(3)
    for kind in ("剧集", "纪录片"):
        chip = chips.get_by_role("button", name=kind)
        chip.click()
        expect(chip).to_have_attribute("aria-pressed", "true")
    expect(results).to_have_count(2)
    search.fill("暮色")
    expect(results).to_have_count(1)
    search.press("Escape")
    expect(search).to_be_focused()
    expect(results).to_have_count(2)
    chip.click()
    expect(chip).to_have_attribute("aria-pressed", "false")
    expect(results).to_have_count(1)

    pager = page.get_by_role("group", name="示例分页")
    previous = pager.get_by_role("button", name="上一页")
    following = pager.get_by_role("button", name="下一页")
    expect(previous).to_be_disabled()
    expect(pager).to_contain_text("1–30 / 76")
    following.press("Enter")
    expect(pager).to_contain_text("31–60 / 76")
    following.click()
    expect(pager).to_contain_text("61–76 / 76")
    expect(following).to_be_disabled()
    previous.press("Space")
    expect(pager).to_contain_text("31–60 / 76")

    panel = page.locator("#notices")
    mode = panel.get_by_role("radiogroup", name="反馈状态")
    mode.get_by_text("警告").click()
    expect(panel.get_by_role("status")).to_contain_text("剩余空间不足")
    mode.get_by_role("radio", name="警告").press("ArrowRight")
    expect(panel.get_by_role("alert")).to_contain_text("下载失败")
    panel.get_by_role("button", name="重试").click()
    expect(mode.get_by_role("radio", name="成功")).to_be_checked()
    expect(panel.get_by_role("status")).to_contain_text("可以离线观看")


def gallery_options(ui: Scenario):
    page = ui.page
    page.get_by_role("link", name="单选与多选").click()
    quality = page.get_by_role("radiogroup", name="播放画质")
    original = quality.get_by_role("radio", name="原画")
    auto = quality.get_by_role("radio", name="自动")
    expect(auto).to_be_checked()
    auto.press("ArrowRight")
    expect(original).to_be_checked()
    expect(auto).not_to_be_checked()
    fields = page.get_by_role("group", name="导出内容", exact=True)
    all_fields = fields.get_by_role("checkbox", name="全选")
    expect(all_fields).to_have_js_property("indeterminate", True)
    all_fields.press("Space")
    expect(all_fields).to_be_checked()
    ui.check("已选 6 / 6")
    fields.get_by_text("演职员", exact=True).click()
    ui.check("已选 5 / 6")
    expect(all_fields).to_have_js_property("indeterminate", True)
    all_fields.press("Space")
    all_fields.press("Space")
    expect(fields.get_by_role("alert")).to_have_text("请至少选择一项导出内容")
    fields.get_by_text("片名", exact=True).click()
    expect(fields.get_by_role("alert")).to_be_hidden()
    language = page.get_by_role("combobox", name="音轨语言")
    page.get_by_role("button", name="移除英语").click()
    expect(language).to_be_focused()
    language.fill("不存在")
    ui.check("没有匹配的选项")
    language.fill("日语")
    language.press("ArrowDown")
    language.press("Enter")
    expect(page.get_by_role("button", name="移除日语")).to_be_visible()
    language.press("Escape")
    page.get_by_role("button", name="清空音轨语言").click()
    expect(language).to_have_attribute("placeholder", "搜索或选择语言")
    language.press("Escape")
    lock = page.get_by_label("禁用选择", exact=True)
    lock.press("Space")
    for control in [original, all_fields, language]:
        expect(control).to_be_disabled()
    lock.press("Space")
    expect(original).to_be_checked()
    expect(language).to_be_enabled()


def connection_and_schedule(ui: Scenario):
    page = ui.page
    ui.mount("Setup", rpc=dict(getStatus=None))
    ui.check("服务不可用，请检查连接")
    expect(page.get_by_role("alert")).to_contain_text("服务不可用")
    ui.mount("Connection", dict(managed=False), rpc=dict(configure={}))
    port = page.get_by_role("spinbutton", name="端口")
    expect(port).to_have_value("5432")
    page.get_by_role("button", name="增加端口").click()
    expect(port).to_have_value("5433")
    port.fill("70000")
    ui.click("测试连接")
    ui.check("请输入 1 至 65535 的端口")
    assert not ui.calls("configure")
    port.fill("5432")
    page.get_by_label("主机地址").fill("localhost")
    page.get_by_role("button", name="减少缓存上限（GiB）").click()
    ui.click("测试连接")
    expect(page.get_by_role("status")).to_have_text("连接成功")
    request, = ui.calls("configure")
    assert request["port"] == 5432 and request["cacheGib"] == 19
    page.get_by_role("button", name="减少端口").click()
    expect(page.get_by_role("button", name="初始化专用库")).to_have_count(0)
    ui.mount("Connection", dict(managed=True), rpc=dict(configure={}))
    ui.check("使用服务端已保存的数据库连接")
    assert not page.get_by_label("密码").count()
    ui.click("测试连接")
    ui.check("连接成功")
    page.get_by_label("服务器名称").fill("测试")
    assert not page.get_by_role("button", name="初始化专用库").count()
    assert [request["apply"] for request in ui.calls("configure")] == [False]
    ui.mount("Libraries", rpc=dict(listLibraries=None))
    ui.check("读取媒体库失败")
    ui.mount("Libraries", rpc=dict(listLibraries=dict(libraries=[library])))
    ui.check("目录不可用")
    ui.mount("Services", rpc=dict(services=None))
    ui.check("读取服务配置失败", "检测失败")
    page.get_by_label("PostgreSQL 连接设置").click()
    ui.click("测试数据库连接")
    ui.check("连接失败，请检查 PostgreSQL 服务和连接配置")
    ui.mount("DirectoryPicker", dict(value=[]))
    ui.click("选择目录")
    ui.check("无法读取 媒体根目录")
    tasks = [dict(id="p", library="电影", status="running"), dict(library="动画", status="failed")]
    rpc = dict(listTasks=dict(tasks=tasks), listLibraries=dict(libraries=[]), manageTask={})
    for cron, text in [
        ("10 4 * * *", "每天 04:10"),
        ("30 1 * * MON", "每周一 01:30"),
        ("*/5 * * * *", "自定义"),
    ]:
        ui.mount("Schedule", dict(library=dict(library, cron=cron)), rpc)
        ui.check(text)
        toggle = page.get_by_role("button", name="扫描计划")
        toggle.click()
        if "MON" in cron:
            period = page.get_by_role("radiogroup", name="扫描周期")
            weekly = period.get_by_role("radio", name="每周")
            expect(weekly).to_be_checked()
            ui.select("星期", "周五")
            weekly.press("ArrowLeft")
            expect(period.get_by_role("radio", name="每天")).to_be_checked()
            expect(weekly).not_to_be_checked()
            expect(page.get_by_role("combobox", name="星期")).to_be_hidden()
            expect(page.get_by_label("北京时间", exact=True)).to_have_value("01:30")
            ui.select("手动扫描的前置任务", "电影")
            ui.click("按条件扫描")
            ui.check("任务已提交")
            assert any(request.get("dependsOn") == "p" for request in ui.calls("manageTask"))
            toggle.click()
            page.get_by_role("button", name="按条件扫描").wait_for(state="hidden")
        if cron.startswith("*"):
            ui.check("Cron（北京时间）")
            ui.click("保存计划")
            ui.check("媒体库不存在")
    props = dict(data=dict(diagnostics="未检测到", missingTools=["FFmpeg"]), libraries=[library])
    ui.mount("Review", props, dict(services=None))
    ui.check("读取服务配置失败", "1 个库有目录不可用")
    for provider, label in [
        (None, "无法读取采集来源"),
        ("tmdb", "缺少 TMDB 凭据"),
        ("auto", "按字段自动补全"),
        ("custom", "custom"),
    ]:
        rules = dict(rules=dict(provider=provider)) if provider else None
        ui.mount("Review", props, dict(rpc, services=dict(services=[]), checkPaths=None, scanRules=rules))
        ui.click("核对媒体库配置")
        ui.check(label, "请在概览页查看失败原因")
    ui.mount("Review", props, dict(services=dict(services=[]), listTasks=None))
    ui.click("核对媒体库配置")
    ui.check("无法核对配置")


def preferences(ui: Scenario):
    page = ui.page
    rpc = dict(
        getStatus=dict(initialized=True, diagnostics="", cacheMib=0, cacheGib=1, serverName="demo"),
        listLibraries=None,
        services=None,
    )
    ui.mount("SettingsPage", rpc=rpc)
    ui.check("无法读取媒体库配置")
    subtitles = page.get_by_role("radiogroup", name="播放字幕")
    expect(subtitles).to_have_count(0)
    viewport = page.viewport_size
    appearance = page.locator("#appearance")
    modes = appearance.get_by_role("radiogroup", name="外观模式")
    auto = modes.get_by_role("radio", name="跟随系统")
    light = modes.get_by_role("radio", name="浅色")
    dark = modes.get_by_role("radio", name="深色")
    root = page.locator("html")
    try:
        page.set_viewport_size(dict(width=375, height=812))
        page.emulate_media(color_scheme="dark")
        expect(modes.get_by_role("radio")).to_have_count(3)
        expect(auto).to_be_checked()
        expect(root).to_have_attribute("data-mantine-color-scheme", "dark")
        for element in (appearance, modes):
            assert element.evaluate(
                "el => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().right <= innerWidth"
            )
        auto.press("ArrowRight")
        expect(light).to_be_focused()
        expect(light).to_be_checked()
        expect(root).to_have_attribute("data-mantine-color-scheme", "light")
        light.press("ArrowRight")
        expect(dark).to_be_checked()
        page.emulate_media(color_scheme="light")
        ui.reload()
        ui.mount("SettingsPage", rpc=rpc)
        expect(dark).to_be_checked()
        expect(root).to_have_attribute("data-mantine-color-scheme", "dark")
        modes.get_by_text("跟随系统", exact=True).click()
        expect(auto).to_be_checked()
        expect(root).to_have_attribute("data-mantine-color-scheme", "light")
        page.emulate_media(color_scheme="dark")
        expect(root).to_have_attribute("data-mantine-color-scheme", "dark")
        links = page.get_by_role("complementary", name="设置分类")
        for title in ("片头片尾", "外观"):
            link = links.get_by_role("link", name=title)
            link.click()
            expect(link).to_have_attribute("aria-current", "location")
            expect(link).to_be_in_viewport(ratio=0.95)
    finally:
        page.emulate_media(color_scheme="null")
        page.set_viewport_size(viewport)
    for lib, label in [
        (dict(library, kind="movie", naming="{flat}{title}", roots=["/media/.private-video"]), "电影直接平铺"),
        (dict(library, naming="{title}{clean}{custom}", kind="movie"), "自动创建片名目录。"),
        (dict(library, naming="{title}"), "自动创建片名和季目录。"),
    ]:
        rpc["listLibraries"] = dict(libraries=[lib])
        ui.mount("SettingsPage", rpc=rpc)
        ui.check(label)
    flat = page.get_by_role("button", name="平铺到库根目录")
    simple = page.get_by_role("button", name="简洁", exact=True)
    expect(simple).to_have_attribute("aria-pressed", "true")
    flat.click()
    expect(flat).to_have_attribute("aria-pressed", "true")
    expect(simple).to_have_attribute("aria-pressed", "false")
    expect(page.get_by_label("命名模板", exact=True)).to_have_value("{flat}{title}")
    viewport = page.viewport_size
    try:
        page.set_viewport_size(dict(width=320, height=740))
        ui.click("可用字段")
        presets = page.get_by_role("group", name="命名预设")
        labels = page.locator(".templateFields .mantine-Button-label")
        expect(labels.first).to_be_visible()
        assert labels.evaluate_all("""els => els.every(el =>
            el.scrollHeight <= el.clientHeight + 1 && el.scrollWidth <= el.clientWidth + 1)""")
        assert presets.evaluate("""el => [...el.querySelectorAll("button")].every(button =>
            button.getBoundingClientRect().bottom <= el.getBoundingClientRect().bottom + 1)""")
    finally:
        page.set_viewport_size(viewport)

    data = dict(rpc["getStatus"], scanLimit=2, completionMode="stop", subtitleMode="zh")
    ui.mount("Settings", dict(data=data), rpc=dict(updateSettings={}, services=None))
    capacity = page.get_by_role("spinbutton", name="缓存上限（GiB）")
    smaller = page.get_by_role("button", name="减少缓存上限（GiB）")
    expect(smaller).to_be_disabled()
    page.get_by_role("button", name="增加缓存上限（GiB）").click()
    expect(capacity).to_have_value("2")
    capacity.fill("")
    expect(page.get_by_role("button", name="保存系统设置")).to_be_disabled()
    page.get_by_role("button", name="增加缓存上限（GiB）").click()
    expect(capacity).to_have_value("1")
    capacity.fill("65537")
    expect(page.get_by_role("button", name="保存系统设置")).to_be_disabled()
    capacity.fill("2")
    smaller.click()
    expect(capacity).to_have_value("1")
    assert not ui.calls("updateSettings")
    chinese = subtitles.get_by_role("radio", name="自动选择中文（简体优先）")
    expect(chinese).to_be_checked()
    chinese.press("ArrowRight")
    expect(subtitles.get_by_role("radio", name="关闭")).to_be_checked()
    expect(chinese).not_to_be_checked()
    ui.click("保存系统设置")
    expect(page.locator("#runtime").get_by_role("status")).to_have_text("设置已保存")
    assert ui.calls("updateSettings") == [
        dict(serverName="demo", cacheGib=1, scanLimit=2, completionMode="stop", subtitleMode="off")
    ]
    budget_data = dict(data, playbackCacheMode="memory", playbackCacheMib=16)
    ui.mount("Settings", dict(data=budget_data), rpc=dict(updateSettings=None, services=None))
    budget = page.get_by_role("spinbutton", name="每路播放缓存预算（MiB）")
    expect(page.get_by_role("button", name="减少每路播放缓存预算（MiB）")).to_be_disabled()
    budget.fill("16.5")
    expect(page.get_by_role("button", name="保存系统设置")).to_be_disabled()
    budget.fill("64")
    budget.press("ArrowUp")
    expect(budget).to_have_value("65")
    ui.click("保存系统设置")
    expect(page.locator("#runtime").get_by_role("alert")).to_contain_text("请求失败")
    expect(page.locator("#runtime").get_by_role("status")).to_have_count(0)
    assert ui.calls("updateSettings")[0]["playbackCacheMib"] == 65


def managed(ui: Scenario):
    page = ui.page
    rows = [dict(provider="tmdb", endpoint="", hasSecret=True), dict(provider="redis", endpoint="")]
    for enabled, label in [(True, "候选缓存已启用"), (False, "候选缓存未启用")]:
        pg = dict(
            redisManaged=True, redisEnabled=enabled, host="localhost", port=5432, user="demo", database="test"
        )
        result = "Redis · 读写正常" if enabled else "Redis · 不可用，已跳过"
        rpc = dict(services=dict(services=rows, result=result))
        ui.mount("Services", rpc=rpc, http={"/manage/connections": pg})
        ui.check("由 MYMEDIA_REDIS_URL 管理", label, "由 Docker Compose 环境变量")
        page.get_by_label("Redis 连接设置", exact=True).click()
        ui.click("检查 Redis")
        expect(page.get_by_role("status" if enabled else "alert").filter(has_text=result)).to_be_visible()
        assert ui.calls("services")[-1]["action"] == "redis"
    connection = dict(provider="tmdb", endpoint="https://api.themoviedb.org", hasSecret=True)
    ui.mount("Services", rpc=dict(services=dict(services=[connection], result="已验证")))
    page.get_by_label("TMDB 连接设置").click()
    field = page.get_by_placeholder("已保存，留空沿用当前密钥")
    assert field.input_value() == ""
    ui.click("测试接口")
    ui.check("已验证")
    page.once("dialog", lambda dialog: dialog.dismiss())
    ui.click("移除配置")
    field.fill("fixture")
    ui.click("验证并保存")
    ui.check("已验证")
    assert field.input_value() == "fixture"
    page.once("dialog", lambda dialog: dialog.accept())
    ui.click("移除配置")
    assert field.input_value() == ""
    actions = [args for args in ui.calls("services") if args["action"] != "list"]
    assert [args["action"] for args in actions] == ["test", "verify_save", "remove"]
    assert not actions[0]["secret"]


def validation(ui: Scenario):
    page = ui.page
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
