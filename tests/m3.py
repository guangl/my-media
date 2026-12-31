"""End-to-end playback using a fresh database, generated local media and FFmpeg."""

import gzip
import json
import os
import shutil
import struct
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from coverage_suites import require_swift_cases, run_swift_tests
from dynamic_hdr import check_dynamic_hdr
from harness import choose, collect_coverage, server, url, wait_for, wait_for_idle_library


def pgs_track():
    # 2x2 opaque white subtitle at (10,10), cleared at 1 second.
    def packet(pts, kind, data=b""):
        return struct.pack(">2sIIBH", b"PG", pts, 0, kind, len(data)) + data

    def display(pts, seq, visible):
        header = struct.pack(">HHBHBBBB", 320, 180, 0x10, seq, 0x80 if visible else 0, 0, 0, int(visible))
        obj = struct.pack(">HBBHH", 0, 0, 0, 10, 10) if visible else b""
        return packet(pts, 0x16, header + obj)

    return b"".join([
        display(0, 0, True),
        packet(0, 0x17, struct.pack(">BBHHHH", 1, 0, 10, 10, 2, 2)),
        packet(0, 0x14, bytes([0, 0, 1, 235, 128, 128, 255])),
        packet(0, 0x15, struct.pack(">HBB", 0, 0, 0xc0) + bytes([0, 0, 12, 0, 2, 0, 2, 1, 1, 0, 0, 1, 1, 0, 0])),
        packet(0, 0x80),
        display(90000, 1, False),
        packet(90000, 0x80),
    ])


def media(args):
    return subprocess.check_output(
        ["ffmpeg", "-nostdin", "-v", "error", *args], timeout=25
    )


def fetch(url, byte_range=None, expected=200):
    try:
        with urlopen(
            Request(
                url, headers={"Range": "bytes=" + byte_range} if byte_range else {}
            ),
            timeout=10,
        ) as resp:
            assert resp.status == expected
            return resp.read()
    except HTTPError as e:
        assert e.code == expected, e
        return b""


# These tests use local fixtures. Keep AppKit serial, but overlap this batch
# with the Python playback checks after the live Swift tests release the player.
OFFLINE_TESTS = (
    "onlyPrimeUnbufferedHighBitrateDirectSeeks",
    "intermediateFrameAndCancelledSeekCannotFinishNewSeek",
    "bufferedReplacementsKeepRateSuppressedUntilFinalSeek",
    "steppedSliderRespondsToTheKeyboardInItsOwnWindow",
    "customAppearanceRendersAndRejectsDamagedPreferences",
    "offlineCacheControlsAndDetails",
    "mirrorResultsRenderWithoutServer",
    "playbackSettingsRenderWithoutAConnectedServer",
    "downloadPanelsRenderWithoutAServer",
    "detailPanelsAndEpisodeRailsRenderWithoutServer",
    "disconnectedDetailPanels",
    "movieSetViews",
    "identifiedCastNavigationRows",
    "embeddedCatalogRendersCardsAndSortingOffline",
    "libraryOptionsUseIsolatedStoresAndHandleMissingStorage",
)
offline_filter = "|".join(OFFLINE_TESTS)
offline_run = None
with (
    ThreadPoolExecutor(max_workers=1) as swift_worker,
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
    films = root / "media/test"
    films.mkdir(parents=True)
    video = films / "Orbit.S01E01.1080p.mp4"
    chapters = root / "chapters.txt"
    chapters.write_text(
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=6000\ntitle=开场\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=6000\nEND=12000\ntitle=返回\n"
    )
    media(
        [
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=24:d=12",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=12",
            "-i",
            str(chapters),
            "-map_metadata",
            "2",
            "-map_chapters",
            "2",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-g",
            "48",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
            str(video),
        ]
    )
    alt = films / "Orbit.S01E01.720p.mkv"
    captions = root / "sub.srt"
    captions.write_text("1\n00:00:01,000 --> 00:00:04,000\n字幕测试\n")
    media([
        "-i", str(video), "-i", str(captions), "-map", "0:v", "-map", "0:a",
        "-map", "0:a:0", "-map", "1:s", "-c", "copy", "-metadata:s:s:0", "language=zho",
        "-metadata:s:a:1", "language=cmn", str(alt),
    ])
    cut = films / "Orbit.S01E01.Director.2160p.mkv"
    media(
        [
            "-i",
            str(video),
            "-map",
            "0:v",
            "-map",
            "0:a",
            "-c:v",
            "copy",
            "-c:a",
            "flac",
            # A timestamp gap must not move the following audio earlier than the video.
            # Drop encoded packets so FLAC frame buffering cannot close the gap.
            "-bsf:a", "noise=drop='between(pts*tb,1.4,2.0)'",
            str(cut),
        ]
    )
    for episode in ("S01E02", "S02E01"):
        shutil.copyfile(video, films / f"Orbit.{episode}.mp4")
    with server(root, 1) as api:
        api("Configure", {"serverName": "播放测试", "cacheGib": 1, "apply": True})
        lib = api(
            "CreateLibrary",
            {
                "kind": "series",
                "roots": [str(films)],
                "language": "zh-CN",
                "name": "剧集",
            },
        )["id"]
        wait_for(api, "completed")
        ids = {
            Path(i["path"]): i["id"]
            for i in api("Catalog", {"libraryId": lib})["items"]
        }

        def matching(**filters):
            criteria = [{"key": k, "value": v} for k, v in filters.items()]
            page = api("Catalog", dict(libraryId=lib, criteria=criteria))
            return {Path(i["path"]) for i in page.get("items", [])}

        assert matching(versions="yes", video="h264", audio="aac") == {video, alt}
        assert matching(versions="no") == set(ids) - {video, alt}
        assert matching(chinese="yes", mandarin="yes", resolution="sd") == {alt}

        def review(action, expected=200, file=video):
            item = next(i for i in api("Catalog", {"libraryId": lib})["items"]
                        if i["id"] == ids[file])
            request = dict(libraryId=lib, action=action, ids=[item["id"]],
                           revisions=[item["revision"]])
            api("ChangeItems", request, expected)
            return request

        for _ in range(150):
            if all(i["state"] not in ("queued", "running")
                   for i in api("Catalog", {"libraryId": lib})["items"]):
                break
            time.sleep(0.1)
        assert not matching(chinese="no")
        assert video in matching(chinese="unknown")
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright
            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1440, "height": 1000})
                save = collect_coverage(page, "captions")
                page.goto(api.base + "/catalog")
                page.goto(api.base+"/catalog?files=1")
                choose(page.get_by_role("combobox", name="中文字幕", exact=True), "unknown")
                row = page.locator(f'[data-item-id="{ids[video]}"]')
                row.locator(".itemName").click()
                page.get_by_role("tab", name="概览").wait_for()
                assert not page.get_by_text("更正字幕状态").count()
                page.get_by_role("dialog").get_by_role("button",name="关闭").click()
                review("captionHard")
                page.reload()
                choose(page.get_by_role("combobox", name="中文字幕", exact=True), "hard")
                row.wait_for()
                assert matching(chinese="hard") == {video}
                if save: save()
                browser.close()
        stale = review("captionMissing")
        api("ChangeItems", stale, 400)
        assert matching(chinese="no") == {video}
        review("captionHard")
        assert matching(chinese="hard") == {video}
        assert matching(chinese="yes") == {video, alt}
        assert matching(chinese="track") == {alt}
        review("captionMissing", 400, alt)
        review("captionReset")
        assert video in matching(chinese="unknown")
        review("captionMissing")

        def start(file, player="apple"):
            return api(
                "Playback",
                {"itemId": ids[file], "player": player, "device": "测试设备"},
            )

        def state(action, **values):
            return api("WatchState", {"action": action, **values})

        missing = "00000000-0000-0000-0000-000000000000"
        for bad in [{"mode": "unknown"}, {"audio": 99}, {"itemId": missing}]:
            api("Playback", {"itemId": ids[video], "player": "apple", **bad}, 400)
        for bad in [
            {"action": "progress", "speed": 3, "sequence": 1},
            {"action": "progress", "session": missing, "sequence": 1},
            {"action": "resume"},
            {"action": "history", "historyFrom": 20, "historyUntil": 10},
            {"action": "history", "historyFrom": 20},
            {"action": "resume", "historyFrom": 1, "historyUntil": 2, "itemId": ids[video]},
            {"action": "remove"},
            {"action": "mark"},
            {"action": "unknown"},
        ]:
            api("WatchState", bad, 400)
        # Two devices start watching while a download requests the same file.
        api("UpdateSettings", dict(serverName="Test", cacheGib=10, scanLimit=2,
                                   playbackCacheMode="disk", playbackCacheMib=192))
        def open_session(index):
            return api("Playback", dict(itemId=ids[video], player="apple",
                                        device=f"Burst {index}", download=index == 0))

        with ThreadPoolExecutor(3) as clients:
            opened = list(clients.map(open_session, range(3)))
        fault_session = opened[1]["session"]
        for code in ("native","native","unexpected"):
            with urlopen(Request(api.base+"/mymedia.v1.SystemService/WatchState",
                    json.dumps(dict(session=fault_session,action="fault")).encode(),
                    {"Content-Type":"application/json","Connect-Protocol-Version":"1","x-mymedia-playback-fault":code})) as response:
                assert response.status==200
        assert db.execute("SELECT count(*) FROM mymedia.event_log WHERE category='playback' AND subject=%s AND warning",(fault_session,)).fetchone()[0]==1
        assert len({entry["session"] for entry in opened}) == 3
        for entry in opened:
            assert (entry["playbackCacheMode"], entry["playbackCacheMib"]) == ("disk", 192)
            assert fetch(api.base + entry["url"], "0-31", 206) == video.read_bytes()[:32]
            state("close", session=entry["session"])
        state("close", session=opened[1]["session"])
        for index, entry in enumerate(opened):
            rows = db.execute("SELECT message FROM mymedia.event_log WHERE category='playback' AND subject=%s AND message LIKE '播放结束%%'",
                              (entry["session"],)).fetchall()
            assert len(rows) == (0 if index == 0 else 1)
            if rows:
                assert "32 字节" in rows[0][0] and str(video) not in rows[0][0]
        # Keep one stream alive while other clients repeatedly seek, disconnect
        # and close during a scan. Sample the server process, not the test runner.
        rounds = max(3, int(os.getenv("MYMEDIA_PLAYBACK_ROUNDS", "3")))
        payload = video.read_bytes()
        anchor = start(video)
        active_url = api.base + "/manage/playback"

        def active_ids():
            with urlopen(active_url, timeout=5) as response:
                return {row["id"] for row in json.load(response)}

        def cycle(index):
            stream = open_session(index + 1)
            address = api.base + stream["url"]
            offset = (index * 4093) % (len(payload) - 1024)
            try:
                with urlopen(address, timeout=5) as response:
                    assert response.read(16) == payload[:16]
                assert fetch(address, f"{offset}-{offset+1023}", 206) == payload[offset:offset+1024]
            finally:
                state("close", session=stream["session"])
            fetch(address, "0-31", 404)
            return stream["session"]

        baseline = active_ids()
        assert anchor["session"] in baseline
        samples = []
        with ThreadPoolExecutor(4) as pool:
            for batch in range(rounds):
                futures = [pool.submit(cycle, batch*4+i) for i in range(4)]
                if batch == 0:
                    scan = api("ManageTask", dict(action="scan", id=lib))["id"]
                assert fetch(api.base + anchor["url"], "-256", 206) == payload[-256:]
                assert len({future.result() for future in futures}) == 4
                assert active_ids() == baseline
                if batch == 0:
                    wait_for(api, "completed", scan)
                if batch % 10 == 0 or batch == rounds-1:
                    samples.append(int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(api.pid)])))
        state("close", session=anchor["session"])
        assert anchor["session"] not in active_ids()
        print("Playback churn:", rounds*4, "sessions; server RSS (KiB)", samples, flush=True)
        if rounds >= 50:
            # Allow allocator warmup and fluctuations, reject sustained large growth.
            assert min(samples[-3:]) <= max(samples[:3]) + 64*1024, samples

        # A sidecar is scoped to its video and session. Do not follow links or
        # expose a different file if the NAS replaces it mid-playback.
        extra = video.with_suffix(".yue.flac")
        media(["-f","lavfi","-i","sine=frequency=880:duration=12","-c:a","flac",str(extra)])
        bogus = video.with_suffix(".eng.mp3")
        bogus.symlink_to(extra)
        companion = start(video, "mpv")
        assert len(companion["externalAudio"]) == 1 and "yue" in companion["externalAudio"][0]
        endpoint = (api.base + companion["url"]).rsplit("/",1)[0]
        assert fetch(endpoint+"/audio-0", "2-45", 206) == extra.read_bytes()[2:46]
        fetch(endpoint+"/audio-1", expected=404)
        chosen = api("Playback", dict(itemId=ids[video], player="apple", audio=1))
        assert chosen["mode"] == "audio" and "外挂" in chosen["reason"]
        playlist = api.base + chosen["url"]
        parts = [line for line in fetch(playlist).decode().splitlines() if line.endswith(".ts")]
        for part in (parts[0],parts[-1]):
            payload = fetch(playlist.rsplit("/",1)[0]+"/"+part)
            pcm = subprocess.check_output(["ffmpeg","-v","error","-i","-","-map","0:a:0",
                "-f","s16le","-ar","8000","-ac","1","-"],input=payload,timeout=10)
            samples = memoryview(pcm).cast("h")
            hz = sum(a<=0<b for a,b in zip(samples,samples[1:])) * 8000 / len(samples)
            assert abs(hz-880)<25, hz
        bogus.unlink()
        extra.unlink()
        fetch(endpoint+"/audio-0", expected=410)
        fetch(playlist.rsplit("/",1)[0]+"/"+parts[0],expected=410)
        for entry in (companion,chosen):
            state("close",session=entry["session"])
        index = video.with_suffix(".zh.idx")
        bitmap = index.with_suffix(".sub")
        pgs = video.with_suffix(".en.sup")
        index.write_bytes(b"# VobSub index file")
        bitmap.write_bytes(b"VobSub data")
        pgs.write_bytes(b"PG")
        offline_graphic = api("Playback", dict(itemId=ids[video],player="mpv",mode="direct",download=True))
        assert offline_graphic["sidecars"]==[pgs.name,index.name]
        state("close",session=offline_graphic["session"])
        apple_graphic = start(video, "apple")
        assert apple_graphic["sidecars"] == [pgs.name, index.name]
        apple_dir = (api.base + apple_graphic["url"]).rsplit("/", 1)[0]
        assert fetch(apple_dir+"/sidecar-1.sub") == b"VobSub data"
        state("close", session=apple_graphic["session"])
        graphic = start(video, "mpv")
        assert graphic["sidecars"] == [pgs.name, index.name]
        directory = (api.base + graphic["url"]).rsplit("/", 1)[0]
        assert fetch(directory+"/sidecar-0") == b"PG"
        assert fetch(directory+"/sidecar-1.sub") == b"VobSub data"
        fetch(directory+"/sidecar-0.sub", expected=404)
        bitmap.unlink()
        bitmap.symlink_to(video)
        fetch(directory+"/sidecar-1.sub", expected=404)
        for file in [index, bitmap, pgs]:
            file.unlink()
        state("close",session=graphic["session"])
        subs = films / "Subs"
        subs.mkdir()
        subtitle = subs / video.with_suffix(".zh-Hans.srt").name
        subtitle.write_bytes(captions.read_bytes())
        def rescan():
            request = {"action": "scan", "id": lib}
            job = api("ManageTask", request)["id"]
            # A coalesced watcher job may have walked the directory before the
            # fixture changed. The next scan necessarily starts after the edit.
            if wait_for(api, "completed", job)["trigger"] != "manual":
                wait_for(api, "completed", api("ManageTask", request)["id"])
        rescan()
        assert matching(chinese="yes") == {video, alt}
        assert matching(sidecar="yes") == {video}
        assert not matching(chinese="no")
        review("captionMissing", 400)
        assert api("Playback", dict(itemId=ids[video], player="apple", download=True, mode="direct"))["sidecars"] == [subtitle.name]
        session = start(video)
        assert session["sidecars"] == [subtitle.name]
        assert fetch(api.base + session["url"].rsplit("/", 1)[0] + "/sidecar-0") == subtitle.read_bytes()
        state("close", session=session["session"])
        file_id = db.execute("SELECT id FROM mymedia.media_file WHERE path=%s", (str(video),)).fetchone()[0]
        central = root / "1/shared/subtitles/active" / str(file_id)
        central.mkdir(parents=True)
        managed = central / "zh-Hans.srt"
        managed.write_bytes(captions.read_bytes() + b"\n")
        (central / "linked.srt").symlink_to(subtitle)
        for player in ("apple", "mpv"):
            for download in (False, True):
                both = api("Playback", dict(itemId=ids[video], player=player, mode="direct", download=download))
                assert both["sidecars"] == [managed.name, subtitle.name]
                endpoint = api.base + both["url"].rsplit("/", 1)[0]
                assert fetch(endpoint + "/sidecar-0") == managed.read_bytes()
                assert fetch(endpoint + "/sidecar-1") == subtitle.read_bytes()
                state("close", session=both["session"])
        other = start(alt)
        assert managed.name not in other.get("sidecars", [])
        state("close", session=other["session"])
        subtitle.unlink()
        rescan()
        assert matching(sidecar="yes") == {video}
        managed.unlink()
        rescan()
        assert matching(chinese="yes") == {alt}
        assert not matching(sidecar="yes")
        assert matching(chinese="no") == {video}
        # A legacy probe without profile data should be refreshed once. Keep the
        # manual subtitle decision and the existing metadata revision intact.
        revision = db.execute("SELECT revision FROM mymedia.catalog WHERE id=%s", (ids[video],)).fetchone()[0]
        db.execute("DELETE FROM mymedia.catalog_track WHERE item_id=%s", (ids[video],))
        db.execute("""INSERT INTO mymedia.catalog_track(item_id,position,kind,codec)
                   VALUES(%s,1,'audio','truehd')""", (ids[video],))
        rescan()
        assert db.execute("""SELECT revision,probe_caption_review,
            EXISTS(SELECT FROM mymedia.catalog_track WHERE item_id=catalog.id AND kind='audio' AND profile IS NOT NULL)
            FROM mymedia.catalog WHERE id=%s""", (ids[video],)).fetchone() == (revision, "missing", True)
        # Graphical sidecars must count even when the video did not change.
        index.write_bytes(b"# VobSub index file")
        bitmap.symlink_to(video)
        rescan()
        assert not matching(sidecar="yes")
        bitmap.unlink()
        bitmap.write_bytes(b"VobSub data")
        rescan()
        assert matching(chinese="yes") == {video, alt}
        assert matching(sidecar="yes") == {video}
        review("captionMissing", 400)
        bitmap.unlink()
        index.unlink()
        package = video.with_suffix(".zh.mks")
        media(["-i", str(captions), "-c:s", "srt", "-f", "matroska", str(package)])
        for download in (False, True):
            native = api("Playback", dict(itemId=ids[video], player="apple", mode="auto", download=download))
            assert native["sidecars"][0].endswith(".srt")
            directory = (api.base + native["url"]).rsplit("/", 1)[0]
            assert "字幕测试" in fetch(directory + "/sidecar-0").decode()
            state("close", session=native["session"])
        package.unlink()
        for extension in [".zh.sup", ".zh.mks"]:
            graphic_file = video.with_suffix(extension)
            graphic_file.write_bytes(b"bitmap")
            rescan()
            assert matching(chinese="yes") == {video, alt}
            graphic_file.unlink()
        rescan()
        assert not matching(sidecar="yes")
        review("captionReset")
        caption = video.with_suffix(".zh.srt")
        caption.write_bytes(captions.read_bytes())
        link = video.with_suffix(".link.srt")
        link.symlink_to(captions)
        sibling = video.with_suffix(".extra.mp4")
        shutil.copyfile(video, sibling)
        sibling_caption = sibling.with_suffix(".zh.srt")
        sibling_caption.write_bytes(captions.read_bytes())
        bundle = api("Playback", dict(itemId=ids[video], player="apple", download=True, mode="direct"))
        assert bundle["sidecars"] == [caption.name]
        sibling_caption.unlink()
        sibling.unlink()
        base_url = api.base + bundle["url"].rsplit("/", 1)[0]
        assert fetch(base_url+"/sidecar-0") == caption.read_bytes()
        fetch(base_url+"/sidecar-1", expected=404)
        caption.unlink()
        caption.symlink_to(captions)
        fetch(base_url+"/sidecar-0", expected=410)
        caption.unlink()
        link.unlink()
        caption.write_bytes(captions.read_bytes())
        api("Playback", dict(itemId=ids[alt], player="apple", download=True, mode="direct"), 400)
        failures=json.load(urlopen(api.base+"/manage/events?category=playback&warnings=true"))["events"]
        assert any(e["subject"]==ids[alt] for e in failures)
        incompatible=Request(api.base+"/mymedia.v1.SystemService/Playback",
            data=json.dumps(dict(itemId=ids[video],player="apple")).encode(),
            headers={"Content-Type":"application/json","Connect-Protocol-Version":"1","X-MyMedia-API-Major":"2"})
        try:
            urlopen(incompatible)
            raise AssertionError("incompatible version accepted")
        except HTTPError as exc:
            assert exc.code==400 and "不兼容" in json.load(exc)["message"]
        test_session=start(video)
        assert fetch(api.base+test_session["url"],"0-31",206)==video.read_bytes()[:32]
        sessions=api.base+"/manage/playback"
        records=json.load(urlopen(sessions))
        active=next(r for r in records if r["id"]==test_session["session"])
        assert active["device"]=="测试设备" and active["bytes"]==32 and active["mode"]=="direct"
        assert active["sourceBitrate"] == test_session["bitrate"] > 0
        assert active["mediaBitrate"] is None and active["buffer"] is None
        assert active["rate"] <= 32
        assert test_session["url"].split("/")[2] not in json.dumps(records)
        close=Request(sessions+"/"+active["id"]+"/stop",data=b"{}",headers={"Content-Type":"application/json"})
        assert urlopen(close).status==204
        fetch(api.base+test_session["url"],expected=404)
        assert all(r["id"]!=active["id"] for r in json.load(urlopen(sessions)))
        a = start(video)
        assert a["mode"] == "direct" and len(a["chapters"]) == 2 and a["speed"] == 1, a
        data = video.read_bytes()
        route = api.base + a["url"]

        def ranges():
            for key, expected in [
                ("0-99", data[:100]),
                ("321-456", data[321:457]),
                ("-60", data[-60:]),
                ("800-", data[800:]),
            ]:
                assert fetch(route, key, 206) == expected

        ranges()
        assert fetch(route) == data
        with urlopen(Request(route, method="HEAD")) as head:
            assert int(head.headers["Content-Length"]) == len(data) and not head.read()
            etag = head.headers["ETag"]
        assert len(etag) == 66 and etag.startswith('"')
        with urlopen(Request(route, headers={"If-Match": etag, "Range": "bytes=5-19"})) as chunk:
            assert chunk.status == 206 and chunk.headers["ETag"] == etag
            assert chunk.read() == data[5:20]
        try:
            urlopen(Request(route, headers={"If-Match": '"changed"', "Range": "bytes=5-19"}))
            raise AssertionError("stale download version accepted")
        except HTTPError as error:
            assert error.code == 412
        fetch(route.rsplit("/", 1)[0] + "/unknown", expected=404)
        fetch(route, str(len(data)) + "-", 416)
        assert fetch(route.rsplit("/", 1)[0] + "/4.jpg").startswith(b"\xff\xd8")
        sample = Request(
            api.base + "/mymedia.v1.SystemService/WatchState",
            data=json.dumps(dict(action="progress", session=a["session"], sequence=2,
                                 position=7, elapsed=4, speed=1.5)).encode(),
            headers={"Content-Type": "application/json", "Connect-Protocol-Version": "1",
                     "X-MyMedia-Buffer-Seconds": "8", "X-MyMedia-Media-Bps": "4123456",
                     "X-MyMedia-Playback-State": "waiting", "X-MyMedia-Dropped-Frames": "4",
                     "X-MyMedia-Prefetched-Bytes": "1048576"},
        )
        assert json.load(urlopen(sample))["affected"] == 1
        measured = next(r for r in json.load(urlopen(sessions)) if r["id"] == a["session"])
        assert measured["buffer"] == 8 and measured["mediaBitrate"] == 4123456
        for seq in [2, 1]:
            assert not state(
                "progress", session=a["session"], sequence=seq, position=2
            ).get("affected")
        measured = next(r for r in json.load(urlopen(sessions)) if r["id"] == a["session"])
        assert measured["diagnosis"] == "播放停滞" and measured["drops"] == 4
        assert measured["prefetchedBytes"] == 1048576 and measured["buffer"] == 8
        notices = db.execute(
            "SELECT message FROM mymedia.event_log WHERE category='playback' AND subject=%s AND warning",
            (a["session"],)).fetchall()
        assert len(notices) == 1 and "播放停滞" in notices[0][0] and str(video) not in notices[0][0]
        mark = dict(id="00000000-0000-4000-8000-000000000001", itemId=ids[video],
                    start=1, end=3, name="开场", note="试播")
        assert state("saveBookmark", bookmark=mark)["affected"] == 1
        assert not state("saveBookmark", bookmark=mark).get("affected")
        saved = state("bookmarks", itemId=ids[alt])["bookmarks"]
        assert len(saved) == 1 and saved[0]["name"] == "开场" and saved[0]["revision"] == 1
        assert not state("bookmarks", itemId=ids[cut]).get("bookmarks")
        edited = dict(saved[0], name="序曲")
        assert state("saveBookmark", bookmark=edited)["affected"] == 1
        assert not state("saveBookmark", bookmark=edited).get("affected")
        api("WatchState", {"action":"saveBookmark","bookmark":saved[0]}, 400)
        api("WatchState", {"action":"saveBookmark","bookmark":dict(mark,end=0.5)}, 400)
        api("WatchState", {"action":"saveBookmark","bookmark":dict(mark,id="invalid")}, 400)
        latest = state("bookmarks")["bookmarks"][0]
        assert latest["name"] == "序曲" and latest["revision"] == 2
        assert state("deleteBookmark", bookmark=latest)["affected"] == 1
        assert not state("deleteBookmark", bookmark=latest).get("affected")
        api("WatchState", {"action":"saveBookmark","bookmark":mark}, 400)
        assert not state("bookmarks").get("bookmarks")
        b = start(alt)
        c = start(cut)
        assert b["position"] == 7 and b["speed"] == 1.5 and not c.get("position"), (
            b,
            c,
        )
        assert (b["mode"], c["mode"]) == ("remux", "audio")
        resources = (api.base + b["url"]).rsplit("/", 1)[0]
        assert "字幕测试" in fetch(resources + "/sub-0-0").decode()
        # Seeking into an active cue must preserve only its remaining duration.
        overlap = fetch(resources + "/sub-0-2").decode()
        assert "00:00.000 --> 00:02." in overlap and "字幕测试" in overlap, overlap
        assert "字幕测试" not in fetch(resources + "/sub-0-6").decode()
        with urlopen(Request(resources + "/sub-0-0", method="HEAD")) as response:
            assert response.headers.get_content_type() == "text/vtt" and not response.read()
        for invalid in ("sub-1-0", "sub-0-99999", "sub-0--1", "sub-x-0"):
            fetch(resources + "/" + invalid, expected=404)
        for reply in [b, c]:
            endpoint = api.base + reply["url"]
            parts = [
                s for s in fetch(endpoint).decode().splitlines() if s.endswith(".ts")
            ]
            assert len(parts) >= 2, parts
            joined = b"".join(fetch(endpoint.rsplit("/", 1)[0] + "/" + part)
                              for part in parts[:2])
            subprocess.run([
                "ffmpeg", "-v", "error", "-xerror", "-i", "-", "-map", "0:v:0",
                "-map", "0:a:0", "-f", "null", "-",
            ], input=joined, check=True, timeout=15)
            if reply is c:
                packets = json.loads(subprocess.check_output([
                    "ffprobe", "-v", "error", "-select_streams", "a:0",
                    "-show_entries", "packet=pts", "-of", "json", "-",
                ], input=joined, timeout=15))["packets"]
                # 1024 samples at 48 kHz span 1920 ticks on the TS clock.
                pts = [int(packet["pts"]) for packet in packets]
                assert len(pts) > 200 and all(y - x == 1920 for x, y in zip(pts, pts[1:]))
            for part in [parts[-1], parts[0], parts[1]]:
                payload = fetch(endpoint.rsplit("/", 1)[0] + "/" + part)
                assert payload[0] == 71
                if reply is c and part == parts[0]:
                    pcm = subprocess.check_output(
                        ["ffmpeg", "-v", "error", "-i", "-", "-map", "0:a:0",
                         "-f", "s16le", "-ar", "8000", "-ac", "1", "-"],
                        input=payload, timeout=10)
                    samples = memoryview(pcm).cast("h")
                    assert abs(len(samples) / 8000 - 4) < 0.12, len(samples)
                    assert max(map(abs, samples[13200:14400])) < 100
                    assert max(map(abs, samples[20000:24000])) > 500
                # A demuxer seeking to the previous GOP must not replay it.
                timestamps = subprocess.check_output(
                    [
                        "ffprobe",
                        "-v",
                        "error",
                        "-show_entries",
                        "packet=pts_time",
                        "-select_streams",
                        "v:0",
                        "-of",
                        "csv=p=0",
                        "-",
                    ],
                    input=payload,
                    timeout=10,
                )
                pts = [
                    float(row.split(b",")[0]) for row in timestamps.splitlines() if row
                ]
                assert (
                    max(pts) - min(pts) < 4.1
                    and abs(min(pts) - 1 - 4 * parts.index(part)) < 0.08
                )
            info = json.loads(
                subprocess.check_output(
                    [
                        "ffprobe",
                        "-v",
                        "error",
                        "-show_entries",
                        "stream=codec_name",
                        "-of",
                        "json",
                        endpoint,
                    ],
                    timeout=20,
                )
            )
            assert [s["codec_name"] for s in info["streams"]] == ["h264", "aac"], info
            media(["-ss", "5", "-i", endpoint, "-t", "1", "-f", "null", "-"])
        state("progress", session=b["session"], sequence=1, position=3, elapsed=2)
        state("progress", session=a["session"], sequence=3, position=9, elapsed=6)
        assert state("resume", itemId=ids[video])["records"][0]["position"] == 3
        def progress_cards():
            page = api("Catalog", dict(libraryId=lib, includeProgress=True))
            return {i["id"]: i.get("progress") for i in page["items"]}

        for order in ("last_watch_desc", "plays_desc"):
            recent = api("Catalog", dict(libraryId=lib, sort=order))["items"]
            assert {i["id"] for i in recent[:2]} == {ids[video], ids[alt]}
        cards = progress_cards()
        assert cards[ids[video]]["position"] == 3
        assert cards[ids[video]]["duration"] > 3
        assert cards[ids[alt]] == cards[ids[video]]
        assert cards[ids[cut]] is None
        assert not any(i.get("progress") for i in api("Catalog", dict(libraryId=lib))["items"])
        continuing = api("Shelf", {"action":"home"})["continuing"]
        assert len(continuing) == 1
        api("Shelf", {"action":"dismiss", "itemId":continuing[0]})
        assert not api("Shelf", {"action":"home"}).get("continuing")
        history = state("history", itemId=ids[video])
        assert history["count"] == 2 and history["elapsed"] == 8, history
        recent, older = history["records"]
        split = recent["startedUnix"]
        assert history["firstUnix"] == older["startedUnix"] < split <= history["latestUnix"]
        early = state("history", historyFrom=split - 86400, historyUntil=split)
        late = state("history", itemId=ids[video], historyFrom=split, historyUntil=split + 86400)
        assert early["records"] == [older] and late["records"] == [recent]
        assert early["elapsed"] + late["elapsed"] == history["elapsed"]
        assert not state("history", historyFrom=1, historyUntil=2).get("records")
        assert state("remove", sessions=[a["session"]])["affected"] == 1
        assert state("history")["count"] == 1
        assert (
            state("mark", scope="season", itemId=ids[video], watched=True)["affected"]
            == 3
        )
        assert state("resume", itemId=ids[alt])["records"][0]["watched"]
        assert progress_cards()[ids[alt]]["watched"]
        home = api("Shelf", {"action": "home"})
        assert ids[films / "Orbit.S02E01.mp4"] in home["nextUp"]
        assert ids[films / "Orbit.S02E01.mp4"] in home["following"]
        assert ids[alt] not in home["following"]
        orbit = {item for path, item in ids.items() if path.name.startswith("Orbit.")}
        assert [i for i in home["recent"] if i in orbit] == [ids[films / "Orbit.S02E01.mp4"]]
        assert not state("resume", itemId=ids[films / "Orbit.S02E01.mp4"]).get(
            "records"
        )
        assert state("mark", scope="series", itemId=ids[video])["affected"] == 4
        assert (
            state(
                "mark",
                scope="before",
                itemId=ids[films / "Orbit.S01E02.mp4"],
                watched=True,
            )["affected"]
            == 2
        )
        clock = state("clock")["latestUnix"]
        db_time = db.execute("SELECT extract(epoch FROM clock_timestamp())").fetchone()[0]
        assert 0 <= float(db_time) - clock < 5
        offline = dict(session="189ef167-642c-4fe5-9bdd-9945c86c09a4",
                       itemId=ids[video], offlineSource=bundle["session"],
                       offlineStarted=clock-7200, elapsed=5, position=5, sequence=1)
        assert state("progress", **offline)["affected"] == 1
        assert not state("progress", **offline).get("affected")
        assert state("history", itemId=ids[video])["records"][-1]["session"] == offline["session"]
        marked = state("resume", itemId=ids[video])["records"][0]
        assert not marked.get("position")
        tied = dict(offline, session="189ef167-642c-4fe5-9bdd-9945c86c09a5",
                    offlineStarted=marked["startedUnix"])
        assert state("progress", **tied)["affected"] == 1
        assert state("resume", itemId=ids[video])["records"][0] == marked
        api("WatchState", dict(offline, action="progress", itemId=ids[cut]), 400)
        api("WatchState", dict(offline, action="progress", offlineStarted=clock+600), 400)
        if os.getenv("MYMEDIA_PLAYBACK_BENCH"):

            def measure(offset):
                ms = []
                for seq in range(offset, offset + 40):
                    t = time.perf_counter()
                    state(
                        "progress",
                        session=a["session"],
                        sequence=seq,
                        position=4,
                        elapsed=8,
                    )
                    ms.append((time.perf_counter() - t) * 1000)
                print("WatchState P95 ms", round(sorted(ms)[37], 2))

            measure(10)
            batch = root / "media/batch"
            batch.mkdir()
            for index in range(32):
                shutil.copyfile(video, batch / f"Example.{index}.mp4")
            api(
                "CreateLibrary",
                {
                    "kind": "movie",
                    "name": "负载",
                    "language": "zh-CN",
                    "roots": [str(batch)],
                },
            )
            with ThreadPoolExecutor(max_workers=2) as workers:
                decoding = workers.submit(
                    media, ["-stream_loop", "4", "-i", str(video), "-f", "null", "-"]
                )
                reading = workers.submit(lambda: [ranges() for _ in range(24)])
                measure(50)
                decoding.result()
                reading.result()
            wait_for(api, "completed")
            for _ in range(200):
                if b"mymedia_subprocesses 0" in fetch(api.base + "/metrics"):
                    break
                time.sleep(0.1)
            else:
                raise AssertionError("remaining subprocesses")
        # A 12-second fixture cannot exercise the 12-second handoff, the
        # 16-second clipping boundary or a seek beyond the FFmpeg lookback.
        timeline = root / "media" / "timeline" / "Timeline.mkv"
        timeline.parent.mkdir()
        dialogue = root / "timeline.srt"
        dialogue.write_text(
            "1\n00:00:11,500 --> 00:00:16,500\n跨段\n第二行\n\n"
            "2\n00:00:15,750 --> 00:00:16,000\n重叠\n\n"
            "3\n00:00:23,750 --> 00:00:24,250\n短句\n\n"
            "4\n00:00:35,125 --> 00:00:37,875\n末句\n"
        )
        media([
            "-f", "lavfi", "-i", "color=s=160x90:r=24:d=48",
            "-f", "lavfi", "-i", "anullsrc=d=48", "-i", str(dialogue),
            "-c:v", "libx264", "-g", "48", "-c:a", "aac", "-c:s", "copy",
            # Offset AAC priming by one frame so older muxers don't shift the
            # entire fixture by 1024/44100 seconds to avoid a negative audio PTS.
            "-af", "asetpts=PTS+1024", "-avoid_negative_ts", "disabled", str(timeline),
        ])
        timeline_lib = api("CreateLibrary", dict(
            kind="movie", roots=[str(timeline.parent)], language="zh-CN", name="字幕时序"
        ))["id"]
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=timeline_lib))["id"])
        timeline_id = api("Catalog", {"libraryId": timeline_lib})["items"][0]["id"]
        playback = api("Playback", dict(player="apple", itemId=timeline_id, mode="remux"))
        base = (api.base + playback["url"]).rsplit("/", 1)[0]
        expected = {
            0: ["11.500 --> 00:16.000\n跨段\n第二行", "15.750 --> 00:16.000\n重叠"],
            12: ["00.000 --> 00:04.500\n跨段\n第二行", "03.750 --> 00:04.000\n重叠",
                 "11.750 --> 00:12.250\n短句"],
            24: ["00.000 --> 00:00.250\n短句", "11.125 --> 00:13.875\n末句"],
            36: ["00.000 --> 00:01.875\n末句"],
            47: [],
        }
        for offset in (0, 12, 24, 36, 47, 12, 36, 0):
            actual = fetch(f"{base}/sub-0-{offset}").decode()
            assert actual == "WEBVTT\n\n" + "".join(
                f"00:{cue}\n\n" for cue in expected[offset]
            ), (offset, actual)
        state("close", session=playback["session"])
        if os.getenv("MYMEDIA_SWIFT_PROBE"):
            # Keep the active playback fixture protected. Exercise source deletion only
            # on a generated, otherwise unused copy in a separate temporary library.
            disposable = root / "media" / "delete-probe" / "Disposable.mp4"
            disposable.parent.mkdir()
            shutil.copyfile(video, disposable)
            deletion_library = api("CreateLibrary", dict(
                kind="movie", roots=[str(disposable.parent)], language="zh-CN", name="删除验收"
            ))["id"]
            wait_for(api, "completed", api("ManageTask", dict(action="scan", id=deletion_library))["id"])
            media(["-f","lavfi","-i","sine=frequency=880:duration=12","-c:a","flac",str(extra)])
            # Exercise the real Apple online and offline clients with managed SRT.
            caption.rename(managed)
            styled_sidecar = video.with_suffix(".zz.ass")
            media(["-i", str(captions), "-c:s", "ass", str(styled_sidecar)])
            black = root / "black.mp4"
            media(["-f", "lavfi", "-i", "color=black:s=320x180:d=15", "-c:v", "libx264", str(black)])
            # The shelf picks the latest addition per series. A bulk import can
            # otherwise tie all versions and use a random UUID as the tiebreaker.
            db.execute("UPDATE mymedia.catalog SET added_at=now() WHERE id=%s", (ids[video],))
            # Exercise the detail panel with completed and stale checks.
            db.execute(
                """INSERT INTO mymedia.deep_check(item_id, fingerprint, due, status)
                   SELECT id, fingerprint, now(), 'done' FROM mymedia.catalog WHERE id=%s""", (ids[alt],))
            db.execute("""INSERT INTO mymedia.deep_finding VALUES
                (%s,1,'冻结',3.5,NULL,NULL),(%s,2,'音画不同步',2,80,NULL)""", (ids[alt], ids[alt]))
            db.execute(
                """INSERT INTO mymedia.deep_check(item_id, fingerprint, due, status)
                   SELECT id, fingerprint || '-old', now(), 'done'
                   FROM mymedia.catalog WHERE id=%s""", (ids[cut],))
            long_video = root / "media" / "buffer-probe" / "Forward.mp4"
            long_video.parent.mkdir()
            indexed = long_video.with_name("Indexed.mkv")
            media(["-i", str(video), "-map", "0:v:0", "-map", "0:a:0", "-c:v", "copy",
                   "-ac", "2", "-ar", "48000", "-c:a", "aac", str(indexed)])
            media(["-stream_loop", "30", "-i", str(video), "-map", "0:v:0", "-map", "0:a:0",
                   "-map_chapters", "-1", "-c", "copy", "-movflags", "+faststart", str(long_video)])
            local_hls = long_video.with_name("LocalStream.m3u8")
            media(["-i", str(video), "-map", "0:v:0", "-map", "0:a:0", "-t", "6",
                   "-c:v", "libx264", "-g", "24", "-c:a", "aac", "-f", "hls",
                   "-hls_time", "1", "-hls_list_size", "0", str(local_hls)])
            buffer_library = api("CreateLibrary", dict(
                kind="movie", roots=[str(long_video.parent)], language="zh-CN", name="缓冲验收"
            ))["id"]
            wait_for(api, "completed", api("ManageTask", dict(action="scan", id=buffer_library))["id"])
            buffer_items = {row["path"]: row["id"] for row in
                            api("Catalog", {"libraryId": buffer_library})["items"]}
            buffer_item = buffer_items[str(long_video)]
            api("UpdateSettings", dict(serverName="Test", cacheGib=10, scanLimit=2,
                                       playbackCacheMode="memory", playbackCacheMib=128))
            coverage = os.getenv("MYMEDIA_APPLE_COVERAGE")
            swift_profile = coverage and os.getenv("MYMEDIA_SWIFT_PROFILE")
            options = (
                [
                    "--enable-code-coverage",
                    *(["--skip-build"] if os.getenv("MYMEDIA_SWIFT_BUILT") == "1" else []),
                    *(["--skip", offline_filter] if swift_profile else []),
                    # These live tests share AppKit, video decoders and one playback database.
                    "--no-parallel",
                    "-Xlinker",
                    "-framework",
                    "-Xlinker",
                    "AVKit",
                ]
                if coverage
                else ["--no-parallel", "--filter", "liveStatus|liveTasks|livePlayback|switchAudioAndLoadNativeSubtitles|downloadResumeAndOfflinePlayback|downloadedMatroskaDecodesWithoutServer"]
            )
            report = root / "playback.xml"
            run_swift_tests(
                "live",
                [
                    "xcrun",
                    "swift",
                    "test",
                    "--disable-automatic-resolution",
                    "--xunit-output", str(report),
                    *options,
                ],
                cwd=Path(__file__).resolve().parents[1] / "apple",
                env=dict(
                    os.environ,
                    MYMEDIA_TEST_URL=api.base,
                    MYMEDIA_OFFLINE_MKV=str(alt),
                    MYMEDIA_TEST_TASK=api("ListTasks")["tasks"][0]["id"],
                    MYMEDIA_LIBRARY=lib,
                    MYMEDIA_DELETION_LIBRARY=deletion_library,
                    MYMEDIA_DELETION_SAMPLE=str(disposable),
                    MYMEDIA_PLAYBACK_URL=api.base,
                    MYMEDIA_UI_PREVIEW_URL=api.base,
                    MYMEDIA_UI_PREVIEW_ITEM=ids[video],
                    MYMEDIA_BLACK_CLIP=str(black),
                    MYMEDIA_SERIES_IDS=",".join(ids.values()),
                    MYMEDIA_ITEM=ids[video],
                    MYMEDIA_BUFFER_ITEM=buffer_item,
                    MYMEDIA_INDEXED_MKV=buffer_items[str(indexed)],
                    MYMEDIA_HLS_ITEM=buffer_items[str(local_hls)],
                    MYMEDIA_TIMELINE_ITEM=timeline_id,
                    MYMEDIA_KEYBOARD_VIDEO=str(long_video),
                    MYMEDIA_HOLD_VIDEO=str(long_video),
                    MYMEDIA_ALT=ids[alt],
                    MYMEDIA_CUT=ids[cut],
                ),
                check=True,
            )
            required = [
                "livePlayback", "livePlaybackLocalHLS", "livePlaybackSubtitleHandoffsFollowNativeSeeks",
                "switchAudioAndLoadNativeSubtitles", "livePlaybackWindowArrowTapHoldAndRelease",
            ]
            if coverage:
                required.extend([
                    "indexedMatroskaDecodesAndSeeksWithoutAnAudioDevice",
                    "matroskaPausedSeekRetainsPositionWhenReturningToSystemPlayer",
                    "preparedBoostKeepsOriginalSessionAndRecoversAfterFailure",
                    "phoneDownloadActionsStayIdleWhileRowsAreRendered",
                    "livePlaybackDeletionPreview",
                    "mountedPhoneCanvasFillsWindowWithoutReplacingPlayer",
                    "phoneCanvasKeepsPictureAlignedWithSystemOrientation",
                    "mountedDragsPreviewBeforeReleaseAndRespectLock",
                    "mouseHoldChangesNativePlaybackAndReleases",
                    "playNowPromotesOnlyTheOfferedEpisode",
                    "shortcutsCycleTracksAndRememberTheExplicitCaptionSelection",
                    "recentSearchesCommitOnlyOnSubmitAndStayLocalToTheirServer",
                    "subscriptionSeriesSearchSubmitsTheChosenSeasonAndSavesItsResult",
                    "subscriptionCodeLookupRequiresExplicitSubmissionAndRecoversFromFailure",
                    "subscriptionAnimeCalendarSearchOpensEditorWithoutDeleting",
                    "subscriptionEditorKeepsCancellationSeparateFromToggle",
                    "subscriptionBoardShowsMissingEpisodesAndActiveTransfer",
                    "subscriptionTransferSeparatesDownloadFromImport",
                    "subscriptionSettingsLoadInTheGroupedFormWithoutEagerSync",
                    "subscriptionFeedDisconnectClearsTheDraftAndRefreshesStatus",
                    "timelineCommitsOnlyOncePerGesture",
                    "timelineCommitsLiftPositionAfterFastForwardAndReverseDrags",
                    "doubleTapAnywhereTogglesPlaybackWithoutSeeking",
                    "systemPlaybackTracksVideoTimeRateAndTitlePrivacy",
                    "lastEpisodeRemainsVisibleAfterCardWidthChanges",
                    "seasonChangeRequiresMatchingDetailAndPreservesFreshProgress",
                    "captionPrefetchPrioritizesSeekAndReusesTheFollowingWindow",
                    "bulkRemovalSurvivesConflictAndOfflineRestart",
                    "restoredWallRetriesTheWholeChainAndKeepsLibraryOffsetsSeparate",
                    "playerPanelsAndShortcutSettingsRenderWithAnEpisodeQueue",
                    "routeControlReleasesWhenTouchLeavesOrEnds",
                    "positionedCuesKeepMillisecondBoundariesAfterBackwardSeeks",
                    "srtNormalizesOnlyTimestampsAndKeepsDialogueNumbers",
                    "webVTTSplitsWhitespaceLinesAndAcceptsPaddedArrows",
                    "subtitleMarkupPreservesComparisonsAndSkipsVTTNotes",
                    "invalidWebVTTClockCannotTurnIntoAnEarlierCue",
                ])
            require_swift_cases(report, required)
            if swift_profile:
                repo = Path(__file__).resolve().parents[1]
                offline_run = swift_worker.submit(
                    run_swift_tests, "offline",
                    ["xcrun", "swift", "test", "--disable-automatic-resolution",
                     "--enable-code-coverage", "--skip-build", "--no-parallel",
                     "--filter", offline_filter],
                    cwd=repo / "apple",
                    check=True,
                )
            extra.unlink()
            styled_sidecar.unlink()
            assert not disposable.exists() and video.is_file()
        state("close", session=b["session"])
        fetch(api.base + b["url"], expected=404)
        for mode in ("direct", "remux", "audio"):
            session = api(
                "Playback", {"itemId": ids[alt], "player": "mpv", "mode": mode}
            )
            assert session["mode"] == mode
            resource = api.base + session["url"]
            probe = resource.rsplit("/", 1)[0] + "/speed-test"
            with urlopen(Request(probe, method="HEAD")) as head:
                assert int(head.headers["Content-Length"]) == 4 << 20 and not head.read()
            assert len(fetch(probe)) == 4 << 20
            if mode == "direct":
                assert fetch(resource, "0-3", 206) == alt.read_bytes()[:4]
            else:
                segment = resource.rsplit("/", 1)[0] + "/0.ts"
                with urlopen(Request(segment, method="HEAD")) as head:
                    assert head.headers["Content-Type"] == "video/mp2t"
                    assert not head.read()
            state("close", session=session["session"])
        # Force MP4 through the packet indexer (no Matroska metadata).
        remux = api("Playback", {"itemId": ids[video], "player": "apple", "mode": "remux"})
        route_mp4 = api.base + remux["url"]
        with urlopen(route_mp4, timeout=10) as response:
            body = response.read()
            assert int(response.headers["Content-Length"]) == len(body)
            assert "Transfer-Encoding" not in response.headers
        entries = body.decode().splitlines()
        segments = [line for line in entries if line.endswith(".ts")]
        assert len(segments) >= 2 and "#EXT-X-ENDLIST" in entries
        prefix = route_mp4.rsplit("/", 1)[0]
        assert fetch(prefix + "/" + segments[-1]).startswith(b"\x47")
        fetch(prefix + "/99999.ts", expected=404)
        state("close", session=remux["session"])
        # HEVC in TS may advance AVPlayer's clock without producing frames.
        # Fetch the final fragment first to exercise independent seek timestamps.
        hevc_dir = root / "media/hevc"
        hevc_dir.mkdir()
        media([
            "-i", str(video), "-i", str(captions), "-map", "0:v", "-map", "0:a",
            "-map", "1:s", "-c:s", "ass",
            "-c:v", "libx265", "-preset", "ultrafast", "-x265-params",
            "pools=2:log-level=error:keyint=48:scenecut=0",
            "-c:a", "copy", str(hevc_dir / "Test.mkv"),
        ])
        # AAC priming can delay the first video frame relative to the MKV
        # clock. HLS must preserve that offset as well as every frame interval.
        source = json.loads(subprocess.check_output([
            "ffprobe", "-v", "error", "-select_streams", "v:0",
            "-show_entries", "format=start_time:frame=pts_time", "-of", "json",
            str(hevc_dir / "Test.mkv"),
        ], timeout=15))
        origin = float(source["format"]["start_time"])
        expected_pts = [1 + float(f["pts_time"]) - origin for f in source["frames"]]
        assert len(expected_pts) == 12 * 24
        # Remove SeekHead and Cues without changing cluster offsets or duration.
        raw = bytearray((hevc_dir / "Test.mkv").read_bytes())
        for marker in ("114d9b74", "1c53bb6b"):
            pos = raw.index(bytes.fromhex(marker))
            width = 9 - raw[pos + 4].bit_length()
            length = int.from_bytes(raw[pos + 4:pos + 4 + width], "big") - (1 << (7 * width))
            raw[pos:pos + 9] = b"\xec" + ((1 << 56) + length + width - 5).to_bytes(8, "big")
        (hevc_dir / "Unindexed.mkv").write_bytes(raw)
        for codec in ("ac3", "eac3"):
            media([
                "-i", str(hevc_dir / "Test.mkv"), "-map", "0:v:0", "-map", "0:a:0",
                "-c:v", "copy", "-c:a", codec, "-ar", "48000", str(hevc_dir / f"Dolby{codec}.mkv"),
            ])
        subtitles = root / "two-dots.sup"
        subtitles.write_bytes(pgs_track())
        media(["-i", str(hevc_dir / "Test.mkv"), "-f", "sup", "-i", str(subtitles),
               "-map", "0:v", "-map", "0:a", "-map", "1:s", "-c", "copy", str(hevc_dir / "Bitmap.mkv")])
        hevc_lib = api("CreateLibrary", {
            "kind": "movie", "name": "HEVC", "language": "zh-CN",
            "roots": [str(hevc_dir)],
        })["id"]
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=hevc_lib))["id"])
        items = api("Catalog", {"libraryId": hevc_lib})["items"]
        assert len(items) == 5
        assert not list(root.rglob("*.clusters"))
        styled = b" subtitles " in media(["-filters"])
        for item in items:
            if Path(item["path"]).stem == "Bitmap":
                reply = api("Playback", {"player": "apple", "itemId": item["id"], "mode": "remux"})
                window = (api.base + reply["url"]).rsplit("/", 1)[0] + "/sub-0-0"
                with urlopen(Request(window, method="HEAD"), timeout=10) as response:
                    assert response.headers["Content-Type"] == "application/octet-stream"
                    assert not response.read()
                frames = fetch(window)
                assert frames.count(b"\x89PNG\r\n\x1a\n") == 32
                assert int.from_bytes(frames[16:20], "big") == 960
                state("close", session=reply["session"])
                continue
            if Path(item["path"]).stem.startswith("Dolby"):
                reply = api("Playback", {"player": "apple", "itemId": item["id"], "mode": "remux"})
                endpoint = api.base + reply["url"]
                base = endpoint.rsplit("/", 1)[0] + "/"
                parts = [s for s in fetch(endpoint).decode().splitlines() if s.endswith(".m4s")]
                init = fetch(base + "init.mp4")
                tag = b"dec3" if "Dolbyeac3" in item["path"] else b"dac3"
                assert b"hvc1" in init and tag in init and len(parts) >= 2
                for part in (parts[-1], parts[0]):
                    frames = json.loads(subprocess.check_output([
                        "ffprobe", "-v", "error", "-show_entries", "frame=media_type,pts_time",
                        "-of", "json", "-",
                    ], input=init + fetch(base + part), timeout=15))["frames"]
                    video_pts, audio_pts = [
                        next(float(f["pts_time"]) for f in frames if f["media_type"] == kind)
                        for kind in ("video", "audio")
                    ]
                    assert abs(video_pts - audio_pts) < 0.07, (part, video_pts, audio_pts)
                state("close", session=reply["session"])
                continue
            for mode in ("remux", "audio"):
                reply = api("Playback", {"player": "apple", "itemId": item["id"], "mode": mode})
                endpoint = api.base + reply["url"]
                playlist = fetch(endpoint).decode()
                assert '#EXT-X-MAP:URI="init.mp4"' in playlist
                base = endpoint.rsplit("/", 1)[0] + "/"
                assert fetch(base + "9.jpg").startswith(b"\xff\xd8")
                if mode == "remux":
                    overlay = fetch(base + "sub-0-0")
                    if styled:
                        assert overlay.count(b"\x89PNG\r\n\x1a\n") == 128
                        window = base + "sub-0-0"
                        headers = {"Accept-Encoding": "gzip"}
                        with urlopen(Request(window, headers=headers, method="HEAD"), timeout=10) as head:
                            assert head.headers.get("Content-Encoding") == "gzip"
                            assert head.read() == b""
                        for _ in range(2):
                            with urlopen(Request(window, headers=headers), timeout=20) as response:
                                assert response.headers.get("Content-Encoding") == "gzip"
                                assert gzip.decompress(response.read()) == overlay
                        assert fetch(window) == overlay
                    else:
                        assert "字幕测试" in overlay.decode()
                init = fetch(base + "init.mp4")
                assert init[4:8] == b"ftyp" and b"hvc1" in init and b"moof" not in init
                parts = [s for s in playlist.splitlines() if s.endswith(".m4s")]
                assert len(parts) >= 2
                durations = [float(s[8:-1]) for s in playlist.splitlines() if s.startswith("#EXTINF:")]
                fragments = [fetch(base + part) for part in reversed(parts)]
                fragments.reverse()
                for i in (len(parts) - 1, 0):
                    fragment = fragments[i]
                    assert fragment[4:8] == b"moof"
                    frames = json.loads(subprocess.check_output([
                        "ffprobe", "-v", "error", "-select_streams", "v:0",
                        "-show_entries", "frame=pts_time,width", "-of", "json", "-",
                    ], input=init + fragment, timeout=15))["frames"]
                    assert frames[0]["width"] == 320
                    assert abs(float(frames[0]["pts_time"]) - 1 - sum(durations[:i])) < 0.05
                # Across open GOP boundaries all 12 seconds must decode exactly once.
                decoded = subprocess.run([
                    "ffprobe", "-v", "error", "-select_streams", "v:0",
                    "-show_entries", "frame=pts_time", "-of", "json", "-",
                ], input=init + b"".join(fragments), capture_output=True, check=True, timeout=15)
                assert not decoded.stderr, decoded.stderr
                pts = [float(f["pts_time"]) for f in json.loads(decoded.stdout)["frames"]]
                for i, (actual, expected) in enumerate(zip(pts, expected_pts, strict=True)):
                    assert abs(actual - expected) < 0.01, (
                        item["path"], mode, durations, i, actual, expected
                    )
                state("close", session=reply["session"])
        assert list(root.rglob("*.clusters"))
        check_dynamic_hdr(api, root, media)
        video.touch()
        api("Playback", {"itemId": ids[video], "player": "apple"}, 400)
        fetch(route, expected=410)
        replacement = films / "Orbit.S02E01.mp4"
        previous = start(replacement)
        state("progress", session=previous["session"], sequence=1, position=4, elapsed=4)
        review("captionHard", file=replacement)
        assert replacement in matching(chinese="hard")
        shutil.copyfile(video, replacement)
        rescan()
        assert replacement in matching(chinese="unknown")
        fetch(api.base + previous["url"], "0-31", 410)
        current = next(i for i in api("Catalog", dict(libraryId=lib))["items"]
                       if i["path"] == str(replacement))
        assert current["id"] == ids[replacement]
        assert state("resume", itemId=current["id"])["records"][0]["position"] == 4
        state("close", session=previous["session"])
        print(
            "M3 OK: Range, HLS, chapters, preview, versions, replay, history, scope, file replacement"
        )

    # Corrupt only this disposable index. Start an actual Range session before
    # the search worker opens it, then read again after the snapshot is rebuilt.
    index = next((root / "1/indexes/search-v3").glob("*/meta.json"))
    index.write_text("invalid metadata")
    with server(root, 1) as api:
        source = films / "Orbit.S01E02.mp4"
        reply = api("Playback", {"itemId": ids[source], "player": "apple", "mode": "direct"})
        endpoint = api.base + reply["url"]
        assert fetch(endpoint, "0-31", 206) == source.read_bytes()[:32]
        for _ in range(150):
            result = api("Catalog", {"libraryId": lib, "query": "Orbit", "skipStats": True})
            if not result.get("literalSearch") and list(index.parent.parent.glob("*.damaged-*")):
                assert ids[source] in [row["id"] for row in result["items"]]
                break
            time.sleep(0.1)
        else:
            raise AssertionError("corrupted index did not recover")
        assert fetch(endpoint, "32-63", 206) == source.read_bytes()[32:64]
        state("close", session=reply["session"])
        print("M3 search recovery: same Range session survived index rebuild")

        # Exercise management only against an isolated media root.
        area = root / "media" / "edit"
        area.mkdir()
        sample = area / "Lake.S01E01.mp4"
        shutil.copyfile(source,sample)
        tmp_id = api("CreateLibrary",dict(name="管理",roots=[str(area)],kind="series",language="zh-CN"))["id"]
        db.execute("""UPDATE mymedia.library SET watch=false WHERE id=%s""", (tmp_id,))
        address = api.base + "/manage/library/" + tmp_id
        def config():
            return json.load(urlopen(address))
        def modify(action, expected=204, **kw):
            req=Request(address,data=json.dumps(dict(action=action,**kw)).encode(),headers={"Content-Type":"application/json"})
            try:
                assert urlopen(req).status==expected
            except HTTPError as err:
                assert err.code==expected, (err,err.read())
        def scan_edit():
            wait_for(api,"completed",api("ManageTask",dict(action="scan",id=tmp_id))["id"])
            wait_for_idle_library(db, tmp_id)
        scan_edit()
        edit=dict(name="新名字",language="zh-CN",roots=[str(area)],kind="series",version=config()["version"])
        modify("edit",400,**dict(edit,roots=[str(root)]))
        modify("edit",400,**edit,cover="ffff")
        cover = media(["-i",str(sample),"-frames:v","1","-f","image2pipe","-vcodec","png","-"])
        modify("edit",**edit,cover=cover.hex())
        assert config()["hasCover"] and config()["name"]=="新名字"
        assert urlopen(api.base+"/manage/cover/"+tmp_id).read()==cover
        modify("edit",400,**edit)
        def library_files():
            return api("Catalog",dict(libraryId=tmp_id)).get("items",[])
        for _ in range(60):
            entry=library_files()[0]
            if entry["state"]=="review":break
            time.sleep(.1)
        modify("hide",item=entry["id"],revision=int(entry["revision"]),version=config()["version"])
        shutil.copyfile(source,area/"Lake.S01E02.mp4")
        scan_edit()
        assert not library_files()
        modify("restore",identity=config()["hidden"][0]["identity"],version=config()["version"])
        scan_edit()
        assert len(library_files())==2
        extra=root/"media"/"alternate"
        extra.mkdir()
        target=extra/"River.2024.mp4"
        shutil.copyfile(source,target)
        modify("edit",**dict(edit,version=config()["version"],language="en-US",kind="movie",roots=[str(extra)]),cover="")
        changed=config()
        assert changed["language"]=="en-US" and changed["kind"]=="movie" and not changed["hasCover"]
        scan_edit()
        assert [r["path"] for r in library_files()]==[str(target)]
        assert sample.is_file() and target.is_file()
        modify("remove",400,confirm="错误",version=config()["version"])
        modify("remove",confirm="新名字",version=config()["version"])
        assert tmp_id not in {v["id"] for v in api("ListLibraries")["libraries"]}
        api("ManageTask",dict(action="scan",id=tmp_id),400)
        assert sample.read_bytes()==source.read_bytes()
        print("Management OK: cover, version guard, hidden series, restore, configuration removal")

        # A low frame rate keeps this 100-minute silent feature small. Two
        # download sessions submit their offline checkpoints in reverse order.
        silent = root / "media" / "silent"
        silent.mkdir()
        movie = silent / "Silent.2025.mp4"
        media(["-f", "lavfi", "-i", "color=s=64x64:r=1:d=6000",
               "-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono:d=6000", "-c:a", "aac",
               "-c:v", "libx264", "-g", "6", "-threads", "2", str(movie)])
        silent_lib = api("CreateLibrary", dict(name="静音", roots=[str(silent)],
                                               kind="movie", language="zh-CN"))["id"]
        task = api("ManageTask", dict(action="scan", id=silent_lib))["id"]
        wait_for(api, "completed", task)
        item = api("Catalog", dict(libraryId=silent_lib))["items"][0]["id"]
        request = dict(itemId=item, player="apple")
        clock = state("clock")["latestUnix"]

        def offline_checkpoint(device, session, start, minutes):
            copy = api("Playback", dict(request, download=True, device=device))
            assert copy["mode"] == "direct" and copy["duration"] == 6000
            assert fetch(api.base + copy["url"]) == movie.read_bytes()
            return dict(session=session, itemId=item, offlineSource=copy["session"],
                        offlineStarted=start, sequence=1, position=minutes * 60,
                        elapsed=minutes * 60)

        mac = offline_checkpoint("Mac", "489ef167-642c-4fe5-9bdd-9945c86c09a4", clock-9600, 80)
        phone = offline_checkpoint("iPhone", "489ef167-642c-4fe5-9bdd-9945c86c09a5", clock-4200, 60)
        assert state("progress", **phone)["affected"] == 1

    with server(root, 1) as api:
        assert state("progress", **mac)["affected"] == 1
        assert not state("progress", **mac).get("affected")
        # A retry cannot borrow the other device's source for the same film.
        api("WatchState", dict(phone, action="progress", sequence=2, position=5000,
                               offlineSource=mac["offlineSource"]), 400)
        resume = state("resume", itemId=item)["records"][0]
        assert resume["session"] == phone["session"] and resume["position"] == 3600
        history = state("history", itemId=item)
        assert history["count"] == 2 and history["elapsed"] == 8400
        assert [(r["device"], r["position"]) for r in history["records"]] == [
            ("iPhone", 3600), ("Mac", 4800)
        ]
        assert api("Playback", request)["position"] == 3600
        print("Offline replay across restart: 80 min then 60 min")

        # A new session must evict the least recently used entry, not the
        # oldest opened stream if that device has just resumed playback.
        sessions = [api("Playback", request) for _ in range(64)]
        first = api.base + sessions[0]["url"]
        assert fetch(first, "0-3", 206) == movie.read_bytes()[:4]
        sessions.append(api("Playback", request))
        fetch(api.base + sessions[1]["url"], expected=404)
        assert fetch(first, "0-3", 206) == movie.read_bytes()[:4]
        for session in sessions:
            state("close", session=session["session"])

        # Verify stream labels, unsupported video and a compatible external
        # audio stream using a separate library to keep playback history isolated.
        samples = root / "media" / "tracks"
        samples.mkdir()
        labelled = samples / "Labels.2025.mkv"
        av1 = samples / "Orbit.2025.mkv"
        encoders = media(["-encoders"])
        encoder = (["libsvtav1", "-preset", "12", "-svtav1-params", "lp=2"]
                   if b"libsvtav1" in encoders else ["libaom-av1", "-cpu-used", "8"])
        media(["-f", "lavfi", "-i", "testsrc2=size=160x96:rate=24000/1001:duration=14",
               "-f", "lavfi", "-i", "anullsrc=d=14", "-c:v", *encoder,
               "-g", "101", "-c:a", "libopus", str(av1)])
        legacy = samples / "Legacy.2025.mp4"
        deep = samples / "HighDepth.2025.mkv"
        if os.getenv("MYMEDIA_DECODE_MATRIX") == "1":
            media(["-i", str(movie), "-t", "3", "-pix_fmt", "yuv420p12le",
                   "-c:v", "libx265", "-preset", "ultrafast", "-x265-params",
                   "pools=2:frame-threads=1:log-level=error", "-c:a", "copy", str(deep)])
        title = "解说\n" + "长" * 140
        media(["-i", str(movie), "-t", "8", "-map", "0:v", "-map", "0:a",
               "-c", "copy", "-metadata:s:a:0", "title=" + title,
               "-disposition:a:0", "comment+hearing_impaired", str(labelled)])
        media(["-i", str(movie), "-t", "8", "-c:v", "mpeg4", "-c:a", "copy", str(legacy)])
        media(["-f", "lavfi", "-i", "sine=frequency=745:duration=8", "-c:a", "aac",
               str(labelled.with_suffix(".eng.m4a"))])
        tracks = api("CreateLibrary", dict(name="音轨", roots=[str(samples)],
                                            provider="local", kind="movie", language="zh-CN"))["id"]
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=tracks))["id"])
        items = {Path(i["path"]): i["id"] for i in api("Catalog", dict(libraryId=tracks))["items"]}
        api("Playback", dict(itemId=items[labelled], player="mpv", discAngle=1), 400)
        for mode in ("auto", "compatible"):
            reply = api("Playback", dict(itemId=items[av1], player="apple", mode=mode))
            assert reply["mode"] == "video" and reply["url"].endswith("/index.m3u8")
            base = api.base + reply["url"].rsplit("/", 1)[0] + "/"
            parts = [line for line in fetch(base + "index.m3u8").decode().splitlines()
                     if line.endswith(".ts")]
            assert len(parts) >= 2
            for part in reversed(parts):
                segment = root / "segment.ts"
                segment.write_bytes(fetch(base + part))
                streams = json.loads(subprocess.check_output([
                    "ffprobe", "-v", "error", "-show_entries", "stream=codec_name,start_time",
                    "-of", "json", str(segment)]))["streams"]
                assert [s["codec_name"] for s in streams] == ["h264", "aac"]
                assert abs(float(streams[0]["start_time"]) - float(streams[1]["start_time"])) < 0.1
                frames = media(["-xerror", "-i", str(segment), "-map", "0:v:0",
                                "-frames:v", "1", "-f", "rawvideo", "-"])
                assert frames, part
            state("close", session=reply["session"])
        # Only a hardware-capable client may receive AV1 fragments. Every
        # fragment must be decodable with the same initialization segment.
        def hardware_session(_):
            request = Request(api.base + "/mymedia.v1.SystemService/Playback",
                              json.dumps(dict(itemId=items[av1], player="apple", mode="auto")).encode(),
                              {"Content-Type": "application/json", "x-mymedia-av1": "hardware"})
            with urlopen(request, timeout=15) as response:
                return json.load(response)

        with ThreadPoolExecutor(6) as workers:
            sessions = list(workers.map(hardware_session, range(6)))
        assert all(s["mode"] == "audio" for s in sessions)
        base = api.base + sessions[0]["url"].rsplit("/", 1)[0] + "/"
        init = fetch(base + "init.mp4")
        parts = [line for line in fetch(base + "index.m3u8").decode().splitlines()
                 if line.endswith(".m4s")]
        assert len(parts) >= 2
        for part in reversed(parts):
            segment = root / "native.mp4"
            fragment = fetch(base + part)
            if part == parts[0]:
                # Start delivering the first long GOP before AAC finishes.
                assert fragment.count(b"moof") >= 2
            segment.write_bytes(init + fragment)
            streams = json.loads(subprocess.check_output([
                "ffprobe", "-v", "error", "-show_entries", "stream=codec_name,start_time",
                "-of", "json", str(segment)]))["streams"]
            assert [s["codec_name"] for s in streams] == ["av1", "aac"]
            assert abs(float(streams[0]["start_time"]) - float(streams[1]["start_time"])) < 0.1
            assert media(["-xerror", "-i", str(segment), "-map", "0:v:0",
                          "-frames:v", "1", "-f", "rawvideo", "-"])
        for session in sessions:
            state("close", session=session["session"])
        api("Playback", dict(itemId=items[legacy], player="apple"), 400)
        converted = api("Playback", dict(itemId=items[legacy], player="apple", mode="auto"))
        assert converted["url"].endswith("/compatible.mp4")
        assert fetch(api.base + converted["url"], "4-7", 206) == b"ftyp"
        state("close", session=converted["session"])
        fetch(api.base + converted["url"], expected=404)
        if deep.exists():
            for download in (False, True):
                reply = api("Playback", dict(itemId=items[deep], player="apple", mode="auto", download=download))
                endpoint = api.base + reply["url"]
                if download:
                    assert endpoint.endswith("/compatible.mp4")
                    data = fetch(endpoint)
                else:
                    playlist = fetch(endpoint).decode()
                    base = endpoint.rsplit("/", 1)[0] + "/"
                    part = next(line for line in playlist.splitlines() if line.endswith(".m4s"))
                    data = fetch(base + "init.mp4") + fetch(base + part)
                assert subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "v:0",
                    "-show_entries", "stream=codec_name,pix_fmt", "-of", "csv=p=0", "-"],
                    input=data, timeout=15).strip() == b"hevc,yuv420p12le"
                state("close", session=reply["session"])
            print("12-bit HEVC preserved in HLS and offline MP4")
        original = api("Playback", dict(itemId=items[legacy], player="mpv"))
        assert original["mode"] == "direct"
        chosen = api("Playback", dict(itemId=items[labelled], player="apple", audio=1))
        track = next(v for v in chosen["tracks"] if v.startswith("audio"))
        assert "解说" + "长" * 126 + " · commentary · hearing impaired" in track, track
        assert chosen["mode"] == "remux" and "外挂" in chosen["reason"]
        playlist = api.base + chosen["url"]
        part = next(s for s in fetch(playlist).decode().splitlines() if s.endswith(".ts"))
        assert fetch(playlist.rsplit("/", 1)[0] + "/" + part).startswith(b"\x47")
        print("Session eviction and audio track compatibility OK")

        # A shared work folder owns its artwork even with nested seasons.
        art_root = root / "media" / "artwork"
        work = art_root / "Series"
        season = work / "Season 1"
        season.mkdir(parents=True)
        shutil.copyfile(movie, season / "Series.S01E01.mp4")
        for name, color in (("poster.jpg", "red"), ("fanart.jpg", "blue")):
            media(["-f", "lavfi", "-i", f"color={color}:size=160x90", "-frames:v", "1", str(work / name)])
        originals = {p: p.read_bytes() for p in work.glob("*.jpg")}
        art = api("CreateLibrary", dict(name="海报", roots=[str(art_root)],
                                       provider="local", kind="series", language="zh-CN"))["id"]
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=art))["id"])
        # A scan can finish while the artwork worker is still queued behind the
        # playback fixtures. Wait for both assets, and fail early on a terminal error.
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            rows = api("Catalog", dict(libraryId=art)).get("items", [])
            row = rows[0] if rows else {}
            backdrop = next((f.get("value") for f in row.get("fields", []) if f["key"] == "backdrop"), None)
            if row.get("thumbnail") and backdrop:
                break
            assert row.get("state") not in ("error", "offline", "missing"), row
            time.sleep(0.25)
        else:
            raise AssertionError(("Missing poster or backdrop after scan", row))
        assert row["thumbnail"] != backdrop
        assert row["thumbnail"].endswith("-1440-q90-v1.webp")
        dimensions = subprocess.check_output(
            ["ffprobe","-v","error","-show_entries","stream=width,height","-of","csv=p=0","pipe:0"],
            input=fetch(api.base + row["thumbnail"]),timeout=10)
        assert dimensions.strip()==b"160,90", dimensions
        assert originals == {p: p.read_bytes() for p in work.glob("*.jpg")}
        for path in originals:
            path.unlink()
        for url_path in (row["thumbnail"], backdrop):
            assert url_path.startswith("/images/posters/")
            assert fetch(api.base + url_path).startswith(b"RIFF")
        print("Independent poster and backdrop storage OK")
        # Check the home RPC beyond its former 50-work cutoff.
        with db.cursor() as cursor:
            cursor.execute(
                """INSERT INTO mymedia.catalog
                   (library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider)
                   SELECT %s,%s,%s||'/'||n||'.mp4','test','Film '||n,'','','','','','local'
                   FROM generate_series(1,51) n RETURNING id::text""",
                (art, str(art_root), str(art_root)),
            )
            films_in_shelf = {record[0] for record in cursor.fetchall()}
        assert films_in_shelf.issubset(api("Shelf", {"action": "home"})["recent"])

if offline_run is not None:
    offline_run.result()
