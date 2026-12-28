from .fixtures import library
from .harness import Scenario


def connection_and_schedule(ui: Scenario):
    page = ui.page
    ui.mount("Setup", rpc=dict(getStatus=None))
    ui.check("服务不可用，请检查连接")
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
        page.locator(".scheduleToggle").click()
        if "MON" in cron:
            ui.select("星期", "周五")
            ui.select("手动扫描的前置任务", "电影")
            ui.click("按条件扫描")
            ui.check("任务已提交")
            assert any(request.get("dependsOn") == "p" for request in ui.calls("manageTask"))
            page.locator(".scheduleToggle").click()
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
        ui.check(label, "请在任务页查看失败原因")
    ui.mount("Review", props, dict(services=dict(services=[]), listTasks=None))
    ui.click("核对媒体库配置")
    ui.check("无法核对配置")


def preferences(ui: Scenario):
    rpc = dict(
        getStatus=dict(initialized=True, diagnostics="", cacheMib=0, cacheGib=1, serverName="demo"),
        listLibraries=None,
        services=None,
    )
    ui.mount("SettingsPage", rpc=rpc)
    ui.check("无法读取媒体库配置")
    for lib, label in [
        (dict(library, naming="{flat}{title}", roots=["/media/.private-video"]), "保留原文件名"),
        (dict(library, naming="{title}{clean}{custom}", kind="movie"), "自动创建片名目录。"),
        (dict(library, naming="{title}"), "自动创建片名和季目录。"),
    ]:
        rpc["listLibraries"] = dict(libraries=[lib])
        ui.mount("SettingsPage", rpc=rpc)
        ui.check(label)


def managed(ui: Scenario):
    page = ui.page
    rows = [dict(provider="tmdb", endpoint="", hasSecret=True), dict(provider="redis", endpoint="")]
    for enabled, label in [(True, "候选缓存已启用"), (False, "候选缓存未启用")]:
        pg = dict(
            redisManaged=True, redisEnabled=enabled, host="localhost", port=5432, user="demo", database="test"
        )
        ui.mount("Services", rpc=dict(services=dict(services=rows)), http={"/manage/connections": pg})
        ui.check("由 MYMEDIA_REDIS_URL 管理", label, "由 Docker Compose 环境变量")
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
