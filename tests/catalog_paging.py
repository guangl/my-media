"""Run against a dedicated, empty mymedia_test database."""

import os
import statistics
import tempfile
import time
from pathlib import Path

import psycopg
from harness import repo, server, url, wait_for


def measure(name, request):
    times = []
    for _ in range(20):
        start = time.perf_counter()
        page = api("Catalog", request)
        times.append(1000 * (time.perf_counter() - start))
    print(f"{name}: p50={statistics.median(times):.2f}ms p95={sorted(times)[18]:.2f}ms")
    return page


with (
    psycopg.connect(url, autocommit=True, cursor_factory=psycopg.ClientCursor) as db,
    tempfile.TemporaryDirectory() as tmp,
):
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError("Requires a new mymedia_test database")
    root = Path(tmp).resolve()
    media = root / "media/shows"
    media.mkdir(parents=True)
    with server(root, 1) as api:
        api("Configure", {"serverName": "M4", "cacheGib": 1, "apply": True})
        library = api(
            "CreateLibrary",
            {
                "name": "分页",
                "kind": "series",
                "roots": [str(media)],
                "language": "zh-CN",
                "provider": "local",
            },
        )["id"]
        wait_for(api, "completed")
        fixture = """
            INSERT INTO mymedia.catalog
            (id,library_id,root,path,fingerprint,series,season,episode,year,
             technical,problem,provider,fields)
            SELECT lpad(i::text,32,'0')::uuid,%s,%s,'episode-'||i,'fixture',
              '天空'||((i-1)/100),'1',((i-1)%%100+1)::text,'2026','','','local',
              jsonb_build_object('title','天空'||((i-1)/100),'summary',repeat('简介',40))
            FROM generate_series(%s,%s) i
        """
        db.execute(fixture, (library, str(media), 1, 10000))
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from catalog_browser import check_table

            check_table(api, db, 10000)
        db.execute(fixture, (library, str(media), 10001, 100000))
        db.execute("ANALYZE mymedia.catalog")
        base = {"libraryId": library}
        browse = dict(base, skipStats=True)
        first = measure("with totals", base)
        assert first["total"] == 100000
        fast = measure("first", browse)
        assert fast["items"] == first["items"] and len(fast["items"]) == 50
        assert len(measure("with progress", dict(browse, includeProgress=True))["items"]) == 50
        after = "00000000-0000-0000-0000-000000090000"
        deep = measure("after 90000", dict(browse, after=after))
        assert deep["items"][0]["path"] == "episode-90001"
        series = dict(browse, query="天空9", exactSeries="天空9")
        page = measure("series", series)
        last = api("Catalog", dict(series, after=page["next"]))
        assert not last.get("next")
        assert [row["path"] for row in page["items"] + last["items"]] == [
            f"episode-{i}" for i in range(901, 1001)
        ]
        assert not api("Catalog", dict(series, filter="ready")).get("items")
        assert not api("Catalog", dict(series, query="海洋")).get("items")
        assert len(measure("short query", dict(browse, query="天空"))["items"]) == 50
        assert not measure("absent", dict(browse, query="海洋")).get("items")
        api("Catalog", dict(browse, sort="unknown"), expected=400)
        for order in ("path_asc", "path_desc"):
            request = dict(browse, sort=order, exactSeries="天空9")
            first = api("Catalog", request)
            last = api("Catalog", dict(request, after=first["next"]))
            paths = [row["path"] for row in first["items"] + last["items"]]
            assert paths == sorted(
                [f"episode-{i}" for i in range(901, 1001)], reverse=order == "path_desc"
            )
            assert not last.get("next")
        sql = (repo / "server/app/src/catalog/page.sql").read_text()
        db.execute("PREPARE cards(text,text,text,text,text,text,text[],text,text,text,boolean) AS " + sql)
        for cursor, title in [("", ""), (after, ""), ("", "天空9")]:
            plan = db.execute(
                "EXPLAIN (ANALYZE,BUFFERS) EXECUTE cards(%s,%s,%s,'',%s,'',NULL,'','','{}',false)",
                (library, cursor, title, title),
                prepare=False,
            )
            print("\n".join(row[0] for row in plan))
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            check_table(api, db, 100000)
