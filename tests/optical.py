"""Author a two-button DVD and drive its actual VM over the session API."""
import os
import shutil
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for


with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.library')"
    ).fetchone()[0]:
        raise RuntimeError("Expected an empty disposable database")
    assert Path(os.environ["MYMEDIA_DISC_HELPER"]).is_file()
    root = Path(tmp).resolve()
    area = root / "media" / "movies"
    area.mkdir(parents=True)
    subprocess.run(["sh", Path(__file__).parent.resolve() / "optical/fixture.sh"], cwd=root, check=True)
    image = area / "Navigation.iso"
    (root / "movie.iso").rename(image)
    original = (root / "disc/VIDEO_TS/VTS_01_1.VOB").read_bytes()
    trusted = area / "trusted"
    java = os.getenv("MYMEDIA_TEST_BDJ") == "1"
    if java:
        trusted.mkdir()
        work = root / "java"
        work.mkdir()
        subprocess.run([sys.executable, Path(__file__).resolve().parent / "optical/bdj.py"], cwd=work, check=True)
        disc = trusted / "Java.iso"
        args = ["hdiutil", "makehybrid", "-udf", "-iso"] if sys.platform == "darwin" else ["genisoimage", "-udf"]
        subprocess.run([*args, "-o", disc, "disc"], cwd=work, check=True)
        shutil.copyfile(disc, area / "Blocked.iso")
    with server(root, 1, MYMEDIA_NATIVE_DVD="1", MYMEDIA_NATIVE_BD="1", MYMEDIA_BDJ_ROOT=str(trusted)) as api:
        api("Configure", dict(apply=True, serverName="原盘", cacheGib=1))
        api("CreateLibrary", dict(name="互动", kind="movie", roots=[str(area)], provider="local", language="zh-CN"))
        wait_for(api, "completed")
        identifier, problem = db.execute("SELECT id::text,problem FROM mymedia.catalog WHERE path=%s", (str(image),)).fetchone()
        assert not problem, problem
        reply = api("Playback", dict(itemId=identifier, player="mpv"))
        source = api.base + reply["url"]
        assert urlopen(source).read() == original
        assert urlopen(Request(source, headers={"Range":"bytes=25-16813"})).read() == original[25:16814]
        def press(key, status=200):
            try:
                response = urlopen(Request(source.rsplit("/", 1)[0] + "/menu/" + key, data=b""), timeout=20)
            except HTTPError as exc:
                assert exc.code == status, exc
                return
            assert response.status == status
            data = response.read()
            if key == "close":
                return
            size = int(response.headers["X-Disc-Background"])
            assert data[size:].startswith(b"\x89PNG")
            if key == "open" and response.headers["X-Disc-Button"] != "0":
                assert data[:size].startswith(b"\xff\xd8")
            return response.headers, data[size:]
        press("down", 410)
        head, first = press("open")
        assert head["X-Disc-Button"] == "1"
        head, second = press("down")
        assert head["X-Disc-Button"] == "2" and first != second
        assert press("up")[0]["X-Disc-Button"] == "1"
        press("down")
        head, _ = press("enter")
        assert head["X-Disc-Title"] == "main" and 2500 <= int(head["X-Disc-Time"]) <= 3500, head
        press("close")
        press("enter", 410)
        press("bad", 400)
        image.write_bytes(b"replaced")
        press("open", 410)
        print("Native DVD range, menu focus, VM chapter jump, close and media replacement OK")

        if java:
            for path in [area / "Blocked.iso", disc]:
                identifier, problem = db.execute("SELECT id::text,problem FROM mymedia.catalog WHERE path=%s", (str(path),)).fetchone()
                assert not problem, problem
                source = api.base + api("Playback", dict(itemId=identifier, player="mpv"))["url"]
                stream = (work / "disc/BDMV/STREAM/00001.m2ts").read_bytes()
                assert len(stream) > 400000
                assert urlopen(source).read() == stream
                assert urlopen(Request(source, headers={"Range":"bytes=25-6813"})).read() == stream[25:6814]
                assert urlopen(Request(source, headers={"Range":"bytes=-512"})).read() == stream[-512:]
                if path != disc:
                    press("open", 403)
                    continue
                for key, expected in [("open", b"\xff\0\0\xff"), ("down", b"\0\xff\0\xff")]:
                    frame = press(key)[1]
                    color = subprocess.check_output(["ffmpeg", "-v", "error", "-i", "-", "-vf",
                        "crop=1:1:10:10,format=rgba", "-f", "rawvideo", "-"], input=frame)
                    assert color == expected, (key, color)
                press("close")
            print("Native Blu-ray range, BD-J trusted-root restriction, Xlet startup, key delivery and ARGB plane OK")
