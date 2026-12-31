"""Check a locally built image in an isolated Docker network. No host media mounts."""

import json
import os
import re
import secrets
import time
from contextlib import ExitStack
from pathlib import Path

import docker
from monitoring import monitor

client = docker.from_env()
name = "mymedia-" + secrets.token_hex(6)
image = os.getenv("MYMEDIA_TEST_IMAGE", "my-media:m3")
password = secrets.token_hex(20)


def check_segment_clock():
    # A valid TS container and AAC stream alone can mask a completely black picture.
    script = """
        set -eu
        ffmpeg -v error -f lavfi -i testsrc2=size=160x90:rate=24:duration=12 \
            -f lavfi -i sine=duration=12 -c:v libx264 -g 96 -sc_threshold 0 -c:a flac /tmp/source.mkv
        ffmpeg -v error -copyts -start_at_zero -ss 4 -i /tmp/source.mkv -to 8 \
            -bsf:v "noise=drop='lt(pts*tb,3.99999)+gte(pts*tb,7.99999)'" \
            -map 0:v:0 -map 0:a:0 -c:v copy -c:a aac -af atrim=start=4 \
            -avoid_negative_ts disabled -output_ts_offset 1 -muxdelay 0 -f mpegts /tmp/sample.ts
        ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames \
            -of csv=p=0 /tmp/sample.ts
    """
    frames = client.containers.run(
        image, ["-ec", script], entrypoint="sh", network="none", read_only=True,
        tmpfs={"/tmp": "size=32m"}, remove=True,
    )
    assert frames.strip().splitlines()[0] == b"96", frames


check_segment_clock()


def eventually(query, expected):
    for _ in range(90):
        try:
            value = query()
            if value == expected:
                return
        except OSError:
            pass
        time.sleep(0.3)
    raise AssertionError(expected)


with ExitStack() as stack:
    net = client.networks.create(name, internal=True)
    stack.callback(net.remove)
    media = client.volumes.create(name + "-media")
    stack.callback(media.remove)
    options = {"network": net.name, "detach": True}
    pg = client.containers.run(
        "postgres:17-alpine",
        name=name + "-pg",
        environment={"POSTGRES_PASSWORD": password, "POSTGRES_DB": "mymedia_test"},
        **options,
    )
    stack.callback(pg.remove, force=True, v=True)
    client.containers.run(
        image,
        [
            "-ec",
            "mkdir /media/films && ffmpeg -v error -f lavfi -i testsrc2=size=160x90:duration=2 -f lavfi -i sine=duration=2 -c:v mpeg4 -c:a aac /media/films/film.mp4 && chown -R 65532:65532 /media/films && chmod 750 /media/films",
        ],
        user="0",
        entrypoint="sh",
        volumes={media.name: {"bind": "/media", "mode": "rw"}},
        remove=True,
        network=net.name,
    )
    print(
        client.containers.run(
            image,
            ["--check-images"],
            network="none",
            read_only=True,
            tmpfs={"/tmp": "size=64m"},
            remove=True,
        ).decode()
    )
    eventually(lambda: pg.exec_run(["pg_isready", "-U", "postgres"]).exit_code, 0)

    def start(database, build=image, suffix=""):
        instance = client.containers.run(
            build,
            name=name + "-" + database + suffix,
            read_only=True,
            environment={
                "MYMEDIA_DATABASE_URL": f"postgresql://postgres:{password}@{pg.name}:5432/{database}"
            },
            volumes={media.name: {"bind": "/media", "mode": "rw"}},
            tmpfs={
                "/tmp": "size=64m",
                "/var/lib/mymedia": "size=64m,uid=65532,gid=65532,mode=0700",
            },
            **options,
        )
        stack.callback(instance.remove, force=True, v=True)
        return instance

    # An optional previous image seeds a real library and resume point.
    previous = os.getenv("MYMEDIA_PREVIOUS_IMAGE")
    app = start("mymedia_test", previous or image, "-seed")
    # Use a client on the internal bridge. Neither the service nor the UI can access WAN.
    browser = client.containers.run(
        "node:24-bookworm-slim", ["sleep", "600"],
        volumes={media.name: {"bind": "/samples", "mode": "ro"}}, **options
    )
    stack.callback(browser.remove, force=True, v=True)

    get = object()

    def call(method, payload=get):
        script = """
        const [base,m,p]=process.argv.slice(1)
        const r=await fetch(base+(m.startsWith('/')?m:'/mymedia.v1.SystemService/'+m),p?{
            method:'POST',headers:{'content-type':'application/json','connect-protocol-version':'1'},body:p
        }:{}); if(!r.ok)throw Error(String(r.status)); console.log(await r.text())
        """
        code, data = browser.exec_run(
            [
                "node",
                "--input-type=module",
                "-e",
                script,
                "http://" + app.name + ":8787",
                method,
                json.dumps(payload) if payload is not get else "",
            ]
        )
        if code:
            raise OSError(data[:350])
        return json.loads(data) if payload is not get else data.decode().strip()

    eventually(lambda: call("/healthz"), "ok")
    page = call("/tasks?status=failed")
    assert 'id="root"' in page
    assets = re.findall(r'(?:src|href)="([^"]+)"', page)
    assert any(path.endswith(".js") for path in assets)
    assert any(path.endswith(".css") for path in assets)
    for path in assets:
        assert path.startswith("/") and not path.startswith("//"), path
        # Read assets inside the isolated bridge without sending bundles over exec.
        code, result = browser.exec_run([
            "node", "--input-type=module", "-e",
            """const r=await fetch(process.argv[1]);
            if (!r.ok || r.headers.get("content-type")?.includes("text/html")
                || !(await r.arrayBuffer()).byteLength) process.exit(1)""",
            "http://" + app.name + ":8787" + path,
        ])
        assert code == 0, (path, result[:200])
    call("Configure", {"apply": True, "serverName": "Docker", "cacheGib": 1})
    assert "具备写权限" in call("CheckPaths", {"roots": ["/media/films"]})["results"][0]
    library = call(
        "CreateLibrary",
        {
            "name": "Movies",
            # The isolated image has no metadata peer for forced remote refreshes.
            "provider": "local",
            "language": "zh-CN",
            "kind": "movie",
            "roots": ["/media/films"],
        },
    )
    eventually(lambda: call("ListTasks", {})["tasks"][0]["status"], "completed")
    row = call("ListTasks", {})["tasks"][0]
    assert row["files"] == 1
    assert 'id="root"' in call("/catalog")

    def preview_ready():
        item = call("Catalog", {"libraryId": library["id"]})["items"][0]
        return item.get("playable") and item.get("thumbnail", "").endswith(".webp")

    eventually(preview_ready, True)
    item = call("Catalog", {"libraryId": library["id"]})["items"][0]["id"]
    stream = call("Playback", {"itemId": item, "player": "mpv", "device": "Docker"})

    def read_range():
        code, data = browser.exec_run(
            [
                "node",
                "--input-type=module",
                "-e",
                """const r=await fetch(process.argv[1],{headers:{Range:'bytes=8-63'}});
            if(r.status!==206)throw Error(String(r.status));
            process.stdout.write(Buffer.from(await r.arrayBuffer()))""",
                "http://" + app.name + ":8787" + stream["url"],
            ]
        )
        assert code == 0 and len(data) == 56, data[:150]
        return data

    before = read_range()
    counters = dict(line.split() for line in call("/metrics").splitlines() if line.startswith("mymedia_"))
    assert int(counters["mymedia_playback_bytes_total"]) == len(before)
    assert int(counters["mymedia_rpc_requests_total"]) > 0
    assert int(counters["mymedia_rpc_headers_microseconds_total"]) > 0
    if os.getenv("MYMEDIA_MONITOR_TEST"):
        monitor(stack, client, net, app, browser, eventually, call, read_range)
    pg.stop(timeout=4)
    eventually(lambda: call("GetStatus", {})["database"], "unavailable")
    assert call("/healthz") == "ok"
    assert read_range() == before
    code, result = browser.exec_run([
        "node", "--input-type=module", "-e",
        """import {readFileSync} from 'node:fs'
        const src=readFileSync('/samples/films/film.mp4')
        for(const pos of [0, Math.floor(src.length/2), src.length-512]){
          const r=await fetch(process.argv[1],{headers:{Range:'bytes='+pos+'-'+(pos+511)}})
          if(r.status!==206||!Buffer.from(await r.arrayBuffer()).equals(src.subarray(pos,pos+512)))
            throw Error('Range mismatch')
        }""", "http://" + app.name + ":8787" + stream["url"],
    ])
    assert code == 0, result[:200]
    print("Offline Range verified at start, middle and end during database outage")
    pg.start()
    eventually(lambda: call("GetStatus", {})["database"], "connected")
    snapshot = {
        "action": "progress",
        "session": stream["session"],
        "sequence": 1,
        "position": 1,
        "elapsed": 1,
        "speed": 1,
    }
    assert call("WatchState", snapshot)["affected"] == 1
    assert not call("WatchState", snapshot).get("affected")
    assert (
        call("WatchState", {"action": "resume", "itemId": item})["records"][0][
            "position"
        ]
        == 1
    )
    assert call("ListTasks", {})["tasks"] == [row]
    # No collector is available here, even when the optional monitor ran earlier.
    if previous:
        app.stop(timeout=5)
        app = start("mymedia_test")
    else:
        app.restart(timeout=5)
    eventually(lambda: call("GetStatus", {})["database"], "connected")
    if previous:
        assert call("Catalog", {"libraryId": library["id"]})["items"][0]["id"] == item
        assert call("WatchState", {"action": "resume", "itemId": item})["records"][0]["position"] == 1
        print("Replacement OK: retained item and resume position")
    job = call("ManageTask", {"action": "scan", "id": library["id"]})["id"]
    eventually(lambda: call("ListTasks", {"id": job})["tasks"][0]["status"], "completed")
    assert json.loads(call("/manage/events"))["events"]
    report = call("/manage/diagnostics", None)
    assert password not in json.dumps(report)
    assert password.encode() not in app.logs()
    assert report["database"] == "connected" and report["logs"]["events"]
    assert any("/media/films" in path for path in report["directories"])
    stream = call("Playback", {"itemId": item, "player": "mpv", "device": "Docker"})
    assert read_range() == before
    print("No collector: restart, rescan, local diagnostics, logs and playback OK")
    print(
        "Release OK: isolated network, read-write media mount, offline Range, database restart, progress replay"
    )

    # Recreate the container against a second database with the original v1
    # schema. The first database and the media volume are untouched.
    upgrade = "mymedia_test_upgrade"
    code, result = pg.exec_run(["createdb", "-U", "postgres", upgrade])
    assert code == 0, result

    def sql(statement):
        code, result = pg.exec_run([
            "psql", "-U", "postgres", "-d", upgrade, "-At", "-v", "ON_ERROR_STOP=1",
            "-c", statement,
        ])
        assert code == 0, result
        return result.decode().strip()

    baseline = Path(__file__).resolve().parent / "fixtures/schema_v1.sql"
    sql(baseline.read_text())
    sql("INSERT INTO mymedia.settings(server_name, cache_gib) VALUES ('Existing', 1);"
        "INSERT INTO mymedia.upgrade_log(previous,target,build) VALUES(0,1,'baseline');"
        "INSERT INTO mymedia.favorite(kind,identity,name) VALUES('person','alex','Alex');"
        "CREATE TABLE mymedia.favorite_clock(test int)")
    original = app
    app = start(upgrade)
    eventually(lambda: call("GetStatus", {})["database"], "incompatible")
    app.stop(timeout=5)
    assert sql("SELECT version FROM mymedia.schema_version") == "1"
    assert sql("SELECT count(*) FROM mymedia.upgrade_log") == "1"
    sql("DROP TABLE mymedia.favorite_clock")
    app.start()
    eventually(lambda: call("GetStatus", {})["database"], "connected")
    assert sql("SELECT server_name FROM mymedia.settings") == "Existing"
    assert sql("SELECT identity FROM mymedia.favorite_clock") == "alex"
    migrations = Path(__file__).resolve().parents[1] / "server/migrations"
    latest = max(int(path.name.split("_", 1)[0]) for path in migrations.glob("*.sql"))
    targets = list(range(1, latest + 1))
    assert int(sql("SELECT version FROM mymedia.schema_version")) == targets[-1]
    assert list(map(int, sql("SELECT target FROM mymedia.upgrade_log ORDER BY id").splitlines())) == targets
    app = original
    assert read_range() == before
    print("Upgrade OK: rollback, retained favorites, original instance still streaming")
