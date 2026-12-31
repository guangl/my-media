"""Manage and export a serial without visiting a public provider."""


def check_novels(page, address):
    book = dict(id="work", title="小院", url="https://books.example/list", enabled=True,
                finished=False, checking=False, checked=1, next=1, error="",
                revision=1, count=2, latest="第二章")
    books = []
    writes = []
    pending = []
    failures = {"list": "书架暂不可用", "subscribe": "暂时无法保存订阅"}

    def fixture(route):
        payload = route.request.post_data_json
        op = payload["op"]
        if op == "subscribe" and op in failures:
            pending.append(route)
            return
        if op in failures:
            route.fulfill(status=503, json={"detail": failures.pop(op)})
            return
        if op == "list":
            route.fulfill(json=dict(books=books))
            return
        writes.append(payload)
        if op == "subscribe":
            books.append(book)
        elif op == "download":
            route.fulfill(json=dict(title="小院", chapters=[
                dict(title="第一章", body="月落"), dict(title="第二章", body="日出")]))
            return
        elif op == "remove":
            books.clear()
        elif op == "pause":
            book["enabled"] = False
        elif op == "resume":
            book.update(enabled=True, finished=False, error="")
        elif op == "finish":
            book["finished"] = True
        else:
            assert op == "refresh"
            book.update(error="来源重试中", next=4102444800)
        route.fulfill(json={"ok": True})

    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    pattern = "**/api/subscriptions/novels"
    page.route(pattern, fixture)
    page.goto(address + "/subscriptions")
    button("小说订阅").click()
    page.get_by_text("书架暂不可用").wait_for()
    button("重试").click()
    page.get_by_text("还没有订阅小说").wait_for()
    button("订阅小说").click()
    button("填入《紅樓夢》示例").click()
    assert page.get_by_label("书名").input_value() == "紅樓夢"
    page.keyboard.press("Escape")
    page.get_by_role("dialog").wait_for(state="hidden")
    button("试用《紅樓夢》书源").click()
    page.get_by_label("书名").fill("小院")
    page.get_by_label("在线书源").fill(book["url"])
    page.get_by_text("自定义解析规则").click()
    page.get_by_label("目录链接 CSS 选择器").fill("ol a")
    page.get_by_label("正文 CSS 选择器").fill("article")
    page.get_by_label("反转章节顺序").check()
    with page.expect_request(lambda req: req.url.endswith("/subscriptions/novels") and req.post_data_json["op"] == "subscribe"):
        button("开始订阅").click()
    page.keyboard.press("Escape")
    page.get_by_role("dialog").wait_for()
    pending.pop().fulfill(status=503, json={"detail": failures.pop("subscribe")})
    page.get_by_role("dialog").get_by_text("暂时无法保存订阅").wait_for()
    button("开始订阅").click()
    page.get_by_text("追更中 · 2 章").wait_for()
    assert writes[-1] == dict(op="subscribe", name="小院", link=book["url"], links="ol a",
                              body="article", reverse=True)
    # A download provider can reject the export without an Error object.
    page.evaluate("""() => {
        const create = URL.createObjectURL;
        URL.createObjectURL = () => { URL.createObjectURL = create; throw "本机空间不足"; };
    }""")
    button("下载 TXT").click()
    # The subscription dialog may still be fading out when a download fails.
    page.get_by_role("main").get_by_text("本机空间不足").wait_for()
    assert page.get_by_text("本机空间不足").count() == 1
    # Observe the real blob lifetime, including the delayed cleanup after leaving the shelf.
    page.evaluate("""() => {
        const create = URL.createObjectURL;
        const revoke = URL.revokeObjectURL;
        let download;
        URL.createObjectURL = (file) => {
            URL.createObjectURL = create;
            download = create.call(URL, file);
            return download;
        };
        URL.revokeObjectURL = (url) => {
            revoke.call(URL, url);
            if (url === download) {
                URL.revokeObjectURL = revoke;
                window.novelDownloadReleased = true;
            }
        };
    }""")
    with page.expect_download() as event:
        button("下载 TXT").click()
    assert event.value.suggested_filename == "小院.txt"
    assert event.value.path().read_text(encoding="utf-8-sig") == "小院\n\n第一章\n\n月落\n\n第二章\n\n日出\n"
    with page.expect_response(pattern):
        button("立即检查").click()
    page.get_by_text("来源重试中").wait_for()
    for label, status in [("暂停追更", "已暂停"), ("标记完结", "已完结")]:
        button("管理").click()
        page.get_by_role("menuitem", name=label).click()
        page.get_by_text(status + " · 2 章").wait_for()
        button("恢复追更").click()
        page.get_by_text("追更中 · 2 章").wait_for()
    button("管理").click()
    page.once("dialog", lambda dialog: dialog.dismiss())
    page.get_by_role("menuitem", name="取消订阅").click()
    assert all(write["op"] != "remove" for write in writes)
    button("管理").click()
    page.once("dialog", lambda dialog: dialog.accept())
    page.get_by_role("menuitem", name="取消订阅").click()
    page.get_by_text("还没有订阅小说").wait_for()
    button("返回订阅").click()
    page.unroute(pattern, fixture)
    page.wait_for_function("window.novelDownloadReleased === true", timeout=60000)
