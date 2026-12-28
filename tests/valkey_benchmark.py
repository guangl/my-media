"""Isolated M8 benchmark. Requires a fresh test DB and Docker or a local valkey-server."""
import json
import os
import secrets
import socket
import statistics
import subprocess
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit
from urllib.request import urlopen

import psycopg
import valkey

from harness import server, url, wait_for


@contextmanager
def local_cache(binary):
    # Authenticate with a fresh password and check process identity before
    # writing any pressure keys, even if another process takes the free port.
    password = secrets.token_hex(24)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    address = f"valkey://:{password}@127.0.0.1:{port}"
    with tempfile.TemporaryDirectory() as directory:
        proc = subprocess.Popen([
            binary, "--bind", "127.0.0.1", "--port", str(port),
            "--requirepass", password, "--save", "", "--appendonly", "no",
            "--maxmemory", "8mb", "--maxmemory-policy", "noeviction",
        ], cwd=directory)
        try:
            with valkey.Valkey.from_url(address, socket_timeout=3) as cache:
                for _ in range(50):
                    if proc.poll() is not None:
                        raise RuntimeError("Local Valkey exited during startup")
                    try:
                        if cache.info("server")["process_id"] == proc.pid:
                            break
                    except valkey.ConnectionError:
                        time.sleep(.2)
                else:
                    raise RuntimeError("Local Valkey did not start")
                assert cache.config_get("maxmemory")["maxmemory"] == str(8 * 1024**2)
                yield cache, address
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


@contextmanager
def isolated_cache():
    if binary := os.getenv("MYMEDIA_TEST_VALKEY_SERVER"):
        with local_cache(binary) as fixture:
            yield fixture
        return
    # Only this throwaway instance accepts pressure writes. Do not consume any
    # Valkey URL from the environment, including the standard integration URL.
    container = subprocess.check_output([
        "docker", "run", "--rm", "-d", "--pull=never", "-p", "127.0.0.1::6379",
        "valkey/valkey:9-alpine", "valkey-server", "--save", "", "--maxmemory", "8mb",
        "--maxmemory-policy", "noeviction",
    ], text=True).strip()
    try:
        port = subprocess.check_output(["docker", "port", container, "6379/tcp"], text=True)
        host, number = port.strip().split(":")
        assert host == "127.0.0.1"
        address = f"valkey://{host}:{int(number)}"
        with valkey.Valkey.from_url(address, socket_timeout=3) as cache:
            for _ in range(50):
                try:
                    if cache.ping():
                        break
                except valkey.ConnectionError:
                    time.sleep(.2)
            assert cache.config_get("maxmemory")["maxmemory"] == str(8 * 1024**2)
            yield cache, address
    finally:
        subprocess.run(["docker", "stop", container], check=True)


class Source(BaseHTTPRequestHandler):
    requests = 0

    def log_message(self, *args):
        pass

    def do_GET(self):
        parts = urlsplit(self.path)
        assert parts.path == "/tmdb/search/tv"
        name = parse_qs(parts.query)["query"][0]
        Source.requests += 1
        body = json.dumps({"results": [{"id": 11, "name": name}]}).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(body)


def metrics(api):
    with urlopen(api.base + "/metrics", timeout=5) as response:
        return {k: float(v) for k, v in (line.split() for line in response.read().decode().splitlines()
                                         if line.startswith("mymedia_"))}


def measure(api, cache, enabled, method, requests):
    with closing(HTTPConnection(urlsplit(api.base).netloc, timeout=8)) as conn:
        def request(payload):
            conn.request("POST", "/mymedia.v1.SystemService/" + method,
                         json.dumps(payload).encode(),
                         {"Content-Type":"application/json","Connect-Protocol-Version":"1"})
            response = conn.getresponse()
            assert response.status == 200
            return json.loads(response.read())

        for payload in requests[:20]:
            request(payload)
        start = metrics(api)
        initial = cache.info()
        sources = Source.requests
        durations = []
        for payload in requests:
            before = time.perf_counter_ns()
            response = request(payload)
            durations.append((time.perf_counter_ns() - before) / 1e6)
            if method == "Candidates":
                assert response["matches"][0]["title"] == payload["title"]
            else:
                assert len(response["items"]) == 50
    final = cache.info()
    end = metrics(api)
    upstream = Source.requests - sources
    if method == "Candidates":
        assert (upstream < len(requests) / 2 if enabled else upstream == len(requests))
    durations.sort()
    print(json.dumps(dict(
        method=method, valkey=enabled, calls=len(requests), p50=statistics.median(durations),
        p95=durations[949], p99=durations[989], max=durations[-1],
        sql=end["mymedia_sql_queries_total"]-start["mymedia_sql_queries_total"],
        peak=end["mymedia_peak_resident_bytes"], upstream=upstream,
        # A Valkey key can be present but hold another digest in the same slot.
        candidate_hits=len(requests) - upstream if method == "Candidates" else None,
        valkey_bytes=[initial["used_memory"], final["used_memory"]],
        keyspace_hits=final["keyspace_hits"]-initial["keyspace_hits"],
        keyspace_misses=final["keyspace_misses"]-initial["keyspace_misses"],
    )), flush=True)


def pressure(api, cache, libs):
    request = dict(libraryId=libs[0], provider="tmdb", title="Pressure")
    def lookup():
        assert api("Candidates", request)["matches"][0]["title"] == "Pressure"
    cache.set("other:keep", "fixture", ex=300)
    cache.rpush("other:queue", *range(100))
    # Copy on the server so transient client input buffers do not cause
    # a rejected write before stored keys alone exceed maxmemory.
    cache.set("pressure:0", bytes(1536 * 1024), ex=120)
    cache.connection_pool.disconnect()
    for i in range(1, 20):
        try:
            assert cache.copy("pressure:0", f"pressure:{i}")
        except valkey.exceptions.OutOfMemoryError:
            break
    used = cache.info("memory")["used_memory"]
    assert used > 8 * 1024**2, used
    assert "已跳过" in api("Services", {"action": "valkey"})["result"]

    before = Source.requests
    lookup()
    lookup()
    assert Source.requests == before + 2

    def scan(library):
        job = api("ManageTask", {"action": "scan", "id": library})["id"]
        assert wait_for(api, "completed", job)["files"] == 1
        return job

    with ThreadPoolExecutor(max_workers=2) as pool:
        tasks = [pool.submit(scan, library) for library in libs]
        for i in range(100):
            assert cache.lpop("other:queue") == str(i).encode()
        assert len({t.result() for t in tasks}) == 2
    assert cache.get("other:keep") == b"fixture" and cache.ttl("other:keep") > 0
    assert "已跳过" in api("Services", {"action": "valkey"})["result"]
    cache.delete(*(f"pressure:{i}" for i in range(20)))
    assert "读写正常" in api("Services", {"action": "valkey"})["result"]
    before = Source.requests
    lookup()
    lookup()
    assert Source.requests == before + 1
    api("UpdateSettings", {"clearCache": True})
    lookup()
    assert Source.requests == before + 2
    assert not list(cache.scan_iter("mymedia:v1:probe:*"))
    keys = list(cache.scan_iter("mymedia:v1:candidates:*"))
    assert 0 < len(keys) <= 256 and all(0 < cache.ttl(k) <= 300 for k in keys)
    assert all(b"dummy" not in cache.get(k) for k in keys)

    print("pressure", used, cache.info("memory")["used_memory"], "scans=2 fifo=100 recovered", flush=True)


with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as temp:
    if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.library')"
    ).fetchone()[0]:
        raise RuntimeError("Expected empty disposable database")
    root = Path(temp).resolve()
    areas = [root / "media" / str(i) for i in range(3)]
    for area in areas:
        area.mkdir(parents=True)
    for area in areas[1:]:
        subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","testsrc2=s=128x80:d=2",
                        "-f","lavfi","-i","sine=duration=2","-c:v","libx264","-c:a","aac",
                        str(area/"FixtureSeries.S01E01.mp4")],check=True)
    with ThreadingHTTPServer(("127.0.0.1", 0), Source) as http, isolated_cache() as (cache, address):
        threading.Thread(target=http.serve_forever, daemon=True).start()
        print("PG", db.info.server_version, "Valkey", cache.info("server")["valkey_version"], flush=True)
        with server(root, 1, MYMEDIA_VALKEY_URL="") as api:
            api("Configure", dict(serverName="M8", apply=True, cacheGib=1))
            libs = []
            for i, area in enumerate(areas):
                libs.append(api("CreateLibrary", dict(name=f"test{i}", kind="series",
                                language="zh-CN", provider="local", roots=[str(area)]))["id"])
                wait_for(api, "completed")
            db.execute("""
              INSERT INTO mymedia.catalog(library_id,root,path,fingerprint,series,season,episode,year,
                       technical,problem,provider,meta_title)
              SELECT %s,%s,'sample-'||i,'fixture','节目'||(i/20),'1',(i%%20+1)::text,'2026',
                     '','','local','节目'||(i/20)
              FROM generate_series(1,1000) i
            """, (libs[0], str(areas[0])))
            db.execute("ANALYZE mymedia.catalog_item")
            for action in ("save", "verify_save", "remove"):
                api("Services", dict(provider="valkey", action=action, endpoint=address), 400)
            assert not db.execute("SELECT 1 FROM mymedia.services").fetchone()
        source = dict(MYMEDIA_FIXTURE_PORT=str(http.server_port), MYMEDIA_TMDB_API_KEY="dummy")
        with server(root, 1, **source, MYMEDIA_VALKEY_URL=address, MYMEDIA_CACHE_CANDIDATES="1") as api:
            result = api("Services", {"action":"valkey"})
            assert "读写正常" in result["result"]
            secret = urlsplit(address).password
            assert not secret or secret not in json.dumps(result)
            req = dict(libraryId=libs[0], provider="tmdb", title="Managed")
            before = Source.requests
            for _ in range(2):
                assert api("Candidates", req)["matches"][0]["title"] == "Managed"
            assert Source.requests == before + 1
        with server(root, 1, **source, MYMEDIA_VALKEY_URL="", MYMEDIA_CACHE_CANDIDATES="1") as api:
            assert "未启用" in api("Services", {"action":"valkey"})["result"]
            api("Candidates", req)
            assert Source.requests == before + 2
            print("Valkey environment, cache hits and disable on restart OK")
        pages = [dict(libraryId=libs[0], skipStats=True)] * 1000
        titles = [dict(libraryId=libs[0], provider="tmdb", title=f"Test{i%20}") for i in range(1000)]
        for enabled in [False, True]:
            with server(root, 1, **source,
                        MYMEDIA_CACHE_CANDIDATES="1" if enabled else "0", MYMEDIA_VALKEY_URL=address if enabled else "") as api:
                assert ("读写正常" if enabled else "未启用") in api("Services", {"action": "valkey"})["result"]
                if enabled:
                    api("Services", dict(action="test", provider="valkey", endpoint="valkey://127.0.0.1:1"))
                    api("Services", dict(action="remove", provider="valkey"), 400)
                time.sleep(2)
                measure(api, cache, enabled, "Candidates", titles)
                measure(api, cache, enabled, "Catalog", pages)
                if enabled:
                    pressure(api, cache, libs[1:])
        http.shutdown()
