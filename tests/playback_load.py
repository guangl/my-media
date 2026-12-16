"""Loopback direct-play test. Needs PyAV, psutil, psycopg, FFmpeg and an empty test DB."""

import argparse
import json
import math
import os
import shutil
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event
from urllib.request import Request, urlopen

import av
import psutil
import psycopg
from harness import server, url, wait_for


def require_running(jobs):
    # Surface worker failures during sampling, not after a 30-minute run.
    for job in jobs:
        if job.done():
            job.result()
            raise RuntimeError(
                "Playback load worker stopped before the end of the phase"
            )


def web(address, body=None):
    request = Request(
        address,
        None if body is None else json.dumps(body).encode(),
        {"Content-Type": "application/json"},
    )
    with urlopen(request, timeout=20) as response:
        return json.load(response)


def until(condition, timeout=15):
    start = time.monotonic()
    while not condition():
        if time.monotonic() - start > timeout:
            raise TimeoutError(condition)
        time.sleep(0.05)
    return round(time.monotonic() - start, 3)


def stats(values):
    ordered = sorted(values)
    return {
        name: round(1000 * ordered[math.ceil(len(values) * p) - 1], 2)
        for name, p in (("p50", 0.5), ("p95", 0.95), ("p99", 0.99), ("max", 1.0))
    }


def run(root, samples, seconds, mixed_seconds, mixed_samples, release):
    media = root / "media"
    films, batch = media / "films", media / "batch"
    films.mkdir(parents=True)
    batch.mkdir()
    video = films / "Load.2025.mp4"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440",
            "-t",
            "45",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-threads",
            "2",
            "-g",
            "24",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
            str(video),
        ],
        check=True,
    )
    small = root / "small.mp4"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-i",
            str(video),
            "-t",
            "1",
            "-c",
            "copy",
            str(small),
        ],
        check=True,
    )
    with server(root, 1, release=release) as api:
        (proc,) = psutil.Process().children()
        api("Configure", {"apply": True, "serverName": "Load", "cacheGib": 1})

        def library(path):
            return api(
                "CreateLibrary",
                {
                    "name": path.name,
                    "roots": [str(path)],
                    "kind": "movie",
                    "language": "zh-CN",
                },
            )["id"]

        def scan(lib):
            task = api("ManageTask", {"action": "scan", "id": lib})["id"]
            wait_for(api, "completed", task)

        lib = library(films)
        ingest = library(batch)
        scan(lib)

        def refresh():
            for i in range(12):
                shutil.copyfile(small, batch / f"Batch.{i:02}.mp4")

        def helpers():
            return [c.name() for c in proc.children(recursive=True) if c.is_running()]

        return exercise(
            api,
            video,
            lib,
            ingest,
            scan,
            refresh,
            helpers,
            lambda: proc.memory_info().rss / 2**20,
            samples,
            seconds,
            mixed_seconds,
            mixed_samples,
        )


def exercise(
    api,
    video,
    lib,
    ingest,
    scan,
    refresh,
    helpers,
    rss,
    samples,
    seconds,
    mixed_seconds,
    mixed_samples,
    *,
    order=(False, True),
    metrics=None,
    heartbeat=None,
):
    """Drive identical playback and background work on loopback or a test LAN."""
    if not __debug__ or not psycopg.conninfo.conninfo_to_dict(url).get(
        "dbname", ""
    ).startswith("mymedia_test"):
        raise RuntimeError("Need assertions and a disposable mymedia_test database")
    (item,) = api("Catalog", {"libraryId": lib})["items"]
    deep = api.base + "/manage/deep/" + lib
    digest = api.base + "/manage/duplicates/" + lib
    live = api.base + "/manage/playback"

    def play(download=False):
        return api(
            "Playback",
            {
                "itemId": item["id"],
                "player": "apple",
                "mode": "direct",
                "device": "Load",
                "download": download,
            },
        )

    def close(session):
        api("WatchState", {"action": "close", "session": session["session"]})

    def observe(label, duration, samples, workers):
        starts, seeks, progress = [], [], []
        opens, positions, decodes = [], [], []
        start = time.monotonic()
        for i in range(samples):
            require_running(workers)
            begin = time.monotonic()
            session = play()
            opens.append(time.monotonic() - begin)
            try:
                with av.open(api.base + session["url"], timeout=8) as stream:
                    frame = next(stream.decode(video=0))
                    assert frame.time < 0.1
                    starts.append(time.monotonic() - begin)
                    target = 2.5 + (i * 17) % 41
                    begin = time.monotonic()
                    stream.seek(int(target * av.time_base))
                    positions.append(time.monotonic() - begin)
                    frame = next(f for f in stream.decode(video=0) if f.time >= target)
                    assert frame.time - target < 0.05
                    seeks.append(time.monotonic() - begin)
                    decodes.append(seeks[-1] - positions[-1])
                    begin = time.monotonic()
                    api(
                        "WatchState",
                        {
                            "action": "progress",
                            "session": session["session"],
                            "position": target,
                            "elapsed": 1,
                            "sequence": 1,
                        },
                    )
                    progress.append(time.monotonic() - begin)
            finally:
                close(session)
            time.sleep(max(0, start + duration * (i + 1) / samples - time.monotonic()))

            if heartbeat and ((i + 1) % 10 == 0 or i + 1 == samples):
                heartbeat(
                    time.monotonic() - start,
                    label,
                    i + 1,
                    samples,
                    stats(starts),
                    stats(seeks),
                )

        def slowest(values):
            index = values.index(max(values))
            return {
                "sample": index + 1,
                "target_s": 2.5 + (index * 17) % 41,
                "session_ms": round(opens[index] * 1000, 2),
                "start_ms": round(starts[index] * 1000, 2),
                "position_ms": round(positions[index] * 1000, 2),
                "read_decode_ms": round(decodes[index] * 1000, 2),
                "seek_ms": round(seeks[index] * 1000, 2),
                "progress_ms": round(progress[index] * 1000, 2),
            }

        return {
            "phase": label,
            "slowest_start": slowest(starts),
            "slowest_seek": slowest(seeks),
            "samples": samples,
            "elapsed": round(time.monotonic() - start, 3),
            "session_ms": stats(opens),
            "position_ms": stats(positions),
            "read_decode_ms": stats(decodes),
            "start_ms": stats(starts),
            "seek_ms": stats(seeks),
            "progress_ms": stats(progress),
        }

    def steady(stop):
        frames = late = 0
        worst = 0
        session = play()
        try:
            while not stop.is_set():
                with av.open(api.base + session["url"], timeout=8) as stream:
                    base = None
                    for frame in stream.decode(video=0):
                        if stop.is_set():
                            break
                        if base is None:
                            base = time.monotonic() - frame.time
                        delta = time.monotonic() - base - frame.time
                        worst = max(worst, delta)
                        late += delta > 0.25
                        frames += 1
                        stop.wait(max(0, -delta))
        finally:
            close(session)
        return {
            "frames": frames,
            "late250ms": late,
            "worst_ms": round(worst * 1000, 2),
        }

    def downloads(stop):
        session = play(True)
        size = 0
        try:
            while not stop.is_set():
                with (
                    urlopen(api.base + session["url"], timeout=8) as reply,
                    video.open("rb") as src,
                ):
                    while not stop.is_set() and (block := reply.read(262144)):
                        assert block == src.read(len(block))
                        size += len(block)
                        stop.wait(0.05)
        finally:
            close(session)
        return {"download_bytes": size}

    def hashes(stop):
        count = 0
        with psycopg.connect(url, autocommit=True) as conn:
            while not stop.is_set():
                assert not web(digest, {})["done"]
                count += 1
                # Reverify only the generated test clip, bounding disk space.
                conn.execute(
                    "DELETE FROM mymedia.file_digest WHERE item_id=%s",
                    (item["id"],),
                )
                stop.wait(0.05)
        return {"hashes": count}

    def scans(stop):
        count = 0
        while not stop.is_set():
            refresh()
            scan(ingest)
            count += 1
        return {"scans": count}

    def status():
        return web(deep)[0]["status"]

    print(json.dumps({"clip_bytes": video.stat().st_size}), flush=True)
    phases = []
    for pressure in order:
        if pressure:
            (item,) = api("Catalog", {"libraryId": lib})["items"]
            # A cancelled previous run may have left the synthetic clip hashed.
            with psycopg.connect(url) as db:
                db.execute(
                    "DELETE FROM mymedia.file_digest WHERE item_id=%s",
                    (item["id"],),
                )
            web(
                deep,
                {"item": item["id"], "revision": int(item["revision"]), "delay": 0},
            )
            until(
                lambda: (
                    status() == "running"
                    and (
                        metrics().get("mymedia_subprocesses", 0) >= 1
                        if metrics
                        else "ffmpeg" in helpers()
                    )
                )
            )
        before = metrics() if metrics else {}
        stop = Event()
        with ThreadPoolExecutor(6) as pool:
            begin = time.monotonic()
            jobs = [pool.submit(steady, stop)]
            if pressure:
                jobs.extend(
                    pool.submit(work, stop) for work in (downloads, hashes, scans)
                )
                pause = pool.submit(until, lambda: status() == "queued")
            try:
                # Measure playback after the background streams have opened.
                until(lambda n=2 if pressure else 1: len(web(live)) >= n)
                result = observe(
                    "mixed" if pressure else "baseline",
                    mixed_seconds if pressure else seconds,
                    mixed_samples if pressure else samples,
                    jobs,
                )
                require_running(jobs)
                if pressure:
                    result["yield_s"] = pause.result()
                    assert status() == "queued"
            finally:
                stop.set()
            if pressure:
                resume = pool.submit(until, lambda: status() == "running")
            for job in jobs:
                result.update(job.result())
            assert not web(live)
            if pressure:
                assert min(result[k] for k in ("hashes", "scans", "download_bytes")) > 0
                result["resume_s"] = resume.result()
                result["finish_s"] = until(
                    lambda: status() == "done", 150 if metrics else 50
                )
            result["cleanup_s"] = until(lambda: not helpers())
            result["rss_mib"] = round(rss(), 1)
            result["total_s"] = round(time.monotonic() - begin, 3)
            if metrics:
                result["delta"] = {
                    key: round(value - before[key], 6)
                    for key, value in metrics().items()
                    if key in before
                    and any(
                        name in key
                        for name in (
                            "pool",
                            "sql_queries",
                            "cpu_seconds",
                            "playback_bytes",
                        )
                    )
                }
            print(json.dumps(result), flush=True)
            phases.append(result)
    assert not web(live) and not helpers()
    return phases


def check_budget(baseline, mixed):
    failures = []
    for metric, limit in (("start_ms", 1500), ("seek_ms", 800)):
        idle = baseline[metric]["p95"]
        loaded = mixed[metric]["p95"]
        if loaded > min(limit, idle * 1.2) or idle > limit:
            failures.append(f"{metric} P95 {idle} -> {loaded} ms")
    if mixed["late250ms"] or baseline["late250ms"]:
        failures.append("frames more than 250ms late")
    if failures:
        raise SystemExit("Playback budget exceeded: " + ", ".join(failures))
    print("Playback latency and frame timing within budget")


if __name__ == "__main__":
    # Exclude only the local test host. urllib can inherit a system proxy
    # on macOS even without HTTP_PROXY in the environment.
    bypass = os.getenv("no_proxy") or os.getenv("NO_PROXY", "")
    if bypass.strip() != "*":
        os.environ["no_proxy"] = ",".join(
            filter(None, [bypass, "127.0.0.1", "localhost"])
        )
    parser = argparse.ArgumentParser()
    parser.add_argument("--samples", type=int, default=30)
    parser.add_argument(
        "--seconds", type=float, default=10, help="Minimum seconds per phase"
    )
    parser.add_argument(
        "--mixed-seconds", type=float, help="Override duration of mixed phase only"
    )
    parser.add_argument(
        "--mixed-samples",
        type=int,
        help="Keep the same cadence for a longer mixed phase",
    )
    parser.add_argument(
        "--release", action="store_true", help="Use server/target/release/mymedia"
    )
    parser.add_argument(
        "--check-budget",
        action="store_true",
        help="Fail above 20%% P95 regression or absolute limits",
    )
    args = parser.parse_args()
    if args.mixed_samples is None:
        args.mixed_samples = args.samples
    if args.mixed_samples < 1 or (
        args.check_budget and min(args.samples, args.mixed_samples) < 30
    ):
        parser.error(
            "Need positive sample counts and at least 30 per phase for budget checks"
        )
    if args.mixed_seconds is None:
        args.mixed_seconds = args.seconds
    if not math.isfinite(args.mixed_seconds) or args.mixed_seconds < 4:
        parser.error("Need at least four seconds for the mixed phase")
    if args.samples < 1 or not math.isfinite(args.seconds) or args.seconds < 4:
        parser.error("Need at least one sample and four seconds per phase")
    with psycopg.connect(url) as db, TemporaryDirectory() as tmp:
        if (
            not __debug__
            or not db.info.dbname.startswith("mymedia_test")
            or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
        ):
            raise RuntimeError("Expected empty disposable mymedia_test database")
        phases = run(
            Path(tmp).resolve(),
            args.samples,
            args.seconds,
            args.mixed_seconds,
            args.mixed_samples,
            args.release,
        )
        if args.check_budget:
            check_budget(*phases)
