"""Exercise the standalone service against the exact same sources as embedded queries."""

import os
import secrets
import signal
import socket
import subprocess
import time
from pathlib import Path
from contextlib import contextmanager
from urllib.request import urlopen


@contextmanager
def metadata_service(fixture_port, **model):
    binary = os.getenv("MYMEDIA_TEST_METADATA_BIN")
    if model and not binary:
        binary = Path(__file__).resolve().parents[1] / "server/metadata/target/debug/mymedia-metadata"
    if not binary:
        yield {"MYMEDIA_METADATA_URL": "", "MYMEDIA_METADATA_TOKEN": ""}
        return
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        bind = f"127.0.0.1:{sock.getsockname()[1]}"
    address = f"http://{bind}"
    token = secrets.token_hex(24)
    env = {k: v for k, v in os.environ.items() if not k.startswith("MYMEDIA_")}
    env.update(
        **model,
        MYMEDIA_BIND=bind,
        MYMEDIA_FIXTURE_PORT=str(fixture_port),
        MYMEDIA_METADATA_TOKEN=token,
        MYMEDIA_TMDB_API_KEY="fixture",
        MYMEDIA_BANGUMI_TOKEN="fixture",
    )
    with subprocess.Popen([binary], env=env) as process:
        try:
            for _ in range(100):
                if process.poll() is not None:
                    raise RuntimeError("Metadata service exited during startup")
                try:
                    with urlopen(address + "/health", timeout=1) as response:
                        assert response.status == 204
                    break
                except OSError:
                    time.sleep(0.05)
            else:
                raise RuntimeError("Metadata service did not start")
            yield {"MYMEDIA_METADATA_URL": address, "MYMEDIA_METADATA_TOKEN": token}
        finally:
            if process.poll() is None:
                process.send_signal(signal.SIGINT)
                try:
                    process.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    process.kill()
