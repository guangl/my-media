"""Start a disposable server with an explicit database choice, including setup mode."""

import json
import os
import signal
import socket
import subprocess
import time
from contextlib import contextmanager
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

repo = Path(__file__).resolve().parents[1]


@contextmanager
def server(root, number, *, database_url, port=0, release=False, **overrides):
    if not port:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
    bind = f"127.0.0.1:{int(port)}"
    env = dict(
        os.environ,
        MYMEDIA_DATA_DIR=str(root / str(number)),
        MYMEDIA_MEDIA_ROOT=str(root / "media"),
        MYMEDIA_DATABASE_URL=database_url,
        MYMEDIA_BIND=bind,
        MYMEDIA_RELEASE_URL="",
        MYMEDIA_ANIME_SYNC="0",
        MYMEDIA_IMDB_SYNC="0",
        MYMEDIA_SCAN_RETRIES="1",
        MYMEDIA_SCAN_RETRY_SECONDS="2",
    )
    env.pop("MYMEDIA_CACHE_DIR", None)
    env.update(overrides)
    profile = "release" if release else "debug"
    p = subprocess.Popen([repo / "server/target" / profile / "mymedia"], cwd=repo, env=env)
    try:

        def call(method, data=None, expected=200, origin=None, *, response_sizes=None):
            headers = {
                "Content-Type": "application/json",
                "Connect-Protocol-Version": "1",
            }
            if origin:
                headers["Origin"] = origin
            req = Request(
                f"http://{bind}/mymedia.v1.SystemService/{method}",
                json.dumps(data or {}).encode(),
                headers,
            )
            try:
                with urlopen(req, timeout=8) as r:
                    assert expected == r.status
                    if response_sizes is not None:
                        payload = r.read()
                        response_sizes.append(len(payload))
                        return json.loads(payload)
                    return json.load(r)
            except HTTPError as e:
                assert expected == e.code, (e.code, e.read())

        for _ in range(100):
            try:
                with urlopen(f"http://{bind}/healthz", timeout=1) as r:
                    assert r.read() == b"ok"
                break
            except OSError:
                time.sleep(0.05)
        else:
            raise RuntimeError("server never started")
        call.base = f"http://{bind}"
        call.pid = p.pid
        call.kill = p.kill
        yield call
    finally:
        if p.poll() is None:
            p.send_signal(signal.SIGINT)
            try:
                p.wait(timeout=4)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
