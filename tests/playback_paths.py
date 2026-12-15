"""Check out-of-order playback, A/V timestamps and abandoned responses on loopback."""

import io
import shutil
import subprocess
import time
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import Request, urlopen

import av
import psutil
import psycopg
from harness import server, url, wait_for


def received(address, span=None, limit=None):
    headers = {"Range": "bytes=" + span} if span else {}
    with urlopen(Request(address, headers=headers), timeout=10) as response:
        assert response.status == (206 if span else 200)
        return response.read(limit)


def output_count(base):
    counters = dict(line.split() for line in received(base + "/metrics").decode().splitlines()
                    if line.startswith("mymedia_"))
    return int(counters["mymedia_playback_bytes_total"])


def verify_clocks(stream, start):
    first = {}
    for frame in stream.decode(video=0, audio=0):
        key = "video" if isinstance(frame, av.VideoFrame) else "audio"
        first.setdefault(key, frame.time)
        if len(first) == 2:
            break
    assert len(first) == 2 and abs(first["video"] - start) < 0.05, (first, start)
    delta = abs(first["video"] - first["audio"])
    assert delta < 0.08, first
    return delta


def idle(process):
    for _ in range(100):
        if not process.children(recursive=True):
            return
        time.sleep(0.05)
    raise AssertionError(process.children(recursive=True))


def exercise(api, film, item, mode, process):
    session = api("Playback", dict(player="apple", itemId=item, mode=mode))
    assert session["mode"] == mode
    endpoint = api.base + session["url"]
    if mode == "direct":
        source = film.read_bytes()
        for index in [0, len(source) // 2, len(source) - 8192]:
            assert received(endpoint, f"{index}-{index + 8191}") == source[index:index + 8192]
    else:
        playlist = received(endpoint).decode().splitlines()
        parts = [line for line in playlist if line.endswith(".ts")]
        assert len(parts) >= 5, parts
        base = endpoint.rsplit("/", 1)[0] + "/"

    idle(process)
    before = output_count(api.base)
    consumed = 0
    for index in (3, 1, 4, 2):
        address = endpoint if mode == "direct" else base + parts[index]
        span = f"{index * 100000}-" if mode == "direct" else None
        consumed += len(received(address, span, 4096))
    assert consumed == 4 * 4096
    idle(process)
    time.sleep(0.25)
    settled = output_count(api.base)
    time.sleep(0.25)
    assert settled == output_count(api.base)
    # Bytes emitted into HTTP, including socket buffers, not physical disk I/O.
    excess = settled - before - consumed
    assert excess >= 0
    if mode == "direct":
        assert excess < 4 * (film.stat().st_size - 400000)

    drift = []
    if mode == "direct":
        with av.open(endpoint, timeout=10) as stream:
            for index in (3, 1, 4, 0, 2):
                target = index * 4
                stream.seek(target * av.time_base)
                drift.append(verify_clocks(stream, target))
    else:
        for index in (3, 1, 4, 0, 2):
            with av.open(io.BytesIO(received(base + parts[index]))) as stream:
                drift.append(verify_clocks(stream, 1 + index * 4))
    api("WatchState", dict(action="close", session=session["session"]))
    idle(process)
    print(mode, "seeks", len(drift), "max AV delta ms", round(max(drift) * 1000, 2),
          "excess HTTP bytes over four cancellations", excess, "children", 0)


def scan_admission(api, db, film, item):
    api("UpdateSettings", dict(serverName="Paths", cacheGib=1, scanLimit=2))
    libraries = []

    def enqueue(index):
        target = film.parent.parent / f"load{index}"
        target.mkdir()
        # A fresh file keeps each real scan in its normal stability interval.
        shutil.copyfile(film, target / "copy.mp4")
        libraries.append(api("CreateLibrary", dict(
            name=target.name, roots=[str(target)], kind="movie", language="zh-CN",
        ))["id"])

    def counts():
        return db.execute(
            """SELECT count(*) FILTER (WHERE status='running'),
                      count(*) FILTER (WHERE status='completed')
                 FROM mymedia.scan WHERE library_id=ANY(%s::uuid[]) AND trigger_kind='initial'""",
            (libraries,),
        ).fetchone()

    def expect(running, completed):
        for _ in range(300):
            state = counts()
            if state == (running, completed):
                return
            time.sleep(0.05)
        raise AssertionError((state, running, completed))

    enqueue(0)
    enqueue(1)
    expect(2, 0)
    session = api("Playback", dict(itemId=item, mode="direct", player="apple"))
    assert received(api.base + session["url"], "0-31") == film.read_bytes()[:32]
    enqueue(2)
    enqueue(3)
    # In-flight scans may finish. New admissions drop from two to one.
    expect(1, 2)
    time.sleep(0.4)
    assert counts() == (1, 2)
    api("WatchState", dict(action="close", session=session["session"]))
    enqueue(4)
    expect(2, 2)
    expect(0, 5)
    print("Scan admissions 2 -> 1 -> 2, all five scans completed")


with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if (not __debug__ or not db.info.dbname.startswith("mymedia_test")
            or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]):
        raise RuntimeError("Use an empty mymedia_test database with assertions enabled")
    root = Path(tmp).resolve()
    folder = root / "media" / "movie"
    folder.mkdir(parents=True)
    film = folder / "Paths.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=960x540:rate=24",
        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-t", "24",
        "-c:v", "libx264", "-threads", "2", "-preset", "ultrafast", "-g", "96",
        "-sc_threshold", "0", "-c:a", "aac", "-movflags", "+faststart", str(film),
    ], check=True)
    with server(root, 1) as api:
        (process,) = psutil.Process().children()
        api("Configure", dict(serverName="Paths", cacheGib=1, apply=True))
        library = api("CreateLibrary", dict(kind="movie", name="Film", language="zh-CN",
                                             roots=[str(folder)]))["id"]
        wait_for(api, "completed")
        (item,) = api("Catalog", {"libraryId": library})["items"]
        for mode in ("direct", "remux", "audio"):
            exercise(api, film, item["id"], mode, process)
        scan_admission(api, db, film, item["id"])
