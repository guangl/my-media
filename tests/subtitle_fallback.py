"""Exercise same-name subtitle fallback and recovery against isolated local providers."""

import json
import os
import shutil
import socket
import struct
import subprocess
import tempfile
import time
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Event, Thread
from urllib.request import urlopen

import psycopg
import translation_rpc
from harness import server, url, wait_for, wait_for_idle_library
from local_server import translation_binary
from protobuf_wire import fields, integer, message, text
from subscription_timing import (
    CHINESE,
    ENGLISH,
    SIMPLIFIED,
    check_playback,
    deliver,
    jobs,
    movie,
    subtitles,
)

ALTERNATE = "We will take a different train and meet you at the old station."
ALIGNED = subtitles(ALTERNATE, (2200,) * 3)
WRONG_CUT = subtitles(ENGLISH, (0, 0, 1700))
JAPANESE = "明日の朝に駅で会いましょう。"
KOREAN = "고속열차는 내일 아침에 출발합니다."
PRIVATE_LINE = "この台詞は最初の翻訳サービスだけに送ります。"
INVALID = subtitles(SIMPLIFIED, (0, 0, 40000))


def check_automatic_choice(api, db, row, directory):
    # A script-specific sibling usually outranks a generic Chinese track.
    # Only this exact, rejected version should lose that preference.
    original = Path(row["path"]).with_suffix(".zh-Hans.srt")
    copy = directory / "mymedia.zh.srt"
    corrected = subtitles(SIMPLIFIED, (2200,) * 3)
    assert original.read_bytes() == INVALID and copy.read_bytes() == corrected
    assert row["timing_source"] is None and len(row["generated"]["rejectedSources"]) == 1
    check_playback(api, row, copy.name, corrected)
    sibling = original.with_name(original.name.replace(".zh-Hans.srt", ".zh.srt"))
    replacement = subtitles("我把这几行对白重新对齐了。", (2200,) * 3)
    with sibling.open("xb") as stream:
        stream.write(replacement)
    try:
        check_playback(api, row, sibling.name, replacement)
    finally:
        sibling.unlink()

    def check_no_default():
        stream = api("Playback", {"itemId": str(row["id"]), "player": "mpv", "mode": "direct"})
        try:
            assert stream["subtitle"] == "no"
            for file in (original, copy):
                index = stream["sidecars"].index(file.name)
                endpoint = api.base + stream["url"].rsplit("/", 1)[0] + f"/sidecar-{index}"
                with urlopen(endpoint, timeout=5) as response:
                    assert response.read() == file.read_bytes()
        finally:
            api("WatchState", {"action": "close", "session": stream["session"]})

    db.execute("UPDATE mymedia.settings SET subtitle_mode='off'")
    check_no_default()
    db.execute("UPDATE mymedia.settings SET subtitle_mode='zh'")
    copy.write_bytes(ALIGNED)
    check_no_default()
    copy.write_bytes(corrected)
    manual = subtitles("這是我自行校正過的字幕，請以這一份為準。", (2200,) * 3)
    original.write_bytes(manual)
    check_playback(api, row, original.name, manual)
    copy.write_bytes(ALIGNED)
    check_playback(api, row, original.name, manual)
    assert copy.read_bytes() == ALIGNED


def completed(db, expected):
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        rows = jobs(db)
        if set(rows) == set(expected) and all(
            row["status"] == expected[name] and (row["status"] != "queued" or row["retry_at"] is not None)
            for name, row in rows.items()
        ):
            return rows
        time.sleep(0.2)
    raise AssertionError({name: (row["status"], row["detail"]) for name, row in rows.items()})


def exercise(api, db, root, template, inbox, requested, batches, restored):
    api("Configure", {"apply": True, "serverName": "字幕故障后备", "cacheGib": 1})
    area = root / "media" / "ordinary"
    private = root / "media" / ".private-video"
    chinese = root / "media" / "chinese"
    for folder in (area, private, chinese):
        folder.mkdir()
        (folder / ".media-subscriptions-root").touch()
        lib = api(
            "CreateLibrary",
            {
                "name": folder.name,
                "kind": "movie",
                "language": "zh-CN" if folder == chinese else "en-GB",
                "roots": [str(folder)],
                "provider": "local",
            },
        )["id"]
        wait_for(api, "completed")
        wait_for_idle_library(db, lib)
    db.execute("UPDATE mymedia.work_limit SET retries=0, delay=600 WHERE kind='subtitle'")

    # No inbound file, a malformed inbox, the wrong language and a video
    # with a supplied SRT from a different cut all share one mirror.
    for name, content in [
        ("Broken", b"not SRT"),
        ("Language", subtitles(CHINESE)),
        ("Replace", b"\xef\xbb\xbf" + WRONG_CUT.replace(b"\n", b"\r\n")),
    ]:
        (inbox / f"{name}.mkv.en.srt").write_bytes(content)
    for title in ["Broken", "Language", "Service", "Mirror", "Relabel"]:
        shutil.copyfile(template, area / f"{title}.mkv")
    deliver(template, area, "Replace", WRONG_CUT)
    deliver(template, area, "Delayed", WRONG_CUT)
    deliver(template, area, "Edited", WRONG_CUT)
    deliver(template, chinese, "Alternate", INVALID, suffix=".zh-Hans.srt")
    # 13 lines exercise a completed batch followed by a transient refusal.
    foreign = subtitles(JAPANESE, (2200,) * 3) + (
        f"13\n00:02:51,000 --> 00:02:52,000\n{JAPANESE}\n\n".encode()
    )
    deliver(template, area, "Translate", foreign, suffix=".ja.srt")
    shutil.copyfile(template, private / "PrivateSentinel.mkv")
    (inbox / "PrivateSpeech.mkv.ja.srt").write_bytes(subtitles(PRIVATE_LINE))
    shutil.copyfile(template, private / "PrivateSpeech.mkv")
    expected = {
        "Broken": "done",
        "Language": "done",
        "Service": "done",
        "Mirror": "done",
        "Relabel": "done",
        "Replace": "done",
        "Edited": "failed",
        "Alternate": "done",
        "Delayed": "queued",
        "Translate": "queued",
        "PrivateSentinel": "queued",
        "PrivateSpeech": "queued",
    }
    first = completed(db, expected)
    storage = root / "1/shared/subtitles"

    def path(name, directory):
        return storage / directory / str(first[name]["file_id"])

    def output(name):
        return path(name, "active") / "mymedia.en.srt"

    assert requested.count("/Broken.mkv.en.srt") == 1
    assert "/Broken.mkv.en-GB.srt" not in requested
    assert "/Language.mkv.en.srt" in requested and "/Language.mkv.en-GB.srt" in requested
    assert "/Service.mkv.en-GB.srt" in requested
    assert [url for url in requested if "Mirror.mkv" in url] == [
        "/Mirror.mkv.en.srt",
        "/Mirror.mkv.en-GB.srt",
        "/limited/Mirror.mkv.en.srt",
        "/backup/Mirror.mkv.en.srt",
    ]
    assert requested.index("/Relabel.mkv.en.srt") < requested.index("/backup/Relabel.mkv.ko.srt")
    assert "已复核译文" in first["Relabel"]["detail"]
    assert not any("Broken.mkv" in url and url.startswith(("/limited/", "/backup/")) for url in requested)
    assert "/Replace.mkv.en.srt" in requested and "/Replace.mkv.en-GB.srt" in requested
    assert "验收替代字幕" in first["Replace"]["detail"]
    assert "原件" in first["Edited"]["detail"]
    assert first["Edited"]["retry_at"] is None and not output("Edited").exists()
    [edited] = path("Edited", "active").glob("import-*.srt")
    assert edited.read_bytes() == ALIGNED
    for name in ("Broken", "Language", "Service", "Replace", "Mirror", "Relabel"):
        assert output(name).read_bytes() == ALIGNED
        assert first[name]["attempt"] == 1 and first[name]["retry_at"] is None
    for name in ("Replace", "Delayed", "Edited"):
        assert (path(name, "original") / f"{name} (2025).en.srt").read_bytes() == WRONG_CUT
    assert first["Replace"]["generated"]["timingSource"] == first["Replace"]["timing_source"]
    check_playback(api, first["Replace"], output("Replace").name, ALIGNED)
    for name in ("Delayed", "Translate", "PrivateSentinel", "PrivateSpeech"):
        row = first[name]
        assert row["auto_fill"] and row["attempt"] == 1 and row["retry_at"] > row["updated"]
        assert row["digest"] is None and row["generated"] is None and not output(name).exists()
    assert "时间轴" in first["Delayed"]["detail"]
    assert "翻译" in first["Translate"]["detail"]
    assert "本地转写" in first["PrivateSentinel"]["detail"]
    assert "翻译" in first["PrivateSpeech"]["detail"]
    assert requested.count("private-primary") == 3
    assert requested.count("public-standby") == 3
    assert "private-standby" in requested
    archived = path("Translate", "original") / "Translate (2025).ja.srt"
    assert archived.read_bytes() == foreign
    assert batches == [12, 1, 1, 1]
    assert any("PrivateSentinel" in request for request in requested)

    # Move only the due date, leaving job ownership, attempts and evidence untouched.
    restored.set()
    (inbox / "PrivateSentinel.mkv.en.srt").write_bytes(ALIGNED)
    (inbox / "PrivateSpeech.mkv.en.srt").write_bytes(ALIGNED)
    waiting = [row["id"] for row in first.values() if row["status"] == "queued"]
    assert (
        db.execute(
            """UPDATE mymedia.subtitle_job SET retry_at=now()-interval '1 second'
                        WHERE status='queued' AND item_id=ANY(%s)""",
            (waiting,),
        ).rowcount
        == 4
    )
    second = completed(db, {**dict.fromkeys(expected, "done"), "Edited": "failed"})
    assert requested.count("/Delayed.mkv.en.srt") == 2
    assert batches == [12, 1, 1, 1, 1]
    for name, row in second.items():
        assert row["retry_at"] is None
        if row["id"] not in waiting:
            assert row == first[name]
            continue
        assert row["attempt"] == 2 and row["current_version"] and row["covered"]
        assert row["timing_source"] == first[name]["timing_source"]
        expected_bytes = ALIGNED
        if name == "Translate":
            expected_bytes += f"13\n00:02:51,000 --> 00:02:52,000\n{ALTERNATE}\n\n".encode()
        assert output(name).read_bytes() == expected_bytes
    assert (path("Delayed", "original") / "Delayed (2025).en.srt").read_bytes() == WRONG_CUT
    assert edited.read_bytes() == ALIGNED
    assert archived.read_bytes() == foreign
    assert any("PrivateSentinel" in request for request in requested)
    assert "private-standby" in requested
    assert (inbox / "Broken.mkv.en.srt").read_bytes() == b"not SRT"
    assert "/Alternate.mkv.zh.srt" in requested
    check_automatic_choice(api, db, second["Alternate"], path("Alternate", "active"))


def check_export(db, root, template, title, language, expected, **services):
    area = root / "media" / title
    area.mkdir()
    (area / ".media-subscriptions-root").touch()
    export = root / f"export-{title}"
    export.mkdir()
    with server(
        root, 1, PATH=f"{root}{os.pathsep}{os.environ['PATH']}",
        MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_ORGANIZE="1", MYMEDIA_AUTO_CAPTION_REVIEW="1",
        MYMEDIA_SUBTITLE_INBOX="", MYMEDIA_SUBTITLE_MIRROR="", MYMEDIA_OPENSUBTITLES_API_KEY="",
        MYMEDIA_SUBTITLES_EXPORT="1", MYMEDIA_SUBTITLES_TRANSLATE="1",
        MYMEDIA_SUBTITLES_OUTPUT_DIR=str(export), MYMEDIA_VALKEY_URL="", **services,
    ) as api:
        lib = api("CreateLibrary", dict(name=title, kind="movie", provider="local",
                                        language=language, roots=[str(area)]))["id"]
        wait_for(api, "completed")
        wait_for_idle_library(db, lib)
        shutil.copyfile(template, area / f"{title}.mkv")
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            row = jobs(db).get(title)
            if row and row["status"] in ("done", "failed"):
                break
            time.sleep(.2)
        assert row and row["status"] == "done" and row["covered"], row
        [copy] = export.glob("*.srt")
        assert copy.read_bytes() == expected
        check_playback(api, row, f"mymedia.{language.split('-')[0]}.srt", expected)


def check_remote_lookup(db, root, template):
    """The host verifies a remote track before translating and exporting the selected result."""
    calls = []

    class Remote(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            assert self.headers["Content-Type"] == "application/proto"
            assert self.headers["Connect-Protocol-Version"] == "1"
            if self.path == translation_rpc.TRANSLATE:
                assert self.headers.get("Authorization") == "Bearer host-only"
                request = translation_rpc.request(self)
                assert request["target_language"] == "en-GB" and request["subtitle"]
                assert request["texts"] == [JAPANESE] * 12
                calls.append("translate")
                translation_rpc.reply(self, [ALTERNATE] * 12)
                return
            assert not self.headers.get("Authorization")
            payload = self.rfile.read(int(self.headers["Content-Length"]))
            if self.path == "/mymedia.subtitles.v1.SubtitlesService/Render":
                calls.append("render")
                assert JAPANESE.encode() not in payload and ALTERNATE.encode() in payload
                self.send_error(503)
                return
            assert self.path == "/mymedia.subtitles.v1.SubtitlesService/Lookup"
            request = dict(fields(payload))
            assert set(request) == {1, 3, 4, 5, 6}, request
            assert len(request[1]) == 16 and request[3] == template.stat().st_size
            assert request[4] == b"en-GB" and request[5] == 1 and struct.unpack("<d", request[6])[0] == 180
            calls.append("lookup")
            wrong = message(1, WRONG_CUT) + text(2, "en") + integer(3, 1) + text(4, "different cut")
            valid = message(1, subtitles(JAPANESE)) + text(2, "ja") + text(4, "fixture")
            body = message(1, wrong) + message(1, valid)
            self.send_response(200)
            self.send_header("Content-Type", "application/proto")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    with ThreadingHTTPServer(("127.0.0.1", 0), Remote) as remote:
        Thread(target=remote.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{remote.server_port}"
        try:
            check_export(
                db, root, template, "Remote", "en-GB", ALIGNED,
                MYMEDIA_AUTO_SUBTITLE_SOURCES="0", MYMEDIA_SUBTITLES_URL=base,
                MYMEDIA_TRANSLATION_URL=base, MYMEDIA_TRANSLATION_TOKEN="host-only",
            )
            assert calls == ["lookup", "translate", "render"], calls
            print("Only the verified remote subtitle was translated, rendered offline and exported by the host")
        finally:
            remote.shutdown()


def check_services(db, root, template, binary):
    """Exercise both debug services. Only the external source and model are fixtures."""
    events = []
    ticket = "https://www.shooter.cn/api/subapi.php?fetch=" + "a" * 32 + "&nonce=" + "1" * 16

    class Source(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def send(self, data):
            body = data if isinstance(data, bytes) else json.dumps(data).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            assert self.path.startswith("/shooter?fetch=") and not self.headers.get("Authorization")
            events.append("download")
            self.send(subtitles(ENGLISH))

        def do_POST(self):
            body = self.rfile.read(int(self.headers["Content-Length"]))
            assert b"Connected.mkv" not in body
            if self.path == "/shooter":
                assert b"pathinfo=video.mkv" in body and not self.headers.get("Authorization")
                self.send([{"Delay": 0, "Files": [{"Link": ticket, "Ext": "srt"}]}] if b"lang=eng" in body else [])
                return
            assert self.path == "/chat/completions" and self.headers["Authorization"] == "Bearer fixture"
            request = json.loads(json.loads(body)["messages"][1]["content"])
            assert request["subtitle"] and list(request["texts"].values()) == [ENGLISH] * 12
            draft = {key: CHINESE for key in request["texts"]}
            if "drafts" in request:
                assert request["drafts"] == draft
                events.append("proofread")
                result = {key: SIMPLIFIED for key in draft}
            else:
                events.append("translate")
                if events.count("translate") == 1:
                    self.send_error(503)
                    return
                result = draft
            self.send({"choices": [{"message": {"content": json.dumps(result)}}]})

    with ThreadingHTTPServer(("127.0.0.1", 0), Source) as site, ExitStack() as children:
        Thread(target=site.serve_forever, daemon=True).start()
        children.callback(site.shutdown)
        port = str(site.server_port)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            bind = f"127.0.0.1:{sock.getsockname()[1]}"
        # Neither module inherits the host database or the other module's credentials.
        translator = children.enter_context(subprocess.Popen(
            [translation_binary()], cwd=root, env=dict(
                MYMEDIA_BIND=bind, MYMEDIA_TRANSLATION_TOKEN="host-only",
                MYMEDIA_DEEPSEEK_API_KEY="model-only", MYMEDIA_DEEPSEEK_TEST_PORT=port,
            ),
        ))
        children.callback(translator.terminate)
        provider = children.enter_context(subprocess.Popen(
            [Path(binary).resolve(), "serve", "127.0.0.1:0"], cwd=root,
            env=dict(MYMEDIA_TEST_SHOOTER_PORT=port), stderr=subprocess.PIPE, text=True,
        ))
        children.callback(provider.terminate)
        endpoint = provider.stderr.readline().strip()
        assert endpoint.startswith("http://127.0.0.1:"), endpoint
        check_export(
            db, root, template, "Connected", "zh-CN", subtitles(SIMPLIFIED, (2200,) * 3),
            MYMEDIA_AUTO_SUBTITLE_SOURCES="1", MYMEDIA_SUBTITLES_URL=endpoint,
            MYMEDIA_TRANSLATION_URL="http://" + bind, MYMEDIA_TRANSLATION_TOKEN="host-only",
            MYMEDIA_TRANSLATION_RETRIES="1",
        )
        assert events == ["download", "translate", "translate", "proofread"], events
        print("Host, subtitle and translation services verified with retry, proofreading, export and playback")


def main():
    requested, batches, restored = [], [], Event()

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def send(self, status, data=b""):
            self.send_response(status)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            requested.append(self.path)
            assert not self.headers.get("Authorization") and not self.headers.get("Api-Key")
            if self.path == "/Service.mkv.en.srt":
                self.send(503)
            elif self.path == "/Mirror.mkv.en.srt":
                self.send(200, WRONG_CUT)
            elif self.path == "/limited/Mirror.mkv.en.srt":
                self.send(429)
            elif self.path == "/backup/Mirror.mkv.en.srt":
                self.send(200, subtitles(ALTERNATE))
            elif self.path in ("/Relabel.mkv.en.srt", "/backup/Relabel.mkv.ko.srt"):
                # The first station used the wrong label. Only the correctly
                # labelled copy may be translated, after independent timing checks.
                self.send(200, subtitles(KOREAN))
            elif self.path == "/Alternate.mkv.zh.srt":
                self.send(200, subtitles(SIMPLIFIED))
            elif self.path == "/Language.mkv.en.srt":
                self.send(200, b"1\n00:00:00,000 --> 00:04:00,000\nToo late\n")
            elif self.path == "/Replace.mkv.en.srt":
                self.send(200, WRONG_CUT)
            elif self.path == "/Edited.mkv.en.srt":
                # A user edit while the mirror is responding must win even
                # though the old, matching source remains in the archive.
                row = jobs(db)["Edited"]
                directory = root / "1/shared/subtitles/active" / str(row["file_id"])
                [edited] = directory.glob("import-*.srt")
                edited.write_bytes(ALIGNED)
                self.send(200, ALIGNED)
            elif self.path == "/Delayed.mkv.en.srt":
                # A sparse reply cannot establish a new timeline after a confirmed mismatch.
                self.send(200, ALIGNED if restored.is_set() else subtitles(ENGLISH, (0,)))
            elif self.path in (
                "/Broken.mkv.en.srt",
                "/Service.mkv.en-GB.srt",
                "/Language.mkv.en-GB.srt",
                "/Replace.mkv.en-GB.srt",
            ):
                self.send(200, subtitles(ALTERNATE))
            else:
                self.send(404)

        def do_POST(self):
            request = translation_rpc.request(self)
            texts = request["texts"]
            if self.path == "/standby" + translation_rpc.TRANSLATE:
                requested.append("private-standby" if PRIVATE_LINE in texts else "public-standby")
                assert self.headers.get("Authorization") == "Bearer backup"
                self.send(503)
                return
            assert self.path == translation_rpc.TRANSLATE
            assert self.headers.get("Authorization") == "Bearer fixture"
            if texts == [PRIVATE_LINE] * 12:
                requested.append("private-primary")
                self.send(503)
                return
            if texts == [KOREAN] * 12:
                assert request["subtitle"] and request["target_language"] == "en-GB"
                translation_rpc.reply(self, [ALTERNATE] * 12, proofread=True)
                return
            assert request["subtitle"] and texts == [JAPANESE] * len(texts)
            batches.append(len(texts))
            if len(texts) == 1 and not restored.is_set():
                self.send(503)
                return
            translation_rpc.reply(self, [ALTERNATE] * len(texts))

    with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
        if (
            not (__debug__ and db.info.dbname.startswith("mymedia_test"))
            or db.execute("SELECT to_regnamespace('mymedia') IS NOT NULL").fetchone()[0]
        ):
            raise RuntimeError("Use a fresh mymedia_test database and enable assertions")
        root = Path(tmp).resolve()
        (root / "media").mkdir()
        inbox = root / "inbox"
        inbox.mkdir()
        template = root / "fixture.mkv"
        movie(template)
        # The Chinese target should proceed to real subtitle checks even if
        # the optional OCR executable cannot complete its frame review.
        ocr = root / "tesseract"
        ocr.write_text("#!/bin/sh\nexit 1\n")
        ocr.chmod(0o755)
        with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as site:
            Thread(target=site.serve_forever, daemon=True).start()
            base = f"http://127.0.0.1:{site.server_port}"
            with server(
                root,
                1,
                PATH=f"{root}{os.pathsep}{os.environ['PATH']}",
                MYMEDIA_AUTO_IMPORT="0",
                MYMEDIA_AUTO_ORGANIZE="1",
                MYMEDIA_AUTO_CAPTION_REVIEW="1",
                MYMEDIA_PRIVATE_AUTO_CAPTIONS="1",
                MYMEDIA_SUBTITLE_INBOX=str(inbox),
                MYMEDIA_OPENSUBTITLES_API_KEY="",
                # A missing model mount must not strand the job. The next
                # attempt will find an aligned local or downloaded subtitle.
                MYMEDIA_WHISPER_MODEL=str(root / "offline-model.bin"),
                # Fallback-only deployments must also discover the mirror slots.
                MYMEDIA_SUBTITLE_MIRROR="",
                MYMEDIA_SUBTITLE_FALLBACK_MIRRORS=f"{base}/ {base}/limited {base}/backup {base}/unused",
                MYMEDIA_TRANSLATION_URL=base,
                MYMEDIA_TRANSLATION_TOKEN="fixture",
                MYMEDIA_TRANSLATION_FALLBACK_URL=base + "/standby",
                MYMEDIA_TRANSLATION_FALLBACK_TOKEN="backup",
                MYMEDIA_VALKEY_URL="",
                MYMEDIA_SUBSCRIPTIONS_URL="",
            ) as api:
                exercise(api, db, root, template, inbox, requested, batches, restored)
            site.shutdown()
        check_remote_lookup(db, root, template)
        if binary := os.getenv("MYMEDIA_TEST_SUBTITLES_BIN"):
            check_services(db, root, template, binary)
    print("Subtitle source fallback, timing rejection, delayed recovery and privacy OK")


if __name__ == "__main__":
    main()
