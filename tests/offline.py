"""Run three Apple client processes with a real service outage and a replaced video."""

import os
import shutil
import subprocess
import tempfile
import uuid
from pathlib import Path
from urllib.parse import urlsplit

import psycopg
from coverage_suites import run_mac_probe
from harness import repo, server, url, wait_for


def sample(path, size):
    subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", f"testsrc2=s={size}:d=3",
         "-f", "lavfi", "-i", "anullsrc", "-t", "3", "-threads", "2",
         "-c:v", "libx264", "-c:a", "aac", str(path)],
        check=True,
    )


def run():
    with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
        if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
            "SELECT to_regclass('mymedia.library')"
        ).fetchone()[0]:
            raise RuntimeError("Use an empty disposable mymedia_test database")
        root = Path(tmp).resolve()
        films = root / "media" / "offline"
        films.mkdir(parents=True)
        names = ["Orbit.S01E01.mp4", "Orbit.OVA.mp4", "Orbit.Movie.mp4"]
        sample(films / names[0], "240x136")
        for name in names[1:]:
            shutil.copyfile(films / names[0], films / name)
        domain = "MyMediaOfflineTest." + str(uuid.uuid4())

        def launch(phase):
            run_mac_probe(
                ["xcrun", "swift", "test", "--disable-automatic-resolution",
                 "-Xlinker", "-framework", "-Xlinker", "AVKit", "-j", "3",
                 *([] if phase == "online" else ["--skip-build"]),
                 "--filter", "offlineClientProcess"],
                cwd=repo / "apple", check=True, timeout=600 if phase == "online" else 120,
                env=dict(os.environ, MYMEDIA_PHASE=phase, MYMEDIA_SANDBOX=str(root),
                         MYMEDIA_ENDPOINT=address, MYMEDIA_QUEUE=",".join(queue), MYMEDIA_SUITE=domain),
            )
            assert (root / phase).read_text() == "ok"

        try:
            with server(root, 1) as api:
                address = api.base
                api("Configure", dict(apply=True, serverName="离线", cacheGib=1))
                library = api("CreateLibrary", dict(name="测试", kind="anime", roots=[str(films)],
                                                    provider="local", language="zh-CN"))["id"]
                wait_for(api, "completed")
                ids = {Path(row["path"]).name: row["id"]
                       for row in api("Catalog", dict(libraryId=library))["items"]}
                queue = [ids[name] for name in names]
                launch("online")
            launch("offline")
            replacement = root / "replacement.mp4"
            sample(replacement, "320x180")
            replacement.replace(films / names[2])
            with server(root, 1, port=urlsplit(address).port) as api:
                task = api("ManageTask", dict(action="scan", id=library))
                wait_for(api, "completed", task["id"])
                remote = api("Shelf", dict(action="list"))["playlists"][0]
                remote["title"] = "远端"
                api("Shelf", dict(action="save", playlist=remote))
                db.execute("""INSERT INTO mymedia.catalog
                    (library_id,root,path,fingerprint,series,season,episode,year,
                     technical,problem,provider,external_id,fields)
                    SELECT %s,%s,'fixture-'||i,'stub','OfflineDelta','1',i::text,'2026',
                     '','','local','','{}' FROM generate_series(1,64) i""", (library, str(films)))
                for _ in range(10):
                    if not db.execute("SELECT EXISTS(SELECT FROM mymedia.outbox WHERE published IS NULL)").fetchone()[0]:
                        break
                    db.execute("SELECT mymedia.publish_batch(500)")
                else:
                    raise AssertionError("Outbox did not drain")
                manual = "SELECT count(*) FROM mymedia.scan WHERE trigger_kind='manual'"
                assert db.execute(manual).fetchone()[0] == 1
                launch("reconnect")
                assert db.execute(manual).fetchone()[0] == 1
                assert db.execute("SELECT count(*) FROM mymedia.file_plan").fetchone()[0] == 0
                assert all((films / name).is_file() for name in names)
                shelf = api("Shelf", dict(action="list"))
                assert len(shelf["favorites"]) == 1
                assert shelf["favorites"][0]["kind"] == "work"
                assert len(shelf["playlists"]) == 2
                print("Offline playlist, replacement, reboot, replay and continuous playback OK")
        finally:
            subprocess.run(["defaults", "delete", domain], check=False, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    run()
