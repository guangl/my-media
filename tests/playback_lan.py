"""Run the direct-play comparison on an existing, isolated NAS test instance.

Set MYMEDIA_TEST_DATABASE_URL to the dedicated mymedia_test_* database. The
remote test root must contain small.mp4, media/Load/Load.2025.mp4 and media/Batch.
Only the twelve synthetic Batch copies may be replaced. Requires Python 3 on
the NAS and the same local dependencies as playback_load.py.
"""

import argparse
import hashlib
import ipaddress
import json
import os
import re
import shlex
import subprocess
import time
from pathlib import Path, PurePosixPath
from urllib.parse import urlsplit
from urllib.request import Request, urlopen

import psycopg

# Run without sudo. Keep writes relative to the checked directory descriptor.
# Never truncate an existing file or follow a link in the scratch directory.
REFRESH = """
import hashlib, os, secrets, stat, sys
from pathlib import Path

root = Path(sys.argv[1])
batch = root / "media/Batch"
clip = root / "media/Load/Load.2025.mp4"
small = root / "small.mp4"
names = ["Batch.%d.mp4" % i for i in range(1, 13)]
for path in (batch, small, clip):
    if path.resolve(strict=True) != path:
        raise SystemExit("Refusing symlink in test paths")
if not small.is_file() or not clip.is_file() or not 0 < small.stat().st_size <= 2**20:
    raise SystemExit("Invalid synthetic media")
if sys.argv[2] == "check":
    if not 0 < clip.stat().st_size <= 64 * 2**20:
        raise SystemExit("Invalid load clip size")
    if hashlib.sha256(clip.read_bytes()).hexdigest() != sys.argv[3]:
        raise SystemExit("Load clip differs from local reference")
data = small.read_bytes()
fingerprint = hashlib.sha256(data).hexdigest()
if sys.argv[2] == "refresh" and fingerprint != sys.argv[3]:
    raise SystemExit("Synthetic scan source changed")
directory = os.open(batch, os.O_DIRECTORY | os.O_NOFOLLOW)
if set(os.listdir(directory)) - set(names):
    raise SystemExit("Unexpected files in Batch")
for name in os.listdir(directory):
    info = os.stat(name, dir_fd=directory, follow_symlinks=False)
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size != len(data):
        raise SystemExit("Unexpected Batch entry")
    with os.fdopen(os.open(name, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=directory), "rb") as f:
        if f.read(len(data) + 1) != data:
            raise SystemExit("Refusing to replace non-test content")
if sys.argv[2] == "check":
    print(fingerprint)
else:
    for name in names:
        temp = "." + secrets.token_hex(12) + ".part"
        fd = os.open(temp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644, dir_fd=directory)
        try:
            with os.fdopen(fd, "wb") as f:
                os.fchmod(f.fileno(), 0o644)
                f.write(data)
            os.replace(temp, name, src_dir_fd=directory, dst_dir_fd=directory)
        finally:
            try:
                os.unlink(temp, dir_fd=directory)
            except FileNotFoundError:
                pass
"""


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", required=True, help="http://LAN-IP:published-port")
    parser.add_argument("--ssh", required=True, help="SSH destination for the NAS")
    parser.add_argument("--container", required=True, help="Dedicated test container")
    parser.add_argument("--root", required=True, help="Absolute NAS test directory")
    parser.add_argument(
        "--video", required=True, type=Path, help="Local reference clip"
    )
    parser.add_argument("--docker", default="docker", help="NAS Docker executable")
    parser.add_argument(
        "--sudo", action="store_true", help="Use sudo -n for Docker only"
    )
    parser.add_argument("--reverse", action="store_true", help="Run mixed load first")
    duration = parser.add_mutually_exclusive_group()
    duration.add_argument(
        "--short-baseline",
        action="store_true",
        help="Run a 3-minute baseline with the full 30-minute load",
    )
    duration.add_argument(
        "--smoke", action="store_true", help="Only 30 samples per phase"
    )
    parser.add_argument(
        "--preflight",
        action="store_true",
        help="Validate the fixture without running or writing",
    )
    args = parser.parse_args()
    base = urlsplit(args.base)
    if not (
        base.scheme == "http"
        and base.hostname
        and base.port
        and args.base == f"http://{base.hostname}:{base.port}"
        and ipaddress.IPv4Address(base.hostname).is_private
    ):
        parser.error(
            "--base must be an HTTP origin with private IPv4 and explicit port"
        )
    root = PurePosixPath(args.root)
    if (
        not root.is_absolute()
        or ".." in root.parts
        or str(root) != args.root
        or not re.fullmatch(r"mymedia[-_][A-Za-z0-9_-]+", root.name)
    ):
        parser.error("Use an absolute test root named mymedia-* or mymedia_*")
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]*", args.container):
        parser.error("Invalid container name")
    if args.docker != "docker" and not re.fullmatch(r"/[\w./-]+/docker", args.docker):
        parser.error("Use docker or an absolute path to docker")
    if not args.video.is_file() or not 0 < args.video.stat().st_size <= 64 * 2**20:
        parser.error("Invalid local reference clip")
    return args


def remote(args, *command, script=None):
    return subprocess.check_output(
        [
            "ssh",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=5",
            "--",
            args.ssh,
            shlex.join(command),
        ],
        input=script,
        text=True,
        timeout=25,
    ).strip()


def docker(args, *command):
    prefix = ["sudo", "-n"] if args.sudo else []
    return remote(args, *prefix, args.docker, *command)


def check_container(args):
    base = urlsplit(args.base)
    template = "{{json .Mounts}}\n{{json .NetworkSettings.Ports}}\n{{.State.Pid}}"
    mounts, ports, pid = docker(
        args, "inspect", "--type", "container", "--format", template, args.container
    ).splitlines()
    bindings = json.loads(ports).get("8787/tcp") or []
    if int(pid) <= 0 or not any(
        b["HostIp"] in ("0.0.0.0", base.hostname) and b["HostPort"] == str(base.port)
        for b in bindings
    ):
        raise ValueError("Test service does not match container port")
    media = [
        m
        for m in json.loads(mounts)
        if m["Destination"] == "/media" or m["Destination"].startswith("/media/")
    ]
    if (
        len(media) != 1
        or media[0]["Destination"] != "/media"
        or not media[0]["RW"]
        or media[0]["Source"] != args.root + "/media"
    ):
        raise ValueError("Expected one read-write test media mount")
    return pid


def check_libraries(api, url):
    dbname = psycopg.conninfo.conninfo_to_dict(url).get("dbname", "")
    if not re.fullmatch(r"mymedia_test_[a-zA-Z0-9_]+", dbname):
        raise ValueError("Require a separate mymedia_test_* database")
    libraries = api("ListLibraries")["libraries"]
    ids = {lib["name"]: lib["id"] for lib in libraries}
    if len(libraries) != 2 or ids.keys() != {"Load", "Batch"}:
        raise ValueError("Expected exactly the Load and Batch test libraries")
    for lib in libraries:
        if lib["kind"] != "movie" or lib["roots"] != ["/media/" + lib["name"]]:
            raise ValueError("Unexpected library configuration")
    (item,) = api("Catalog", {"libraryId": ids["Load"]})["items"]
    with psycopg.connect(url, connect_timeout=5) as db:
        db.read_only = True
        if db.info.dbname != dbname:
            raise ValueError("Unexpected database name")
        rows = db.execute("SELECT name, id::text FROM mymedia.library").fetchall()
        if (
            dict(rows) != ids
            or not db.execute(
                "SELECT 1 FROM mymedia.catalog WHERE library_id = %s AND id = %s "
                "AND path = '/media/Load/Load.2025.mp4'",
                (ids["Load"], item["id"]),
            ).fetchone()
        ):
            raise ValueError("API and database test fixtures do not match")
    return ids["Load"], ids["Batch"]


def main():
    args = arguments()
    if not os.getenv("MYMEDIA_TEST_DATABASE_URL"):
        raise SystemExit("Set MYMEDIA_TEST_DATABASE_URL to the dedicated test database")
    from playback_load import exercise, until
    from playback_report import evaluate

    if not __debug__:
        raise SystemExit("Run Python with assertions enabled")
    bypass = os.getenv("no_proxy") or os.getenv("NO_PROXY", "")
    if bypass.strip() != "*":
        os.environ["no_proxy"] = ",".join(
            filter(None, (bypass, urlsplit(args.base).hostname))
        )

    def api(method, data=None):
        request = Request(
            args.base + "/mymedia.v1.SystemService/" + method,
            json.dumps(data or {}).encode(),
            {"Content-Type": "application/json", "Connect-Protocol-Version": "1"},
        )
        with urlopen(request, timeout=20) as response:
            return json.load(response)

    api.base = args.base
    pid = check_container(args)
    lib, ingest = check_libraries(api, os.environ["MYMEDIA_TEST_DATABASE_URL"])
    source = remote(
        args,
        "python3",
        "-",
        args.root,
        "check",
        hashlib.sha256(args.video.read_bytes()).hexdigest(),
        script=REFRESH,
    )

    def refresh():
        remote(args, "python3", "-", args.root, "refresh", source, script=REFRESH)

    def scan(library):
        task = api("ManageTask", {"action": "scan", "id": library})["id"]
        until(
            lambda: any(
                t["id"] == task and t["status"] == "completed"
                for t in api("ListTasks", {"id": task}).get("tasks", [])
            ),
            90,
        )

    def helpers():
        rows = docker(args, "top", args.container, "-eo", "pid,comm").splitlines()[1:]
        processes = dict(row.split(maxsplit=1) for row in rows)
        if pid not in processes:
            raise RuntimeError("Test container restarted")
        return [name for key, name in processes.items() if key != pid]

    def metrics():
        with urlopen(args.base + "/metrics", timeout=10) as response:
            lines = response.read().decode().splitlines()
        return {
            line.split()[0]: float(line.split()[1])
            for line in lines
            if not line.startswith("#") and "{" not in line and len(line.split()) == 2
        }

    def rss():
        return round(metrics()["mymedia_resident_bytes"] / 2**20, 1)

    if args.preflight:
        helpers()
        rss()
        print("Test fixture checks passed")
        return

    deadline = time.monotonic() + 300

    def heartbeat(elapsed, label, completed, total, start_stats, seek_stats):
        nonlocal deadline
        now = time.monotonic()
        if now >= deadline:
            print(
                json.dumps(
                    {
                        "progress": label,
                        "completed": completed,
                        "total": total,
                        "elapsed": round(elapsed, 2),
                        "start_ms": start_stats,
                        "seek_ms": seek_stats,
                    }
                ),
                flush=True,
            )
            deadline += 300

    samples = 30 if args.smoke else 1200
    baseline = 120 if args.short_baseline else samples
    seconds = samples * 1.5
    # An overlapping wired or wireless run would invalidate both samples.
    # The session lock is released automatically on disconnect.
    with psycopg.connect(
        os.environ["MYMEDIA_TEST_DATABASE_URL"], autocommit=True
    ) as db:
        if not db.execute(
            "SELECT pg_try_advisory_lock(hashtext('mymedia.playback_lan'))"
        ).fetchone()[0]:
            raise SystemExit("A playback comparison is already running")
        if helpers() or metrics().get("mymedia_subprocesses", 0):
            raise SystemExit("The test service still has active media workers")
        phases = exercise(
            api,
            args.video,
            lib,
            ingest,
            scan,
            refresh,
            helpers,
            rss,
            baseline,
            baseline * 1.5,
            seconds,
            samples,
            order=(True, False) if args.reverse else (False, True),
            metrics=metrics,
            heartbeat=heartbeat,
        )
    errors = evaluate(phases, smoke=args.smoke)
    if errors:
        raise SystemExit("\n".join(errors))
    print("Smoke integrity passed" if args.smoke else "Playback budget passed")


if __name__ == "__main__":
    main()
