"""Exercise non-video indexing, user edits and identity on a fresh test DB."""

import json
import os
import shlex
import shutil
import subprocess
import tempfile
import time
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for
from local_media_browser import check_players
from local_media_delivery import check_audio_formats, check_delivery
from local_media_progress import check_moved, check_progress, check_shorter_disc, check_unavailable


def generate(*args):
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", *args], check=True, timeout=20)


def samples(media):
    for kind in ("movie", "music", "novel", "comic"):
        (media / kind).mkdir(parents=True)
    video = media / "movie/Harbor.mkv"
    generate(
        "-f",
        "lavfi",
        "-i",
        "color=blue:size=320x180:rate=10",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440",
        "-t",
        "5",
        "-c:v",
        "libx264",
        "-c:a",
        "aac",
        video,
    )
    (video.with_suffix(".ass")).write_text("[Events]\n")
    generate(
        "-f", "lavfi", "-i", "sine=frequency=330:duration=12", media / "music/Disc.flac"
    )
    cue = media / "music/Disc.cue"
    cue.write_text(
        'FILE "Disc.flac" WAVE\n'
        + "".join(
            f"  TRACK {i + 1:02} AUDIO\n    INDEX 01 00:{i:02}:00\n" for i in range(12)
        )
    )
    (media / "novel/Book.txt").write_text(
        "第一卷 港口\n第一章 夜雨\n他重新翻回第一章。\n第二卷 北岸\n第一章 天明\n"
    )
    page = media / "page.png"
    generate("-i", video, "-frames:v", "1", page)
    with zipfile.ZipFile(media / "comic/Vol10.cbz", "w") as z:
        for n in range(91, 100):
            for p in range(12, 0, -1):
                z.write(page, f"{n}/{p}.png")
    return video, cue


def wait_for_initial_scan(api, db, library_id):
    # Watcher jobs from earlier libraries can appear first in ListTasks.
    (task,) = db.execute(
        "SELECT id::text FROM mymedia.scan WHERE library_id=%s AND trigger_kind='initial'",
        (library_id,),
    ).fetchone()
    wait_for(api, "completed", task)


def fallback_tools(directory):
    # Leave all other operations intact, including source poster validation.
    directory.mkdir()
    encoders = subprocess.check_output(["ffmpeg", "-hide_banner", "-encoders"], timeout=10)
    if b" libwebp " in encoders:
        tools = ("vips", "cwebp")
    elif shutil.which("cwebp"):
        tools = ("vips",)
    else:
        tools = ()
    for name in tools:
        binary = shutil.which(name)
        wrapper = directory / name
        wrapper.write_text(
            "#!/bin/sh\n"
            'case "$*" in *"/shared/images/catalog/v2-"*) '
            f'touch {shlex.quote(str(directory / (name + ".failed")))}; exit 1;; esac\n'
            + (f'exec {shlex.quote(binary)} "$@"\n' if binary else "exit 127\n")
        )
        wrapper.chmod(0o700)
    return str(directory) + os.pathsep + os.environ["PATH"], tools


def check_posters(api, db, media):
    # Two titles share the same artwork. A truncated image with plausible
    # dimensions must not prevent the second extension from being tried.
    folder = media / "posters"
    folder.mkdir()
    video = (media / "movie/Moved/Harbor.mkv").read_bytes()
    png = (media / "page.png").read_bytes()
    for name in ("North", "South", "East", "West"):
        (folder / f"{name}.mkv").write_bytes(video)
    (folder / "North.poster.jpg").write_bytes(png[:33])
    (folder / "North.poster.png").write_bytes(png)
    (folder / "North-thumb.jpg").write_bytes(png)
    (folder / "North.clearlogo.png").write_bytes(png)
    (folder / "South.poster.jpg").write_bytes(b"not an image")
    (folder / "South.poster.png").write_bytes(png)
    (folder / "East.poster.jpg").symlink_to(media / "page.png")
    generate("-f", "lavfi", "-i", "color=size=400x40", "-frames:v", "1",
             folder / "East.poster.png")
    with (folder / "West.poster.png").open("wb") as f:
        f.truncate(16 * 1024 * 1024 + 1)
    lib = api("CreateLibrary", {
        "kind": "movie", "provider": "local", "name": "Artwork", "language": "zh-CN", "roots": [str(folder)],
    })["id"]
    wait_for_initial_scan(api, db, lib)
    for _ in range(150):
        rows = api("Catalog", {"libraryId": lib}).get("items", [])
        images = {Path(i["path"]).stem: i.get("thumbnail") for i in rows}
        if len(images) == 4 and all(images.values()):
            break
        time.sleep(0.1)
    else:
        raise AssertionError(images)
    fields = {Path(i["path"]).stem: {f["key"]: f.get("value") for f in i.get("fields", [])} for i in rows}
    # A missing metadata peer must not block local poster processing or
    # consume the retries of an unrelated automatic lookup.
    assert db.execute("""
        SELECT EXISTS (SELECT 1 FROM mymedia.catalog_item
          WHERE provider='auto' AND refresh_at IS NOT NULL AND claim IS NULL
          AND refresh_failures=0 AND NOT removed AND missing_since IS NULL)
    """).fetchone()[0]
    assert images["North"].endswith("-1440-q90-v1.webp")
    digest = images["North"].removesuffix("-1440-q90-v1.webp")
    assert fields["North"]["still"] == fields["North"]["logo"] == digest + "-480-q82-v1.webp"
    assert not fields["South"].get("still")
    assert images["North"] == images["South"]
    assert images["North"].startswith("/images/posters/")
    for key in ("East", "West"):
        assert images[key].startswith("/images/catalog/")
        with urlopen(api.base + images[key], timeout=10) as response:
            assert response.read(12)[8:] == b"WEBP"

    def fetch_width(width):
        address = api.base + digest + f"-{width}-q82-v1.webp"
        with urlopen(address, timeout=10) as response:
            assert response.headers["Content-Type"] == "image/webp"
            assert "immutable" in response.headers["Cache-Control"]
            tag = response.headers["ETag"]
            data = response.read()
            assert data[:4] == b"RIFF" and data[8:12] == b"WEBP"
        assert_status(Request(address, headers={"If-None-Match": tag}), 304)
        return data

    with ThreadPoolExecutor(max_workers=4) as pool:
        copies = list(pool.map(fetch_width, [240] * 4))
    assert len(set(copies)) == 1
    for width in (240, 480, 960):
        data = fetch_width(width)
        size = subprocess.check_output([
            "ffprobe", "-v", "error", "-show_entries", "stream=width",
            "-of", "csv=p=0", "-",
        ], input=data, timeout=5)
        assert int(size) == width
    for name in ("missing", "0" * 64 + "-480-q82-v1.webp"):
        assert_status(api.base + "/images/posters/" + name, 404)
    print("Posters OK: fallback, reuse, concurrent variants and ETags")


def check_tracks(api, db, media):
    folder = media / "tracks"
    folder.mkdir()
    video = media / "movie/Moved/Harbor.mkv"
    for name, stream in (("Silent", "0:v"), ("Audio", "0:a")):
        generate("-i", video, "-map", stream, "-c", "copy", folder / f"{name}.mkv")
    generate("-f", "lavfi", "-i", "testsrc2=size=160x96:rate=24:duration=6",
             "-c:v", "mpeg2video", folder / "Elementary.M2V")
    for name, codec, options in [
        ("RawAVC.h264", "libx264", []),
        ("RawHEVC.hevc", "libx265", ["-x265-params", "pools=1:log-level=error"]),
    ]:
        generate("-f", "lavfi", "-i", "testsrc2=size=160x96:rate=24:duration=6",
                 "-c:v", codec, *options, folder / name)
    (folder / "Disguised.mp4").write_bytes(video.read_bytes())
    trailing = media / "ending.srt"
    trailing.write_text("1\n00:00:04,000 --> 00:00:12,000\nEnding\n")
    generate("-i", video, "-f", "lavfi", "-i", "sine=duration=8", "-i", trailing,
             "-map", "0:v:0", "-map", "0:a:0", "-map", "1:a:0", "-map", "2:s:0",
             "-c", "copy", "-c:a:1", "aac", "-disposition:a:0", "default",
             "-disposition:a:1", "0", folder / "Trailing.mkv")
    (folder / "Caption.mkv").write_bytes(video.read_bytes())
    (folder / "Caption.srt").write_text("missing time range")
    lib = api("CreateLibrary", {
        "kind": "movie", "name": "Tracks", "language": "zh-CN", "roots": [str(folder)],
    })["id"]
    wait_for_initial_scan(api, db, lib)
    rows = api("Catalog", {"libraryId": lib})["items"]
    items = {Path(row["path"]).stem: row for row in rows}
    for name, reason in (("Silent", "缺少音频轨"), ("Audio", "缺少视频轨")):
        assert items[name]["reason"] == reason, items[name]
        assert not items[name].get("playable")
    for audio, expected in [(0, 5), (1, 8)]:
        session = api("Playback", dict(itemId=items["Trailing"]["id"], player="apple",
                                        mode="auto", audio=audio))
        assert abs(session["duration"] - expected) < 0.1, session["duration"]
        with urlopen(api.base + session["url"], timeout=10) as playlist:
            total = sum(float(row.split(":")[1].rstrip(",")) for row in
                        playlist.read().decode().splitlines() if row.startswith("#EXTINF:"))
        assert abs(total - expected) < 0.1, total
        api("WatchState", dict(action="close", session=session["session"]))
    for name in ("Elementary", "RawAVC", "RawHEVC"):
        raw = items[name]
        assert raw["playable"]
        playback = api("Playback", dict(itemId=raw["id"], player="apple", mode="auto"))
        assert abs(playback["duration"] - 6) < 0.01
        assert playback["audio"] == "no" and playback["fps"] == 24
        assert playback["url"].endswith("/compatible.mp4")
        with urlopen(api.base + playback["url"], timeout=10) as response:
            payload = response.read()
        frames = subprocess.check_output([
            "ffprobe", "-v", "error", "-count_frames", "-show_entries", "stream=codec_name,nb_read_frames",
            "-of", "csv=p=0", "-",
        ], input=payload, timeout=10)
        assert frames.strip() == b"h264,144", frames
        api("WatchState", dict(action="close", session=playback["session"]))
    disguised = items["Disguised"]["id"]
    for player in ("apple", "mpv"):
        session = api("Playback", dict(itemId=disguised, player=player, mode="auto"))
        with urlopen(api.base + session["url"], timeout=10) as stream:
            if player == "apple":
                assert session["mode"] == "remux" and stream.read().startswith(b"#EXTM3U")
            else:
                assert stream.headers.get_content_type() == "video/x-matroska"
        api("WatchState", dict(action="close", session=session["session"]))
    assert "外挂字幕异常" in items["Caption"]["technical"]
    assert items["Caption"]["playable"]
    print("Tracks OK: incomplete streams and damaged sidecar subtitles")


def check_hls(api, db, media):
    folder = media / "streams"
    folder.mkdir()
    for kind in ("mpegts", "fmp4"):
        sub = folder / kind
        sub.mkdir()
        generate("-i", media / "movie/Moved/Harbor.mkv", "-c:v", "libx264", "-g", "10",
                 "-c:a", "aac", "-f", "hls", "-hls_time", "1", "-hls_list_size", "0",
                 "-hls_segment_type", kind, sub / "secret.m3u8")
        (folder / f"{kind}.m3u8").write_text(
            f"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900000\n{kind}/secret.m3u8\n")
    (folder / "Remote.m3u8").write_text(
        "#EXTM3U\n#EXTINF:5,\nhttps://example.invalid/part.ts\n#EXT-X-ENDLIST\n")
    lib = api("CreateLibrary", dict(kind="movie", name="HLS", language="zh-CN", roots=[str(folder)]))["id"]
    wait_for_initial_scan(api, db, lib)
    rows = api("Catalog", {"libraryId": lib})["items"]
    items = {Path(row["path"]).stem: row for row in rows}
    assert set(items) == {"mpegts", "fmp4", "Remote"} and len(rows) == 3, items
    assert not items["Remote"].get("playable")
    for kind in ("mpegts", "fmp4"):
        assert items[kind]["playable"], items[kind]
        session = api("Playback", dict(itemId=items[kind]["id"], player="apple", mode="auto"))
        assert abs(session["duration"] - 5) < 0.1, session
        manifest = api.base + session["url"]
        with urlopen(manifest, timeout=10) as response:
            body = response.read()
            assert int(response.headers["Content-Length"]) == len(body)
            assert "Transfer-Encoding" not in response.headers
            content = body.decode()
            assert "secret" not in content and "#EXT-X-ENDLIST" in content
        segment = manifest.rsplit("/", 1)[0] + "/" + ("0.ts" if kind == "mpegts" else "0.m4s")
        with urlopen(Request(segment, headers={"Range": "bytes=0-31"}), timeout=10) as part:
            assert part.status == 206 and len(part.read()) == 32
        # Decode the HTTP playlist through the session, including fMP4 init.
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-i", manifest,
                        "-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"], timeout=20, check=True)
        assert_status(manifest.replace("index.m3u8", "original"), 404)
        (folder / kind / ("secret0.ts" if kind == "mpegts" else "secret0.m4s")).write_bytes(b"changed")
        assert_status(segment, 410)
        api("WatchState", dict(action="close", session=session["session"]))
    print("Local HLS OK: TS and fMP4 playback, ranges and replacement")


def assert_status(request, status):
    try:
        with urlopen(request, timeout=10) as response:
            raise AssertionError(response.status)
    except HTTPError as error:
        assert error.code == status, error
        error.close()


with (
    psycopg.connect(url, autocommit=True) as db,
    tempfile.TemporaryDirectory() as folder,
):
    if (
        not __debug__
        or not db.info.dbname.startswith("mymedia_test")
        or db.execute("select to_regclass('mymedia.library')").fetchone()[0]
    ):
        raise RuntimeError("Requires new mymedia_test database")
    root = Path(folder).resolve()
    media = root / "media"
    video, cue = samples(media)
    tools = root / "tools"
    search_path, failures = fallback_tools(tools)
    libraries = {}
    with server(root, 1, MYMEDIA_NON_VIDEO="1", PATH=search_path) as api:
        api("Configure", {"serverName": "Test", "cacheGib": 10, "apply": True})

        def scan(library_id):
            task = api("ManageTask", {"id": library_id, "action": "scan"})["id"]
            wait_for(api, "completed", task)

        def items(library_id):
            return api("Catalog", {"libraryId": library_id})["items"]

        for kind in ("movie", "music", "novel", "comic"):
            directory = media / kind
            req = {
                "kind": kind,
                "name": kind,
                "language": "zh-CN",
                "roots": [str(directory)],
            }
            if kind != "movie":
                api("CreateLibrary", dict(req, provider="tmdb"), 400)
            lib = api("CreateLibrary", req)["id"]
            wait_for_initial_scan(api, db, lib)

            libraries[kind] = lib
            (row,) = items(lib)
            check_delivery(api, kind, row, media)
            saved = check_progress(api, kind, row)
            key = row["id"]

            def index(offset=0, lib=lib, key=key):
                return api(
                    "Catalog", {"libraryId": lib, "contentsId": key, "offset": offset}
                )

            if kind == "movie":
                assert row["playable"]
                assert row["technical"].endswith(" · sd"), row["technical"]
                # A previous probe timed out. Rescanning must inspect the exact
                # same bytes even when the file fingerprint has not changed.
                db.execute(
                    "UPDATE mymedia.catalog SET problem='探测失败或超时',technical='' WHERE id=%s",
                    (key,),
                )
                assert not items(lib)[0].get("playable")
                scan(lib)
                (recovered,) = items(lib)
                assert recovered["id"] == key and recovered["playable"]
                assert recovered["technical"] == row["technical"]
                session = api(
                    "Playback", {"itemId": key, "player": "apple", "device": "Mac"}
                )["session"]
                api(
                    "WatchState",
                    {
                        "action": "progress",
                        "session": session,
                        "sequence": 1,
                        "position": 2,
                        "elapsed": 2,
                    },
                )
            else:
                assert row["state"] == "indexed" and not row.get("playable"), row
                api("Playback", {"itemId": key, "player": "apple"}, 400)
                units = index()["contents"]
                if kind == "music":
                    assert len(units) == 12 and int(units[-1]["startMs"]) == 11000
                elif kind == "novel":
                    assert [u["line"] for u in units] == [2, 5]
                    assert units[1]["group"] == "第二卷 北岸"
                else:
                    assert index()["total"] == 108 and len(units) == 100
                    assert units[1]["title"] == "91/2.png"
                    assert index(100)["contents"][-1]["title"] == "99/12.png"
            (row,) = items(lib)
            api(
                "ChangeItems",
                {
                    "libraryId": lib,
                    "ids": [key],
                    "revisions": [row["revision"]],
                    "action": "edit",
                    "fields": [{"key": "title", "value": "修订名称"}],
                },
            )
            dest = directory / "Moved"
            dest.mkdir()
            for path in directory.iterdir():
                if path.is_file():
                    path.rename(dest / path.name)
            scan(lib)
            assert len(items(lib)) == 1, items(lib)
            (moved,) = items(lib)
            assert moved["id"] == key and moved["title"] == "修订名称", moved
            assert "title" in moved["locked"] and Path(moved["path"]).parent == dest
            if saved:
                check_moved(api, row, moved, saved)
            scan(lib)
            assert items(lib)[0]["id"] == key
            if kind == "movie":
                assert (
                    api("WatchState", {"action": "resume", "itemId": key})["records"][
                        0
                    ]["position"]
                    == 2
                )
            elif kind == "music":
                path = dest / cue.name
                path.write_text(path.read_text().split("  TRACK 12")[0])
                assert_status(f"{api.base}/api/local-media/{key}/{moved['revision']}/audio", 410)
                check_unavailable(api, moved, 410)
                scan(lib)
                assert index()["total"] == 11
                check_shorter_disc(api, items(lib)[0], saved)
            elif kind == "novel":
                with zipfile.ZipFile(directory / "Another.epub", "w") as z:
                    z.writestr(
                        "META-INF/container.xml",
                        '<container><rootfile full-path="OPS/book.opf"/></container>',
                    )
                    z.writestr(
                        "OPS/book.opf",
                        '<package><manifest><item id="a" href="a.xhtml"/></manifest><spine><itemref idref="a"/></spine></package>',
                    )
                    z.writestr("OPS/a.xhtml", """<!DOCTYPE html><html>
                      <head><title>Not prose</title></head>
                      <body><h2>序章</h2><script>alert(1)</script>
                      <p>窗外的雨<em>停了</em>。</p></body></html>""")
                scan(lib)
                assert len(items(lib)) == 2
                book = next(i for i in items(lib) if "EPUB" in i["technical"])
                chapter = f"{api.base}/api/local-media/{book['id']}/{book['revision']}/chapters/0"
                with urlopen(chapter, timeout=10) as response:
                    assert response.headers.get_content_type() == "text/plain"
                    assert response.read().decode() == "序章\n窗外的雨停了。"
            if saved:
                # Leave the browser's first-open fixtures untouched by the protocol checks.
                assert db.execute("DELETE FROM mymedia.local_media_progress WHERE item_id=%s",
                                  (key,)).rowcount == 1
            print(kind, "OK", moved["technical"], flush=True)

        formats = check_audio_formats(api, db, media)
        if formats:
            libraries["formats"] = formats
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            check_players(api, libraries, media)

        # The downloader hands off finished files only. No external source is configured.
        shows = media / "anime"
        shows.mkdir()
        episode = shows / "Harbor.S02E06.mkv"
        episode.write_bytes((media / "movie/Moved/Harbor.mkv").read_bytes())
        lib = api(
            "CreateLibrary",
            {
                "kind": "anime",
                "name": "Animation",
                "language": "zh-CN",
                "roots": [str(shows)],
            },
        )["id"]
        wait_for_initial_scan(api, db, lib)
        (original,) = items(lib)
        api(
            "ChangeItems",
            {
                "libraryId": lib,
                "ids": [original["id"]],
                "revisions": [original["revision"]],
                "action": "edit",
                "fields": [{"key": "season", "value": "1"}],
            },
        )
        (shows / "Harbor.S01E07.mkv").write_bytes(episode.read_bytes())
        episode.rename(shows / "Harbor.S01E06.mkv")
        for _ in range(2):
            scan(lib)
            results = items(lib)
            assert len(results) == 2, results
            assert {entry["episode"] for entry in results} == {"6", "7"}
            edited = next(entry for entry in results if entry["id"] == original["id"])
            assert edited["season"] == "1" and "season" in edited["locked"]
        print(
            "Animation OK: moved episode 6, added episode 7, locked season, two scans"
        )
        check_posters(api, db, media)
        for name in failures:
            assert (tools / f"{name}.failed").exists()
        check_tracks(api, db, media)
        check_hls(api, db, media)


    # Turning the feature off leaves the catalog available but disables delivery.
    with server(root, 1, MYMEDIA_NON_VIDEO="0") as api:
        with urlopen(api.base + "/api/local-media/capabilities", timeout=10) as response:
            assert json.load(response) == {"enabled": False}
        (comic,) = api("Catalog", {"libraryId": libraries["comic"]})["items"]
        assert comic["state"] == "indexed"
        check_unavailable(api, comic)
        assert_status(f"{api.base}/api/local-media/{comic['id']}/{comic['revision']}/pages/0", 404)
        print("Local media disabled OK")
