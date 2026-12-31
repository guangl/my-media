"""Disposable media, loopback translation fixture and real FFmpeg.

Default CI checks the CLI contracts with isolated Python executables. Set
MYMEDIA_TEST_SPEECH + MYMEDIA_TEST_MODEL and/or MYMEDIA_TEST_OCR_IMAGE to
exercise installed whisper-cli and Tesseract against known test inputs.
"""
import json
import os
import shutil
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
import translation_rpc

from coverage_suites import run_mac_probe
from harness import collect_coverage, server, url, wait_for

chinese = "1\n00:00:01,000 --> 00:00:02,000\n你好\n"
foreign = chinese.replace("你好", "Hello")
requests = []


def install_tool(directory, name, program):
    path = directory / name
    path.write_text("#!/usr/bin/env python3\n" + program, encoding="utf-8")
    path.chmod(0o700)


# The process boundary matters: the Rust worker invokes these with the same
# arguments and disposable WAV/PNG files it gives the real executables.
whisper_fixture = r"""
import os
import sys
import time
import wave
from pathlib import Path

args = sys.argv[1:]
reset = args[:2] == ["-mc", "0"]
if reset:
    args = args[2:]
model = Path(os.environ["MYMEDIA_WHISPER_MODEL"])
assert model.read_bytes() == b"fixture-model"
assert args[:3] == ["-m", str(model), "-t"] and args[3] in {"2", "3", "4"}
assert args[4:9] == ["-l", "auto", "-pp", "-osrt", "-of"]
assert len(args) == 12 and args[10] == "-f"
output, audio = Path(args[9]), Path(args[11])
print("whisper_print_progress_callback: progress =  25%", file=sys.stderr)
assert output == audio.parent / "transcript"
assert audio.name == "audio.wav" and audio.parents[2] == Path(os.environ["MYMEDIA_DATA_DIR"]).resolve() / "transcription"
with wave.open(str(audio), "rb") as wav:
    assert (wav.getframerate(), wav.getnchannels(), wav.getsampwidth()) == (16000, 1, 2)
    seconds = round(wav.getnframes() / 16000)
    if seconds in (305, 25):
        calls = model.with_name("segments")
        with calls.open("a") as log:
            print(seconds, file=log)
        if seconds == 305:
            cues = "1\n00:00:01,000 --> 00:00:03,000\nStart\n\n2\n00:04:59,000 --> 00:05:01,000\nCrossing\n"
        else:
            if calls.read_text().splitlines().count("25") == 1:
                # The harness kills the worker here. Never complete this invocation.
                parent = os.getppid()
                for _ in range(100):
                    if os.getppid() != parent:
                        break
                    time.sleep(.1)
                sys.exit(1)
            cues = "1\n00:00:04,000 --> 00:00:06,000\nCrossing\n\n2\n00:00:17,000 --> 00:00:18,000\nEnd\n"
        output.with_suffix(".srt").write_text(cues)
        sys.exit(0)
    assert seconds == 14
    assert any(wav.readframes(16000))
# Only the retry without previous text may reach the translation fixture.
if not reset:
    output.with_suffix(".srt").write_text("".join(
        f"{i+1}\n00:00:{2*i:02},000 --> 00:00:{2*i+2:02},000\nLooping speech\n\n"
        for i in range(7)
    ))
    model.with_name("loop").touch()
    sys.exit(0)
assert model.with_name("loop").exists()
output.with_suffix(".srt").write_text(
    "1\n00:00:01,250 --> 00:00:02,500\nFixture audio\n\n"
    "2\n00:00:04,000 --> 00:00:05,000\nSecond line\n"
)
"""

ocr_fixture = r"""
import json
import os
import struct
import sys
from pathlib import Path
from urllib.request import urlopen

assert sys.argv[2:] == ["stdout", "-l", "chi_sim+chi_tra", "--psm", "6"]
assert os.environ["OMP_THREAD_LIMIT"] == "1"
image = Path(sys.argv[1])
assert image.name == "frame.png" and image.parent.parent == Path(os.environ["MYMEDIA_DATA_DIR"])
data = image.read_bytes()
assert data.startswith(b"\x89PNG\r\n\x1a\n") and data[12:16] == b"IHDR" and b"IDAT" in data
width, height, depth, color = struct.unpack(">IIBB", data[16:26])
assert 0 < width <= 1280 and 0 < height <= 400 and width > height * 3
assert (depth, color) == (8, 0)
calls = Path(__file__).with_name("frames")
with calls.open("a") as log:
    log.write(str(image) + "\n")
index = len(calls.read_text().splitlines())
if index == 1:
    with urlopen(calls.with_name("dashboard").read_text(), timeout=5) as response:
        rows = json.load(response)["recent"]
    current, = [row for row in rows if row.get("phase") == "frame_review"]
    assert current["progress"] == 1 and current["total"] == 6, current
    assert "review_duration" not in current
# The initial 128x80 fixture must include three wider, raised-caption samples.
if 4 <= index <= 6:
    assert height * 7 > width, (index, width, height)
if Path(__file__).with_name("dialogue").exists():
    print(["你今天怎么来了", "我們明天再見吧", "这到底是怎么回事"][index % 3])
else:
    print("字幕示例" if index in (2, 4) else "AB 中文")
"""


class Fixture(BaseHTTPRequestHandler):
    def reply(self, body):
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        requests.append(self.path)
        if self.path == "/mirror/Mirror.mp4.zh.srt":
            self.reply(chinese.encode())
        elif self.path == "/mirror/Arrival.mp4.ja.srt":
            self.reply(foreign.replace("Hello", "おはよう").encode())
        elif self.path == "/mirror/EnglishOnly.mp4.ja.srt":
            self.send_error(503)
        elif self.path == "/mirror/EnglishOnly.mp4.en.srt":
            self.reply(foreign.replace("Hello", "Good day").encode())
        else:
            self.send_error(404)

    def do_POST(self):
        assert self.path == translation_rpc.TRANSLATE
        assert self.headers.get("Authorization") == "Bearer example-only"
        body = translation_rpc.request(self)
        assert body["target_language"] == "zh" and len(body["texts"]) <= 12
        requests.append(body["texts"])
        if body["texts"] == ["fail"]:
            self.send_error(503)
            return
        translation_rpc.reply(self, ["翻译样例"] * len(body["texts"]))


with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as fixture:
    if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.library')"
    ).fetchone()[0]:
        raise RuntimeError("Expected an empty disposable database")
    threading.Thread(target=fixture.serve_forever, daemon=True).start()
    root = Path(tmp).resolve()
    area = root / "media" / "film"
    area.mkdir(parents=True)
    inbox = root / "inbox"
    inbox.mkdir()
    clip = area / "Local.mp4"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=128x80:d=14",
                    "-f", "lavfi", "-i", "sine=duration=14", "-c:v", "libx264", "-c:a", "aac", str(clip)], check=True)
    for title in ["Mirror", "Foreign", "Hard", "Unknown", "Failure", "Collision", "Bilingual"]:
        shutil.copyfile(clip, area / (title + ".mp4"))
    (inbox / "Local.mp4.zh.srt").write_text(chinese)
    (area / "Foreign.[eng].srt").write_text(foreign)
    (area / "Bilingual.eng.繁體中文.srt").write_text(chinese)
    (area / "Failure.en.srt").write_text(foreign.replace("Hello", "fail"))
    (area / "English.srt").write_text(foreign)
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(clip), "-i", str(area / "English.srt"),
                    "-map", "0", "-map", "1", "-c", "copy", "-metadata:s:s:0", "language=eng",
                    str(area / "Embedded.mkv")], check=True)
    tools = root / "test-tools"
    tools.mkdir()
    image = os.getenv("MYMEDIA_TEST_OCR_IMAGE")
    if image:
        (area / "Unknown.mp4").unlink()
        subprocess.run(["ffmpeg", "-v", "error", "-loop", "1", "-i", image, "-i", str(clip), "-t", "14",
                        "-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "copy",
                        str(area / "Unknown.mp4")], check=True)
    else:
        install_tool(tools, "tesseract", ocr_fixture)
    speech = os.getenv("MYMEDIA_TEST_SPEECH")
    if speech:
        model = os.environ["MYMEDIA_TEST_MODEL"]
        subprocess.run(["ffmpeg", "-v", "error", "-i", str(clip), "-i", speech,
                        "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac",
                        str(area / "Speech.mp4")], check=True)
    else:
        shutil.copyfile(clip, area / "Speech.mp4")
        model = str(tools / "fixture-model")
        Path(model).write_bytes(b"fixture-model")
        install_tool(tools, "whisper-cli", whisper_fixture)
    base = f"http://127.0.0.1:{fixture.server_port}"
    env = dict(MYMEDIA_SUBTITLE_INBOX=str(inbox), MYMEDIA_SUBTITLE_MIRROR=base + "/mirror",
               MYMEDIA_TRANSLATION_URL=base, MYMEDIA_TRANSLATION_TOKEN="example-only",
               MYMEDIA_WHISPER_MODEL=model, PATH=str(tools) + os.pathsep + os.environ["PATH"])
    with server(root, 1, **env) as api:
        api("Configure", dict(apply=True, serverName="字幕", cacheGib=1))
        lib = api("CreateLibrary", dict(name="影片", kind="movie", roots=[str(area)],
                                        provider="local", language="zh-CN"))["id"]
        wait_for(api, "completed")
        for _ in range(200):
            if not db.execute("SELECT EXISTS(SELECT FROM mymedia.catalog WHERE refresh_at IS NOT NULL)").fetchone()[0]:
                break
            time.sleep(.1)

        def items():
            return {Path(i["path"]).stem: i for i in api("Catalog", dict(libraryId=lib))["items"]}

        def manage(data=None, status=200, query=""):
            request = Request(api.base + "/manage/subtitles/" + lib + query, None if data is None else json.dumps(data).encode(),
                              {"Content-Type": "application/json"})
            try:
                result = json.load(urlopen(request, timeout=5))
                assert status == 200, result
                return result
            except HTTPError as e:
                assert e.code == status, (e.code, e.read())

        def queue(name, status=200):
            item = items()[name]
            return manage(dict(all=False, items=[dict(id=item["id"], revision=item["revision"])]), status)

        assert items()["Bilingual"]["chineseSubtitles"] == "track"
        queue("Bilingual", 400)
        queue("Unknown", 400)
        for name, item in items().items():
            if name not in ("Unknown", "Bilingual"):
                api("ChangeItems", dict(libraryId=lib, ids=[item["id"]], revisions=[item["revision"]],
                                        action="captionHard" if name == "Hard" else "captionMissing"))
        queue("Hard", 400)
        count = 7
        assert manage(dict(all=True, items=[]))["queued"] == count
    def managed(name):
        file_id = db.execute("SELECT id FROM mymedia.media_file WHERE path=%s",
                             (str(area / (name + (".mkv" if name == "Embedded" else ".mp4"))),)).fetchone()[0]
        return root / "1/shared/subtitles/active" / str(file_id) / "mymedia.zh.srt"

    managed("Collision").parent.mkdir(parents=True)
    managed("Collision").write_text("preserve")
    managed("Foreign").parent.mkdir(parents=True)
    (area / "Foreign.[eng].srt").rename(managed("Foreign").with_name("en.srt"))
    db.execute("UPDATE mymedia.subtitle_job SET status='running',lease=gen_random_uuid(),updated=now()-interval '2 minutes'")
    # A restart must recover every expired lease even when new work is disabled.
    slots = db.execute("SELECT slots FROM mymedia.work_limit WHERE kind='subtitle'").fetchone()[0]
    db.execute("UPDATE mymedia.work_limit SET slots=0 WHERE kind='subtitle'")
    active, lease = db.execute("""UPDATE mymedia.subtitle_job SET updated=now()
        WHERE item_id=(SELECT min(item_id::text)::uuid FROM mymedia.subtitle_job)
        RETURNING item_id,lease""").fetchone()
    with server(root, 1, **env) as api:
        for _ in range(60):
            if db.execute("SELECT count(*) FROM mymedia.subtitle_job WHERE status='queued'").fetchone()[0] == count - 1:
                break
            time.sleep(.2)
        assert db.execute("""SELECT count(*) FROM mymedia.subtitle_job WHERE status='queued'
            AND lease IS NULL AND started IS NULL AND stage='' AND failures=0""").fetchone() == (count - 1,)
        assert db.execute("SELECT item_id,lease FROM mymedia.subtitle_job WHERE status='running'").fetchall() == [(active, lease)]
        dashboard = json.load(urlopen(api.base + "/manage/background?kind=subtitle"))
        assert sum(j["status"] == "running" for j in dashboard["recent"]) == 1
        assert sum(j["status"] == "queued" for j in manage()["jobs"]) == count - 1
        db.execute("UPDATE mymedia.subtitle_job SET updated=now()-interval '2 minutes' WHERE item_id=%s", (active,))
        db.execute("UPDATE mymedia.work_limit SET slots=%s WHERE kind='subtitle'", (slots,))
        def settle():
            for _ in range(500):
                jobs = {Path(i["path"]).stem: i for i in manage()["jobs"]}
                if len(jobs) == count and all(j["status"] in ("failed", "done") for j in jobs.values()):
                    return jobs
                time.sleep(.2)
            raise AssertionError(jobs)

        jobs = settle()
        assert manage(query="?item=" + jobs["Collision"]["id"])["jobs"] == [jobs["Collision"]]
        manage(query="?item=invalid", status=400)
        print({k: j["detail"] for k, j in jobs.items()})
        assert set(k for k, j in jobs.items() if j["status"] == "failed") == {"Collision", "Failure"}
        assert db.execute("SELECT count(*) FROM mymedia.notice WHERE category='字幕处理失败' AND reason LIKE '%%Failure%%' AND reason NOT LIKE '%%任务执行失败%%'").fetchone()[0] > 0
        assert managed("Collision").read_text() == "preserve"
        assert managed("Foreign").with_name("en.srt").read_text() == foreign
        assert "字幕翻译" in jobs["Foreign"]["detail"]
        assert not managed("Bilingual").exists()
        assert "/mirror/Local.mp4.zh.srt" not in requests
        assert not managed("Failure").exists()
        assert items()["Local"]["chineseSubtitles"] == "track"
        assert items()["Hard"]["chineseSubtitles"] == "hard"
        assert items()["Unknown"]["chineseSubtitles"] == "unknown"
        assert "翻译样例" in managed("Embedded").read_text()
        if speech:
            print("Local Whisper:", [r for r in requests if isinstance(r, list) and r not in (["Hello"], ["fail"])])
        else:
            print("Whisper CLI fixture verified WAV and translated cues")
            assert (tools / "loop").exists()
            assert not any("Looping speech" in r for r in requests)
            assert ["Fixture audio", "Second line"] in requests
            output = managed("Speech").read_text()
            assert output.count("翻译样例") == 2 and "00:00:01,250 --> 00:00:02,500" in output
        assert "转写翻译" in jobs["Speech"]["detail"]
        if os.getenv("MYMEDIA_TEST_MAC") == "1":
            run_mac_probe(
                ["swift", "test", "--disable-automatic-resolution", "--filter",
                 "playOriginalCaptionsAfterTranslationFailure"],
                cwd=Path(__file__).resolve().parents[1] / "apple",
                env=dict(os.environ, MYMEDIA_PLAYBACK_URL=api.base,
                         MYMEDIA_FAILED_TRANSLATION=items()["Failure"]["id"]),
                check=True,
            )
        (inbox / "Failure.mp4.zh.srt").write_text(chinese)
        if os.environ.get("MYMEDIA_TEST_BROWSER"):
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 1440, "height": 1024})
                save = collect_coverage(page, "subtitles")
                page.goto(api.base + "/catalog")
                assert not page.get_by_role("button", name="字幕补全", exact=True).count()
                if save:
                    page.goto(api.base + "/tests/component-test.html?subtitles&library=" + lib)
                    page.get_by_text("翻译服务请求失败", exact=False).first.wait_for()
                    if shot := os.getenv("MYMEDIA_SUBTITLE_SCREENSHOT"):
                        page.get_by_role("button", name="补全整库缺失字幕").hover()
                        page.screenshot(path=shot, animations="disabled")
                    failed = page.locator(f'[data-subtitle-item="{jobs["Failure"]["id"]}"]')
                    failed.get_by_role("button", name="重试").click()
                    page.get_by_text("已加入 1 个任务", exact=False).wait_for()
                    save()
                else:
                    assert queue("Failure")["queued"] == 1
                browser.close()
        else:
            assert queue("Failure")["queued"] == 1
        assert settle()["Failure"]["status"] == "done"
        assert items()["Failure"]["chineseSubtitles"] == "track"
        if not image:
            (tools / "dashboard").write_text(api.base + "/manage/background?kind=subtitle")
        assert manage(dict(all=True, items=[], review=True))["queued"] == 1
        count += 1
        review = settle()["Unknown"]
        print("Local Tesseract" if image else "Tesseract CLI fixture", review["detail"])
        assert review["review"] and "疑似汉字" in review["detail"]
        assert items()["Unknown"]["chineseSubtitles"] == "unknown"
        if not image:
            frames = (tools / "frames").read_text().splitlines()
            assert len(frames) == 6 and all(not Path(f).exists() for f in frames)
            assert review["detail"].endswith("4.0 秒、8.0 秒")
            assert manage(dict(all=True, items=[], review=True))["queued"] == 1
            assert "未检出中文硬字幕" in settle()["Unknown"]["detail"]
        assert not list((root / "1").rglob("audio.wav"))
        # Simulate a crash after the atomic write but before reporting success.
        src = managed("Local")
        assert not list(area.glob("*.mymedia.zh.srt"))
        before = src.stat().st_ino
        db.execute("UPDATE mymedia.subtitle_job SET status='running',lease=gen_random_uuid(),updated=now()-interval '2 minutes' WHERE item_id=%s", (items()["Local"]["id"],))
        assert settle()["Local"]["detail"] == "恢复已写入的字幕"
        assert before == src.stat().st_ino
    if not image:
        # Simulate a legacy review, without requesting another scan of this file.
        db.execute("UPDATE mymedia.subtitle_job SET review_version=0 WHERE review")
        (tools / "dialogue").touch()
    with server(root, 1, MYMEDIA_AUTO_CAPTION_REVIEW="1", **env) as api:
        if not image:
            for _ in range(150):
                if items()["Unknown"]["chineseSubtitles"] == "hard":
                    break
                time.sleep(.2)
            assert settle()["Unknown"]["automatic"]
            assert items()["Hard"]["chineseSubtitles"] == "hard"

        shutil.copyfile(clip, area / "Auto.mp4")
        shutil.copyfile(clip, area / "WithChinese.mp4")
        (area/"WithChinese.zh.srt").write_text(chinese)
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=lib))["id"])
        assert items()["Local"]["chineseSubtitles"] == "track"
        count += 1
        automatic = settle()
        assert automatic["Auto"]["review"] and "WithChinese" not in automatic
        assert items()["Auto"]["chineseSubtitles"] == ("unknown" if image else "hard")
        if not image:
            assert automatic["Auto"]["automatic"] and "抽样 3 帧" in automatic["Auto"]["detail"]
            assert db.execute("SELECT count(*) FROM mymedia.subtitle_job WHERE review AND review_version=2").fetchone() == (2,)
            assert not managed("Auto").exists()
            if os.environ.get("MYMEDIA_TEST_BROWSER"):
                with sync_playwright() as pw:
                    browser = pw.chromium.launch(channel="chrome", headless=True)
                    page = browser.new_page(viewport={"width": 390, "height": 844})
                    page.set_default_timeout(8000)
                    page.goto(api.base + "/catalog?library=" + lib)
                    page.locator('[data-item-id="' + items()["Auto"]["id"] + '"] .itemName').click()
                    panel = page.get_by_role("dialog")
                    panel.get_by_text("自动识别到中文硬字幕", exact=False).wait_for()
                    assert panel.locator(".captionEvidence span").all_text_contents() == ["00:02", "00:04", "00:06"]
                    if shot := os.getenv("MYMEDIA_REVIEW_SCREENSHOT"):
                        page.screenshot(path=shot, animations="disabled")
                    browser.close()
            # Both corrections must survive a restart. Force a legacy job on
            # the manually marked item so the precedence guard is exercised.
            for name, action in [("Auto", "captionMissing"), ("Unknown", "captionReset")]:
                item = items()[name]
                api("ChangeItems", dict(libraryId=lib, ids=[item["id"]], revisions=[item["revision"]], action=action))
            db.execute("UPDATE mymedia.subtitle_job SET review_version=0 WHERE item_id=%s", (items()["Auto"]["id"],))
            recorded = db.execute("SELECT item_id,updated FROM mymedia.subtitle_job WHERE review ORDER BY item_id").fetchall()
    if not image:
        with server(root, 1, MYMEDIA_AUTO_CAPTION_REVIEW="1", **env) as api:
            time.sleep(4)
            assert items()["Auto"]["chineseSubtitles"] == "missing"
            assert items()["Unknown"]["chineseSubtitles"] == "unknown"
            assert db.execute("SELECT item_id,updated FROM mymedia.subtitle_job WHERE review ORDER BY item_id").fetchall() == recorded
    # A Chinese sidecar arrived while a review was waiting for a scan.
    # The file version still matches, but there is no work left for OCR.
    with server(root, 1, **env) as api:
        item_id = items()["WithChinese"]["id"]
        db.execute("""INSERT INTO mymedia.subtitle_job(item_id,version,status,review)
            SELECT id,fingerprint,'queued',true FROM mymedia.catalog WHERE id=%s""", (item_id,))
        for _ in range(100):
            row = db.execute("""SELECT status,lease,failures,attempt FROM mymedia.subtitle_job
                WHERE item_id=%s""", (item_id,)).fetchone()
            if row[0] == "cancelled":
                break
            time.sleep(.2)
        assert row == ("cancelled", None, 0, 1), row
        assert items()["WithChinese"]["chineseSubtitles"] == "track"
    # Change only the managed directory, without touching the media root or
    # explicitly requesting a scan. Include a populated directory move.
    with server(root, 1, **env) as api:
        time.sleep(3)
        def wait_track(expected):
            for _ in range(100):
                if (items()["Local"]["chineseSubtitles"] == "track") == expected:
                    return
                time.sleep(.2)
            raise AssertionError(items()["Local"])

        wait_track(True)
        saved = root / "saved-captions"
        src.parent.rename(saved)
        wait_track(False)
        saved.rename(src.parent)
        wait_track(True)
        src.unlink()
        wait_track(False)
        src.with_name("zh-Hans.srt").write_text(chinese)
        wait_track(True)
    if not image:
        # A watched arrival should need neither a manual missing decision nor a queue request.
        (tools / "dialogue").unlink()
        with server(root, 1, MYMEDIA_AUTO_CAPTION_REVIEW="1", MYMEDIA_AUTO_IMPORT="1",
                    MYMEDIA_AUTO_ORGANIZE="0", **env) as api:
            time.sleep(3)
            for name in ["Arrival", "EnglishOnly", "Archived"]:
                shutil.copyfile(clip, area / (name + ".mp4"))
            original = area / "Archived.ja.srt"
            original.write_text(foreign.replace("Hello", "こんにちは"))
            os.utime(original, (time.time() - 120,) * 2)
            for _ in range(450):
                jobs = {Path(i["path"]).stem: i for i in manage()["jobs"]}
                if all(jobs.get(n, {}).get("status") == "done" and not jobs[n]["review"]
                       for n in ("Arrival", "EnglishOnly", "Archived")):
                    break
                time.sleep(.2)
            else:
                raise AssertionError(jobs)
            for name in ["Arrival", "EnglishOnly", "Archived"]:
                assert "翻译样例" in managed(name).read_text()
                assert items()[name]["chineseSubtitles"] == "track"
            assert ["おはよう"] in requests and ["Good day"] in requests and ["こんにちは"] in requests
            assert "/mirror/Arrival.mp4.en.srt" not in requests
            assert "/mirror/Archived.mp4.ja.srt" not in requests
            assert not original.exists()
            assert not managed("Hard").exists()
    if not speech:
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=s=128x80:r=1:d=320",
                        "-f", "lavfi", "-i", "sine=duration=320", "-c:v", "libx264", "-c:a", "aac",
                        str(area / "Resume.mp4")], check=True)
        calls = tools / "segments"
        with server(root, 1, **env) as api:
            wait_for(api, "completed", api("ManageTask", dict(action="scan", id=lib))["id"])
            item = items()["Resume"]
            api("ChangeItems", dict(libraryId=lib, ids=[item["id"]], revisions=[item["revision"]],
                                    action="captionMissing"))
            assert queue("Resume")["queued"] == 1
            for _ in range(300):
                if calls.exists() and calls.read_text().splitlines() == ["305", "25"]:
                    break
                time.sleep(.1)
            else:
                raise AssertionError(manage()["jobs"])
            api.kill()
        assert not managed("Resume").exists()
        assert len(list((root / "1/transcription").glob("*/*.part"))) == 1
        db.execute("UPDATE mymedia.subtitle_job SET updated=now()-interval '2 minutes' WHERE item_id=%s",
                   (item["id"],))
        with server(root, 1, **env) as api:
            for _ in range(300):
                if db.execute("SELECT status FROM mymedia.subtitle_job WHERE item_id=%s",
                              (item["id"],)).fetchone() == ("done",):
                    break
                time.sleep(.1)
            else:
                raise AssertionError(manage()["jobs"])
            assert calls.read_text().splitlines() == ["305", "25", "25"]
            assert ["Start", "Crossing", "End"] in requests
            output = managed("Resume").read_text()
            assert "00:04:59,000 --> 00:05:01,000" in output and "00:05:12,000" in output
            assert not list((root / "1/transcription").glob("*/*.part"))
            print("Whisper resumed after process kill, first segment reused")
    fixture.shutdown()
    print("Subtitle jobs OK")
