"""Run against a dedicated, empty mymedia_test database."""

import json
import os
import statistics
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.request import urlopen

import psycopg
from harness import repo, server, url, wait_for
from render_query import render_query


def check_literal_metadata(db, library):
    # Query the fallback directly so the background index cannot mask a lost match.
    sql = render_query(repo / "server/app/src/library/catalog/page.sql").replace("VALUES ($11::text, $12::text)", "SELECT NULL::text,NULL::text WHERE false")
    with db.transaction(force_rollback=True):
        item = db.execute(
            "UPDATE mymedia.catalog_item SET note='仅限内部' WHERE path='episode-1' RETURNING id"
        ).fetchone()[0]
        db.execute("INSERT INTO mymedia.catalog_credit(item_id,position,name) VALUES(%s,1,'山川')", (item,))
        db.execute("INSERT INTO mymedia.catalog_identifier VALUES(%s,'test','雨林')", (item,))
        db.execute("INSERT INTO mymedia.catalog_rating(item_id,provider,score) VALUES(%s,'test','优秀')", (item,))
        db.execute("INSERT INTO mymedia.catalog_translation(item_id,field,translated) VALUES(%s,'title','海港')", (item,))
        db.execute("PREPARE literal(text,text,text,text,text,text,text[],text,text,boolean) AS " + sql)
        for term in ("山川", "雨林", "优秀", "海港", "仅限内部"):
            rows = db.execute(
                "EXECUTE literal(%s,'',%s,'','','',NULL,'','',false)",
                (library, term), prepare=False,
            ).fetchall()
            expected = [] if term == "仅限内部" else [str(item)]
            assert [str(row[3]) for row in rows] == expected, term
        db.execute("DEALLOCATE literal")


def concurrent_snapshots(api, db):
    def publish():
        while db.execute("SELECT EXISTS(SELECT FROM mymedia.outbox WHERE published IS NULL)").fetchone()[0]:
            db.execute("SELECT mymedia.publish_batch(500)")

    def peak_rss():
        with urlopen(api.base + "/metrics", timeout=5) as response:
            return next(int(line.split()[1]) for line in response
                        if line.startswith(b"mymedia_peak_resident_bytes "))

    def mirror(page, sizes, initial_seconds):
        start = time.perf_counter()
        result = {}
        # Include the post-snapshot delta even if the final snapshot has no more pages.
        # Allow a full replay even if unrelated changes arrive during the walk.
        for _ in range(2 * (100000 // 50) + 100):
            for item in page.get("items", []):
                result[item["id"]] = item["title"]
            for key in page.get("removed", []):
                result.pop(key, None)
            cursor = page["cursor"]
            page = api("LibraryChanges", {"cursor": cursor}, response_sizes=sizes)
            assert not page.get("reset")
            if page["cursor"] == cursor:
                assert cursor.endswith(":-"), "snapshot stalled before delta replay"
                elapsed = initial_seconds + time.perf_counter() - start
                print(f"Snapshot and replay: {len(result)} items in {elapsed:.2f}s, "
                      f"{len(sizes)} responses, {sum(sizes)} body bytes")
                return result, cursor
        raise AssertionError("cursor failed to converge")

    publish()
    samples = []
    pages = []
    for _ in range(2):
        sizes = []
        start = time.perf_counter()
        pages.append(api("LibraryChanges", response_sizes=sizes))
        samples.append((sizes, time.perf_counter() - start))
    assert pages[0] == pages[1] and len(pages[0]["items"]) == 50
    with ThreadPoolExecutor(max_workers=2) as pool:
        clients = [pool.submit(mirror, page, *sample) for page, sample in zip(pages, samples, strict=True)]
        # Insert behind the first cursor, remove one cached item and edit another.
        db.execute("""
            INSERT INTO mymedia.catalog
            (id,library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,meta_title)
            SELECT '00000000-0000-0000-0000-00000000000a',library_id,root,'added','fixture',
              '新增','1','1','2026','','','local','新增'
            FROM mymedia.catalog WHERE path='episode-1'
        """)
        db.execute("UPDATE mymedia.catalog SET removed=true, revision=revision+1 WHERE path='episode-2'")
        db.execute("""UPDATE mymedia.catalog SET meta_title='修正',
                   revision=revision+1 WHERE path='episode-4'""")
        publish()
        expected = dict(db.execute("SELECT id::text,meta_title FROM mymedia.catalog WHERE NOT removed"))
        assert len(expected) == 100000
        snapshots = [client.result() for client in clients]
        for result, _ in snapshots:
            assert result == expected

    print(f"After snapshots: service lifetime peak RSS {peak_rss()} bytes")
    # Interrupt at the 50-item boundary, then request the same page again.
    start = time.perf_counter()
    changed = dict(db.execute("""
        UPDATE mymedia.catalog SET meta_title='改名'||path,
            revision=revision+1 WHERE id IN (
            SELECT id FROM mymedia.catalog WHERE NOT removed ORDER BY id LIMIT 100)
        RETURNING id::text,meta_title
    """))
    assert len(changed) == 100
    publish()
    for _, cursor in snapshots:
        sizes = []
        seen = {}
        for _ in range(2):
            page = api("LibraryChanges", {"cursor": cursor}, response_sizes=sizes)
            assert page == api("LibraryChanges", {"cursor": cursor}, response_sizes=sizes)
            assert not page.get("reset") and not page.get("removed")
            seen.update((row["id"], row["title"]) for row in page["items"])
            cursor = page["cursor"]
        assert seen == changed
        assert api("LibraryChanges", {"cursor": cursor}, response_sizes=sizes) == {"cursor": cursor}
        print(f"Replay including duplicate requests: {len(sizes)} responses, {sum(sizes)} body bytes")
    print(f"After replay: service lifetime peak RSS {peak_rss()} bytes")
    print(f"Concurrent snapshots and 100 changes OK in {time.perf_counter()-start:.2f}s for replay")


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
             technical,problem,provider,meta_title,meta_summary)
            SELECT lpad(i::text,32,'0')::uuid,%s,%s,'episode-'||i,'fixture',
              '天空'||((i-1)/100),'1',((i-1)%%100+1)::text,'2026','','','local',
              '天空'||((i-1)/100),repeat('简介',40)
            FROM generate_series(%s,%s) i
        """
        db.execute(fixture, (library, str(media), 1, 10000))
        check_literal_metadata(db, library)
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from catalog_browser import check_table

            check_table(api, db, 10000)
        db.execute(fixture, (library, str(media), 10001, 100000))
        db.execute("ANALYZE mymedia.catalog_item")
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
        window = dict(series, sort="last_watch_desc", episodeIndex=True, displayOnly=True,
                      includeProgress=True, skipStats=True, episodeAnchor="recent",
                      episodeWork=page["items"][0]["workKey"])
        start = api("Catalog", window)
        assert start["episodeSeasons"][0]["count"] == 100
        assert not start.get("episodePrevious")
        chunk = start
        seen = []
        while True:
            assert 0 < len(chunk["items"]) <= 12
            seen.extend(int(row["episode"]) for row in chunk["items"])
            if not chunk.get("episodeFollowing"):
                break
            chunk = api("Catalog", dict(window, episodeAnchor=chunk["episodeFollowing"]))
            assert len(seen) <= 100
        assert seen == list(range(1, 101))
        back = api("Catalog", dict(window, episodeAnchor=chunk["episodePrevious"]))
        assert [int(row["episode"]) for row in back["items"]] == list(range(85, 97))
        jumped = api("Catalog", dict(window, episodeAnchor=back["items"][5]["id"]))
        assert jumped["items"][4]["episode"] == "90"
        assert not api("Catalog", dict(window, episodeWork="unrelated")).get("items")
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
        if os.getenv("MYMEDIA_EXPLAIN_PAGING") == "1":
            sql = render_query(repo / "server/app/src/library/catalog/page.sql").replace("VALUES ($11::text, $12::text)", "SELECT NULL::text,NULL::text WHERE false")
            db.execute("PREPARE cards(text,text,text,text,text,text,text[],text,text,boolean) AS " + sql)
            for cursor, title in [("", ""), (after, ""), ("", "天空9")]:
                plan = db.execute(
                    "EXPLAIN (ANALYZE,BUFFERS) EXECUTE cards(%s,%s,%s,'',%s,'',NULL,'','',false)",
                    (library, cursor, title, title),
                    prepare=False,
                )
                print("\n".join(row[0] for row in plan))
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            # The UI must enqueue exactly two refreshes. There are no real
            # files to scrape here, so do not let missing paths trigger a
            # 100k-row reconciliation during the concurrent snapshot test.
            db.execute("UPDATE mymedia.work_limit SET slots=0 WHERE kind='metadata'")
            check_table(api, db, 100000)

        db.execute("""UPDATE mymedia.catalog SET
          meta_title='阿尔法',meta_filming_date='2021-04-23',meta_date='2030-08-21',meta_votes='100',meta_country='中国',meta_language='zh',meta_rating='8.1',
          probe_present=true,probe_audio=ARRAY['aac','flac'],probe_video='hevc',probe_hdr='yes',probe_resolution='4k',probe_chinese='yes',probe_mandarin='no',probe_duration=21,
          fingerprint='1:2:100:4' WHERE path='episode-999'""")
        db.execute("""UPDATE mymedia.catalog SET
          meta_title='北京',meta_votes='9',meta_rating='9.0',
          probe_present=true,probe_duration=9,fingerprint='1:2:9:4' WHERE path='episode-902'""")
        # An exact series forces the PostgreSQL fallback even after indexing.
        for literal, expected in [
            ("阿尔法", ["episode-999"]), ("北京", ["episode-902"]),
            ("EPISODE-999", ["episode-999"]), ("999 天空9", ["episode-999"]),
            ("999天空9", []), ("しろ", []),
        ]:
            result = api("Catalog", dict(series, query=literal))
            assert [item["path"] for item in result.get("items", [])] == expected, literal
        for field in ("pinyin", "original", "release", "filmed", "added", "updated", "rating",
                      "votes", "last_watch", "plays", "size", "duration", "random"):
            for suffix in (("",) if field == "random" else ("_asc", "_desc")):
                request = dict(series, sort=field + suffix)
                first = api("Catalog", request)
                cursor = first["next"]
                last = api("Catalog", dict(request, after=cursor))
                assert not last.get("next")
                paths = [row["path"] for row in first["items"] + last["items"]]
                assert len(paths) == len(set(paths)) == 100
                if field in ("votes", "size", "duration", "rating"):
                    expected = ["episode-902", "episode-999"]
                    if (suffix == "_desc") != (field == "rating"):
                        expected.reverse()
                    assert paths[:2] == expected, (field, suffix, paths[:2])
                if field == "filmed" and suffix == "_asc":
                    assert paths[0] == "episode-999"
                if field == "pinyin" and suffix == "_asc":
                    assert paths[:2] == ["episode-999", "episode-902"]
                if field == "random":
                    start = cursor.split(":")[0] + ":"
                    assert first == api("Catalog", dict(request, after=start))
                    api("Catalog", dict(request, after="random-fake:"), expected=400)
                    assert last == api("Catalog", dict(request, after=cursor))
                    api("Catalog", dict(request, sort="rating_desc", after=cursor), expected=400)
        rules = dict(country="中国", language="zh", resolution="4k", hdr="yes", audio="FLAC",
                     video="HEVC", chinese="yes", mandarin="no", versions="no")
        criteria = [{"key": key, "value": value} for key, value in rules.items()]
        assert [r["path"] for r in api("Catalog", dict(series, criteria=criteria))["items"]] == ["episode-999"]
        api("Catalog", dict(series, criteria=[{"key": "hdr", "value": "maybe"}]), expected=400)
        # An alternate cut at the page boundary must not consume another slot.
        db.execute("UPDATE mymedia.catalog SET episode='12' WHERE path='episode-913'")
        db.execute("UPDATE mymedia.catalog SET season='2',episode='1' WHERE path='episode-1000'")
        versions = api("Catalog", window)
        assert len(versions["items"]) == 13
        assert [s["count"] for s in versions["episodeSeasons"]] == [98, 1]
        more = api("Catalog", dict(window, episodeAnchor=versions["episodeFollowing"]))
        assert more["items"][0]["episode"] == "14"
        jump = api("Catalog", dict(window, episodeAnchor=versions["episodeSeasons"][1]["firstId"]))
        assert jump["items"][-1]["season"] == "2"
        db.execute("UPDATE mymedia.catalog SET episode='13' WHERE path='episode-913'")
        db.execute("UPDATE mymedia.catalog SET season='1',episode='100' WHERE path='episode-1000'")
        concurrent_snapshots(api, db)
