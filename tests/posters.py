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

import psycopg
from harness import server, url, wait_for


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


with psycopg.connect(url) as db, tempfile.TemporaryDirectory() as tmp:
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
            assert get(url1.replace("-480-", f"-{width}-"))[0] != first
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
