"""Compare production Web browsing with and without a concurrent metadata batch."""

import json
import statistics
import subprocess
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import parse_qs, urlparse
from urllib.request import urlopen

import psycopg
from harness import choose, server, url, wait_for
from playwright.sync_api import sync_playwright


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        request = urlparse(self.path)
        if request.path == "/tmdb/search/movie":
            title = parse_qs(request.query)["query"][0]
            data = {
                "results": [{"id": 7, "title": title, "release_date": "2020-01-01"}]
            }
        elif request.path == "/tmdb/movie/7":
            data = {
                "id": 7,
                "title": "Film",
                "overview": "Plot",
                "release_date": "2020-01-01",
            }
        else:
            return self.send_error(404)
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())


def wait_until(predicate, timeout=90):
    start = time.monotonic()
    while not predicate():
        if time.monotonic() - start > timeout:
            raise AssertionError("fixture not ready")
        time.sleep(0.2)


def measure(browser, api, library, completed):
    page = browser.new_page(viewport={"width": 1440, "height": 960})
    cdp = page.context.new_cdp_session(page)
    # Capture a weak reference to TanStack Query's Map, then restore the
    # original method before taking any samples. No application test hooks.
    page.add_init_script("""
        const set = Map.prototype.set
        Map.prototype.set = function(key, value) {
          if (value?.queryKey?.[0] === "catalog" && value.queryHash === key) {
            Map.prototype.set = set
            const cache = new WeakRef(this)
            window.pages = () => Array.from(cache.deref().values())
              .filter(q => q.queryKey[0] === "catalog" && q.queryKey[2] === "files").flatMap(q => q.state.data?.pages.map(p => p.items.length) ?? [])
          }
          return set.call(this, key, value)
        }
    """)
    page.goto(api.base + "/catalog?library=" + library)
    page.goto(api.base+"/catalog?library="+library+"&files=1")
    page.get_by_text("库内文件 · 10000").wait_for()
    page.get_by_role("button", name="列表显示").click()
    with page.expect_response("**/Catalog"):
        choose(page.get_by_role("combobox", name="排序方式"), "path_asc")
    page.locator('[title="episode-00001"]').wait_for()
    search = page.get_by_label("查找", exact=True)
    samples = {"search": [], "next": [], "return": []}
    memory = []

    def snapshot():
        cdp.send("HeapProfiler.collectGarbage")
        sizes = page.evaluate("pages()")
        assert sizes and all(n == 50 for n in sizes), sizes
        memory.append((len(sizes), cdp.send("Runtime.getHeapUsage")["usedSize"]))

    def action(key, button, first):
        # Start at the click, stop one frame after the new row enters the DOM.
        target = page.locator(".mediaList") if key == "next" else page.get_by_role("button", name=button, exact=True)
        duration = target.evaluate(
            """(button, first) => new Promise((resolve, reject) => {
              const selector = '[title="episode-' + String(first).padStart(5, '0') + '"]'
              if (button.disabled || document.querySelector(selector)) return reject("invalid start")
              const timeout = setTimeout(() => reject("missing " + selector), 8000)
              function frame() {
                if (document.querySelector(selector)) {
                  clearTimeout(timeout)
                  requestAnimationFrame(() => resolve(performance.now() - start))
                } else requestAnimationFrame(frame)
              }
              const start = performance.now()
              if(button.matches(".mediaList")) button.scrollTop=button.scrollHeight
              else button.click()
              requestAnimationFrame(frame)
            })""",
            first,
        )
        samples[key].append(duration)

    snapshot()
    page.evaluate("performance.clearResourceTimings()")
    initial = completed()
    for n in range(20):
        search.fill(f"剧目{n + 10}")
        action("search", "查询", 100 * (n + 10) + 1)
        action("next", "", 100 * (n + 10) + 51)
        page.locator(".mediaList").evaluate("el => el.scrollTop=0")
        search.fill("")
        action("return", "查询", 1)
        if n in (9, 19):
            snapshot()
    final = completed()
    records = page.evaluate("""performance.getEntriesByType('resource')
      .filter(r=>r.initiatorType === 'fetch')
      .map(r=>[new URL(r.name).pathname, r.transferSize, r.encodedBodySize])""")
    catalog = [r for r in records if r[0].endswith("/Catalog")]
    assert 40 <= len(catalog) < 70
    print(
        "metadata",
        initial,
        final,
        "fetch count/transfer/body",
        len(records),
        sum(r[1] for r in records),
        sum(r[2] for r in records),
        "catalog count/body",
        len(catalog),
        sum(r[2] for r in catalog),
    )
    for key, times in samples.items():
        print(
            key,
            "P50/P95 ms",
            round(statistics.median(times), 2),
            round(sorted(times)[18], 2),
        )
    page.wait_for_function("pages().length === 1", timeout=40000)
    snapshot()
    print("cached pages, JS heap bytes", memory)
    assert memory[2][0] > 1 and memory[3][0] == 1
    page.context.close()
    return final - initial


def exercise(api, db, root, pw):
    def create(name, kind, provider):
        path = root / "media" / name
        library = api(
            "CreateLibrary",
            {
                "name": name,
                "kind": kind,
                "roots": [str(path)],
                "language": "zh-CN",
                "provider": provider,
            },
        )["id"]
        if kind == "movie":
            wait_until(
                lambda: (
                    db.execute(
                        "SELECT count(*) FROM mymedia.catalog WHERE library_id=%s",
                        (library,),
                    ).fetchone()[0]
                    == 250
                )
            )
        wait_for(api, "completed")
        return library

    api("Configure", {"serverName": "M4", "cacheGib": 1, "apply": True})
    api("Services", {"action": "save", "provider": "tmdb", "secret": "dummy"})
    library = create("browse", "series", "local")
    db.execute("UPDATE mymedia.work_limit SET slots=0 WHERE kind='metadata'")
    batch = create("batch", "movie", "tmdb")
    db.execute(
        """
        INSERT INTO mymedia.catalog
          (id,library_id,root,path,fingerprint,series,season,episode,year,
           technical,problem,provider,fields)
        SELECT lpad(i::text,32,'0')::uuid,%s,%s,'episode-'||lpad(i::text,5,'0'),'fixture',
          '剧目'||((i-1)/100),'1',((i-1)%%100+1)::text,'2026','','','local',
          jsonb_build_object('title','剧目'||((i-1)/100),'summary',repeat('简介',40))
        FROM generate_series(1,10000) i
    """,
        (library, str(root / "media/browse")),
    )
    db.execute("ANALYZE mymedia.catalog")

    def synced():
        watermark = db.execute("""
            SELECT watermark FROM mymedia.publish_state
            WHERE NOT EXISTS(SELECT FROM mymedia.outbox WHERE published IS NULL)
        """).fetchone()
        with urlopen(api.base + "/metrics", timeout=3) as response:
            return watermark and any(
                line.startswith(b"mymedia_search_position ")
                and int(line.split()[1]) == watermark[0]
                for line in response
            )

    def completed():
        return db.execute(
            "SELECT count(*) FROM mymedia.catalog WHERE library_id=%s AND note='已采集'",
            (batch,),
        ).fetchone()[0]

    wait_until(synced)
    browser = pw.chromium.launch(channel="chrome")
    assert measure(browser, api, library, completed) == 0
    db.execute("UPDATE mymedia.work_limit SET slots=2 WHERE kind='metadata'")
    wait_until(completed)
    assert measure(browser, api, library, completed) > 0
    browser.close()


if __name__ == "__main__":
    with (
        psycopg.connect(url, autocommit=True) as db,
        TemporaryDirectory() as tmp,
        ThreadingHTTPServer(("127.0.0.1", 0), Provider) as http,
        sync_playwright() as pw,
    ):
        if (
            not __debug__
            or not db.info.dbname.startswith("mymedia_test")
            or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
        ):
            raise RuntimeError("Requires a fresh mymedia_test database")
        root = Path(tmp).resolve()
        (root / "media/browse").mkdir(parents=True)
        batch = root / "media/batch"
        batch.mkdir()
        seed = root / "seed.mp4"
        subprocess.run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=160x90:d=2",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=2",
                "-c:v",
                "libx264",
                "-c:a",
                "aac",
                str(seed),
            ],
            check=True,
        )
        for i in range(250):
            (batch / f"Film{i} (2020).mp4").hardlink_to(seed)
        Thread(target=http.serve_forever, daemon=True).start()
        try:
            with server(root, 1, MYMEDIA_FIXTURE_PORT=str(http.server_port)) as api:
                exercise(api, db, root, pw)
        finally:
            http.shutdown()
