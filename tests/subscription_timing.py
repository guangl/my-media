"""Verify automatic timing of incoming same-language SRTs in a fresh test database."""

import base64
import hashlib
import os
import shutil
import subprocess
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.request import urlopen

import psycopg
from harness import server, url, wait_for, wait_for_idle_library
from psycopg.rows import dict_row

# Each third contains four non-periodic bursts. The reference SRT is 2.2s early.
STARTS = (12, 19, 29, 43)
ENGLISH = "We will meet at the station before the last train arrives."
CHINESE = "這是一段從車站傳來的聲音，我們會在這裡等到最後一班車。"
SIMPLIFIED = "这是一段从车站传来的声音，我们会在这里等到最后一班车。"


def movie(path):
    gates = "+".join(f"between(mod(t,60),{s + 2}.2,{s + 3}.2)" for s in STARTS)
    subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=64x64:r=2",
            "-f",
            "lavfi",
            "-i",
            f"aevalsrc='0.5*sin(2*PI*330*t)*({gates})':s=8000",
            "-t",
            "180",
            "-threads",
            "1",
            "-c:v",
            "mpeg4",
            "-c:a",
            "pcm_s16le",
            path,
        ],
        check=True,
        timeout=30,
    )


def subtitles(text, shifts=(0, 0, 0)):
    def clock(ms):
        return f"00:{ms // 60000:02}:{ms // 1000 % 60:02},{ms % 1000:03}"

    blocks = []
    for minute, shift in enumerate(shifts):
        for second in STARTS:
            start = (minute * 60 + second) * 1000 + shift
            blocks.append(f"{len(blocks) + 1}\n{clock(start)} --> {clock(start + 1000)}\n{text}\n\n")
    return "".join(blocks).encode()


def deliver(template, area, title, content, *, suffix=".en.srt", fresh=False):
    # Place both files atomically, as the subscription handoff does.
    folder = template.parent / f"{title} (2025)"
    folder.mkdir()
    shutil.copyfile(template, folder / f"{folder.name}.mkv")
    (folder / "Subs").mkdir()
    caption = folder / "Subs" / (folder.name + suffix)
    caption.write_bytes(content)
    if not fresh:
        old = time.time() - 90
        os.utime(caption, (old, old))
    folder.rename(area / folder.name)


def jobs(db):
    with db.cursor(row_factory=dict_row) as cur:
        rows = cur.execute("""
            SELECT c.id, c.path, f.id AS file_id, c.receipt_tag AS tag,
                   c.generated_subtitle_digest AS generated_digest,
                   c.receipt_timing AS generated_timing,
                   (SELECT array_agg(ARRAY[e.source,e.reason]) FROM mymedia.subtitle_rejected_source e
                      WHERE e.item_id=c.id) AS rejected,
                   j.status, j.attempt, j.review, j.review_version, j.auto_fill, j.updated,
                   j.detail, j.digest, j.timing_source, j.retry_at, j.version=c.fingerprint AS current_version,
                   c.probe_subtitle_target=l.language AND j.language=l.language AS covered
            FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
            JOIN mymedia.edition e ON e.media_id=c.id
            JOIN mymedia.media_file f ON f.edition_id=e.id AND f.path=c.path
            LEFT JOIN mymedia.subtitle_job j ON j.item_id=c.id WHERE NOT c.removed
        """).fetchall()
    for row in rows:
        row["generated"] = dict(tag=row["tag"], digest=row["generated_digest"],
                                timingSource=row["generated_timing"]) if row["tag"] else None
        if rejected := row.pop("rejected"):
            row["generated"]["rejectedSources"] = dict(rejected)
    items = {Path(row["path"]).stem: row for row in rows}
    assert len(items) == len(rows)
    return items


def wait_jobs(db, expected, *, deferred=()):
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        rows = jobs(db)
        if {name: row["status"] for name, row in rows.items()} == expected and all(
            rows[name]["retry_at"] is not None for name in deferred
        ):
            return rows
        time.sleep(0.2)
    raise AssertionError({name: (row["status"], row["detail"]) for name, row in rows.items()})


def check_playback(api, row, name, content):
    stream = api("Playback", {"itemId": str(row["id"]), "player": "mpv", "mode": "direct"})
    try:
        assert stream["subtitleMode"] == "zh"
        key = base64.b64encode(hashlib.sha256(name.encode()).digest()).decode()
        assert stream["subtitle"] == f"external-0-{key}", stream["sidecars"]
        index = stream["sidecars"].index(name)
        endpoint = api.base + stream["url"].rsplit("/", 1)[0] + f"/sidecar-{index}"
        with urlopen(endpoint, timeout=5) as response:
            assert response.read() == content
    finally:
        api("WatchState", {"action": "close", "session": stream["session"]})


def exercise(api, db, root, template, requests):
    api("Configure", {"apply": True, "serverName": "随片字幕校时测试", "cacheGib": 1})
    area = root / "media" / "english"
    local = root / "media" / "chinese"
    libraries = []
    for folder, language in ((area, "en-GB"), (local, "zh-CN")):
        folder.mkdir()
        (folder / ".media-subscriptions-root").touch()
        if folder == area:
            # Historical matches must not gain automatic jobs on initial scan.
            shutil.copyfile(template, area / "Legacy.mkv")
            legacy = area / "Legacy.en.srt"
            legacy.write_bytes(subtitles(ENGLISH))
            old = time.time() - 90
            os.utime(legacy, (old, old))
        lib = api(
            "CreateLibrary",
            {
                "name": folder.name,
                "kind": "movie",
                "language": language,
                "roots": [str(folder)],
                "provider": "local",
            },
        )["id"]
        wait_for(api, "completed")
        wait_for_idle_library(db, lib)
        libraries.append(lib)

    # Hold only the background worker, so scanning and organization must finish independently.
    db.execute("UPDATE mymedia.work_limit SET slots=0, retries=0 WHERE kind='subtitle'")
    original = b"\xef\xbb\xbf" + subtitles(ENGLISH).replace(b"\n", b"\r\n")
    aligned = subtitles(ENGLISH, (2200,) * 3)
    conflict = subtitles(ENGLISH, (0, 0, 1700))
    sparse = subtitles(ENGLISH, (0,))
    for name, content in (
        ("Coast", original),
        ("Ready", aligned),
        ("Sparse", sparse),
        ("Conflict", conflict),
        ("Changed", original),
    ):
        deliver(template, area, name, content)
    # The archived Chinese original differs from its localized active copy.
    deliver(template, local, "Harbor", subtitles(CHINESE), suffix=".zh.srt")
    deliver(template, local, "Bridge", subtitles(CHINESE), suffix=".srt", fresh=True)
    expected = {
        "Legacy": None,
        "Coast": "done",
        "Ready": "done",
        "Sparse": "done",
        "Bridge": "done",
        "Harbor": "done",
        "Conflict": "queued",
        "Changed": "failed",
    }
    pending = wait_jobs(db, {name: "queued" if state else None for name, state in expected.items()})
    storage = root / "1/shared/subtitles"

    def managed(row, directory):
        return storage / directory / str(row["file_id"])

    for name, row in pending.items():
        if name != "Legacy":
            assert row["auto_fill"] and row["covered"] and not row["review"]
            assert len(row["timing_source"]) == 64 and row["attempt"] == 0
    [converted] = managed(pending["Harbor"], "active").glob("import-*.srt")
    assert converted.read_bytes() == subtitles(SIMPLIFIED)
    harbor = managed(pending["Harbor"], "original") / "Harbor (2025).zh.srt"
    assert harbor.read_bytes() == subtitles(CHINESE)
    # Another movie has the same original bytes. Neither that copy nor a
    # symlink to identical bytes may be used to rescue this changed file.
    changed = pending["Changed"]
    [active] = managed(changed, "active").glob("*.srt")
    active.write_bytes(aligned)
    [source] = managed(changed, "original").glob("*.srt")
    outside = root / "outside.srt"
    outside.write_bytes(original)
    source.unlink()
    source.symlink_to(outside)
    db.execute("UPDATE mymedia.work_limit SET slots=1 WHERE kind='subtitle'")
    # A first attempt and a deferred retry both use the "queued" status.
    finished = wait_jobs(db, expected, deferred=("Conflict",))
    for name, row in finished.items():
        if name == "Legacy":
            continue
        assert row["current_version"] and row["covered"] and row["attempt"] == 1
        assert row["auto_fill"] and not row["review"] and row["review_version"] == 0
        assert row["timing_source"] == pending[name]["timing_source"]
        if name in ("Coast", "Bridge", "Harbor"):
            tag = "en" if name == "Coast" else "zh"
            output = aligned if tag == "en" else subtitles(SIMPLIFIED, (2200,) * 3)
            assert row["generated"] == {
                "tag": tag,
                "digest": row["digest"],
                "timingSource": row["timing_source"],
            }
            assert "2200" in row["detail"]
            file = managed(row, "active") / f"mymedia.{tag}.srt"
            assert file.read_bytes() == output
            assert not list(file.parent.glob("import-*.srt"))
            # This track would sort ahead of mymedia.* without the timing proof.
            manual = file.parent / ("manual.en.srt" if tag == "en" else "manual.zh-Hans.srt")
            manual.write_bytes(original if tag == "en" else subtitles(SIMPLIFIED))
            check_playback(api, row, file.name, output)
            assert manual.read_bytes() == (original if tag == "en" else subtitles(SIMPLIFIED))
        else:
            assert row["generated"] is None and row["digest"] is None
            assert not list(managed(row, "active").glob("mymedia.*"))
    assert "时间一致" in finished["Ready"]["detail"]
    assert "仅核对时间范围" in finished["Sparse"]["detail"]
    assert "时间轴" in finished["Conflict"]["detail"]
    assert finished["Conflict"]["retry_at"] > finished["Conflict"]["updated"]
    assert "原件" in finished["Changed"]["detail"]
    assert finished["Changed"]["retry_at"] is None
    assert source.is_symlink() and outside.read_bytes() == original and active.read_bytes() == aligned
    for name, raw in (("Coast", original), ("Ready", aligned), ("Sparse", sparse), ("Conflict", conflict)):
        archived = managed(finished[name], "original") / f"{name} (2025).en.srt"
        assert archived.read_bytes() == raw
    # Age any remaining young sidecar to exercise subsequent archival without a 45s sleep.
    for path in local.rglob("*.srt"):
        assert path.read_bytes() == subtitles(CHINESE)
        old = time.time() - 90
        os.utime(path, (old, old))
    for lib in libraries:
        wait_for_idle_library(db, lib)
        wait_for(api, "completed", api("ManageTask", {"action": "scan", "id": lib})["id"])
        wait_for_idle_library(db, lib)
    originals = managed(finished["Bridge"], "original").glob("*.srt")
    assert any(path.read_bytes() == subtitles(CHINESE) for path in originals)
    assert harbor.read_bytes() == subtitles(CHINESE)
    assert not list(managed(finished["Bridge"], "active").glob("import-*.srt"))
    assert jobs(db) == finished
    assert ("GET", "/Conflict.mkv.en.srt") in requests
    assert all(method == "GET" and path.startswith("/Conflict.mkv.") for method, path in requests)
    assert len(requests) == len(set(requests))


def main():
    requests = []

    class Trap(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            requests.append((self.command, self.path))
            self.send_error(404)

        do_POST = do_GET

    with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
        if (
            not (__debug__ and db.info.dbname.startswith("mymedia_test"))
            or db.execute("SELECT to_regnamespace('mymedia') IS NOT NULL").fetchone()[0]
        ):
            raise RuntimeError("Use a fresh mymedia_test database and enable assertions")
        root = Path(tmp).resolve()
        (root / "media").mkdir()
        template = root / "fixture.mkv"
        movie(template)
        for name in ("tesseract", "whisper-cli"):
            spy = root / name
            spy.write_text('#!/bin/sh\necho "$0" >> "$TOOLS_LOG"\nexit 1\n')
            spy.chmod(0o755)
        with ThreadingHTTPServer(("127.0.0.1", 0), Trap) as trap:
            Thread(target=trap.serve_forever, daemon=True).start()
            address = f"http://127.0.0.1:{trap.server_port}"
            with server(
                root,
                1,
                PATH=f"{root}{os.pathsep}{os.environ['PATH']}",
                TOOLS_LOG=str(root / "tools.log"),
                MYMEDIA_AUTO_IMPORT="0",
                MYMEDIA_AUTO_ORGANIZE="1",
                MYMEDIA_AUTO_CAPTION_REVIEW="1",
                MYMEDIA_SUBTITLE_INBOX="",
                MYMEDIA_OPENSUBTITLES_API_KEY="",
                MYMEDIA_WHISPER_MODEL="",
                MYMEDIA_SUBTITLE_MIRROR=address,
                MYMEDIA_TRANSLATION_URL=address,
                MYMEDIA_TRANSLATION_TOKEN="fixture",
                MYMEDIA_VALKEY_URL="",
                MYMEDIA_SUBSCRIPTIONS_URL="",
            ) as api:
                exercise(api, db, root, template, requests)
            assert not (root / "tools.log").exists()
            trap.shutdown()
    print("Incoming SRT timing, original preservation, playback and idempotent rescans OK")


if __name__ == "__main__":
    main()
