"""Detach and remount one disposable APFS volume while the other root stays live."""

import errno
import shutil
import subprocess
import time
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory

import psycopg
from harness import server, url, wait_for


@contextmanager
def mounted(image, target):
    target.mkdir(exist_ok=True)
    subprocess.run(["hdiutil", "attach", "-nobrowse", "-mountpoint", target, image], check=True)
    try:
        assert target.is_mount()
        yield
    finally:
        # Indexing can still hold the fixture briefly after the catalog commits.
        deadline = time.monotonic() + 30
        while True:
            result = subprocess.run(["hdiutil", "detach", target])
            if result.returncode != errno.EBUSY or time.monotonic() >= deadline:
                result.check_returncode()
                break
            time.sleep(1)


def wait(predicate, timeout=55):
    end = time.monotonic() + timeout
    while not predicate():
        if time.monotonic() > end:
            raise TimeoutError("Timed out waiting for a mount transition")
        time.sleep(0.25)


with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if (not __debug__ or not db.info.dbname.startswith("mymedia_test")
            or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]):
        raise RuntimeError("Use a fresh mymedia_test database")
    root = Path(tmp).resolve()
    stable = root / "media" / "stable"
    stable.mkdir(parents=True)
    volume = root / "media" / "test-volume"
    source = volume / "films"
    image = root / "sample.dmg"
    subprocess.run(["hdiutil", "create", "-quiet", "-size", "180m", "-fs", "APFS",
                    "-volname", "MyMediaFixture", image], check=True)
    clip = stable / "First.mp4"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:d=2",
                    "-f", "lavfi", "-i", "sine=d=2", "-c:v", "libx264", "-c:a", "aac", clip],
                   check=True)

    def record():
        return db.execute(
            """SELECT id,fields,removed,missing_since FROM mymedia.catalog WHERE path=%s""",
            (str(source / "Keep.mp4"),),
        ).fetchone()

    def offline():
        return db.execute("SELECT unavailable FROM mymedia.library WHERE id=%s", (library,)).fetchone()[0]

    def indexed(name):
        return db.execute("SELECT count(*) FROM mymedia.catalog WHERE library_id=%s AND path=%s AND NOT removed",
                          (library, str(name))).fetchone()[0] == 1

    with server(root, 1) as api:
        api("Configure", dict(serverName="Mount", cacheGib=1, apply=True))
        with mounted(image, volume):
            source.mkdir()
            shutil.copyfile(clip, source / "Keep.mp4")
            library = api("CreateLibrary", dict(name="Mount", kind="movie", language="zh-CN",
                                                  roots=[str(stable), str(source)]))["id"]
            wait_for(api, "completed")
            wait(lambda: db.execute(
                "SELECT count(*) FROM mymedia.catalog WHERE thumbnail<>'' AND claim IS NULL"
            ).fetchone()[0] == 2)
            db.execute("""UPDATE mymedia.catalog SET fields=fields||'{"title":"Keep edited"}'::jsonb,
                           locked=ARRAY['title'], revision=revision+1 WHERE path=%s""",
                       (str(source / "Keep.mp4"),))
            original = record()
        assert not source.exists()
        wait(lambda: offline() == [str(source)])
        assert original == record()
        added = stable / "StillOnline.mp4"
        shutil.copyfile(clip, added)
        db.execute("UPDATE mymedia.library SET dirty_at=now() WHERE id=%s", (library,))
        wait(lambda: indexed(added))
        assert record() == original
        with mounted(image, volume):
            returned = source / "Returned.mp4"
            shutil.copyfile(clip, returned)
            wait(lambda: not offline() and indexed(returned))
            wait(lambda: db.execute(
                """SELECT count(*) FROM mymedia.scan WHERE library_id=%s AND trigger_kind='recovery'
                   AND status='completed'""", (library,),
            ).fetchone()[0] == 1)
            assert record() == original
            print("APFS recovery OK: retained ID and edits, sibling indexed, recovery completed")
