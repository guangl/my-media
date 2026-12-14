"""Cross-library results must retain their own library even across page boundaries."""

from harness import wait_for


def check_global(api, db, root, synced, first, target):
    movies = root / "media/movies"
    movies.mkdir()
    other = api("CreateLibrary", dict(name="电影", kind="movie", language="zh-CN",
                                     roots=[str(movies)], provider="local"))["id"]
    wait_for(api, "completed")
    db.execute(
        """INSERT INTO mymedia.catalog
        (library_id,root,path,fingerprint,series,season,episode,year,technical,
         problem,provider,external_id,fields)
        SELECT %s,%s,'film-'||i,'fixture','航海故事'||(i/2),'','','2025',
          '','','local','test'||i,
          jsonb_build_object('title',CASE WHEN i=1 THEN '孩子' ELSE '航海故事'||(i/2) END,
          'actors','花泽香菜','characters','星河','summary','孩子')
        FROM generate_series(1,110) i""", (other, str(movies)))
    synced()

    def page(q, **kwargs):
        return api("Catalog", dict(query=q, allLibraries=True, **kwargs))

    def rows(q, **kwargs):
        result = page(q, **kwargs)
        items = result.get("items", [])
        while result.get("next"):
            assert len(items) < 1500
            result = page(q, after=result["next"], **kwargs)
            items.extend(result.get("items", []))
        assert len(items) == len({item["id"] for item in items})
        return items

    hits = rows("孩子")
    assert len(hits) == 171
    assert hits[0]["libraryId"] == other and hits[0]["title"] == "孩子"
    assert hits[0]["libraryKind"] == "movie" and hits[0]["libraryName"] == "电影"
    assert hits[1]["libraryId"] == first and hits[1]["id"] == target
    assert len(rows("孩子", searchGroup="episode")) == 61
    works = rows("航海故事", searchGroup="work")
    assert len(works) == len({r["series"] for r in works}) == 56
    assert len(rows("花澤香菜", searchGroup="person")) == 111
    assert len(rows("星河", searchGroup="character")) == 110
    assert not rows("孩子", searchGroup="person")
    assert not rows("孩子", filter="review")
    assert rows("wtdhz")[0]["id"] == target
    assert rows("doraeomn")[0]["title"] == "ドラえもん"
    assert len(rows("天")) == 1034
    assert page("天空")["literalSearch"]
    for invalid in (
        {}, {"query": "孩子"}, {"allLibraries": True, "query": " "},
        {"allLibraries": True, "query": "孩子", "libraryId": first},
        {"allLibraries": True, "query": "孩子", "sort": "path_asc"},
        {"allLibraries": True, "query": "孩子", "searchGroup": "invalid"},
    ):
        api("Catalog", invalid, 400)
    db.execute("UPDATE mymedia.catalog SET removed=true WHERE library_id=%s", (other,))
    synced()
    assert len(rows("孩子")) == 61
    print("Global search OK: scope, ranking, fields, grouping, pagination and removal")
