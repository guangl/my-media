"""Explicit chapter boundaries, skip policies, version changes and locked overrides."""
import json
import math
import random
import wave
from array import array
import os
import shutil
import subprocess
import time
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from coverage_suites import run_mac_probe
from harness import choose, collect_coverage, server, url, wait_for


with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.library')"
    ).fetchone()[0]:
        raise RuntimeError("Expected an empty disposable database")
    root = Path(tmp).resolve()
    area = root / "media" / "series"
    area.mkdir(parents=True)
    meta = root / "episodes.txt"
    chapters = ["Recap", "OP", "剧情", "ED", "彩蛋", "次回予告"]
    meta.write_text(";FFMETADATA1\n" + "".join(
        f"[CHAPTER]\nTIMEBASE=1/1000\nSTART={i*2000}\nEND={i*2000+2000}\ntitle={name}\n"
        for i, name in enumerate(chapters)
    ))
    first = area / "Stars.S01E01.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:d=12",
        "-f", "lavfi", "-i", "sine=duration=12", "-i", str(meta), "-map_metadata", "2",
        "-map_chapters", "2", "-c:v", "libx264", "-c:a", "aac", str(first)
    ], check=True)
    shutil.copyfile(first, area / "Stars.S01E02.mp4")
    shutil.copyfile(first, area / "Stars.S02E01.mp4")
    # Two variable-offset themes, a silent middle and a post-credit tail.
    def theme(seed):
        rng = random.Random(seed)
        samples = array("h")
        for _ in range(80):
            freq = rng.randrange(150, 3500)
            samples.extend(int(12000 * math.sin(2 * math.pi * freq * i / 8192)) for i in range(2048))
        return samples

    silence = array("h", [0]) * 8192
    for episode in (1, 2):
        with wave.open(str(root / "audio.wav"), "wb") as output:
            output.setparams((1, 2, 8192, 0, "NONE", ""))
            output.writeframes(silence * (4*episode) + theme(13) + silence * 30 +
                               theme(24) + silence * (16-4*episode))
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=s=160x90:d=86:r=1",
            "-i", str(root / "audio.wav"), "-c:v", "libx264", "-c:a", "pcm_s16le",
            str(area / f"Stars.S03E0{episode}.mkv")
        ], check=True)
        # Silent episodes use identical moving frames at different offsets.
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:d=20:r=4",
            "-vf", f"tpad=start_duration={4*episode}:stop_duration={66-4*episode}",
            "-c:v", "libx264", "-crf", str(16+episode),
            str(area / f"Stars.S04E0{episode}.mkv")
        ], check=True)
    # Manually specified reference boundaries, independent of recovered candidates.
    # Both themes change between E02 and E03.
    # E05/E06 have no opening and different visuals during the same ED music.
    references = [
        (3, 11, 52, 12), (8, 11, 58, 12), (12, 21, 56, 22),
        (6, 21, 60, 22), (None, None, 54, 22), (None, None, 62, 22),
    ]
    for episode, (start, opening, ending, credits) in enumerate(references, 1):
        samples = silence * 90
        if start is not None:
            samples[start * 8192:(start + 20) * 8192] = theme(opening)
        samples[ending * 8192:(ending + 20) * 8192] = theme(credits)
        with wave.open(str(root / "episode.wav"), "wb") as output:
            output.setparams((1, 2, 8192, 0, "NONE", ""))
            output.writeframes(samples)
        video = "testsrc2" if episode == 5 else "smptebars" if episode == 6 else "color"
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"{video}=s=160x90:d=90:r=2",
            "-i", str(root / "episode.wav"), "-c:v", "libx264", "-c:a", "pcm_s16le",
            str(area / f"Stars.S05E0{episode}.mkv")
        ], check=True)

    # The middle episode opens with the previous story and ends with the next.
    for episode, padding in enumerate([
        "tpad=start_duration=120:stop_duration=192",
        "split[a][b];[a]tpad=stop_duration=304[x];[x][b]concat=n=2:v=1:a=0",
        "tpad=start_duration=120:stop_duration=192",
    ], 1):
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:d=8:r=4",
            "-filter_complex", padding, "-c:v", "libx264", "-crf", "0",
            str(area / f"Stars.S09E0{episode}.mkv")
        ], check=True)

    # Optional spoken scene over shared opening and credits music. Mark the whole scene
    # as protected story content regardless of the music candidate returned.
    dialogue = os.getenv("MYMEDIA_TEST_DIALOGUE")
    if dialogue:
        voice = array("h")
        voice.frombytes(subprocess.check_output([
            "ffmpeg", "-nostdin", "-v", "error", "-i", dialogue, "-t", "8",
            "-ac", "1", "-ar", "8192", "-f", "s16le", "-"
        ], timeout=20))
        assert len(voice) >= 4 * 8192 and max(map(abs, voice)) > 0
        gain = 18000 / max(map(abs, voice))
        for episode, ending in [(1, 56), (2, 62)]:
            samples = silence * 90
            opening = ending - 54
            samples[opening * 8192:(opening + 20) * 8192] = theme(41)
            samples[ending * 8192:(ending + 20) * 8192] = theme(42)
            if episode == 2:
                for start in (opening, ending):
                    for index, sample in enumerate(voice, (start + 6) * 8192):
                        samples[index] += round(gain * sample)
            with wave.open(str(root / "dialogue.wav"), "wb") as output:
                output.setparams((1, 2, 8192, 0, "NONE", ""))
                output.writeframes(samples)
            video = "color" if episode == 1 else "testsrc2"
            subprocess.run([
                "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                f"{video}=s=160x90:d=90:r=2", "-i", str(root / "dialogue.wav"),
                "-c:v", "libx264", "-c:a", "pcm_s16le", str(area / f"Stars.S06E0{episode}.mkv")
            ], check=True)
        print("Protected dialogue", [(start, start + len(voice) / 8192) for start in (14, 68)])

    with server(root, 1) as api:
        api("Configure", dict(apply=True, serverName="片段", cacheGib=1))
        lib = api("CreateLibrary", dict(name="剧集", kind="series", roots=[str(area)],
                                        provider="local", language="zh-CN"))["id"]
        wait_for(api, "completed")
        # Local metadata finalization also increments revision. Start the edit
        # race only once there is no unrelated writer in the fixture.
        for _ in range(200):
            if not db.execute(
                "SELECT EXISTS(SELECT FROM mymedia.catalog WHERE library_id=%s AND refresh_at IS NOT NULL)",
                (lib,),
            ).fetchone()[0]:
                break
            time.sleep(0.1)
        else:
            raise AssertionError("metadata finalization timed out")
        items = sorted(api("Catalog", dict(libraryId=lib))["items"], key=lambda i: i["path"])

        def endpoint(i):
            return api.base + "/manage/segments/" + items[i]["id"]

        def read(i):
            return json.load(urlopen(endpoint(i), timeout=5))

        def mark(i, kind="op"):
            return next(s for s in read(i)["segments"] if s["kind"] == kind)

        def change(i, action, expected=200, **fields):
            row = read(i)
            data = json.dumps(dict({"revision": row["revision"], "generation": row["generation"]},
                                   action=action, **fields)).encode()
            try:
                req = Request(endpoint(i), data, {"Content-Type": "application/json"})
                value = json.load(urlopen(req, timeout=5))
                assert expected == 200
                return value
            except HTTPError as e:
                assert e.code == expected, (e.code, e.read())

        def check_mac(policy):
            if os.getenv("MYMEDIA_TEST_MAC") == "1":
                run_mac_probe(
                    ["swift", "test", "--disable-automatic-resolution", "--filter",
                     "chapterPolicyFromServerControlsMacPlayback"],
                    cwd=Path(__file__).resolve().parents[1] / "apple",
                    env=dict(os.environ, MYMEDIA_PLAYBACK_URL=api.base,
                             MYMEDIA_SKIP_ITEMS=",".join(i["id"] for i in items[:2]),
                             MYMEDIA_SKIP_POLICY=policy),
                    check=True,
                )

        check_mac("default")
        assert [s["kind"] for s in read(0)["segments"]] == ["recap","op","ed","preview"], read(0)
        for i in (0, 1, 2):
            for kind, start in [("recap", 0), ("op", 2), ("ed", 6), ("preview", 10)]:
                chapter = mark(i, kind)
                assert chapter["start"] == start and chapter["end"] == start + 2
        defaults = api.base + "/manage/skip-defaults"
        def set_defaults(opening):
            return json.load(urlopen(Request(defaults, json.dumps(dict(opening=opening,ending="first")).encode(), {"Content-Type":"application/json"})))
        assert json.load(urlopen(defaults)) == {"opening":"first","ending":"first"}
        assert set_defaults("manual")["opening"] == "manual"
        assert mark(1)["action"] == "manual"
        set_defaults("first")
        for kind in ("op", "ed"):
            assert mark(0, kind)["action"] == "off" and mark(1, kind)["action"] == "auto"
        for kind in ("recap", "preview"):
            assert mark(0, kind)["action"] == mark(1, kind)["action"] == "manual"
        assert mark(1,"ed")["end"] == 8 and mark(1,"preview")["action"] == "manual"
        before = read(0)
        change(0, "lock", 400, kind="credits")
        change(0, "lock", 400, kind="op", season=True)
        change(0, "unlock", 400, kind="op")
        change(0, "importSeason", 400, season=True, records=[])
        assert read(0) == before
        change(0, "disable", kind="op")
        change(0, "lock", 400, kind="op")
        change(0, "reset", kind="op")
        assert mark(0)["source"] == "chapter"
        change(0, "set", kind="op", start=2, end=3, locked=True)
        change(0, "import", 400, kind="op", start=2, end=4)
        change(0, "reset", 400, kind="op")
        change(0, "unlock", 400, kind="op", season=True)
        assert change(1, "set", kind="op", start=2, end=5, locked=False, season=True) == dict(applied=1,skipped=1)
        assert [mark(i)["end"] for i in range(3)] == [3,5,4]
        records = [
            dict(episode=1, kind="op", start=2, end=4),
            dict(episode=2, kind="op", start=1, end=3.5),
            dict(episode=2, kind="recap", start=0, end=1),
        ]
        for extra in [dict(episode=2, kind="unknown", start=0, end=1),
                      dict(episode=2, kind="preview", start=1, end=1),
                      dict(episode=2, kind="preview", start=-1, end=1),
                      records[0], dict(episode=3, kind="op", start=2, end=4),
                      dict(episode=2, kind="ed", start=3, end=8),
                      dict(episode=2, kind="ed", start=6, end=14)]:
            change(0, "importSeason", 400, season=True, records=[*records, extra])
            assert mark(1)["end"] == 5 and mark(1, "recap")["end"] == 2
        change(0, "importSeason", 400, records=records)
        assert change(0, "importSeason", season=True, records=records) == dict(applied=2, skipped=1)
        assert mark(0)["locked"] and mark(0)["end"] == 3 and mark(2)["source"] == "chapter"
        assert mark(1)["start"] == mark(1, "recap")["end"] == 1
        change(1, "lock", kind="op")
        assert mark(1)["locked"] and mark(1)["source"] == "external" and mark(1)["action"] == "manual"
        change(1, "unlock", kind="op")
        change(1, "reset", kind="op")
        change(1, "reset", kind="recap")
        change(1, "policy", 400, opening="bad", ending="off")
        change(1, "policy", 400, opening="auto", ending="off", generation=0)
        change(1, "policy", opening="off", ending="manual")
        assert mark(1)["action"] == "off" and mark(1, "ed")["action"] == "manual"
        check_mac("manual")
        change(1, "policy", opening="auto", ending="off")
        assert mark(0)["action"] == "auto" and mark(1,"ed")["action"] == "off"
        change(0, "unlock", kind="op")
        change(0, "import", kind="op", start=2, end=4.5)
        assert mark(0)["action"] == "manual"
        change(0, "set", 400, kind="op", start=2, end=7, locked=False, season=True)
        change(0, "set", 400, kind="op", start=2, end=13, locked=False)
        change(0, "disable", kind="op")
        assert len(read(0)["segments"]) == 3
        change(0, "reset", kind="op")
        assert mark(0)["source"] == "chapter"
        change(1, "set", kind="op", start=2, end=3, locked=True)
        change(2, "analyze", 400, season=True)
        change(3, "set", kind="op", start=3, end=20, locked=True)
    # Check that edits survive a clean restart before simulating a crash.
    with server(root, 1) as api:
        assert mark(3)["locked"] and mark(3)["start"] == 3
        assert change(3, "analyze", season=True)["applied"] == 2
        for _ in range(1000):
            # Hold completion until the process is stopped, even on fast machines.
            with db.transaction():
                running = db.execute(
                    "SELECT item_id FROM mymedia.segment_analysis WHERE status='running' FOR UPDATE"
                ).fetchone()
                if running:
                    playback = api("Playback", dict(itemId=items[0]["id"], player="mpv", mode="direct"))
                    request = Request(api.base + playback["url"], headers={"Range": "bytes=0-63"})
                    with urlopen(request, timeout=5) as result:
                        assert result.status == 206 and result.read() == first.read_bytes()[:64]
                    api.kill()
                    break
            time.sleep(.01)
        else:
            raise AssertionError("analysis never started")
    # Advance the interrupted lease clock rather than waiting a full minute.
    expired = db.execute("UPDATE mymedia.segment_analysis SET updated=now()-interval '2 minutes' WHERE status='running'")
    assert expired.rowcount > 0
    with server(root, 1) as api:
        assert mark(1)["locked"] and mark(1)["end"] == 3
        for _ in range(300):
            results = [read(i)["analysis"] for i in (3,4)]
            if all(result and result["status"] in ("done", "failed") for result in results):
                break
            time.sleep(.1)
        print("Audio analysis", results)
        for episode, result in enumerate(results, 1):
            assert result["status"] == "done", result
            assert [s["kind"] for s in result["candidates"]] == ["op","ed"]
            for candidate, offset in zip(result["candidates"], [4*episode,50+4*episode]):
                assert abs(candidate["start"] - offset) <= .5
                assert abs(candidate["end"] - offset - 20) <= .5
        assert mark(3)["locked"] and mark(3)["start"] == 3
        assert not read(4)["segments"]
        # Emulate a protected region on an actual analysis result. A client
        # without manualOnly support must not turn dialogue into an auto-skip.
        protected = db.execute("""UPDATE mymedia.segment_candidate SET manual_only=true
            WHERE item_id=%s AND kind='op' RETURNING starts,ends""", (items[4]["id"],)).fetchone()
        assert protected
        assert read(4)["opening"] == "auto"
        change(4, "set", kind="op", start=protected[0]+1, end=protected[1]-1, locked=False)
        assert mark(4)["action"] == "manual"
        change(4, "set", kind="op", start=protected[1]+1, end=protected[1]+4, locked=False)
        assert mark(4)["action"] == "auto"
        change(4, "reset", kind="op")
        assert not read(4)["segments"]
        assert change(5, "analyze", season=True)["applied"] == 2
        for _ in range(300):
            visual = [read(i)["analysis"] for i in (5,6)]
            if all(r and r["status"] in ("done", "failed") for r in visual):
                break
            time.sleep(.1)
        for episode, result in enumerate(visual, 1):
            assert result["status"] == "done" and len(result["candidates"]) == 1, result
            candidate = result["candidates"][0]
            assert candidate["kind"] == "op" and abs(candidate["start"] - 4*episode) <= .5, result
            assert abs(candidate["end"] - 4*episode - 20) <= .5, result
            assert not read(4+episode)["segments"]
        assert change(7, "analyze", season=True)["applied"] == len(references)
        for _ in range(600):
            reports = [read(i)["analysis"] for i in range(7, 7 + len(references))]
            if all(r and r["status"] in ("done", "failed") for r in reports):
                break
            time.sleep(.1)
        print("Theme switch and absent openings", reports)
        for episode, (report, reference) in enumerate(zip(reports, references), 1):
            assert report["status"] == "done", report
            opening, _, ending, _ = reference
            expected = {"ed": ending}
            if opening is not None:
                expected["op"] = opening
            assert len(report["candidates"]) == len(expected)
            for candidate in report["candidates"]:
                offset = expected.pop(candidate["kind"])
                assert abs(candidate["start"] - offset) <= .5, candidate
                assert abs(candidate["end"] - offset - 20) <= .5, candidate
            # Never turn matching music into an automatic skip over dialogue.
            assert not read(6 + episode)["segments"]
        assert int(reports[1]["peer"]) == 1
        if dialogue:
            assert change(13, "analyze", season=True)["applied"] == 2
            for _ in range(300):
                scenes = [read(i) for i in (13, 14)]
                if all(row["analysis"]["status"] == "done" for row in scenes):
                    break
                time.sleep(.1)
            else:
                raise AssertionError("dialogue analysis timed out")
            print("Themes over dialogue", [row["analysis"] for row in scenes])
            for i, row in enumerate(scenes, 13):
                assert not row["segments"], row
                candidates = row["analysis"]["candidates"]
                assert all(c["kind"] in ("op", "ed") for c in candidates), row
                if os.getenv("MYMEDIA_EXPECT_DIALOGUE_MATCH") == "1":
                    assert [c["kind"] for c in candidates] == ["op", "ed"], row
                    for c, offset in zip(candidates, (2, 56) if i == 13 else (8, 62)):
                        assert c["manualOnly"] and abs(c["start"] - offset) <= .5
                        assert abs(c["end"] - offset - 20) <= .5
            if os.getenv("MYMEDIA_EXPECT_DIALOGUE_MATCH") == "1":
                change(14, "policy", opening="auto", ending="auto")
                # Confirm the candidate from the UI, then simulate an older
                # client omitting the flag. Neither may skip dialogue.
                for c in scenes[1]["analysis"]["candidates"]:
                    fields = dict(c)
                    if fields["kind"] == "ed":
                        del fields["manualOnly"]
                    change(14, "set", locked=True, **fields)
                    saved = mark(14, c["kind"])
                    assert saved["locked"] and saved["action"] == "manual", saved
                change(14, "policy", opening="auto", ending="off")

        assert change(3, "analyze", season=True)["applied"] == 2
        for _ in range(300):
            if all(read(i)["analysis"]["status"] == "done" for i in (3, 4)):
                break
            time.sleep(.1)
        else:
            raise AssertionError("reanalysis timed out")
        assert mark(3)["locked"] and mark(3)["start"] == 3 and mark(3)["end"] == 20
        if os.getenv("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1360, "height": 940})
                page.set_default_timeout(7000)
                save = collect_coverage(page, "segments")
                page.goto(api.base + "/catalog")
                page.goto(api.base+"/catalog?files=1")
                page.locator(f'[data-item-id="{items[0]["id"]}"] input[type=checkbox]').check()

                def click(name):
                    page.get_by_role("button", name=name, exact=True).click()

                assert not page.get_by_role("button", name="片头片尾").count()
                page.goto(api.base + "/settings#skipping")
                choose(page.get_by_role("combobox", name="片头模式"), "manual")
                click("保存跳过设置")
                page.get_by_text("已保存跳过设置").wait_for()
                page.reload()
                page.locator('input[value="手动跳过"]').wait_for()
                assert read(0)["opening"] == "auto"
                if screenshot := os.getenv("MYMEDIA_SEGMENTS_SCREENSHOT"):
                    page.locator("#skipping").screenshot(path=screenshot)
                if save:
                    save()
                browser.close()
        # The fallback comparison must retain the actual source version.
        peer = area / "Stars.S05E01.mkv"
        updated_peer = root / "peer.mkv"
        shutil.copyfile(peer, updated_peer)
        updated_peer.replace(peer)
        if dialogue and os.getenv("MYMEDIA_EXPECT_DIALOGUE_MATCH") == "1":
            clean_peer = area / "Stars.S06E01.mkv"
            shutil.copyfile(clean_peer, updated_peer)
            updated_peer.replace(clean_peer)
        target=area/"Stars.S01E02.mp4"
        replacement=root/"replacement.mp4"
        shutil.copyfile(first,replacement)
        replacement.replace(target)
        task=api("ManageTask",dict(action="scan",id=lib))["id"]
        wait_for(api,"completed",task)
        assert mark(1)["source"]=="chapter" and mark(1)["end"]==4 and not mark(1)["locked"],read(1)
        assert read(1)["ending"]=="off"
        assert read(8)["analysis"] is None
        assert read(9)["analysis"]["status"] == "done"
        if dialogue and os.getenv("MYMEDIA_EXPECT_DIALOGUE_MATCH") == "1":
            assert read(14)["analysis"] is None
            change(14, "policy", opening="auto", ending="auto")
            for kind in ("op", "ed"):
                assert mark(14, kind)["action"] == "manual"
                # Unlocking and trimming in an older client after the peer
                # disappeared must still preserve the dialogue guard.
                saved = mark(14, kind)
                change(14, "unlock", kind=kind)
                change(14, "set", kind=kind, start=saved["start"] + .1,
                       end=saved["end"], locked=False)
                assert mark(14, kind)["action"] == "manual"
        assert mark(3)["locked"] and mark(3)["start"] == 3 and mark(3)["end"] == 20
        print("Replaced file used new chapter marks and retained work-level preferences")
        assert change(-2, "analyze", season=True)["applied"] == 3
        for _ in range(300):
            story = read(-2)
            if story["analysis"]["status"] == "done":
                break
            time.sleep(.1)
        assert mark(-2, "recap")["action"] == "manual", story
        assert mark(-2, "preview")["action"] == "manual", story
        assert abs(mark(-2, "recap")["end"] - 8) <= .5
        assert abs(mark(-2, "preview")["start"] - 312) <= .5
        print("Segments OK")
