"""Cross-library results must retain their own library even across page boundaries."""

from harness import wait_for
from shelf import check_shelf


def check_global(api, db, root, synced, first, target):
    movies = root / "media/movies"
    movies.mkdir()
    other = api("CreateLibrary", dict(name="电影", kind="movie", language="zh-CN",
                                     roots=[str(movies)], provider="local"))["id"]
    wait_for(api, "completed")
    # These catalog rows have no files. A startup rescan would mark them missing.
    db.execute("""UPDATE mymedia.library SET watch=false, dirty_at=NULL WHERE id=%s""", (other,))
    db.execute(
        """INSERT INTO mymedia.catalog
        (library_id,root,path,fingerprint,series,season,episode,year,technical,
         problem,provider,external_id,meta_title,meta_actors,meta_characters,meta_summary)
        SELECT %s,%s,'film-'||i,'fixture','航海故事'||(i/2),'','','2025',
          '','','local','test'||i,
          CASE WHEN i=1 THEN '孩子' ELSE '航海故事'||(i/2) END,'花泽香菜','星河','孩子'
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
    people = rows("花澤香菜", searchGroup="person")
    # The series is credited only under voices. Other results are actor credits.
    assert len(people) == 111
    assert [clip["id"] for clip in people if clip["libraryId"] == first] == [target]
    assert rows("我推的孩子", searchGroup="work")[0]["id"] == target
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
    check_shelf(api, hits[0]["id"], target)
    # Episode 12 alone is not a complete season. Exclude specials and later seasons.
    episode = db.execute(
        "SELECT id::text FROM mymedia.catalog WHERE library_id=%s AND external_id='tt000012'",
        (first,)).fetchone()[0]
    db.execute("""INSERT INTO mymedia.guide(provider,external_id,language,mapping) VALUES ('local','tt000012','zh-CN','');
        INSERT INTO mymedia.guide_episode(provider,external_id,language,mapping,position,season,episode)
        SELECT 'local','tt000012','zh-CN','',row_number() over (order by s,i),s,i
        FROM generate_series(0,2) s, generate_series(1,15) i WHERE s<>1 OR i<=12""")
    seasons = api("Shelf", dict(action="home"))["recentSeasons"]
    assert next(s for s in seasons if s["itemId"] == episode) == dict(
        itemId=episode, available=1, total=12)
    db.execute("DELETE FROM mymedia.guide WHERE provider='local' AND external_id='tt000012'")
    # A metadata edit on a standalone film is not a new episode or version.
    db.execute("UPDATE mymedia.catalog SET meta_status='released' WHERE library_id=%s AND path='film-1'", (other,))
    home = api("Shelf", dict(action="home"))
    for section in ("recent", "updated"):
        works = db.execute("SELECT series FROM mymedia.catalog WHERE id=ANY(%s::uuid[]) AND library_id=%s", (home[section], other)).fetchall()
        assert works and len(works) == len(set(works))
    assert hits[0]["id"] not in home["updated"]
    # Recent arrivals use the last addition per work, independent of metadata edits.
    db.execute(
        """UPDATE mymedia.catalog SET added_at=now() - interval '169 hours'
           WHERE library_id=%s AND path IN ('film-1','film-2','film-3')""", (other,))
    def recent_titles():
        recent = api("Shelf", dict(action="home")).get("recent", [])
        return [row[0] for row in db.execute(
            "SELECT series FROM mymedia.catalog WHERE library_id=%s AND id=ANY(%s::uuid[])",
            (other, recent))]
    titles = recent_titles()
    assert "航海故事0" not in titles and "航海故事1" not in titles
    db.execute(
        """UPDATE mymedia.catalog SET added_at=now() - interval '167 hours'
           WHERE library_id=%s AND path='film-3'""", (other,))
    assert recent_titles().count("航海故事1") == 1
    # Group before the cursor and limit, keeping the newest matching file per work.
    wall = dict(libraryId=other, searchGroup="work", sort="added_desc")
    first_page = api("Catalog", wall)
    second_page = api("Catalog", dict(wall, after=first_page["next"]))
    cards = first_page["items"] + second_page["items"]
    assert len(first_page["items"]) == 50 and not second_page.get("next")
    assert len(cards) == len({card["workKey"] for card in cards}) == 56
    assert cards[-2]["path"] == "film-3" and cards[-1]["path"] == "film-1"
    api("Catalog", dict(wall, searchGroup="episode"), 400)
    api("Catalog", dict(wall, query="孩子"), 400)
    check_rules(api, db, other, rows)
    db.execute("UPDATE mymedia.catalog SET removed=true WHERE library_id=%s", (other,))
    synced()
    assert len(rows("孩子")) == 61
    check_featured(api, db, first, root / "media/shows")
    print("Global search OK: scope, ranking, fields, grouping, pagination and removal")


def check_rules(api, db, library, rows):
    db.execute("""UPDATE mymedia.catalog SET meta_status='Ended',meta_genres='动画,冒险',meta_rating=CASE path
        WHEN 'film-1' THEN 'N/A' ELSE '8.4' END WHERE library_id=%s""", (library,))
    request = dict(decade="2020", year="2025", genres="动画", provider="local",
                   actors="香菜", minRating="8", maxRating="8.5", status="ended")

    def criteria(**values):
        return [dict(key=k, value=v) for k, v in values.items()]

    def selected(watch):
        return rows("孩子", criteria=criteria(**request, watch=watch))

    assert len(selected("new")) == 109
    assert not rows("孩子", criteria=criteria(minRating="9", year="2025", actors="香菜", status="ended"))
    db.execute("""INSERT INTO mymedia.resume(watch_key,item_id,started,position,watched)
        SELECT mymedia.watch_key(library_id,path),id,now(),42,path='film-3'
        FROM mymedia.catalog WHERE library_id=%s AND path IN ('film-2','film-3')""", (library,))
    assert len(selected("new")) == 107
    assert [r["path"] for r in selected("progress")] == ["film-2"]
    assert [r["path"] for r in selected("watched")] == ["film-3"]
    for rules in [criteria(minRating="NaN"), criteria(year="abc"), criteria(watch="other"),
                  criteria(minRating="8", maxRating="3"), criteria(foo="1"), criteria(year="2025") * 2]:
        api("Catalog", dict(libraryId=library, criteria=rules), 400)
    db.execute("""INSERT INTO mymedia.catalog_rating(item_id,provider,score,votes)
        SELECT id,'bangumi',CASE path WHEN 'film-2' THEN '8.7' WHEN 'film-3' THEN '8.2' ELSE 'N/A' END,
            CASE path WHEN 'film-2' THEN '34' WHEN 'film-3' THEN '300' END FROM mymedia.catalog WHERE library_id=%s""",(library,))
    db.execute("""INSERT INTO mymedia.catalog_rating(item_id,provider,score)
        SELECT id,'imdb',CASE path WHEN 'film-2' THEN '6.2' ELSE '9.3' END
        FROM mymedia.catalog WHERE library_id=%s AND path IN ('film-2','film-3')""",(library,))
    db.execute("""UPDATE mymedia.catalog SET
        probe_atmos=CASE WHEN path='film-2' THEN 'yes' END,
        probe_range=CASE WHEN path='film-2' THEN 'Dolby Vision' END WHERE library_id=%s""", (library,))
    def ordered(sort, **filters):
        return [i["path"] for i in api("Catalog", dict(libraryId=library, sort=sort,
                criteria=criteria(**filters))).get("items", [])]
    assert ordered("rating_desc",ratingSource="bangumi",provider="local") == ["film-2","film-3"]
    assert ordered("votes_desc",ratingSource="bangumi") == ["film-3","film-2"]
    assert ordered("rating_asc",ratingSource="imdb",minRating="8") == ["film-3"]
    assert ordered("rating_desc",ratingSource="tmdb") == []
    assert ordered("rating_desc",ratingSource="bangumi",maxRating="8.4") == ["film-3"]
    assert ordered("path_asc",range="dolbyVision",audio="Atmos") == ["film-2"]

    # The poster wall picks the newest *matching* file. A rating filter can
    # exclude the newer film-3 without excluding the whole work.
    db.execute("""INSERT INTO mymedia.catalog_property(item_id,ordinal,path,kind,number_value)
        SELECT id,1,ARRAY['episodeCount'],'number',12 FROM mymedia.catalog_item
        WHERE library_id=%s AND path='film-2'""", (library,))
    wall = dict(libraryId=library, searchGroup="work", sort="added_desc",
                skipStats=True, displayOnly=True, includeProgress=True)

    def posters(**filters):
        return api("Catalog", dict(wall, criteria=criteria(**filters)))["items"]

    assert [r["path"] for r in posters(ratingSource="bangumi")] == ["film-3"]
    older = posters(ratingSource="bangumi", minRating="8.5")
    assert [r["path"] for r in older] == ["film-2"]
    assert older[0]["progress"]["position"] == 42
    fields = {f["key"]: f["value"] for f in older[0]["fields"]}
    assert fields["episodeCount"] == "12" and fields["rating"] == "8.4"
    assert "bangumiScore" not in fields and "summary" not in fields
    page = api("Catalog", wall)
    next_page = api("Catalog", dict(wall, after=page["next"]))
    assert len(page["items"]) == 50 and len(next_page["items"]) == 6
    assert len({r["workKey"] for r in page["items"] + next_page["items"]}) == 56
    assert next_page["items"][-2]["path"] == "film-3"
    assert next_page["items"][-2]["progress"]["watched"]
    for invalid in [criteria(ratingSource="bad"),criteria(range="unknown")]:
        api("Catalog",dict(libraryId=library,criteria=invalid),400)
    print("Combined filters and independent rating sources OK")


def check_featured(api, db, library, root):
    # The last import is episode 12. Episode zero and season zero are specials.
    rows = db.execute('''INSERT INTO mymedia.catalog
        (library_id,root,path,fingerprint,series,season,episode,year,technical,
         problem,provider,external_id,added_at)
        SELECT %s,%s,'Banner.S0'||s||'E'||lpad(i::text,2,'0')||'.mp4','fixture',
               'Banner',s::text,i::text,'2026','','','local','banner',
               now()-(12-i)*interval '1 minute'
        FROM generate_series(0,1) s, generate_series(0,12) i WHERE s=1 OR i=1
        RETURNING season,episode,id::text''', (library, str(root))).fetchall()
    episodes = {int(i): key for season, i, key in rows if season == "1"}

    def check(expected):
        home = api("Shelf", dict(action="home"))
        assert home["updated"][0] == episodes[expected]
        assert home["recent"][0] == episodes[12]

    check(1)
    alternate = db.execute('''INSERT INTO mymedia.catalog
        (library_id,root,path,fingerprint,series,season,episode,year,technical,
         problem,provider,external_id,added_at)
        SELECT library_id,root,'Banner.S01E04.720p.mp4','alternate',series,season,episode,year,
               technical,problem,provider,external_id,added_at
        FROM mymedia.catalog WHERE id=%s RETURNING id::text''', (episodes[4],)).fetchone()[0]
    db.execute('''INSERT INTO mymedia.resume(watch_key,item_id,started,position)
        SELECT mymedia.cut_key(library_id,path,manual_cut),id,now(),84
        FROM mymedia.catalog WHERE id=%s''', (episodes[4],))
    check(4)
    home = api("Shelf", dict(action="home"))
    assert episodes[4] in home["continuing"] and alternate not in home["continuing"]
    assert not {episodes[4], alternate}.intersection(home["following"])
    db.execute("UPDATE mymedia.resume SET watched=true,position=0 WHERE item_id=%s", (episodes[4],))
    check(5)
    home = api("Shelf", dict(action="home"))
    assert episodes[5] in home["nextUp"] and episodes[5] in home["following"]
    assert not {episodes[4], alternate}.intersection(home.get("continuing", []))
    assert not {episodes[4], alternate}.intersection(home["following"])
