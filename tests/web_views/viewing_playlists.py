from uuid import UUID

from playwright.sync_api import expect

from .fixtures import item
from .harness import Scenario


def playlists(ui: Scenario):
    page = ui.page
    video = dict(item, title="夜航", series="", libraryId="film", libraryKind="movie",
                 libraryName="电影", playable=True)
    row = dict(id="list", title="周末", summary="海上旅行", revision=3, items=["missing", "a"],
               coverId="a", currentId="a", pinned=True)
    shelf = dict(favorites=[], playlists=[row])
    empty = dict(favorites=[], playlists=[])

    def mount(replies, catalog=None):
        ui.mount("Viewing", dict(page="playlists"), rpc={
            "getStatus": dict(initialized=True),
            "shelf": {"$queue": replies},
            "catalog": catalog or dict(items=[video], next=""),
        })

    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    def writes():
        return [request for request in ui.calls("shelf") if request["action"] in ("save", "delete")]

    mount([None, empty, None, empty, shelf, shelf])
    ui.check("无法读取最新片单")
    button("刷新").click()
    ui.check("还没有片单")
    button("新建片单").click()
    save = button("保存片单")
    expect(save).to_be_disabled()
    title = page.get_by_label("片单名称")
    title.fill("周末")
    page.get_by_label("简介").fill("海上旅行")
    page.get_by_role("switch", name="置顶片单").check()
    page.get_by_label("搜索本地视频").fill("夜航")
    page.get_by_role("button", name="选择 夜航").click()
    ui.check("播放顺序 · 1 个视频")
    button("管理第 1 项").click()
    page.get_by_role("menuitem", name="设为封面").click()
    save.click()
    ui.check("请核对后重试")
    expect(title).to_have_value("周末")
    save.click()
    ui.check("已保存片单「周末」")
    first, second = writes()
    assert first == second
    draft = first["playlist"]
    assert UUID(draft["id"]).version == 4
    assert draft["items"] == ["a"] and draft["coverId"] == "a"
    assert draft["pinned"] and draft["summary"] == "海上旅行" and draft["revision"] == 0

    # The invalidated list reflects another device. Never silently overwrite its revision.
    changed = dict(shelf, playlists=[dict(row, revision=4, items=["b"])])
    mount([shelf, {"$error": "aborted"}, changed, shelf, shelf])
    search = page.get_by_label("搜索片单")
    search.fill("无结果")
    ui.check("没有匹配的片单")
    search.fill("旅行")
    edit = button("编辑片单 周末")
    edit.click()
    ui.check("视频不可用", "上次播放")
    button("封面跟随第一项").click()
    button("上移第 2 项").click()
    button("下移第 1 项").click()
    title.fill("长假")
    save.click()
    ui.check("草稿已保留")
    expect(title).to_have_value("长假")
    button("转为新片单").click()
    expect(button("删除片单")).to_have_count(0)
    save.click()
    ui.check("已保存片单「长假」")
    old, new = [request["playlist"] for request in writes()]
    assert old["id"] == "list" and old["revision"] == 3
    assert new["id"] != old["id"] and new["revision"] == 0
    assert new["items"] == old["items"] == ["missing", "a"]
    assert not new["coverId"] and not new["currentId"]

    # Even if the catalog is unavailable, every member ID must remain editable.
    long_list = dict(row, items=["a"] + [str(i) for i in range(10)])
    many = dict(shelf, playlists=[long_list] + [
        dict(row, id=str(i), title=f"片单{i}", items=[], coverId="", currentId="") for i in range(12)
    ])
    mount([many], {"$queue": [dict(items=[video]), None, dict(items=[video])]})
    button("下一页").click()
    ui.check("片单11")
    button("上一页").click()
    edit.click()
    ui.check("未能读取视频信息")
    button("重试").click()
    ui.check("上次播放")
    button("管理第 1 项").click()
    page.get_by_role("menuitem", name="移至末尾").click()
    ui.check("11–11 / 11")
    button("管理第 11 项").click()
    page.get_by_role("menuitem", name="移至开头").click()
    button("管理第 1 项").click()
    page.get_by_role("menuitem", name="移出片单").click()
    ui.check("播放顺序 · 10 个视频")
    page.once("dialog", lambda dialog: dialog.dismiss())
    button("取消").click()
    expect(title).to_be_visible()
    page.once("dialog", lambda dialog: dialog.accept())
    button("取消").click()
    expect(title).to_have_count(0)
    assert not writes()

    mount([shelf, empty, empty])
    edit.click()
    page.once("dialog", lambda dialog: dialog.dismiss())
    button("删除片单").click()
    assert not writes()
    page.once("dialog", lambda dialog: dialog.accept())
    button("删除片单").click()
    ui.check("已删除片单「周末」", "还没有片单")
    assert writes() == [dict(action="delete", playlist=dict(id="list", revision=3))]

    # Simulate the app shell polling while an editor holds an unsaved draft.
    ready = dict(initialized=True, database="connected")
    busy = dict(initialized=False, database="busy")
    ui.mount("Viewing", dict(page="playlists"), rpc={
        "getStatus": {"$queue": [busy, ready, busy, ready]},
        "shelf": {"$queue": [empty, None, empty]},
    })
    ui.check("PostgreSQL 繁忙")
    assert not ui.calls("shelf")
    button("重试").click()
    ui.check("还没有片单")
    button("新建片单").click()
    title.fill("保留草稿")
    page.evaluate("window.recheckStatus()")
    ui.check("PostgreSQL 繁忙")
    expect(title).to_have_value("保留草稿")
    page.evaluate("window.recheckStatus()")
    expect(title).to_have_value("保留草稿")
    # An offline event must not queue the write until the next reconnect.
    page.evaluate("window.dispatchEvent(new Event('offline'))")
    try:
        save.click()
        ui.check("请核对后重试")
        expect(title).to_have_value("保留草稿")
        assert len(writes()) == 1
    finally:
        page.evaluate("window.dispatchEvent(new Event('online'))")
    page.once("dialog", lambda dialog: dialog.accept())
    button("取消").click()
    expect(title).to_have_count(0)
    assert len(writes()) == 1
