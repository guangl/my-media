"""Exercise cross-library ordering, conflict detection, favorites and shelf reads."""

from uuid import uuid4


def check_shelf(api, movie, series):
    ids = [series, movie]
    page = api("Catalog", dict(itemIds=ids))
    assert [c["id"] for c in page["items"]] == ids
    api("Catalog", dict(itemIds=ids, query="film"), 400)
    api("Catalog", dict(itemIds=["oops"]), 400)
    api("Catalog", dict(itemIds=[movie] * 51), 400)

    def shelf(action, **data):
        return api("Shelf", dict(action=action, **data))

    for invalid in [
        dict(action="unknown"),
        dict(action="save"),
        dict(action="delete", playlist=dict(id="malformed")),
        dict(action="favorite"),
        dict(action="favorite", favorite=dict(kind="work", itemId=str(uuid4()))),
        dict(action="favorite", favorite=dict(kind="person", name="A", bangumiCharacterId="5")),
        dict(action="favorite", favorite=dict(kind="work", itemId=movie), operatedAt=-1),
    ]:
        api("Shelf", invalid, 400)
    assert not shelf("list").get("favorites")

    playlist = dict(id=str(uuid4()), title="跨库", items=ids, pinned=True, coverId=movie, summary="周末")
    created = shelf("save", playlist=playlist)["playlists"][0]
    assert created["revision"] == 1 and created["items"] == ids
    assert shelf("save", playlist=playlist)["playlists"] == [created]
    shelf("play", playlist=created, itemId=series)
    assert shelf("list")["playlists"][0]["currentId"] == series
    edit = dict(created, items=list(reversed(ids)), title="更新", pinned=False)
    updated = shelf("save", playlist=edit)["playlists"][0]
    assert updated["items"] == [movie, series] and updated["currentId"] == series
    assert updated["revision"] == 2 and not updated.get("pinned")
    api("Shelf", dict(action="save", playlist=dict(created,title="冲突")), 409)
    api("Shelf", dict(action="delete", playlist=created), 409)
    api("Shelf", dict(action="save", playlist=dict(updated, items=[movie, movie])), 400)
    cleared = shelf("save", playlist=dict(updated, items=[movie]))["playlists"][0]
    assert not cleared.get("currentId")
    assert not shelf("delete", playlist=cleared).get("playlists")
    api("Shelf",dict(action="save",playlist=playlist),409)
    favorites = [dict(kind="work", itemId=series),dict(kind="person",name="花泽香菜"),
                 dict(kind="character",name="星河")]
    preview = dict(itemIds=[series], skipStats=True, includeProgress=True)
    assert not api("Catalog", preview)["items"][0].get("favorite")
    assert not shelf("home").get("favorites")
    for fav in favorites:
        shelf("favorite",favorite=fav)
        shelf("favorite",favorite=fav)
    assert api("Catalog", preview)["items"][0]["favorite"]
    home = shelf("home")
    assert len(home["favorites"]) == 3 and home["recent"]
    saved = shelf("list")
    assert saved["favorites"] == home["favorites"]
    assert saved.get("playlists", []) == home.get("playlists", [])
    assert not any(saved.get(key) for key in ("recent", "continuing", "following", "nextUp", "today", "updated"))
    selected = api("Catalog", dict(itemIds=ids, criteria=[dict(key="favorite",value="yes")]))
    assert len(selected["items"]) == 1 and selected["items"][0]["favorite"]
    for fav in favorites:
        shelf("unfavorite",favorite=fav)
    assert not shelf("list").get("favorites")
    assert not shelf("home").get("favorites")
    assert not api("Catalog", preview)["items"][0].get("favorite")
    api("Shelf",dict(action="favorite", favorite=dict(kind="studio",name="a")),400)
    now = api("WatchState", dict(action="clock"))["latestUnix"]
    for fav in [*favorites, dict(kind="character",name="星河",bangumiCharacterId="42")]:
        shelf("favorite", favorite=fav, operatedAt=now + 2)
        assert shelf("unfavorite", favorite=fav, operatedAt=now + 1)["favorites"]
        assert not shelf("unfavorite", favorite=fav, operatedAt=now + 3).get("favorites")
        assert not shelf("favorite", favorite=fav, operatedAt=now + 2).get("favorites")
        api("Shelf", dict(action="favorite", favorite=fav, operatedAt=now + 600), 400)
    for identity in ["42", "43"]:
        reply = shelf("favorite", favorite=dict(kind="character",name="星河",bangumiCharacterId=identity),
                      operatedAt=now + 4)
    assert {row["bangumiCharacterId"] for row in reply["favorites"]} == {"42", "43"}
    for row in reply["favorites"]:
        shelf("unfavorite", favorite=row, operatedAt=now + 5)
    print("Shelf OK: cross-library order, revision, replay, removal, resume and favorites")
