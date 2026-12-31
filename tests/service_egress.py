"""Loopback-only probes for the real, independently built Connect services."""
import base64
import gzip
import json
import os
import secrets
import signal
import socket
import subprocess
import threading
import time
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
TOKEN = secrets.token_hex(20)
ADAPTER = "mymedia.integrations.v1.IntegrationsService/Execute"


@contextmanager
def peer(name, *, binary=None, **settings):
    folder = "subscriptions" if name == "discovery" else name
    default = ROOT / f"server/{folder}/target/debug/mymedia-{name}"
    binary = binary or os.getenv(f"MYMEDIA_TEST_{name.upper()}_BIN") or default
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    bind = f"127.0.0.1:{port}"
    args = [binary, "serve", bind] if name == "subtitles" else [binary]
    env = {k: v for k, v in os.environ.items() if k in ("PATH", "HOME", "TMPDIR", "LLVM_PROFILE_FILE")}
    if name == "integrations" and os.getenv("MYMEDIA_ADAPTER_HARNESS"):
        args = [binary, "--exact", "tests::serve_loopback"]
        env["MYMEDIA_TEST_SERVE_ADAPTER"] = "1"
    env.update(settings, MYMEDIA_BIND=bind)
    with subprocess.Popen(args, env=env) as process:
        try:
            for _ in range(150):
                if process.poll() is not None:
                    raise RuntimeError(f"{name} exited before listening")
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=1):
                        break
                except OSError:
                    time.sleep(0.04)
            else:
                raise RuntimeError(f"{name} startup timed out")
            yield f"http://{bind}"
        finally:
            if process.poll() is None:
                if name == "integrations":
                    process.send_signal(signal.SIGINT)
                else:
                    process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    raise
                if name == "integrations":
                    assert process.returncode == 0


def call(url, method, message, *, token=TOKEN, status=200, **headers):
    req = Request(f"{url}/{method}", json.dumps(message).encode(), {
        "Content-Type": "application/json", "Connect-Protocol-Version": "1",
        "Authorization": f"Bearer {token}", **headers,
    })
    try:
        with urlopen(req, timeout=20) as res:
            assert res.status == status
            return json.load(res), res.headers
    except HTTPError as error:
        assert error.code == status, (error.code, error.read())
        return None, error.headers


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        self.server.seen.append((self.path, self.headers, body))
        # A second anonymous probe must observe a newly unavailable source.
        if self.path == "/Bangumi/v0/subjects/253" and any(
            path == self.path for path, _, _ in self.server.seen[:-1]
        ):
            self.send_error(503)
            return
        if self.path == "/disconnect":
            self.close_connection = True
            return
        if self.path in ("/oversized", "/incomplete"):
            self.send_response(200)
            self.send_header("Content-Length", str((20 << 20) + 1))
            self.end_headers()
            if self.path == "/oversized":
                self.wfile.write(bytes((20 << 20) + 1))
            return
        data = {
            "/Bangumi/v0/subjects/253": b'{"id":253}',
            "/images/private.jpg": b"\xff\xd8\xff",
            "/movie.zh.srt": b"1\n00:00:01,000 --> 00:00:03,000\nHello\n\n",
            "/api/v2/auth/login": b"Ok.",
            "/release": b'{"tag_name":"v9.1.0","body":"fixture"}',
        }.get(self.path, b"[]")
        self.send_response(302 if self.path == "/redirect" else 200)
        self.send_header("Content-Type", "application/json")
        if self.path == "/redirect":
            self.send_header("Location", "/never")
        if self.path.endswith("/login"):
            self.send_header("Set-Cookie", "SID=one; Path=/; HttpOnly")
            self.send_header("Set-Cookie", "QBT_SID_v2=two; Path=/")
            self.send_header("Set-Cookie", "unrelated=drop")
            self.send_header("Set-Cookie", "SID=\xff")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_POST = do_GET
    do_DELETE = do_GET


def adapters(base, seen):
    with peer("integrations", MYMEDIA_INTEGRATIONS_TOKEN=TOKEN, QB_URL=base, QB_USER="account",
              MYMEDIA_QBITTORRENT_URL=base, MYMEDIA_QBITTORRENT_USERNAME="reader",
              QB_PASSWORD="secret", MYMEDIA_NOVEL_ORIGINS=base, MYMEDIA_RELEASE_URL=base + "/release",
              MYMEDIA_APPRISE_KEY="demo", MYMEDIA_APPRISE_URL=base, WEBHOOK=base + "/redirect",
              WEBHOOK_AUTHORIZATION="external", XUNLEI_URL=base, XUNLEI_API_KEY="xl",
              MYMEDIA_METADATA_TRANSLATION_URL=base + "/translate",
              MYMEDIA_METADATA_TRANSLATION_TOKEN="upstream") as url:
        def rpc(op, verb="POST", **options):
            return call(url, ADAPTER, {"operation": op, "verb": verb}, **options)
        with urlopen(url + "/health", timeout=5) as probe:
            assert probe.read() == b"ok"
        rpc("notify", token="wrong", status=401)
        rpc("notify", "invalid verb", status=400)
        call(url, ADAPTER, {"operation": "notify", "verb": "POST",
                            "payload": base64.b64encode(bytes((20 << 20) + 1)).decode()}, status=400)
        for invalid in ("qb/api/v2/app/shutdown", "https://example.org", "xunlei/v1/tasks/../pause"):
            rpc(invalid, status=400)
        assert not seen
        result, _ = rpc("release", "GET")
        assert json.loads(base64.b64decode(result["payload"]))["tag_name"] == "v9.1.0"
        assert result["mediaType"] == "application/json"
        assert "Authorization" not in seen[-1][1]
        call(url, ADAPTER, {"operation": "novel", "verb": "GET", "query": base + "/novel?id=3"})
        assert seen[-1][0] == "/novel?id=3" and "Authorization" not in seen[-1][1]
        call(url, ADAPTER, {"operation": "novel", "verb": "GET", "query": "http://localhost/other"}, status=400)
        result, headers = rpc("qb/api/v2/auth/login")
        assert "SID=one" in headers["Set-Cookie"] and b"username=account" in seen[-1][2]
        cookies = headers.get_all("Set-Cookie")
        assert len(cookies) == 2 and "QBT_SID_v2=two" in cookies[1]
        rpc("protection/api/v2/auth/login")
        assert b"username=reader" in seen[-1][2]
        rpc("qb/api/v2/torrents/info", "GET")
        assert not seen[-1][1].get("Cookie")
        rpc("qb/api/v2/torrents/info", "GET", Cookie="SID=one")
        assert seen[-1][1]["Cookie"] == "SID=one"
        for op, verb, query, status in (
            ("qb/api/v2/torrents/files", "GET", "hash=123", 200),
            ("qb/api/v2/app/version", "GET", "bad", 400),
            ("release", "GET", "bad", 400),
            ("xunlei/v1/tasks", "POST", "bad", 400),
            ("xunlei/v1/tasks/abc", "DELETE", "bad", 400),
            ("xunlei/v1/tasks/abc", "DELETE", "delete_files=true", 200),
        ):
            call(url, ADAPTER, {"operation": op, "verb": verb, "query": query}, status=status)
            if status == 200:
                assert seen[-1][0].endswith("?" + query)
        rpc("xunlei/v1/device", "GET")
        assert "Idempotency-Key" not in seen[-1][1]
        call(url, ADAPTER, {"operation": "notify", "verb": "POST", "mediaType": "application/json",
                            "payload": base64.b64encode(b"{}").decode()})
        assert seen[-1][1]["Content-Type"] == "application/json" and seen[-1][2] == b"{}"
        assert seen[-1][0] == "/notify/demo"
        rpc("translate")
        assert seen[-1][1]["Authorization"] == "Bearer upstream"
        rpc("xunlei/v1/tasks", **{"Idempotency-Key": "retry"})
        assert seen[-1][1]["Idempotency-Key"] == "retry"
        assert seen[-1][1]["Authorization"] == "Bearer xl"
        result, _ = rpc("webhook")
        assert result["status"] == 302 and seen[-1][0] == "/redirect"
        assert seen[-1][1]["Authorization"] == "external"


def adapter_failures(base, seen):
    before = len(seen)
    with peer("integrations", MYMEDIA_INTEGRATIONS_TOKEN=TOKEN, QB_URL=base,
              MYMEDIA_QBITTORRENT_URL=base + "?unsafe", MYMEDIA_RELEASE_URL="file:///x",
              MYMEDIA_METADATA_TRANSLATION_URL=base, WEBHOOK=base + "/incomplete") as url:
        for op, verb in (("notify", "POST"), ("translate", "POST"), ("release", "GET"),
                         ("xunlei/v1/device", "GET"), ("protection/api/v2/auth/login", "POST")):
            call(url, ADAPTER, {"operation": op, "verb": verb}, status=503)
        result, _ = call(url, ADAPTER, {"operation": "qb/api/v2/auth/login", "verb": "POST"})
        assert result["status"] == 200 and len(seen) == before
        call(url, ADAPTER, {"operation": "webhook", "verb": "POST"}, status=503)
        assert "Authorization" not in seen[-1][1]
    with peer("integrations", MYMEDIA_INTEGRATIONS_TOKEN=TOKEN, WEBHOOK=base + "/oversized",
              MYMEDIA_RELEASE_URL=base + "/disconnect", QB_URL=base + "#bad", XUNLEI_URL=base.replace(
                  "http://", "http://user@"), MYMEDIA_APPRISE_KEY="x",
              MYMEDIA_APPRISE_URL=base.replace("http://", "http://:pwd@")) as url:
        for op, verb in (("webhook", "POST"), ("release", "GET"), ("notify", "POST"),
                         ("qb/api/v2/auth/login", "POST"), ("xunlei/v1/device", "GET")):
            call(url, ADAPTER, {"operation": op, "verb": verb}, status=503)


def services(base, seen):
    with peer("metadata", MYMEDIA_METADATA_TOKEN=TOKEN, MYMEDIA_FIXTURE_PORT=base.rsplit(":", 1)[1]) as url:
        validate = "mymedia.metadata.v1.MetadataService/Validate"
        call(url, validate, {"provider": "bangumi"})
        call(url, validate, {"provider": "bangumi"}, status=400)
        assert [r[0] for r in seen[-2:]] == ["/Bangumi/v0/subjects/253"] * 2
        method = "mymedia.metadata.v1.MetadataService/Transfer"
        req = {"queryJson": json.dumps({"Asset": "https://pics.dmm.co.jp/private.jpg"})}
        call(url, method, req, status=401, token="wrong")
        for _ in range(2):
            data, _ = call(url, method, req)
            assert json.loads(gzip.decompress(base64.b64decode(data["data"]))) == [255, 216, 255]
        assert [r[0] for r in seen[-2:]] == ["/images/private.jpg"] * 2
        missing = {"queryJson": json.dumps({"Asset": "https://pics.dmm.co.jp/absent.jpg"})}
        data, _ = call(url, method, missing)
        assert json.loads(gzip.decompress(base64.b64decode(data["data"]))) is None
    with peer("subtitles", MYMEDIA_SUBTITLES_TOKEN=TOKEN, MYMEDIA_SUBTITLE_MIRROR=base) as url:
        method = "mymedia.subtitles.v1.SubtitlesService/Material"
        req = {"queryJson": json.dumps({"Mirror": [0, "movie.zh.srt"]})}
        call(url, method, req, status=401, token="wrong")
        data, _ = call(url, method, req)
        assert b"Hello" in base64.b64decode(data["data"])
        for unsafe in ({"Mirror": [0, "../movie.zh.srt"]}, {"Archive": "//example.com"}, {"Private": "/bad"}):
            call(url, method, {"queryJson": json.dumps(unsafe)}, status=503)
    with peer("discovery", TOKEN=TOKEN) as url:
        method = "mymedia.subscriptions.v1.SubscriptionsService/Execute"
        req = {"action": "query", "parametersJson": json.dumps({"query": {"Pack": {}}})}
        call(url, method, req, token="wrong", status=401)
        data, _ = call(url, method, req)
        assert json.loads(data["resultJson"]) is None
        call(url, method, {"action": "download", "parametersJson": "{}"}, status=400)
        labels = {"action": "query", "parametersJson": json.dumps({"query": "Labels"})}
        data, _ = call(url, method, labels)
        assert json.loads(data["resultJson"]) == ["Wikidata · Torrents.csv", "TVmaze · Torrents.csv"]
    with peer("discovery", TOKEN=TOKEN, TMDB_API_KEY="fixture-key") as url:
        data, _ = call(url, method, labels)
        assert json.loads(data["resultJson"]) == ["TMDB · Torrents.csv"] * 2


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as fixture:
        fixture.seen = []
        thread = threading.Thread(target=fixture.serve_forever, daemon=True)
        thread.start()
        origin = f"http://127.0.0.1:{fixture.server_port}"
        try:
            adapters(origin, fixture.seen)
            print("SCENARIO adapters.authenticated_operations")
            adapter_failures(origin, fixture.seen)
            print("SCENARIO adapters.fail_closed")
            if not os.getenv("MYMEDIA_ADAPTER_ONLY"):
                services(origin, fixture.seen)
        finally:
            fixture.shutdown()
            thread.join()
    print("Loopback RPC checks passed")
