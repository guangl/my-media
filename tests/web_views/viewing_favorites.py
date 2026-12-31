"""Manage favorites and inspect local credit matches without contacting a provider."""

import json

from playwright.sync_api import expect

from .fixtures import item
from .harness import Scenario


def favorites(ui: Scenario):
    page = ui.page
    video = dict(item, title="海潮", series="海潮", libraryId="library", libraryName="电影",
                 libraryKind="movie", favorite=False, locked=[], provider="tmdb")
    work = dict(kind="work", itemId=video["id"], name=video["title"], tmdbPersonId="", bangumiCharacterId="")
    person = dict(work, kind="person", name="江黎", itemId="", tmdbPersonId="37")
    character = dict(person, kind="character", tmdbPersonId="", bangumiCharacterId="37")
    empty = dict(favorites=[], playlists=[])
    one = dict(empty, favorites=[work])
    catalog = dict(items=[video], next="")

    def show(*replies, videos=catalog):
        ui.mount("Viewing", dict(page="favorites"), rpc=dict(
            getStatus=dict(initialized=True), shelf={"$queue": list(replies)}, catalog=videos,
        ))

    def changes():
        return [call for call in ui.calls("shelf") if call["action"] != "list"]

    show(None, empty, None, one, one)
    ui.check("无法读取收藏")
    ui.click("重试")
    ui.check("还没有收藏")
    ui.click("收藏作品")
    page.get_by_label("搜索本地视频").fill("海潮")
    page.get_by_role("button", name="选择 海潮").click()
    search = ui.calls("catalog")[0]
    assert search["allLibraries"] and search["searchGroup"] == "work"
    assert search["criteria"] == [dict(key="favorite", value="no")]
    ui.check("同一作品的不同分集只收藏一次")
    assert not changes()
    ui.click("确认收藏")
    ui.check("无法连接服务，请重试")
    ui.click("确认收藏")
    ui.check("已收藏作品")
    expect(page.get_by_role("link", name="海潮")).to_be_visible()
    first, retry = changes()
    assert first == retry and first["action"] == "favorite"
    assert first["favorite"]["kind"] == "work" and first["favorite"]["itemId"] == video["id"]
    ui.click("关闭")
    ui.click("刷新")

    # Search all favorites before slicing. Only the current page requests video details.
    many = dict(empty, favorites=[dict(person, name="江黎" + str(i), tmdbPersonId=str(i + 50))
                                  for i in range(12)] + [work])
    show(many, videos={"$queue": [None, dict(items=[], next="")]})
    ui.check("全部 13")
    assert not ui.calls("catalog")
    ui.click("下一页")
    ui.check("无法读取作品详情")
    ui.click("重试")
    ui.check("媒体库中已找不到此条目")
    assert [call["itemIds"] for call in ui.calls("catalog")] == [[video["id"]]] * 2
    page.get_by_label("搜索收藏").fill("无匹配")
    ui.check("没有符合条件的收藏")
    page.get_by_label("搜索收藏").fill("TMDB #52")
    ui.check("江黎2", "全部 1")

    # Same name and number but different providers. Keep the exact target in the confirmation.
    both = dict(empty, favorites=[person, character])
    remaining = dict(empty, favorites=[person])
    show(both, both, remaining, remaining)
    ui.click("角色 1")
    ui.check("Bangumi #37")
    ui.click("取消收藏")
    ui.click("保留收藏")
    assert not changes()
    ui.click("取消收藏")
    ui.click("确认取消")
    ui.check("收藏已发生变化")
    ui.click("确认取消")
    ui.check("已取消收藏", "角色 0")
    assert changes() == [dict(action="unfavorite", favorite=character)] * 2
    ui.click("人物 1")
    ui.check("TMDB #37")

    # A name hit is only a candidate. Only a matching provider ID should produce a local link.
    def credited(ref):
        credit = dict(name=person["name"], id=ref, role="actors")
        return dict(video, fields=[dict(key="actors", value=person["name"]),
                                   dict(key="_credits", value=json.dumps([credit]))])

    miss = dict(items=[credited("38")], next="same-name")
    hit = dict(items=[credited("37")], next="")
    show(remaining, videos={"$queue": [miss, None, hit]})
    ui.click("关联作品")
    ui.check("继续查找关联作品")
    expect(page.get_by_role("link", name="海潮")).to_have_count(0)
    ui.click("继续查找关联作品")
    ui.check("无法加载关联作品")
    ui.click("重试")
    expect(page.get_by_role("link", name="海潮")).to_be_visible()
    requests = ui.calls("catalog")
    assert [q["after"] for q in requests] == ["", "same-name", "same-name"]
    assert all(q["searchGroup"] == "person" and q["query"] == person["name"] for q in requests)
    assert not changes()

    show(dict(empty, favorites=[character]), videos=dict(items=[], next=""))
    ui.click("关联作品")
    ui.check("本地媒体库暂无匹配作品")
    assert ui.calls("catalog")[0]["searchGroup"] == "character"
    page.keyboard.press("Escape")
    expect(page.get_by_role("dialog")).to_have_count(0)
