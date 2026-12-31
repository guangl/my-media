"""Run a serial source through the actual integrations service and a disposable catalog."""
import json
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from harness import server, url


class Source(BaseHTTPRequestHandler):
    pages = {}
    waiting = threading.Event()
    release = threading.Event()

    def do_GET(self):
        if self.path == "/slow":
            self.waiting.set()
            self.release.wait(10)
        data = self.pages.get(self.path)
        self.send_response(200 if data else 503)
        self.end_headers()
        if data:
            self.wfile.write(data if isinstance(data, bytes) else data.encode())

    def log_message(self, *args):
        pass


def request(api, op, **fields):
    req = Request(api.base + "/api/subscriptions/novels", json.dumps(dict(op=op, **fields)).encode(),
                  {"Content-Type": "application/json"})
    with urlopen(req, timeout=15) as response:
        return json.load(response)


def rejected(api, op, **fields):
    try:
        request(api, op, **fields)
    except HTTPError as error:
        assert json.load(error)["detail"]
        return
    raise AssertionError((op, fields))


def wait(api, key, condition, seconds=20):
    deadline = time.monotonic() + seconds
    while True:
        row = next(b for b in request(api, "list")["books"] if b["id"] == key)
        if not row["checking"] and condition(row):
            return row
        assert time.monotonic() < deadline, row
        time.sleep(0.2)


def directory(*numbers):
    return "<ol>" + "".join(f'<li><a href="/{n}">第{n}章</a></li>' for n in numbers) + "</ol>"


def main():
    with (psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp,
          ThreadingHTTPServer(("127.0.0.1", 0), Source) as http):
        if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
            "SELECT to_regnamespace('mymedia')"
        ).fetchone()[0]:
            raise RuntimeError("Requires a fresh disposable database")
        root = Path(tmp).resolve()
        (root / "media").mkdir()
        origin = f"http://127.0.0.1:{http.server_port}"
        threading.Thread(target=http.serve_forever, daemon=True).start()
        pages = Source.pages
        pages["/dir?a=1&b=2"] = directory(1, 2, 3, 3)
        for n in (1, 3, 4):
            pages[f"/{n}"] = f'<main>风吹过小院{n}<br>月亮升起<script>bad</script></main>'
        fields = dict(name="小院", link=origin + "/dir?a=1&b=2", links="ol a", body="main")
        with server(root, 1, MYMEDIA_NOVEL_ORIGINS=origin) as api:
            api("Configure", dict(apply=True, serverName="小说验收", cacheGib=1))
            assert not request(api, "list")["books"]
            rejected(api, "subscribe", name="错误", link="file:///private")
            rejected(api, "subscribe", name="错误", link=origin, links="[")
            key = request(api, "subscribe", **fields)["id"]
            rejected(api, "subscribe", **fields)
            row = wait(api, key, lambda b: b["checked"])
            assert row["count"] == 2 and row["error"] and row["latest"] == "第3章", row
            first = request(api, "download", key=key)["chapters"]
            assert first[0]["body"] == "风吹过小院1\n月亮升起", first
            request(api, "pause", key=key)
            rejected(api, "refresh", key=key)
        pages["/2"] = "<main>雨落在青石板上</main>"
        pages["/dir?a=1&b=2"] = directory(2, 3, 4)
        with server(root, 2, MYMEDIA_NOVEL_ORIGINS=origin) as api:
            assert request(api, "download", key=key)["chapters"] == first
            request(api, "resume", key=key)
            row = wait(api, key, lambda b: b["count"] == 4)
            assert not row["error"] and row["revision"] == 2
            chapters = request(api, "download", key=key)["chapters"]
            assert [x["title"] for x in chapters] == [f"第{n}章" for n in range(1, 5)]
            assert first == chapters[::2]
            request(api, "finish", key=key)
            assert request(api, "list")["books"][0]["finished"]
            pages["/dir?a=1&b=2"] = '<ol><a href="https://example.org/x">第五章</a></ol>'
            request(api, "resume", key=key)
            assert wait(api, key, lambda b: b["error"])["revision"] == 2
            assert request(api, "download", key=key)["chapters"] == chapters
            pages["/txt"] = ("第一卷\n第一章 初遇\n天边的云很淡\n第二卷\n第一章 再见\n那时风很轻\n"
                             "*** END OF THE PROJECT GUTENBERG EBOOK").encode("gb18030")
            pages["/rss"] = """<rss><channel>
                <item><title>乙</title><description>故事还会继续</description></item>
                <item><title>甲</title><description>很久很久以前</description></item>
                </channel></rss>"""
            for path, title in [("/txt", "第一卷 第一章 初遇"), ("/rss", "甲")]:
                book = request(api, "subscribe", name="故事", link=origin + path)["id"]
                row = wait(api, book, lambda b: b["checked"])
                assert row["count"] == 2 and row["finished"] == (path == "/txt"), row
                assert request(api, "download", key=book)["chapters"][0]["title"] == title
                request(api, "remove", key=book)
            # More inaccessible links than the batch budget must not starve later pages.
            pages["/long"] = directory(*range(10, 23))
            pages["/22"] = "<article>最后一章仍然可读</article>"
            long = request(api, "subscribe", name="长篇", link=origin + "/long", links="ol a")["id"]
            row = wait(api, long, lambda b: b["checked"])
            assert row["error"] and row["count"] == 0
            rejected(api, "download", key=long)
            request(api, "refresh", key=long)
            assert wait(api, long, lambda b: b["count"])["latest"] == "第22章"
            for n in range(10, 22):
                pages[f"/{n}"] = "<article>被补齐的历史章节</article>"
            request(api, "refresh", key=long)
            assert not wait(api, long, lambda b: b["count"] == 13)["error"]
            assert request(api, "download", key=long)["chapters"][0]["title"] == "第10章"
            request(api, "remove", key=long)
            # A pause between requesting a book and receiving it revokes the lease.
            pages["/slow"] = pages["/txt"]
            slow = request(api, "subscribe", name="慢书源", link=origin + "/slow")["id"]
            assert Source.waiting.wait(10)
            request(api, "pause", key=slow)
            Source.release.set()
            barrier = request(api, "subscribe", name="后续任务", link=origin + "/rss")["id"]
            wait(api, barrier, lambda b: b["checked"])
            assert wait(api, slow, lambda b: not b["enabled"])["revision"] == 0
            request(api, "remove", key=slow)
            request(api, "remove", key=barrier)
            request(api, "remove", key=key)
            assert not request(api, "list")["books"]
            assert not db.execute("SELECT 1 FROM mymedia.novel_chapter").fetchall()
        http.shutdown()
    print("Novel subscriptions passed")


if __name__ == "__main__":
    main()
