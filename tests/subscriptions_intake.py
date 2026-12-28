"""Exercise the real directory watcher after a simulated subscription download."""

import argparse
import json
import os
import subprocess
import tempfile
import time
from pathlib import Path
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for, wait_for_idle_library

FOLDERS = {"movie": "movie", "series": "series", "av": ".private-video"}


def prepare(api, db, media):
    folders = [*FOLDERS.values(), "anime", "stage"]
    for name in folders:
        folder = media / name
        folder.mkdir()
        (folder / ".media-subscriptions-root").touch()
    api("Configure", dict(apply=True, serverName="订阅交付测试", cacheGib=1))
    libraries = {}
    for name, folder in FOLDERS.items():
        roots = [str(media / folder)]
        library = api("CreateLibrary", dict(name=name, kind="series" if name == "series" else "movie",
                                            language="zh-CN", provider="local", roots=roots))["id"]
        wait_for(api, "completed")
        wait_for_idle_library(db, library)
        assert not api("Catalog", dict(libraryId=library)).get("items")
        libraries[name] = library
    return libraries


def publish(project, root):
    env = dict(PATH=os.environ["PATH"], TMPDIR=str(root), PYTHONPATH=str(project),
               STATE=str(root / "isolated.json"))
    output = subprocess.check_output(
        [project / ".venv/bin/python", "-B", "tests/intake_fixture.py", root / "media"],
        cwd=project, env=env, timeout=90,
    )
    targets = json.loads(output)
    assert targets.keys() == FOLDERS.keys()
    return targets


def wait_for_deliveries(api, libraries):
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        rows = {k: api("Catalog", dict(libraryId=lib)).get("items", [])
                for k, lib in libraries.items()}
        if all(len(v) == 1 and v[0].get("playable") for v in rows.values()):
            return {k: v[0] for k, v in rows.items()}
        time.sleep(0.25)
    raise AssertionError({k: [(row.get("state"), row.get("reason")) for row in v]
                          for k, v in rows.items()})


def check_session(api, item, video, subtitle):
    # Direct byte ranges and the session-scoped caption must be the files just delivered.
    stream = api("Playback", dict(itemId=item["id"], player="mpv", mode="direct"))
    try:
        address = api.base + stream["url"]
        with urlopen(Request(address, headers={"Range": "bytes=0-63"}), timeout=5) as response:
            assert response.status == 206 and response.read() == video.read_bytes()[:64]
        assert stream.get("sidecars") == [subtitle.name], stream.get("sidecars")
        with urlopen(address.rsplit("/", 1)[0] + "/sidecar-0", timeout=5) as response:
            assert response.read() == subtitle.read_bytes()
    finally:
        api("WatchState", dict(action="close", session=stream["session"]))


def exercise(project, db, root):
    media = root / "media"
    media.mkdir()
    with server(root, 1, MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_CAPTION_REVIEW="0",
                MYMEDIA_REDIS_URL="", MYMEDIA_SUBSCRIPTIONS_URL="", MYMEDIA_SUBSCRIPTIONS_TOKEN="") as api:
        libraries = prepare(api, db, media)
        targets = publish(project, root)
        items = wait_for_deliveries(api, libraries)
        for kind, item in items.items():
            video = media / targets[kind]
            assert video.resolve().is_relative_to(media / FOLDERS[kind])
            assert video == Path(item["path"]) and item["videoHeight"] == 1080, item
            if kind == "series":
                assert (item.get("season"), item.get("episode")) == ("2", "1"), item
            folder = video.parent if kind == "av" else video.parent / "Subs"
            subtitle = folder / (video.stem + ".chs.srt")
            assert subtitle.is_file() and item.get("chineseSubtitles") == "track", item
            check_session(api, item, video, subtitle)
            print(kind, "watch, playback and sidecar OK")
        for lib in libraries.values():
            wait_for_idle_library(db, lib)
        for kind, lib in libraries.items():
            [again] = api("Catalog", dict(libraryId=lib))["items"]
            assert again["id"] == items[kind]["id"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path, help="media-subscriptions checkout with uv sync completed")
    args = parser.parse_args()
    with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
        if not (__debug__ and db.info.dbname.startswith("mymedia_test")) or db.execute(
            "SELECT to_regnamespace('mymedia') IS NOT NULL"
        ).fetchone()[0]:
            raise RuntimeError("Use a fresh mymedia_test database and enable assertions")
        exercise(args.project.resolve(), db, Path(tmp).resolve())


if __name__ == "__main__":
    main()
