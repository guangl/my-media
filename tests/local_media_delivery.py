"""HTTP checks for the indexed fixtures created by local_media.py."""

import json
import subprocess
import zipfile
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from harness import wait_for


def _request(url, status=200, *, headers=None, method="GET", mime=None):
    request = Request(url, method=method, headers=headers or {})
    try:
        response = urlopen(request, timeout=10)
    except HTTPError as error:
        response = error
    with response:
        assert response.status == status, (url, response.status, status)
        fields = response.headers
        if mime:
            assert fields.get_content_type() == mime, (url, fields)
            assert fields["X-Content-Type-Options"] == "nosniff"
            assert fields["Cross-Origin-Resource-Policy"] == "same-origin"
            assert "no-store" in fields["Cache-Control"]
        return fields, response.read()


def _check_flac(url, source):
    size = len(source)
    headers, body = _request(url, method="HEAD", mime="audio/flac")
    assert not body and int(headers["Content-Length"]) == size
    assert headers["Accept-Ranges"] == "bytes"
    tag = headers["ETag"]
    assert tag and tag.startswith('"')
    headers, block = _request(
        url, 206, headers={"Range": "bytes=4-35", "If-Range": tag}, mime="audio/flac"
    )
    assert headers["Content-Range"] == f"bytes 4-35/{size}"
    assert int(headers["Content-Length"]) == 32 and block == source[4:36]
    _, suffix = _request(url, 206, headers={"Range": "bytes=-64"}, mime="audio/flac")
    assert suffix == source[-64:]
    headers, _ = _request(url, 416, headers={"Range": f"bytes={size}-"})
    assert headers["Content-Range"] == f"bytes */{size}"
    _request(url, 412, headers={"If-Match": '"obsolete"'})
    # A stale resume request must restart at byte zero, even for an obsolete offset.
    _, whole = _request(
        url, headers={"Range": f"bytes={size}-", "If-Range": '"obsolete"'}, mime="audio/flac"
    )
    assert whole == source


def check_delivery(api, kind, row, media):
    base = api.base + "/api/local-media"
    item = f"{base}/{row['id']}"
    revision = int(row["revision"])
    current = f"{item}/{revision}"
    resources = {"music": "audio", "novel": "chapters/0", "comic": "pages/0"}
    for owner, resource in resources.items():
        if owner != kind:
            _request(f"{current}/{resource}", 404)
    if kind == "movie":
        headers, body = _request(base + "/capabilities")
        assert headers.get_content_type() == "application/json"
        assert "no-store" in headers["Cache-Control"]
        assert json.loads(body)["enabled"] is True
        _request(base + "/missing/1/audio", 400)
        return

    resource = resources[kind]
    url = f"{current}/{resource}"
    _request(f"{item}/{revision - 1}/{resource}", 404)
    _request(url, 403, headers={"Origin": "https://unrelated.invalid"})
    _request(url, 403, headers={"Sec-Fetch-Site": "same-site"})
    _request(url, 403, headers={"Sec-Fetch-Site": "cross-site"})
    if kind == "music":
        _check_flac(url, (media / "music/Disc.flac").read_bytes())
    elif kind == "novel":
        book = (media / "novel/Book.txt").read_text()
        boundary = book.index("第二卷 北岸")
        for index, expected in enumerate((book[:boundary], book[boundary:])):
            fields, body = _request(f"{current}/chapters/{index}", mime="text/plain")
            assert fields.get_content_charset() == "utf-8"
            assert body.decode() == expected
        _request(current + "/chapters/2", 404)
    else:
        # Check both sides of the catalog's 100-unit pagination boundary.
        with zipfile.ZipFile(media / "comic/Vol10.cbz") as archive:
            for index in (0, 1, 99, 100, 107):
                _, body = _request(f"{current}/pages/{index}", mime="image/png")
                assert body == archive.read(f"{91 + index // 12}/{1 + index % 12}.png")
        _request(current + "/pages/108", 404)
        _request(current + "/pages/-1", 400)
        _request(current + "/pages/1.png", 400)


def check_audio_formats(api, db, media):
    """Create a separate music library of short, synthetic tones without CUE files."""
    folder = media / "audio-formats"
    folder.mkdir()
    output = subprocess.check_output(
        ["ffmpeg", "-hide_banner", "-encoders"], text=True, timeout=10
    )
    available = {
        fields[1] for line in output.splitlines()
        if len(fields := line.split()) > 1 and fields[0].startswith("A")
    }
    expected = {}
    for extension, mime, encoders in (
        ("mp3", "audio/mpeg", ("libmp3lame", "libshine")),
        ("aac", "audio/aac", ("aac", "libfdk_aac")),
        ("ogg", "audio/ogg", ("libvorbis", "vorbis")),
        ("opus", "audio/ogg", ("libopus", "opus")),
        ("m4a", "audio/mp4", ("aac", "libfdk_aac")),
    ):
        encoder = next((name for name in encoders if name in available), None)
        if not encoder:
            print("Skipping", extension, "because FFmpeg has no suitable encoder")
            continue
        path = folder / f"Tone-{extension}.{extension}"
        # Some FFmpeg builds only ship the experimental native Vorbis/Opus encoders.
        flags = ["-strict", "experimental"] if encoder in ("vorbis", "opus") else []
        subprocess.run(
            [
                "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi",
                "-i", "sine=frequency=330:sample_rate=48000:duration=3",
                "-ac", "2", "-c:a", encoder, *flags, path,
            ],
            check=True,
            timeout=20,
        )
        expected[path] = mime
    if not expected:
        return
    library = api("CreateLibrary", {
        "kind": "music", "name": "Audio formats", "language": "zh-CN", "roots": [str(folder)],
    })["id"]
    (task,) = db.execute(
        "SELECT id::text FROM mymedia.scan WHERE library_id=%s AND trigger_kind='initial'",
        (library,),
    ).fetchone()
    wait_for(api, "completed", task)
    rows = api("Catalog", {"libraryId": library}).get("items", [])
    assert len(rows) == len(expected) and {Path(row["path"]) for row in rows} == expected.keys(), rows
    for row in rows:
        path = Path(row["path"])
        assert row["state"] == "indexed" and not row.get("playable"), row
        index = api("Catalog", {"libraryId": library, "contentsId": row["id"]})
        assert index["total"] == 1 and index["contents"][0]["title"] == path.stem, index
        url = f"{api.base}/api/local-media/{row['id']}/{row['revision']}/audio"
        _, body = _request(url, mime=expected[path], headers={"Sec-Fetch-Site": "same-origin"})
        assert body == path.read_bytes(), path
        _, audio = _request(url, 206, headers={"Range": "bytes=8-31"}, mime=expected[path])
        assert audio == body[8:32], path
    print("Audio formats OK", ", ".join(path.suffix[1:] for path in expected))
    if {"mp3", "m4a"} <= {path.suffix[1:] for path in expected}:
        return library
