"""Verify local artwork with an isolated database, real encoders and HTTP clients."""

import os
import shutil
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen
from uuid import uuid4

import psycopg
from coverage_suites import run_mac_probe
from harness import insert_guide
from harness import repo, server, url, wait_for


def generate(path, color, size):
    subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            f"color=c={color}:s={size}:d=2",
            *(
                ["-frames:v", "1"]
                if path.suffix == ".jpg"
                else ["-f", "lavfi", "-i", "sine=duration=2"]
            ),
            str(path),
        ],
        check=True,
    )


def swift_probe(marker):
    run_mac_probe(
        [
            "swift",
            "test",
            "--disable-automatic-resolution",
            "--no-parallel",
            "--filter",
            "posterReplacementAndSmartList|appearanceAndDiscoveryAgainstPlaybackFixture",
        ],
        check=True,
        cwd=repo / "apple",
        timeout=180,
        env=dict(
            os.environ,
            MYMEDIA_POSTER_SIGNAL=str(marker),
            MYMEDIA_PLAYBACK_URL=api.base,
            MYMEDIA_LIBRARY=library,
            MYMEDIA_ITEM=row["id"],
        ),
    )


def new_episode(media, first):
    assert first in api("Shelf", {"action": "home"})["unwatched"]
    # A completed download is not visible until it reaches the monitored directory.
    pending = media.parent / "Show.S01E02.mp4"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=160x90:r=5:d=60",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=60",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            str(pending),
        ],
        check=True,
    )
    api(
        "WatchState",
        {"action": "mark", "scope": "item", "watched": True, "itemId": first},
    )
    home = api("Shelf", {"action": "home"})
    assert not home.get("unwatched")
    assert (
        not home.get("following") and not home.get("nextUp") and not home.get("today")
    )
    assert [clip["id"] for clip in api("Catalog", {"libraryId": library})["items"]] == [
        first
    ]
    pending.rename(media / pending.name)
    wait_for(
        api, "completed", api("ManageTask", {"action": "scan", "id": library})["id"]
    )
    second = next(
        clip
        for clip in api("Catalog", {"libraryId": library})["items"]
        if clip["episode"] == "2"
    )
    item = second["id"]
    assert second["playable"]
    db.execute(
        """UPDATE mymedia.catalog SET meta_episode_summary='可按需加载的分集简介',meta_episode_title='第二集',
            episode_air_date=(now() AT TIME ZONE 'Asia/Shanghai')::date,meta_verified_title=true,meta_verified_original=true,
            revision=revision+1 WHERE id=%s""",(item,))
    db.execute("""INSERT INTO mymedia.catalog_translation(item_id,field,source_text,translated,target_language)
        VALUES (%s,'episodeSummary','Original episode text','可按需加载的分集简介','zh-CN'),(%s,'title','Show',NULL,NULL)
        ON CONFLICT(item_id,field) DO UPDATE SET source_text=excluded.source_text,translated=excluded.translated,target_language=excluded.target_language""",(item,item))
    db.execute("""INSERT INTO mymedia.catalog_property(item_id,ordinal,path,kind,string_value)
        VALUES (%s,10001,ARRAY['_episodeSummarySource','url'],'string','https://en.wikipedia.org/w/index.php?oldid=123#ep2')""",(item,)
    )
    home = api("Shelf", {"action": "home"})
    index = api("Catalog", {"libraryId": library, "exactSeries": "Show", "sort": "last_watch_desc",
                            "episodeIndex": True, "includeProgress": True})
    assert {entry["id"] for entry in index["items"]} == {first, item}, index
    assert next(row for row in index["items"] if row["id"] == first)["progress"]["watched"]
    display = api("Catalog", {"libraryId": library, "displayOnly": True, "includeProgress": True})
    poster = next(r for r in display["items"] if r["id"] == item)
    assert "mp4" in poster["container"] and poster["videoCodec"] and poster["audioCodecs"]
    assert poster["measuredSeconds"] > 0 and poster["videoWidth"] > 0 and poster["videoHeight"] > 0
    assert not {"episodeSummary", "_episodeSummarySource", "_machineSource"} & {f["key"] for f in poster["fields"]}
    nav_request = {
        "libraryId": library, "exactSeries": "Show", "query": "Show", "sort": "last_watch_desc",
        "episodeIndex": True, "displayOnly": True, "includeProgress": True, "skipStats": True,
    }
    with ThreadPoolExecutor(max_workers=6) as workers:
        pages = list(workers.map(lambda _: api("Catalog", nav_request), range(12)))
    # Background thumbnail writes may advance the revision during the burst.
    for nav in pages:
        assert [r["id"] for r in nav["items"]] == [r["id"] for r in index["items"]]
        assert next(r for r in nav["items"] if r["id"] == first)["progress"]["watched"]
    def keys(page):
        return {f["key"] for r in page["items"] if r["id"] == item for f in r["fields"]}
    assert all("episodeTitle" in keys(page) and "episodeSummary" not in keys(page) for page in pages)
    window = dict(nav_request, episodeAnchor="recent")
    assert api("Catalog", window)["episodeRecent"] == first
    for watched in (False, True):
        api("WatchState", {"action": "mark", "scope": "item", "watched": watched, "itemId": first})
        assert api("Catalog", window)["episodeSeasons"][0].get("watched", 0) == int(watched)
        current = api("Catalog", nav_request)
        row = next(r for r in current["items"] if r["id"] == first)
        assert row.get("progress", {}).get("watched", False) == watched
    db.execute(
        """UPDATE mymedia.catalog SET meta_episode_title='更新标题',
        revision=revision+1 WHERE id=%s""", (item,),
    )
    updated = next(r for r in api("Catalog", nav_request)["items"] if r["id"] == item)
    assert {"key": "episodeTitle", "value": "更新标题"} in updated["fields"]
    assert "episodeSummary" in keys(index)
    assert "_episodeSummarySource" in keys(index)
    details = keys(api("Catalog", {"itemIds": [item], "displayOnly": True}))
    assert {"episodeSummary", "_episodeSummarySource"} <= details
    internal = {"_machine", "_machineSource", "_machineTarget", "_verifiedTitle", "_verifiedOriginal"}
    assert not internal & (details | keys(index) | keys(display))
    assert all(not internal & keys(page) for page in pages)
    assert home["unwatched"] == [item], home
    assert home["following"] == home["nextUp"] == home["today"] == [item], home
    # An explicit date, even a malformed one, must take precedence over the guide.
    provider,external,lang,mapping,season,episode,air=db.execute("""
        SELECT c.provider,c.external_id,l.language,coalesce(c.meta_group_id,''),c.season::int,c.episode::int,
               (now() AT TIME ZONE 'Asia/Shanghai')::date
        FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id WHERE c.id=%s""",(item,)).fetchone()
    insert_guide(db,provider,external,[dict(season=season,episode=episode,air=air)],lang,mapping)
    db.execute("UPDATE mymedia.catalog SET episode_air_date=NULL WHERE id=%s",(item,))
    db.execute("""INSERT INTO mymedia.catalog_property(item_id,ordinal,path,kind,string_value)
        VALUES (%s,10002,ARRAY['episodeAirDate'],'string',%s)""",(item,str(air)+'x'))
    assert not api("Shelf", {"action": "home"}).get("today")
    db.execute("DELETE FROM mymedia.catalog_property WHERE item_id=%s AND path=ARRAY['episodeAirDate']",(item,))
    db.execute("UPDATE mymedia.catalog SET revision=revision+1 WHERE id=%s",(item,))
    assert api("Shelf", {"action": "home"})["today"] == [item]
    saved = api(
        "Shelf",
        {
            "action": "save",
            "playlist": {"id": str(uuid4()), "title": "追番", "items": [first, item]},
        },
    )["playlists"][0]
    api("Shelf", {"action": "play", "playlist": saved, "itemId": item})
    session = api("Playback", {"itemId": item, "player": "apple"})["session"]
    api(
        "WatchState",
        {
            "action": "progress",
            "session": session,
            "sequence": 1,
            "position": 12,
            "elapsed": 12,
        },
    )
    api("WatchState", {"action": "close", "session": session})
    home = api("Shelf", {"action": "home"})
    assert not home.get("following") and not home.get("nextUp")
    assert home["unwatched"] == [item]
    current = home["playlists"][0]["currentId"]
    assert current == item and home["continuing"] == [item]
    assert (
        api("WatchState", {"action": "resume", "itemId": current})["records"][0][
            "position"
        ]
        == 12
    )
    # A manual rewrite no longer carries the provider attribution or the old translation.
    db.execute("""UPDATE mymedia.catalog SET meta_summary='原作品简介',meta_verified_title=true,meta_verified_original=true,
                   revision=revision+1 WHERE id=%s""",(item,))
    db.execute("""INSERT INTO mymedia.catalog_property(item_id,ordinal,path,kind,string_value)
        VALUES (%s,10003,ARRAY['_summarySource','url'],'string','https://en.wikipedia.org/w/index.php?oldid=123#Plot')""",(item,))
    db.execute("""INSERT INTO mymedia.catalog_translation(item_id,field,source_text,translated,target_language)
        VALUES (%s,'summary','Original plot','原作品简介','zh-CN')
        ON CONFLICT(item_id,field) DO UPDATE SET source_text=excluded.source_text,translated=excluded.translated,target_language=excluded.target_language""",(item,))
    detail = api("Catalog", {"itemIds": [item]})["items"][0]
    detail_keys = {field["key"] for field in detail["fields"]}
    assert {"_summarySource", "_episodeSummarySource"} <= detail_keys
    assert not internal & detail_keys
    api("ChangeItems", {"libraryId": library, "ids": [item], "revisions": [detail["revision"]],
                        "action": "edit", "fields": [{"key": "episodeSummary", "value": "人工分集简介"},
                                                     {"key": "summary", "value": "人工作品简介"}]})
    assert db.execute("""SELECT meta_summary,meta_episode_summary,meta_summary_source,meta_episode_summary_source
        FROM mymedia.catalog WHERE id=%s""",(item,)).fetchone()==("人工作品简介","人工分集简介",None,None)
    assert not db.execute("""SELECT FROM mymedia.catalog_property WHERE item_id=%s AND path[1] IN
        ('_summarySource','_episodeSummarySource')""",(item,)).fetchall()
    assert db.execute("""SELECT field,source_text FROM mymedia.catalog_translation WHERE item_id=%s AND
        field IN ('title','summary','episodeSummary')""",(item,)).fetchall()==[("title","Show")]
    print("OK: handoff, today, follow, next, playlist resume")


def ready(previous=""):
    for _ in range(120):
        row = api("Catalog", {"libraryId": library})["items"][0]
        if row.get("thumbnail") and row["thumbnail"] != previous:
            return row
        time.sleep(0.1)
    raise AssertionError(row)


def get(path):
    with urlopen(api.base + path, timeout=15) as response:
        assert response.headers["Content-Type"] == "image/webp"
        return response.read(), response.headers.get("ETag")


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
    generate(media / "Show.S01E01.mp4", "blue", "160x90")
    poster = media / "Show.S01E01.poster.jpg"
    generate(poster, "red", "640x960")
    # Count actual encoder attempts at the first step, even on hosts without vips.
    wrapper = root / "vips"
    wrapper.write_text(
        '#!/bin/sh\nif [ "$1" = thumbnail ]; then echo 1 >> "$COUNT"; fi\n'
        'exec "$REAL_VIPS" "$@"\n'
    )
    wrapper.chmod(0o700)
    count = root / "count"
    with server(
        root,
        1,
        PATH=f"{root}:{os.environ['PATH']}",
        COUNT=str(count),
        REAL_VIPS=shutil.which("vips") or "/usr/bin/false",
    ) as api:
        api("Configure", {"serverName": "M4", "cacheGib": 1, "apply": True})
        library = api(
            "CreateLibrary",
            {
                "name": "海报",
                "kind": "series",
                "roots": [str(media)],
                "language": "zh-CN",
                "provider": "local",
            },
        )["id"]
        wait_for(api, "completed")
        row = ready()
        url1 = row["thumbnail"]
        assert url1.startswith("/images/posters/"), row
        first, tag = get(url1)
        assert first.startswith(b"RIFF") and tag
        try:
            urlopen(Request(api.base + url1, headers={"If-None-Match": tag}))
            raise AssertionError("expected 304")
        except HTTPError as error:
            assert error.code == 304
        api("UpdateSettings", {"clearCache": True})
        poster.unlink()
        count.write_text("")
        with ThreadPoolExecutor(12) as workers:
            results = list(workers.map(get, [url1] * 12))
        assert results == [(first, tag)] * 12 and count.read_text() == "1\n"
        for width in ["240", "960"]:
            assert get(url1.replace("-1440-q90-", f"-{width}-q82-"))[0] != first
        with ThreadPoolExecutor(1) as workers:
            probe = None
            if os.getenv("MYMEDIA_POSTER_SWIFT"):
                marker = root / "ready"
                probe = workers.submit(swift_probe, marker)
                while not marker.exists():
                    if probe.done():
                        probe.result()
                        raise AssertionError("Missing Mac probe signal")
                    time.sleep(0.1)
            generate(poster, "green", "640x960")
            api(
                "ChangeItems",
                {
                    "libraryId": library,
                    "ids": [row["id"]],
                    "revisions": [row["revision"]],
                    "action": "refresh",
                },
            )
            url2 = ready(url1)["thumbnail"]
            second, new_tag = get(url2)
            assert second != first and tag != new_tag
            print(
                "OK: prewarm, 304, clear, 12 parallel reads / 1 encode, resize, replacement"
            )
            new_episode(media, row["id"])
            if probe:
                probe.result()
