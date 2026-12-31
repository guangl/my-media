"""Exercise production Web players with real indexed files and native browser decoding."""

from harness import choose, collect_coverage


def check_players(api, libraries, media):
    from playwright.sync_api import expect, sync_playwright

    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="chrome", headless=True)
        page = browser.new_page(viewport={"width": 390, "height": 850}, has_touch=True)
        page.set_default_timeout(12000)
        save = collect_coverage(page, "local_media")
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))

        def button(name):
            return page.get_by_role("button", name=name, exact=True)

        def details(kind):
            page.goto(api.base + "/catalog?library=" + libraries[kind])
            button("修订名称").first.click()
            expect(page.get_by_role("tab", name="匹配")).to_have_count(0)
            assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")

        def second_device(kind):
            # browser.new_page creates an isolated browser context without the first
            # device's storage. Only server progress is shared between the two.
            other = browser.new_page(viewport={"width": 1024, "height": 790})
            other.set_default_timeout(12000)
            other.on("pageerror", lambda error: errors.append(str(error)))
            other.goto(api.base + "/catalog?library=" + libraries[kind])
            other.get_by_role("button", name="修订名称", exact=True).first.click()
            label = "继续收听" if kind == "music" else "继续阅读"
            other.get_by_role("button", name=label, exact=True).click()
            return other

        def close_synced(device, index, label="关闭阅读器"):
            with device.expect_response(
                lambda r: r.url.endswith("/progress") and r.request.method == "GET"
            ) as refreshed:
                device.get_by_role("button", name=label, exact=True).click()
            response = refreshed.value
            assert response.ok, response.status
            point = response.json()
            assert point["version"] > 0 and point["index"] == index, point
            return point

        def fits():
            expect(page.locator(".localViewer")).to_be_visible()
            assert page.locator(".localViewerBody").evaluate(
                "el => el.clientHeight > 200 && el.scrollWidth <= el.clientWidth"
            )

        # The setup form must use the local provider and reset to video after creation.
        page.goto(api.base + "/setup")
        kinds = page.get_by_role("combobox", name="媒体类型", exact=True)
        kinds.click()
        choices = page.locator('[role="listbox"]:visible .choice')
        expect(choices).to_have_text(["电影", "电视剧", "番剧", "纪录片", "音乐", "小说", "漫画"])
        page.keyboard.press("Escape")
        choose(kinds, "novel")
        page.get_by_label("媒体库标题").fill("试读")
        (media / "sample").mkdir()
        button("选择目录").click()
        page.get_by_role("checkbox", name="选择 sample", exact=True).check()
        button("确认选择").click()
        button("创建并扫描").click()
        page.get_by_text("媒体库已创建，首次扫描已排队。").wait_for()
        created = next(lib for lib in api("ListLibraries")["libraries"] if lib["name"] == "试读")
        assert created["kind"] == "novel"
        expect(kinds).to_have_value("电影")

        details("comic")
        page.get_by_text("91/2.png", exact=True).wait_for()
        button("下 100 项").click()
        button("99/12.png").click()
        fits()
        number = page.get_by_label("跳至页码")
        expect(number).to_have_value("108")
        expect(page.get_by_role("img", name="第 108 页")).to_be_visible()
        expect(button("下一页")).to_be_disabled()
        button("上一页").click()
        expect(number).to_have_value("107")
        expect(page.get_by_role("img", name="第 107 页")).to_be_visible()
        button("放大").click()
        button("适应宽度").click()
        button("关闭阅读器").click()
        button("上 100 项").click()
        button("继续阅读").click()
        expect(number).to_have_value("107")
        number.fill("2")
        number.press("Enter")
        expect(page.get_by_role("img", name="第 2 页")).to_be_visible()
        # Loading a bad page should preserve the last readable one.
        page.route("**/pages/8", lambda route: route.fulfill(status=422))
        number.fill("9")
        number.press("Enter")
        expect(button("重试本页")).to_be_visible()
        button("关闭阅读器").click()
        button("继续阅读").click()
        expect(number).to_have_value("2")
        expect(page.get_by_role("img", name="第 2 页")).to_be_visible()
        other = second_device("comic")
        expect(other.get_by_role("img", name="第 2 页")).to_be_visible()
        other.get_by_role("button", name="下一页", exact=True).click()
        expect(other.get_by_role("img", name="第 3 页")).to_be_visible()
        close_synced(other, 2)
        other.close()
        # A stale foreground reader must neither jump nor overwrite another device.
        page.evaluate("window.dispatchEvent(new Event('focus'))")
        expect(page.locator(".localSyncStatus")).to_contain_text("其他设备已更新进度")
        expect(number).to_have_value("2")
        number.fill("4")
        number.press("Enter")
        expect(page.get_by_role("img", name="第 4 页")).to_be_visible()
        close_synced(page, 2)
        button("继续阅读").click()
        expect(page.get_by_role("img", name="第 3 页")).to_be_visible()
        button("关闭阅读器").click()
        assert not page.get_by_text("搜索候选与纠正匹配").count()

        details("novel")
        button("开始阅读").click()
        fits()
        text = page.get_by_role("region", name="章节正文")
        expect(text).to_contain_text("他重新翻回第一章。")
        expect(text).not_to_contain_text("第二卷")
        button("阅读设置").click()
        button("增大字号").click()
        button("关闭阅读设置").click()
        button("下一章").click()
        expect(text).to_contain_text("第一章 天明")
        close_synced(page, 1)
        other = second_device("novel")
        expect(other.get_by_role("region", name="章节正文")).to_contain_text("第二卷 北岸")
        other.close()
        button("继续阅读").click()
        expect(text).to_contain_text("第二卷 北岸")
        page.route("**/chapters/0", lambda route: route.fulfill(status=422), times=1)
        button("上一章").click()
        expect(button("重试")).to_be_visible()
        button("关闭阅读器").click()
        button("继续阅读").click()
        expect(text).to_contain_text("第二卷 北岸")
        button("目录").click()
        page.get_by_label("搜索章节").fill("夜雨")
        page.get_by_role("button").filter(has_text="夜雨").last.click()
        expect(text).to_contain_text("夜雨")
        close_synced(page, 0)

        # Force an overflowing chapter to verify the scroll fraction, then make
        # sure ordinary chapter navigation no longer reapplies the entry position.
        page.route("**/chapters/0", lambda route: route.fulfill(
            content_type="text/plain; charset=utf-8", body="第一章 夜雨\n" + "远处传来汽笛声。\n" * 240
        ))
        button("继续阅读").click()
        expect(text).to_contain_text("远处传来汽笛声")
        text.evaluate("el => el.scrollTop = (el.scrollHeight - el.clientHeight) / 2")
        fraction = page.get_by_role("progressbar", name="本章阅读进度")
        expect(fraction).to_have_attribute("aria-valuenow", "50")
        assert abs(close_synced(page, 0)["fraction"] - 0.5) < 0.01
        button("继续阅读").click()
        expect(fraction).to_have_attribute("aria-valuenow", "50")
        button("下一章").click()
        expect(text).to_contain_text("第二卷 北岸")
        button("上一章").click()
        expect(text).to_contain_text("远处传来汽笛声")
        expect(fraction).to_have_attribute("aria-valuenow", "0")
        button("关闭阅读器").click()
        page.unroute("**/chapters/0")

        page.set_viewport_size({"width": 1180, "height": 820})
        details("music")
        button("打开播放器").click()
        fits()
        expect(button("播放")).to_be_enabled()
        button("下一首").click()
        page.wait_for_function("document.querySelector('audio')?.currentTime === 1")
        button("静音").click()
        button("播放").click()
        page.wait_for_function("document.querySelector('audio')?.currentTime > 1.1")
        page.route("**/audio", lambda route: route.fulfill(status=410))
        # Replacing the resource before the asynchronous pause event can reset
        # the clock. Simulate both actions in one turn of the browser event loop.
        position = button("暂停").evaluate("""button => {
          button.click();
          const audio = document.querySelector("audio");
          const saved = audio.currentTime;
          audio.load();
          return saved;
        }""")
        expect(button("重新载入")).to_be_visible()
        page.unroute("**/audio")
        button("重新载入").click()
        page.wait_for_function(
            "position => Math.abs(document.querySelector('audio')?.currentTime - position) < 0.1",
            arg=position,
        )
        point = close_synced(page, int(position), "关闭播放器")
        assert abs(point["positionMs"] / 1000 - position) < 0.1, point
        other = second_device("music")
        other.wait_for_function(
            "position => Math.abs(document.querySelector('audio')?.currentTime - position) < 0.1",
            arg=position,
        )
        other.close()
        # Offline sync should still retain the browser's playable position.
        page.route("**/progress", lambda route: route.fulfill(status=503))
        button("继续收听").click()
        expect(button("播放")).to_be_enabled()
        page.wait_for_function(
            "position => Math.abs(document.querySelector('audio')?.currentTime - position) < 0.1",
            arg=position,
        )
        expect(page.locator(".localSyncStatus")).to_contain_text("进度暂时无法同步")
        button("关闭播放器").click()
        page.unroute("**/progress")
        if "formats" in libraries:
            page.goto(api.base + "/catalog?library=" + libraries["formats"])
            for name in ("mp3", "m4a"):
                page.locator('.mediaGrid .line').filter(has_text="Tone-" + name + ".").get_by_role("checkbox").check()
            button("播放所选 · 2").click()
            queue = page.get_by_role("combobox", name="播放队列")
            expect(queue).to_have_value("0")
            source = page.locator("audio").evaluate("el => el.src")
            expect(queue).to_have_value("1", timeout=12000)
            page.wait_for_function(
                """async url => {
                  const value = await (await fetch(url)).json();
                  return value.version > 0 && value.index === 0 && value.positionMs === 0;
                }""",
                arg=source.rsplit("/", 1)[0] + "/progress", polling=150,
            )
            button("上一首").click()
            expect(queue).to_have_value("0")
            button("关闭播放器").click()
        assert not errors, errors
        if save:
            save()
        browser.close()
        print("Web players OK: setup, comics, chapter navigation, audio and cross-device resume")
