"""Run only inside the disposable offline container described in docs/v1.1.0验收.md."""

import errno
import hashlib
import http.client as http
import json
import os
import re
import socket
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import Request, urlopen


def check_sandbox():
    # Linux may also create a dormant sit0 tunnel in a network-less namespace.
    active = {
        name
        for _, name in socket.if_nameindex()
        if int(Path(f"/sys/class/net/{name}/flags").read_text(), 16) & 1
    }
    if not __debug__ or active != {"lo"}:
        raise RuntimeError("Use --network none and enable assertions")
    mounts = {
        row[1]: row[2]
        for row in (
            line.split() for line in Path("/proc/mounts").read_text().splitlines()
        )
    }
    for root in ("/lab", "/tiny"):
        if mounts.get(root) != "tmpfs" or any(Path(root).iterdir()):
            raise RuntimeError(f"{root} must be an empty tmpfs")
    if os.statvfs("/tiny").f_blocks * os.statvfs("/tiny").f_frsize != 1024**2:
        raise RuntimeError("Mount /tiny with size=1m")


check_sandbox()
os.chdir("/lab")
os.environ["HOME"] = "/lab"
os.environ["XDG_CONFIG_HOME"] = "/lab/cfg"
cfg = Path("/lab/cfg/qBittorrent/qBittorrent.conf")
cfg.parent.mkdir(parents=True)
cfg.write_text(r"""[Preferences]
WebUI\LocalHostAuth=false
WebUI\Address=127.0.0.1
WebUI\Port=19991
Connection\UPnP=false
[BitTorrent]
Session\DHTEnabled=false
Session\LSDEnabled=false
Session\PeXEnabled=false
""")
path = Path("/lab/data")
path.mkdir()
payload = path / "Coast.S02E07.mkv"
data = bytes(range(256)) * 4096


def bencode(x):
    if isinstance(x, bytes):
        return str(len(x)).encode() + b":" + x
    if isinstance(x, int):
        return b"i%de" % x
    return b"d" + b"".join(bencode(k) + bencode(x[k]) for k in sorted(x)) + b"e"


info = {
    b"name": payload.name.encode(),
    b"length": len(data),
    b"piece length": 16384,
    b"pieces": b"".join(
        hashlib.sha1(data[i : i + 16384]).digest() for i in range(0, len(data), 16384)
    ),
    b"private": 1,
}
key = hashlib.sha1(bencode(info)).hexdigest()


class Seed(BaseHTTPRequestHandler):
    transfers = 0

    def do_GET(self):
        if self.path != "/" + payload.name:
            return self.send_error(404)
        requested = self.headers.get("Range")
        if requested:
            bounds = re.fullmatch(r"bytes=(\d+)-(\d*)", requested)
            start = int(bounds[1])
            end = int(bounds[2] or len(data) - 1)
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(data)}")
        else:
            start, end = 0, len(data) - 1
            self.send_response(200)
        self.send_header("Content-Length", str(end - start + 1))
        self.send_header("Accept-Ranges", "bytes")
        self.end_headers()
        self.wfile.write(data[start : end + 1])
        Seed.transfers += 1


seed = ThreadingHTTPServer(("127.0.0.1", 0), Seed)
threading.Thread(target=seed.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{seed.server_port}/{payload.name}"
torrent = bencode(
    {
        b"info": info,
        b"announce": b"http://127.0.0.1:29009/announce",
        b"url-list": url.encode(),
    }
)


def call(route, body=None, ct="application/x-www-form-urlencoded"):
    r = Request(
        "http://127.0.0.1:19991/api/v2/" + route,
        body,
        {"Content-Type": ct, "Referer": "http://127.0.0.1:19991/"},
    )
    return urlopen(r, timeout=3).read()


def wait(fn):
    for i in range(200):
        try:
            if v := fn():
                return v
        except (OSError, IndexError) as error:
            if i % 25 == 0:
                print(error, proc.poll())
        time.sleep(0.2)
    raise AssertionError("timeout")


def start():
    global proc
    proc = subprocess.Popen(
        ["/app/qbittorrent-nox-lib2", "--confirm-legal-notice", "--webui-port=19991"],
        stdout=subprocess.DEVNULL,
    )
    print("qB", wait(lambda: call("app/version")))


def jobs():
    return json.loads(call("torrents/info"))


def stop():
    proc.terminate()
    proc.wait(timeout=30)


def submit(drop=False):
    body = b""
    for field, val in [
        ("savepath", str(path).encode()),
        ("tags", b"m4-7"),
        ("stopped", b"true"),
        ("torrents", torrent),
    ]:
        extra = (
            b'; filename="demo.torrent"\r\nContent-Type: application/x-bittorrent'
            if field == "torrents"
            else b""
        )
        body += (
            b'--boundary\r\nContent-Disposition: form-data; name="'
            + field.encode()
            + b'"'
            + extra
            + b"\r\n\r\n"
            + val
            + b"\r\n"
        )
    body += b"--boundary--\r\n"
    ct = "multipart/form-data; boundary=boundary"
    if not drop:
        return call("torrents/add", body, ct)

    accepted = []

    class Drop(BaseHTTPRequestHandler):
        def do_POST(self):
            answer = call(
                "torrents/add", self.rfile.read(int(self.headers["Content-Length"])), ct
            )
            accepted.extend(json.loads(answer)["added_torrent_ids"])
            print("committed before loss", answer)
            self.close_connection = True

    proxy = ThreadingHTTPServer(("127.0.0.1", 0), Drop)
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    try:
        urlopen(
            Request(
                f"http://127.0.0.1:{proxy.server_port}/tasks",
                body,
                {"Content-Type": ct},
            ),
            timeout=8,
        )
    except http.RemoteDisconnected:
        print("response dropped")
    else:
        raise AssertionError("expected loss")
    finally:
        proxy.shutdown()
        proxy.server_close()
    assert accepted == [key]


try:
    try:
        Path("/tiny/full").write_bytes(data * 2)
    except OSError as e:
        assert e.errno == errno.ENOSPC
    else:
        raise AssertionError("missing ENOSPC")
    Path("/tiny/full").unlink()
    Path("/tiny/retry").write_bytes(b"OK")
    print("ENOSPC, retry OK")
    start()
    assert not jobs()
    assert not payload.exists()
    submit(True)
    row = wait(lambda: jobs()[0])
    assert row["hash"] == key and row["tags"] == "m4-7", row
    print("accepted", row["state"], key)
    stop()
    try:
        jobs()
    except OSError:
        print("offline confirmed")
    else:
        raise AssertionError()
    start()
    wait(
        lambda: jobs()[0]["state"] in ("stoppedDL", "stoppedUP", "pausedDL", "pausedUP")
    )
    print("pause retained", jobs()[0]["state"])
    print("Explicit resume after restart", jobs()[0]["state"])
    call("torrents/start", urlencode({"hashes": key}).encode())
    wait(lambda: jobs()[0]["progress"] == 1)
    assert Seed.transfers > 0 and payload.read_bytes() == data
    print("Downloaded from loopback web seed", len(data))
    call("torrents/stop", urlencode({"hashes": key}).encode())
    wait(lambda: jobs()[0]["state"] == "stoppedUP")
    call("torrents/recheck", urlencode({"hashes": key}).encode())
    wait(lambda: jobs()[0]["progress"] == 1)
    try:
        submit()
    except HTTPError as error:
        assert error.code == 409
        print("duplicate refused", error.code)
    else:
        raise AssertionError("duplicate not refused")
    wait(lambda: jobs()[0]["state"] == "stoppedUP")
    rows = jobs()
    assert (
        len(rows) == 1
        and rows[0]["hash"] == key
        and rows[0]["progress"] == 1
        and rows[0]["state"] == "stoppedUP"
    )
    assert payload.read_bytes() == data
    print(
        "PASS interrupted response, restart, recheck and duplicate submission",
        jobs()[0]["state"],
    )
finally:
    seed.shutdown()
    seed.server_close()
    if "proc" in globals() and proc.poll() is None:
        stop()
