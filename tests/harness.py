"""Shared test harness for isolated local services."""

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
url = os.environ["MYMEDIA_TEST_DATABASE_URL"]
if not url.startswith(("postgresql://", "postgres://")):
    raise ValueError(
        "Use a complete PostgreSQL URL including host, port, role and test database"
    )


@contextmanager
def server(root, number, *, port=0, release=False, **overrides):
    if not port:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
    bind = f"127.0.0.1:{int(port)}"
    env = dict(
        os.environ,
        MYMEDIA_DATA_DIR=str(root / str(number)),
        MYMEDIA_MEDIA_ROOT=str(root / "media"),
        MYMEDIA_DATABASE_URL=url,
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


def wait_for(call, expected, task_id="", *, retry=False):
    for _ in range(130):
        tasks = call("ListTasks", {"id": task_id}).get("tasks", [])
        if (
            tasks
            and tasks[0]["status"] == expected
            and (not retry or tasks[0].get("reason"))
        ):
            return tasks[0]
        time.sleep(0.1)
    raise AssertionError(tasks)


def wait_for_idle_library(db, library):
    """Wait for pending reconciliation and active scans before exclusive operations."""
    for _ in range(450):  # Mount availability is checked every 30 seconds.
        if db.execute(
            """SELECT cardinality(unavailable)=0 AND dirty_at IS NULL AND NOT EXISTS (
                   SELECT FROM mymedia.scan WHERE library_id=l.id AND status IN ('running','queued')
               ) FROM mymedia.library l WHERE id=%s""",
            (library,),
        ).fetchone()[0]:
            return
        time.sleep(0.1)
    raise AssertionError(f"Library {library} did not finish scanning")


def collect_coverage(page, name):
    """Keep Istanbul counters across full page loads in the same tab."""
    directory = os.getenv("MYMEDIA_WEB_COVERAGE")
    if not directory:
        return
    page.add_init_script("""
        window.addEventListener("pagehide", () => {
            // A full statement map per navigation can exhaust Chrome's storage quota.
            const merged = JSON.parse(sessionStorage.getItem("coverage") || "{}");
            for (const [file, {statementMap, s, b}] of Object.entries(window.__coverage__)) {
                const counters = merged[file] ??= {statementMap, s: {}, b: {}};
                for (const [key, hits] of Object.entries(s)) {
                    counters.s[key] = (counters.s[key] || 0) + hits;
                }
                for (const [key, arms] of Object.entries(b)) {
                    const counts = counters.b[key] ??= [];
                    arms.forEach((hits, i) => counts[i] = (counts[i] || 0) + hits);
                }
            }
            sessionStorage.setItem("coverage", JSON.stringify(merged));
        });
    """)

    def save():
        runs = page.evaluate(
            '() => [JSON.parse(sessionStorage.getItem("coverage") || "{}"), window.__coverage__]'
        )
        # A suite that never navigated only has counters for the current page.
        if not runs[-1]:
            raise RuntimeError("Build Web with coverage.config.mjs first")
        Path(directory, name + ".json").write_text(json.dumps(runs))

    return save


def choose(control, value=None, *, index=None):
    """Select an option in the visible Mantine popup, including portalled menus."""
    control.click()
    options = control.page.locator('[role="listbox"]:visible .choice')
    if index is not None:
        options.nth(index).click()
    else:
        control.page.locator(f'[role="listbox"]:visible .choice[data-value={json.dumps(value, ensure_ascii=False)}]').click()
