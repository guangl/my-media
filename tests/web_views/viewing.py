"""Resume management and local video search with controlled RPC failures."""

from playwright.sync_api import expect

from .fixtures import item
from .harness import Scenario


def progress(ui: Scenario):
    page = ui.page
    movie = dict(item, title="码头", series="", libraryId="film", libraryName="影院",
                 libraryKind="movie", playable=True, progress=dict(position=15, duration=80))
    episode = dict(movie, id="b", title="沿海公路", season="2", episode="3",
                   libraryKind="series", progress=None, playable=False, state="offline")
    empty = dict(continuing=[], nextUp=[], following=[])
    home = dict(empty, continuing=["a"], nextUp=["b"])
    ready = dict(initialized=True)
    catalog = dict(items=[movie, episode])
    ui.mount("Viewing", rpc=dict(getStatus={"$queue": [None, dict(initialized=False)]}))
    ui.check("无法连接服务器")
    ui.click("重试")
    ui.check("配置媒体库")
    assert not ui.calls("shelf")
    ui.mount("Viewing", rpc=dict(getStatus=ready, shelf={"$queue": [None, home, empty, empty]},
                                 catalog=catalog))
    ui.check("无法读取观看进度")
    ui.click("重试")
    ui.check("已看 00:15 / 01:20")
    assert ui.calls("catalog")[0] == dict(itemIds=["a"], skipStats=True, includeProgress=True)
    expect(page.get_by_role("link", name="码头")).to_have_attribute(
        "href", "/catalog?library=film&files=%221%22&item=a"
    )
    ui.click("下一集")
    ui.check("沿海公路 · S02 E03", "目录离线")
    assert not page.get_by_text("移出续播").count()
    ui.click("追剧更新")
    ui.check("关注的剧集暂无")
    ui.click("继续观看")
    ui.click("移出续播")
    ui.click("取消")
    assert all(r["action"] == "home" for r in ui.calls("shelf"))
    ui.click("移出续播")
    ui.click("确认移出")
    ui.check("已移出继续观看", "暂无未看完的视频")
    assert ui.calls("shelf")[-2:] == [dict(action="dismiss", itemId="a"), dict(action="home")]

    ui.mount("Viewing", rpc=dict(getStatus=ready, shelf=home, catalog={"$queue": [None, catalog]},
                                 watchState={"$queue": [None, dict(affected=0), dict(affected=1)]}))
    ui.click("重试")
    for feedback in ("请刷新后核对进度", "未标记为已看", "已标记为已看"):
        ui.click("标为已看")
        ui.click("确认标记")
        ui.check(feedback)
        if "刷新" in feedback:
            ui.click("取消")
            ui.click("刷新")
    assert ui.calls("watchState") == [dict(action="mark", scope="item", itemId="a", watched=True)] * 3
    ui.mount("Viewing", rpc=dict(getStatus=ready, shelf=home, catalog=dict(items=[])))
    ui.check("视频已不可用")

    # The picker must skip non-video hits and keep opaque cursors across errors.
    other = dict(items=[dict(movie, libraryKind="music")], next="rank:music", literalSearch=True)
    ui.mount("Viewing", dict(page="bookmarks"), rpc=dict(
        getStatus=ready, watchState=dict(bookmarks=[], next=""),
        catalog={"$queue": [None, other, None, dict(catalog, next="rank:music")]},
    ))
    ui.click("添加书签")
    field = page.get_by_label("搜索本地视频")
    field.fill("   ")
    assert not ui.calls("catalog")
    field.fill("  海  ")
    ui.click("重试")
    ui.check("仅按原文匹配", "当前结果中暂无视频")
    ui.click("加载更多视频")
    ui.click("重试")
    expect(page.get_by_role("button", name="选择 沿海公路 · S02 E03")).to_be_visible()
    assert not page.get_by_text("加载更多视频").count()
    calls = ui.calls("catalog")
    assert [c["after"] for c in calls] == ["", "", "rank:music", "rank:music"]
    assert all(c["query"] == "海" and c["allLibraries"] and c["displayOnly"] for c in calls)
    page.keyboard.press("Escape")
    page.keyboard.press("Escape")
