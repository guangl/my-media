"""Exercise live logs, diagnostics, and two independent playback sessions in Chrome."""

import json
import os
import statistics
import subprocess
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event, Thread
from urllib.error import HTTPError
from urllib.parse import parse_qs
from urllib.request import Request, urlopen

import psycopg
from harness import choose, collect_coverage, server, url, wait_for
from playwright.sync_api import sync_playwright


class Provider(BaseHTTPRequestHandler):
    responsive = Event()

    def do_GET(self):
        assert self.path.startswith("/api/v2/torrents/info?filter=")
        if not self.responsive.is_set():
            self.responsive.wait(12)
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"[]")


def playback(page, api, db, media):
    Provider.responsive.set()
    api("Configure", {"apply": True, "serverName": "Overview", "cacheGib": 1})
    lib = api(
        "CreateLibrary",
        {
            "name": "电影样例",
            "kind": "movie",
            "roots": [str(media.parent)],
            "language": "zh-CN",
            "provider": "local",
        },
    )["id"]
    wait_for(api, "completed")
    item = api("Catalog", {"libraryId": lib})["items"][0]
    failed = db.execute(
        """INSERT INTO mymedia.scan(library_id,status,reason)
        VALUES(%s,'failed','检查失败示例') RETURNING id::text""",
        (lib,),
    ).fetchone()[0]
    page.goto(api.base)
    page.locator(f'a[href*="{failed}"]').click()
    page.get_by_text("检查失败示例", exact=True).first.wait_for()
    page.get_by_role("link", name="概览", exact=True).click()
    page.get_by_text("连接与目录诊断", exact=True).click()
    diagnose = page.get_by_role("button", name="生成诊断报告")
    Provider.responsive.clear()
    diagnose.click()
    page.get_by_text("qbittorrent · 检测超时", exact=False).wait_for(timeout=15000)
    Provider.responsive.set()
    diagnose.click()
    page.get_by_text("qbittorrent · 连接成功", exact=False).wait_for()

    def read(session):
        with urlopen(
            Request(api.base + session["url"], headers={"Range": "bytes=0-63"}),
            timeout=5,
        ) as response:
            assert response.status == 206 and response.read() == media.read_bytes()[:64]

    a, b = [
        api("Playback", {"itemId": item["id"], "device": device, "player": "apple"})
        for device in ("客厅", "书房")
    ]
    read(a)
    read(b)
    page.get_by_text("运行统计与数据库升级记录").click()
    page.get_by_text("服务累计 CPU", exact=False).wait_for()
    page.get_by_text("峰值内存", exact=False).wait_for()
    living = page.locator("article").filter(has_text="客厅")
    sample = Request(
        api.base + "/mymedia.v1.SystemService/WatchState",
        data=json.dumps(dict(action="progress", session=a["session"], sequence=1,
                             position=7, elapsed=4, speed=1)).encode(),
        headers={"Content-Type": "application/json", "Connect-Protocol-Version": "1",
                 "X-MyMedia-Playback-State": "waiting", "X-MyMedia-Dropped-Frames": "4",
                 "X-MyMedia-Prefetched-Bytes": "1048576"},
    )
    assert json.load(urlopen(sample, timeout=5))["affected"] == 1
    living.get_by_text("播放停滞 · 累计丢帧 4", exact=True).wait_for()
    living.get_by_text("额外预取 1.0 MiB", exact=True).wait_for()
    study = page.locator("article").filter(has_text="书房")
    assert study.get_by_role("status").count() == 0
    page.once("dialog", lambda dialog: dialog.accept())
    living.get_by_role("button", name="终止播放").click()
    living.wait_for(state="detached")
    try:
        read(a)
        raise AssertionError("Stopped session still readable")
    except HTTPError as error:
        assert error.code == 404
    read(b)
    api("WatchState", {"action": "close", "session": b["session"]})
    print("failed task, diagnostics, CPU/RSS and playback 404/206 OK")


def attention(page, address):
    # Exercise the lazy overview and the real router without changing any queue.
    work = dict(id="work", kind="anime", title="灯塔", typeName="番剧", enabled=True,
                status="待补齐", progress="2 / 4 集", updated=1, image="")
    state = dict(kinds=["anime"], live=True, preview=False, interval=10,
                 items=[work, dict(work, id="other", title="远方", status="已完成")],
                 events=[dict(at=1, text="灯塔 · 缺少第 3 集")], shows={}, jobs={},
                 downloader=dict(connected=True), upgrades=[
                     dict(title="星夜", state="下载超时", tag="result-1", at=1,
                          progress=0, failed=True, version=dict(title="1080p")),
                 ])
    row = dict(kind="deep", status="failed", control=None, source="movie.mp4",
               updated="2026-12-31T12:00:00Z", detail="解码异常", available=101)
    queue = [row] + [dict(row, source=f"other-{i}.mp4", detail="画面异常", control=str(i))
                     for i in range(100)]
    requests = []
    offline = True

    def subscription(route):
        requests.append("state")
        assert route.request.post_data_json == {"compact": True}
        if offline:
            return route.fulfill(status=503, json={"detail": "服务不可用"})
        route.fulfill(json=state)

    def background(route):
        assert route.request.method == "GET"
        requests.append(route.request.url.split("?")[-1])
        offset = int(parse_qs(requests[-1]).get("offset", ["0"])[0])
        route.fulfill(json=dict(limits=[], recent=queue[offset:offset + 100]))

    page.route("**/api/subscriptions/state", subscription)
    page.route("**/manage/background?*", background)
    page.goto(address)
    toggle = page.get_by_text("订阅与任务排查", exact=True)
    toggle.wait_for()
    assert not requests
    toggle.click()
    panel = page.get_by_role("region", name="订阅与任务排查")
    panel.get_by_text("无法读取订阅，请检查订阅服务。").wait_for()
    deep = panel.get_by_role("link", name="深度检查 101")
    deep.wait_for()
    assert sorted(requests) == ["bucket=attention", "state"], requests
    offline = False
    panel.get_by_role("button", name="刷新排查结果").click()
    flagged = panel.get_by_role("link", name="需要关注的作品 1")
    flagged.wait_for()
    page.route("**/manage/background?*", lambda route: route.fulfill(status=503), times=1)
    panel.get_by_role("button", name="刷新排查结果").click()
    panel.get_by_text("无法读取后台任务，请稍后重试。").wait_for()
    flagged.wait_for()
    assert "灯塔" not in panel.inner_text() and "movie.mp4" not in panel.inner_text()
    for width in (390, 1280):
        page.set_viewport_size({"width": width, "height": 900})
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    flagged.click()
    page.get_by_role("button", name="需要关注 1", pressed=True).wait_for()
    assert "远方" not in page.get_by_role("region", name="作品订阅").inner_text()
    page.get_by_role("button", name="清除筛选").click()
    page.get_by_text("远方", exact=True).wait_for()
    assert "focus" not in page.url
    page.go_back()
    deep.click()
    page.get_by_role("button", name="需要处理 101", pressed=True).wait_for()
    page.get_by_text("失败 · 解码异常").wait_for()
    assert "kind=deep" in requests
    page.go_back()
    panel.get_by_role("link", name="画质升级历史失败 1").click()
    history = page.get_by_role("button", name="历史失败 1", pressed=True)
    history.wait_for()
    page.reload()
    history.wait_for()
    page.get_by_role("button", name="清除筛选").click()
    page.get_by_role("button", name="全部 2", pressed=True).wait_for()
    assert "group" not in page.url
    page.go_back()
    panel.get_by_role("link", name="查看订阅运行记录").click()
    page.get_by_text("灯塔 · 缺少第 3 集").wait_for()
    page.go_back()
    panel.wait_for()
    toggle.click()
    panel.wait_for(state="detached")
    page.unroute("**/api/subscriptions/state", subscription)
    page.unroute("**/manage/background?*", background)
    print("lazy task overview, independent recovery and filtered navigation OK")


def logs(page, db):
    region = page.get_by_role("region", name="日志列表")
    toggle = page.get_by_text("运行日志", exact=True)
    requests = []
    page.on(
        "request",
        lambda req: requests.append(req.url) if "/manage/events?" in req.url else None,
    )
    cdp = page.context.new_cdp_session(page)

    def heap():
        cdp.send("HeapProfiler.collectGarbage")
        return cdp.send("Runtime.getHeapUsage")["usedSize"]

    def write(count):
        return db.execute(
            """INSERT INTO mymedia.event_log(category,subject,message,warning)
             SELECT 'scan',gen_random_uuid(),'failed Fixture '||repeat(md5(random()::text),12),true
             FROM generate_series(1,%s) RETURNING id""",
            (count,),
        ).fetchall()

    def download(label):
        with page.expect_download() as saved:
            page.get_by_role("link", name=label, exact=True).click()
        return saved.value.path().read_text()

    ids = write(4000)
    toggle.click()
    choose(page.get_by_role("combobox", name="日志类别"), "scan")
    choose(page.get_by_role("combobox", name="日志级别"), "error")
    page.get_by_label("按事件或编号搜索").fill("Fixture")
    region.wait_for()
    assert region.locator("p").count() == 100
    extra = write(1)
    current = json.loads(download("导出本页"))["events"]
    assert [e["id"] for e in current] == sorted([row[0] for row in ids], reverse=True)[
        :100
    ]
    full = [json.loads(line) for line in download("导出全部筛选结果").splitlines()]
    assert [e["id"] for e in full] == sorted(
        [row[0] for row in ids + extra], reverse=True
    )
    db.execute("""INSERT INTO mymedia.event_log(created,category,subject,message,warning)
           VALUES(now()-interval '3 days','scan',gen_random_uuid(),'Expired',false)""")
    page.get_by_label("日志保留天数").fill("1")
    page.get_by_label("日志容量上限 (MiB)").fill("1")
    page.get_by_role("button", name="保存并清理超限日志").click()
    page.get_by_text("已保存并清理过期日志。").wait_for()
    count, size, old = (
        db.execute("""SELECT count(*),sum(pg_column_size(e)),bool_or(message='Expired')
               FROM mymedia.event_log e""").fetchone()
    )
    assert 100 < count < 4000 and size <= 1048576 and not old
    print("JSON + NDJSON, retained rows/bytes", count, size)

    def switch():
        page.get_by_role("link", name="入库", exact=True).click()
        page.get_by_label("查找").wait_for()
        page.wait_for_function("eventPages() === 0")
        page.get_by_role("link", name="概览", exact=True).click()
        page.get_by_text("运行统计与数据库升级记录").click()
        toggle.wait_for()

    def baseline():
        times = []
        for _ in range(10):
            switch()
            start = time.perf_counter()
            toggle.click()
            region.wait_for()
            times.append(1000 * (time.perf_counter() - start))
            assert page.evaluate("eventPages()") == 1
        print("heap bytes, open median ms", heap(), round(statistics.median(times), 2))

    baseline()
    region.evaluate("el=>el.scrollTop=1200")
    page.get_by_text("阅读中", exact=False).wait_for()
    region.evaluate("el=>el.scrollTop=720")
    before = region.inner_text()
    initial = len(requests)
    started = time.monotonic()
    cycles = int(os.getenv("MYMEDIA_LOG_CYCLES", "60"))
    for _ in range(cycles):
        with page.expect_response("**/manage/events?*"):
            write(100)
        assert (
            region.evaluate("el=>el.scrollTop") == 720 and before == region.inner_text()
        )
        assert page.evaluate("eventPages()") == 1
    elapsed = time.monotonic() - started
    print(
        "live polls, seconds, heap bytes",
        len(requests) - initial,
        round(elapsed, 2),
        heap(),
    )
    page.get_by_text("有更新，回到顶部查看", exact=False).wait_for()
    page.get_by_role("button", name="最新日志").click()
    page.get_by_text("每 3 秒刷新", exact=False).wait_for()
    assert before != region.inner_text()
    page.get_by_role("button", name="更早日志").click()
    page.get_by_text("正在查看历史记录", exact=False).wait_for()
    for i in range(2):
        if i:
            baseline()
            switch()
        closed = len(requests)
        page.wait_for_timeout(4000)
        assert len(requests) == closed
    print("no polling on history or after route change")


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
        raise RuntimeError("Requires new mymedia_test database")
    root = Path(tmp).resolve()
    media = root / "media/movies/Film.mp4"
    media.parent.mkdir(parents=True)
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=160x90:d=30",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=30",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            str(media),
        ],
        check=True,
    )
    Thread(target=http.serve_forever, daemon=True).start()
    try:
        with server(root, 1, MYMEDIA_QBITTORRENT_URL=f"http://127.0.0.1:{http.server_port}") as api:
            browser = pw.chromium.launch(channel="chrome")
            page = browser.new_page()
            page.set_default_timeout(9000)
            save = collect_coverage(page, "overview-browser")
            page.add_init_script("""
              const set=Map.prototype.set
              Map.prototype.set=function(key,value){
                if(value?.queryKey?.[0]==='events' && value.queryHash===key){
                  Map.prototype.set=set
                  const cache=new WeakRef(this)
                  window.eventPages=()=>Array.from(cache.deref().values()).filter(q=>q.queryKey[0]==='events').length
                }
                return set.call(this,key,value)
              }
            """)
            playback(page, api, db, media)
            logs(page, db)
            attention(page, api.base)
            if save:
                save()
            browser.close()
    finally:
        http.shutdown()
