import json
from uuid import uuid4

from .fixtures import item, library
from .harness import Scenario


def pending_file_operation(ui: Scenario):
    page = ui.page
    base = "/manage/files/a"
    props = dict(lib=library, selection=[item])
    entry = dict(item=item["id"], path=item["path"], bytes=100, links=1)
    plan = dict(token=str(uuid4()), action="delete", files=[entry], bytes=100, reclaimable=100)

    def preview():
        ui.click("文件操作")
        ui.select("操作方式", "永久删除")
        ui.click("预览文件清单")
        page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
        return page.get_by_role("button", name="执行永久删除")

    ui.mount("FileActions", props, http={base: [], ("POST", base): plan})
    execute = preview()
    page.evaluate("""() => {
        window.saveItem = Storage.prototype.setItem;
        Storage.prototype.setItem = () => { throw new DOMException('QuotaExceededError') };
    }""")
    execute.click()
    ui.check("无法保存操作编号，未提交")
    assert not any(path.endswith("/execute") for path, _ in ui.posts)
    page.evaluate("() => { Storage.prototype.setItem = window.saveItem }")

    # Leave fetch pending: no error handler has had a chance to save the token.
    endpoint = ui.origin + base + "/execute"
    held = []
    page.route(endpoint, lambda route: held.append(route))
    with page.expect_request(endpoint):
        execute.click()
    ui.reload()
    assert len(held) == 1
    page.unroute(endpoint)
    ui.mount(
        "FileActions",
        dict(lib=dict(library, id="b"), selection=[item]),
        http={"/manage/files/b": [], ("POST", "/manage/files/b"): dict(plan, token=str(uuid4()))},
    )
    assert preview().is_enabled()
    ui.mount("FileActions", props, http={base: [], ("POST", base): dict(plan, token=str(uuid4()))})
    assert preview().is_disabled()
    ui.check("切勿直接重试")
    ui.click("取消预览")
    ui.responses[base] = [
        dict(id=plan["token"], action="delete", status="interrupted", count=0, files=[entry])
    ]
    ui.click("刷新记录")
    ui.check("请逐项核对磁盘")
    ui.click("已核对磁盘，解除本次操作的重试限制")
    ui.mount("FileActions", props, http={base: [], ("POST", base): dict(plan, token=str(uuid4()))})
    assert preview().is_enabled()
    assert not any(path.endswith("/execute") for path, _ in ui.posts)

    # Another tab submitted after the preview appeared. The local operation
    # must stop and retain that tab's newer token, even after acknowledgement.
    key = "mymedia:pending:" + base
    page.evaluate("key => localStorage.setItem(key, 'other')", key)
    ui.click("执行永久删除")
    ui.check("请先刷新记录，核对上次操作结果。")
    assert not any(path.endswith("/execute") for path, _ in ui.posts)
    page.evaluate("key => localStorage.setItem(key, 'newer')", key)
    ui.click("已核对磁盘，解除本次操作的重试限制")
    assert page.evaluate("key => localStorage.getItem(key)", key) == "newer"
    page.evaluate("key => localStorage.removeItem(key)", key)


def deletion_checks(ui: Scenario):
    page = ui.page
    base = "/manage/files/receipts"
    props = dict(lib=dict(library, id="receipts"), selection=[item])
    entry = dict(item=item["id"], path=item["path"], bytes=100, links=1)
    plan = dict(token=str(uuid4()), action="delete", files=[entry], bytes=100, reclaimable=100)
    move = dict(
        id="move",
        action="move",
        status="done",
        count=1,
        reversible=True,
        files=[dict(entry, target="moved.mkv")],
    )
    ui.mount("FileActions", props, http={base: [move], base + "/undo/move": plan})
    ui.click("文件操作")
    ui.click("移动 · 已完成 · 已处理 1 个")
    ui.click("预览撤销")
    ui.check("预览操作与请求不一致")
    copied = dict(move, id="copy", action="copy", files=[dict(entry, target="copied.mkv")])
    ui.mount("FileActions", props, http={base: [copied], base + "/undo/copy": plan})
    ui.click("文件操作")
    ui.click("复制 · 已完成 · 已处理 1 个")
    ui.click("预览撤销")
    ui.check("删除清单与所选范围不一致")
    assert not page.get_by_role("button", name="执行永久删除").count()
    ui.responses[base + "/undo/copy"] = dict(plan, files=[dict(entry, path="copied.mkv")])
    ui.click("预览撤销")
    ui.check("永久删除无法恢复", "copied.mkv")
    assert not any(path.endswith("/execute") for path, _ in ui.posts)

    props["selection"] = [dict(item, path="/video/demo.mkv")]
    entry["path"] = "/video/demo.mkv"
    extra = dict(path="/video/Subs/demo.zh.srt", bytes=5, links=1)
    ui.mount(
        "FileActions",
        props,
        http={
            base: [],
            ("POST", base): dict(plan, files=[entry, extra]),
            base + "/execute": dict(completed=2, verifiedDelete="another"),
        },
    )
    ui.click("文件操作")
    ui.select("操作方式", "永久删除")
    ui.click("预览文件清单")
    ui.check("附件 · /video/Subs/demo.zh.srt")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    ui.click("执行永久删除")
    ui.check("未收到匹配的删除回执", "切勿直接重试")
    assert page.evaluate("key => localStorage.getItem(key)", "mymedia:pending:" + base) == plan["token"]
    ui.click("已核对磁盘，解除本次操作的重试限制")
    ui.mount("FileActions", dict(props, selection=[item, item]), http={base: []})
    ui.click("文件操作")
    ui.select("操作方式", "永久删除")
    ui.check("请重新选择 1 至 100 个有效文件。")
    assert page.get_by_role("button", name="预览文件清单").is_disabled()


def file_actions(ui: Scenario):
    page = ui.page
    base = "/manage/files/a"
    props = dict(lib=dict(library, roots=["/video", "/backup"]), selection=[item])
    ui.mount("FileActions", props)
    ui.click("文件操作")
    ui.check("无法读取操作记录")
    ui.click("预览文件清单")
    ui.check("操作失败")
    entry = dict(item=item["id"], path=item["path"], bytes=100, links=1)
    plan = dict(
        action="delete", files=[entry], token=str(uuid4()), bytes=100, reclaimable=100, exclusive=True
    )
    history = [dict(id="move", action="move", status="done", count=1, files=[entry], reversible=True)]
    ui.mount(
        "FileActions",
        props,
        http={
            base: history,
            ("POST", base): plan,
            base + "/execute": None,
            "/manage/versions/a": dict(versions=[item]),
        },
    )
    ui.click("文件操作")
    ui.click("移动 · 已完成 · 已处理 1 个")
    ui.click("预览撤销")
    ui.check("操作失败")
    ui.select("目标目录", "/backup")
    ui.select("目标目录", "/backup")
    assert page.get_by_role("combobox", name="目标目录", exact=True).input_value() == "/backup"
    ui.select("操作范围", "本集所有版本")
    ui.select("操作方式", "永久删除")
    ui.click("预览文件清单")
    ui.check("按独占空间估算", "永久删除无法恢复")
    assert json.loads(ui.posts[-1][1])["scope"] == "episode"
    button = page.get_by_role("button", name="执行永久删除")
    assert button.is_disabled()
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    # Deliver two activations in the same turn, then reconcile the lost reply
    # against the exact preview token instead of resubmitting the operation.
    button.evaluate("button => {button.click(); button.click()}")
    ui.check("未收到服务器响应", "切勿直接重试")
    ui.responses[("POST", base)] = 503
    ui.click("预览文件清单")
    ui.check("操作失败", "切勿直接重试")
    ui.click("移动 · 已完成 · 已处理 1 个")
    ui.click("预览撤销")
    ui.check("操作失败", "切勿直接重试")
    progress = dict(id=plan["token"], action="delete", status="running", count=0, files=[])
    ui.responses[base] = [progress, *history]
    ui.click("刷新记录")
    ui.check("本次操作仍在执行")
    ui.responses[("POST", base)] = dict(plan, token=str(uuid4()))
    ui.click("预览文件清单")
    ui.check("永久删除无法恢复", "勿重复提交")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    ui.click("取消预览")
    progress.update(status="done", count=1)
    ui.click("刷新记录")
    ui.check("未核实删除回执")
    ui.click("已核对磁盘，解除本次操作的重试限制")
    assert len([p for p, _ in ui.posts if p.endswith("/execute")]) == 1

    # The next operation may proceed only after the history check succeeds.
    ui.responses[base] = 503
    ui.click("预览文件清单")
    ui.check("无法读取操作记录")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    ui.click("取消预览")
    ui.responses[base] = [dict(progress, id="other", status="running"), progress]
    ui.click("预览文件清单")
    ui.check("另有文件操作正在执行")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    ui.click("取消预览")
    ui.responses[base] = [progress]
    ui.click("预览文件清单")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    ui.click("执行永久删除")
    ui.check("切勿直接重试")
    assert [json.loads(body)["token"] for path, body in ui.posts if path.endswith("/execute")] == [
        plan["token"],
        ui.responses[("POST", base)]["token"],
    ]
    ui.responses[base] = 503
    ui.click("刷新记录")
    ui.check("无法读取操作记录")
    release = page.get_by_role("button", name="已核对磁盘，解除本次操作的重试限制")
    assert not release.count()
    ui.responses[base] = [progress]
    ui.click("刷新记录")
    release.click()
    ui.responses[("POST", base)] = dict(plan, token=str(uuid4()))
    ui.responses[base + "/execute"] = dict(completed=1, verifiedDelete=ui.responses[("POST", base)]["token"])
    ui.click("预览文件清单")
    assert button.is_disabled()
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    ui.click("执行永久删除")
    ui.check("已处理 1 个文件，媒体库将重新扫描。")
    assert not release.count()

    # Exercise the nested cleanup drawer. The parent must stay mounted until
    # the user has seen the outcome, then clear the stale selection on close.
    group = dict(kind="exact", files=[item, dict(item, id="b", path="backup.mkv")])
    ui.mount(
        "Duplicates",
        dict(lib=library),
        http={
            "/manage/duplicates/a": dict(total=1, failed=0, ignored=[], groups=[group]),
            base: [],
            ("POST", base): plan,
            base + "/execute": None,
        },
    )
    ui.click("轨道与版本对比")
    selected = page.get_by_role("checkbox", name="demo.mkv")
    selected.check()
    secondary = page.get_by_role("checkbox", name="backup.mkv")
    secondary.check()
    ui.click("在两个版本之间保留音轨或字幕")
    ui.check("没有轨道信息，旧条目请先重新检测。")
    ui.select("提取来源", "backup.mkv")
    ui.check("外挂关联到 demo.mkv")
    secondary.uncheck()
    ui.check("已勾选 1 个文件")
    ui.click("核对清理清单")
    ui.click("预览文件清单")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    ui.click("执行永久删除")
    ui.check("切勿直接重试")
    ui.responses[("POST", base)] = 503
    ui.click("预览文件清单")
    ui.check("操作失败", "切勿直接重试")
    ui.responses[("POST", base)] = dict(plan, token=str(uuid4()))
    ui.click("预览文件清单")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    ui.click("取消预览")
    ui.responses[base] = [dict(progress, status="running", count=0)]
    ui.click("刷新记录")
    ui.check("本次操作仍在执行")
    ui.click("预览文件清单")
    page.get_by_label("请输入“确认永久删除”").fill("确认永久删除")
    assert button.is_disabled()
    ui.click("取消预览")
    ui.responses[base] = [progress]
    ui.click("刷新记录")
    ui.check("未核实删除回执")
    ui.click("已核对磁盘，解除本次操作的重试限制")
    page.keyboard.press("Escape")
    page.get_by_text("核对清理清单", exact=True).wait_for(state="hidden")
    assert selected.is_visible() and not selected.is_checked()
    assert len([p for p, _ in ui.posts if p.endswith("/execute")]) == 1

    props.update(stream=2, selection=[item, dict(item, id="b", path="backup.mp4")])
    plan.update(action="extract", files=[dict(entry, target="demo.srt", track=dict(convert_text=True))])
    ui.mount("FileActions", props, http={base: [], ("POST", base): plan})
    ui.click("预览提取轨道")
    ui.check("提取第 3 条", "backup.mp4")
    ui.click("预览文件清单")
    ui.check("文本字幕将转为 SRT", "demo.mkv → demo.srt")
    assert json.loads(ui.posts[-1][1])["track"] == 2
    ui.click("取消预览")
    ui.check("预览文件清单")
    page.keyboard.press("Escape")
    page.get_by_text("预览文件清单").wait_for(state="hidden")
