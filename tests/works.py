"""Cross-library grouping on an isolated empty database."""
import json
import tempfile
from pathlib import Path
from urllib.request import Request, urlopen

import psycopg
from harness import server, url


def post(api, payload, item=""):
    path = api.base + "/api/works" + ("/" + item if item else "")
    req = Request(path, json.dumps(payload).encode(), {"Content-Type": "application/json"})
    with urlopen(req, timeout=8) as response:
        if item:
            assert response.status == 204
        else:
            return json.load(response)


with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
    if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.schema_version')"
    ).fetchone()[0]:
        raise RuntimeError("Requires an empty mymedia_test database")
    root = Path(tmp).resolve()
    (root / "media").mkdir()
    with server(root, 1) as api:
        api("Configure", {"serverName": "Works", "cacheGib": 10, "apply": True})
        db.execute("""INSERT INTO mymedia.library(name,kind,language,roots)
            SELECT kind,kind,'zh',ARRAY['/'||kind] FROM unnest(ARRAY['movie','series','anime','documentary','music']) kind""")
        db.execute("""INSERT INTO mymedia.catalog
            (library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,fields)
            SELECT l.id,'/',l.kind||n,'test',title,'1',n::text,'2020','','','local',
                jsonb_build_object('title',title,'aliases','Spidey')
            FROM mymedia.library l CROSS JOIN generate_series(1,2) n
            CROSS JOIN LATERAL (SELECT CASE l.kind WHEN 'movie' THEN '蜘蛛侠：平行宇宙'
              WHEN 'documentary' THEN '创作记录' ELSE '蜘蛛侠' END title) names""")
        page = post(api, {"search": "平行宇宙"})
        group, = page["groups"]
        assert len(group["items"]) == 1 and not page["more"]
        assert len(post(api, {"search": "蜘蛛侠"})["groups"]) == 3
        movie = group["items"][0]["id"]
        detail = post(api, {"work": group["id"]})
        assert len(detail["suggestions"]) == 2
        for candidate in detail["suggestions"]:
            post(api, {"action": "join", "work": group["id"]}, candidate["id"])
        post(api, {"action": "rename", "name": "蜘蛛侠"}, group["id"])
        post(api, {"action": "save"}, group["id"])
        group, = post(api, {"favorites": True})["groups"]
        assert group["title"] == "蜘蛛侠" and not any(m["saved"] for m in group["items"])
        post(api, {"action": "unsave"}, group["id"])
        assert not post(api, {"favorites": True})["groups"]
        assert {m["kind"] for m in group["items"]} == {"movie", "series", "anime"}
        assert all(m["files"] == 2 for m in group["items"])
        assert len(post(api, {"search": "spidey"})["groups"]) == 2
        item = post(api, {"kind": "documentary"})["groups"][0]["items"][0]["id"]
        post(api, {"action": "join", "work": group["id"]}, item)
        assert len(post(api, {"item": item})["groups"][0]["items"]) == 4
        db.execute("""INSERT INTO mymedia.favorite(kind,identity,name,item_id)
            SELECT 'work',identity,title,id FROM mymedia.work_members WHERE id=%s""", (item,))
        assert sum(m["saved"] for m in post(api, {"favorites": True})["groups"][0]["items"]) == 1
        split = next(m["id"] for m in group["items"] if m["kind"] == "anime")
        post(api, {"action": "separate"}, split)
        assert len(post(api, {"item": split})["groups"][0]["items"]) == 1
    with server(root, 2) as api:
        assert len(post(api, {"item": item})["groups"][0]["items"]) == 3
        post(api, {"action": "reset"}, split)
        assert len(post(api, {"item": split})["groups"][0]["items"]) == 1
        post(api, {"action": "join", "work": group["id"]}, split)
        post(api, {"action": "reset"}, item)
        assert len(post(api, {"item": item})["groups"][0]["items"]) == 1
        assert len(post(api, {"item": split})["groups"][0]["items"]) == 3
        db.execute("""INSERT INTO mymedia.catalog
            (library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider)
            SELECT id,'/',n::text,'test','title'||n,'','','','','','local'
            FROM mymedia.library CROSS JOIN generate_series(1,40) n WHERE kind='movie'""")
        first, second = post(api, {}), post(api, {"offset": 40})
        assert first["more"] and not second["more"]
        assert len({g["id"] for g in first["groups"] + second["groups"]}) == 42
        assert db.execute("SELECT count(*) FROM mymedia.favorite").fetchone()[0] == 1
        db.execute("""UPDATE mymedia.catalog SET series='蜘蛛侠2',fields='{}'
            WHERE path='1'""")
        sequel, = post(api, {"search": "蜘蛛侠2"})["groups"]
        assert len(sequel["items"]) == 1
        db.execute("""INSERT INTO mymedia.collection_source
            (external_id,language,title,poster,backdrop,summary,parts)
            VALUES ('77','zh','蜘蛛侠（系列）','','','','[]')""")
        db.execute("""UPDATE mymedia.catalog SET provider='tmdb',external_id='42',
            fields='{"_setId":"77","_setMovie":"42","title":"远征"}' WHERE path='2'""")
        db.execute("""UPDATE mymedia.catalog SET provider='tmdb',external_id='43',
            fields='{"_setId":"77","_setMovie":"43","title":"归来"}' WHERE path='1'""")
        pair, = post(api, {"search": "远征"})["groups"]
        assert len(pair["items"]) == 2 and pair["id"] != group["id"]
        assert all(m["basis"] == "TMDB 合集" for m in pair["items"])
        db.execute("UPDATE mymedia.catalog SET series='新标题',year='2026' WHERE path LIKE 'movie%'")
        assert post(api, {"item": movie})["groups"][0]["id"] == group["id"]
        db.execute("UPDATE mymedia.catalog SET removed=true WHERE path IN ('1','2')")
        assert len(post(api, {"item": split})["groups"][0]["items"]) == 3
        post(api, {"action": "save"}, pair["id"])
        missing, = post(api, {"work": pair["id"]})["groups"]
        assert missing["saved"] and missing["items"] == []
        db.execute("UPDATE mymedia.catalog SET removed=false WHERE path='2'")
        assert post(api, {"search": "远征"})["groups"][0]["id"] == pair["id"]
print("Work groups OK")
