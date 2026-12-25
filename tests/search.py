"""Search ranking, outbox catch-up, restart and rebuild in a disposable database."""

import os
import statistics
import tempfile
import time
from pathlib import Path
from urllib.request import urlopen

import psycopg
from harness import server, url, wait_for
from search_global import check_global
from search_mentions import check_quality


def metric(key):
    with urlopen(api.base + "/metrics", timeout=3) as response:
        for line in response.read().decode().splitlines():
            if line.startswith("mymedia_" + key + " "):
                return int(line.split()[1])
    raise AssertionError(key)


def synced(timeout=15):
    start = time.monotonic()
    while time.monotonic() - start < timeout:
        mark = db.execute(
            "SELECT watermark FROM mymedia.publish_state WHERE NOT EXISTS(SELECT FROM mymedia.outbox WHERE published IS NULL)"
        ).fetchone()
        if mark and mark[0] and mark[0] == metric("search_position"):
            print(
                "Indexed", mark[0], "events in", round(time.monotonic() - start, 3), "s"
            )
            return
        time.sleep(0.15)
    raise AssertionError(("index not current", mark, metric("search_position")))


def query(term, **kwargs):
    return api("Catalog", dict(libraryId=library, skipStats=True, query=term, **kwargs))


def ids(term, **kwargs):
    return [row["id"] for row in query(term, **kwargs).get("items", [])]


def wait_metric(name, threshold, timeout=30):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if metric(name) >= threshold:
            return
        time.sleep(0.05)
    raise AssertionError((name, metric(name)))


with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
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
        api("Configure", {"serverName": "Search", "cacheGib": 1, "apply": True})
        library = api(
            "CreateLibrary",
            {
                "name": "搜索",
                "kind": "series",
                "roots": [str(media)],
                "language": "zh-CN",
                "provider": "local",
            },
        )["id"]
        wait_for(api, "completed")
        # These catalog rows have no files. A startup rescan would mark them missing.
        db.execute("""UPDATE mymedia.library SET rules='{"watch":false}', dirty_at=NULL WHERE id=%s""", (library,))
        size = 100000 if os.getenv("MYMEDIA_SEARCH_BENCH") else 1100
        db.execute(
            """INSERT INTO mymedia.catalog
            (id,library_id,root,path,fingerprint,series,season,episode,year,
             technical,problem,provider,external_id,fields)
            SELECT lpad(i::text,32,'0')::uuid,%s,%s,'episode-'||lpad(i::text,6,'0'),'fixture',
              'Series '||i,'1',i::text,'2026','','','local','tt'||lpad(i::text,6,'0'),
              CASE WHEN i=99 THEN '{"title":"我推的孩子","voices":"花泽香菜","aliases":"星野爱"}'::jsonb
              WHEN i=71 THEN '{"title":"龙猫"}'::jsonb
              WHEN i=72 THEN '{"title":"龍貓"}'::jsonb
              WHEN i=73 THEN '{"title":"ドラえもん"}'::jsonb
              WHEN i=74 THEN '{"title":"さくら"}'::jsonb
              WHEN i=75 THEN '{"title":"魔法少女","summary":"ドラえもん"}'::jsonb
              WHEN i<=60 THEN '{"summary":"我推的孩子"}'::jsonb
              ELSE jsonb_build_object('title','天空之城'||i) END
            FROM generate_series(1,%s) i""",
            (library, str(media), size),
        )
        db.execute("ANALYZE mymedia.catalog")
        target = db.execute(
            "SELECT id::text FROM mymedia.catalog WHERE external_id='tt000099'"
        ).fetchone()[0]
        if size == 100000:
            for _ in range(300):
                position = metric("search_position")
                if position > 1000:
                    break
                time.sleep(0.05)
            assert 1000 < position < size
            print("Stopping mid-index at", position)
    with server(root, 1) as api:
        synced(300)
        before = metric("indexed_searches_total")
        for term in [
            "孩子",
            "我推的孩子",
            "wtdhz",
            "wotui",
            "wotuidehaizi",
            "香菜",
            "星野爱",
            "TT000099",
            "episode-000099",
        ]:
            result = ids(term)
            assert result and result[0] == target, (term, result[:3])
        assert metric("indexed_searches_total") == before + 9
        samples = dict(db.execute(
            "SELECT episode::int, id::text FROM mymedia.catalog WHERE episode::int BETWEEN 71 AND 75"
        ).fetchall())
        assert ids("龙猫") == [samples[71], samples[72]]
        assert ids("龍貓") == [samples[72], samples[71]]
        assert ids("花澤香菜") == [target]
        assert ids("どらえもん") == [samples[73], samples[75]]
        assert ids("Doraemon") == [samples[73]]
        assert ids("サクラ") == ids("sakura") == [samples[74]]
        assert ids("我推的孩了") == [target]
        assert ids("doraeomn") == [samples[73]]
        assert not ids("tt999999")
        first = query("孩子")
        rest = query("孩子", after=first["next"])
        assert len({row["id"] for row in first["items"] + rest["items"]}) == 61
        assert not ids("孩子", filter="review")
        assert ids("孩子", sort="path_asc")[0] != target
        assert not ids("不匹配")
        broad = query("天空")
        assert len(broad["items"]) == 50 and broad["literalSearch"]
        assert not first.get("literalSearch")
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1440, "height": 900})
                page.set_default_timeout(8000)
                page.goto(api.base + f"/catalog?library={library}&files=1")
                search = page.get_by_label("查找", exact=True)
                search.fill("wtdhz")
                search.press("Enter")
                page.locator(f'[data-item-id="{target}"]').wait_for()
                assert page.locator("[data-item-id]").count() == 1
                if dest := os.getenv("MYMEDIA_SCREENSHOT_DIR"):
                    page.screenshot(path=Path(dest) / "catalog-search.png")
                search.fill("天空")
                search.press("Enter")
                page.get_by_text("当前仅按原文匹配", exact=False).wait_for()
                browser.close()
        if os.getenv("MYMEDIA_SEARCH_BENCH"):
            for term in ["孩子", "wtdhz", "龍貓", "サクラ", "doraemon", "我推的孩了", "doraeomn", "不匹配", "天空"]:
                times = []
                for _ in range(50):
                    start = time.perf_counter()
                    ids(term)
                    times.append((time.perf_counter() - start) * 1000)
                print(
                    term,
                    "ms P50/P95/P99",
                    round(statistics.median(times), 2),
                    round(sorted(times)[47], 2),
                    round(max(times), 2),
                )
        if size == 1100:
            check_global(api, db, root, synced, library, target)
            synced()
            api("LibraryChanges", {"cursor": "bad"}, 400)
            api("LibraryChanges", {"cursor": "1:invalid:-"}, 400)
            page = api("LibraryChanges", {})
            assert page["reset"] and page["more"] and len(page["items"]) == 50
            stale = "9999999999:00000000-0000-0000-0000-000000000000:-"
            assert api("LibraryChanges", {"cursor": stale}) == page
            snapshot = [row["id"] for row in page["items"]]
            while page.get("more"):
                page = api("LibraryChanges", {"cursor": page["cursor"]})
                assert not page.get("reset")
                snapshot.extend(row["id"] for row in page.get("items", []))
            assert len(snapshot) == len(set(snapshot)) == db.execute(
                "select count(*) from mymedia.catalog where not removed").fetchone()[0]
            checkpoint = {"cursor": page["cursor"]}
            assert api("LibraryChanges", checkpoint) == checkpoint
        active = next((root / "1/indexes/search-v3").glob("*/meta.json")).parent
        active.with_suffix(".rebuild").touch()
        if size == 100000:
            wait_metric("search_rebuild_position", 1)
            assert ids("wtdhz") == [target]
            assert metric("search_rebuilds_total") == 0
            print("Old index serving during rebuild at", metric("search_rebuild_position"))
        db.execute(
            """UPDATE mymedia.catalog SET fields='{"title":"流浪地球"}',revision=revision+1 WHERE id=%s""",
            (target,),
        )
        assert ids("流浪地球") == [target]
        synced()
        assert not ids("wtdhz") and ids("lldq") == [target]
        wait_metric("search_rebuilds_total", 1, 300)
        assert active.with_suffix(".active").read_text() == "b"
        assert not ids("wtdhz") and ids("lldq") == [target]
    db.execute(
        "UPDATE mymedia.catalog SET external_id='nm4321',revision=revision+1 WHERE id=%s",
        (target,),
    )
    with server(root, 1) as api:
        synced()
        assert not ids("tt000099") and ids("nm4321") == [target]
        if size == 1100:
            active.with_suffix(".rebuild").touch()
            wait_metric("search_rebuilds_total", 1)
            assert active.with_suffix(".active").read_text() == "a"
            assert ids("lldq") == [target]
            delta = api("LibraryChanges", checkpoint)
            assert [row["id"] for row in delta["items"]] == [target]
            assert delta == api("LibraryChanges", checkpoint)
            checkpoint = {"cursor": delta["cursor"]}
        db.execute(
            "UPDATE mymedia.catalog SET removed=true,revision=revision+1 WHERE id=%s",
            (target,),
        )
        synced()
        assert not ids("lldq") and not ids("流浪地球")
        if size == 1100:
            assert api("LibraryChanges", checkpoint)["removed"] == [target]
            print("Library sync OK: snapshot, replay, updates across restart, deletion and cursor reset")
    if size == 1100:
        meta = active / "meta.json"
        meta.write_text("bad metadata")
        with server(root, 1) as api:
            assert len(ids("孩子")) == 50
            synced()
            assert ids("sakura") == ids("sakuar") == [samples[74]]
            assert (
                not ids("lldq")
                and ids("tkzc1100")
                and metric("indexed_searches_total") >= 2
            )
            assert list(meta.parent.parent.glob("*.damaged-*"))
            check_quality(db, library, synced, query)
    print("Search OK")
