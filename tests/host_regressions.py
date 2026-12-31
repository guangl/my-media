"""Run the host's database-backed Rust tests after a real initial installation."""

import gzip
import json
import os
import secrets
import struct
import subprocess
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.error import HTTPError
from urllib.request import Request, urlopen
from uuid import uuid4

import psycopg
import translation_rpc
from harness import repo, server, url, wait_for, wait_for_idle_library
from protobuf_wire import fields, message, text


MEDIA_CASES = (
    "early_translation_rechecks_subscription_permission_before_sending",
    "review_keeps_audio_local_and_blocks_lookup_and_export_after_replacement",
    "retries_invalid_inspector_reports_without_caching_or_following_subtitle_links",
)

DATABASE_CASES = (
    "refresh_isolates_credit_history_and_rejects_unsafe_sidecars",
    "actress_identity_preserves_history_and_separates_homonyms",
    "portraits_use_the_linked_id_and_reject_ambiguous_or_broken_favorites",
    "credit_review_requires_opt_in_and_preserves_configuration_on_peer_failure",
    "promotion_is_atomic_across_movies_and_replays_saved_evidence_after_interruption",
    "checks_delivery_receipts_against_current_disk_and_mount_state",
    "track_warmup_uses_current_media_versions_and_skips_existing_entries",
    "records_database_recovery_once_and_rejects_invalid_log_queries",
    "monthly_plan_records_a_missing_catalog_item_and_defers_it",
    "prefetch_respects_library_availability_and_download_identity",
    "archive_reservation_requires_a_current_public_identity_and_lease",
)


class ProcessingPeer(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path == translation_rpc.TRANSLATE:
            if self.headers.get("Authorization") != f"Bearer {self.server.token}":
                return self.send_error(401)
            self.server.translations.append(translation_rpc.request(self))
            return translation_rpc.reply(self, ["欢迎回家。"], proofread=True)
        if self.path != "/mymedia.inspector.v1.InspectorService/Inspect":
            return self.send_error(404)
        query = dict(fields(self.rfile.read(int(self.headers["Content-Length"]))))
        self.server.requests.append(query)
        # Two syntactically valid responses with no report, then a successful retry.
        body = b""
        if len(self.server.requests) > 2:
            details = dict(fileBytes=query[7], video=json.loads(query[1])["streams"][0]["codec_name"])
            body = text(1, json.dumps(details)) + struct.pack("<Bd", 6 << 3 | 1, 1.0) + text(8, "AVC")
        self.send_response(200)
        self.send_header("Content-Type", "application/proto")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class MetadataPeer(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path != "/mymedia.metadata.v1.MetadataService/Transfer":
            return self.send_error(404)
        if self.headers.get("Authorization") != f"Bearer {self.server.token}":
            return self.send_error(401)
        query = json.loads(dict(fields(self.rfile.read(int(self.headers["Content-Length"]))))[1])
        self.server.queries.append(query)
        if query == {"Snapshot": ""}:
            result = None
        elif "Ratings" in query:
            result = [dict(id=key, score="8.2", votes="120") for key in query["Ratings"]]
        elif query == {"Portrait": ["AB-123", 321]}:
            result = list(self.server.portrait)
        else:
            return self.send_error(400)
        body = message(1, gzip.compress(json.dumps(result).encode()))
        self.send_response(200)
        self.send_header("Content-Type", "application/proto")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def expect_http(api, path, status, payload=None):
    body = None if payload is None else json.dumps(payload).encode()
    request = Request(api.base + path, data=body, headers={"Content-Type": "application/json"})
    try:
        with urlopen(request, timeout=5) as response:
            assert response.status == status, (path, response.status)
            return response.read()
    except HTTPError as error:
        assert error.code == status, (path, error.code, error.read())


def check_uninitialized(api):
    # A reachable but empty database must never be treated as an empty library.
    identifier = str(uuid4())
    for path in (
        "/api/people?name=Sample", "/api/people/42", "/api/characters?name=Sample",
        "/api/characters/42", "/api/characters/subject/42", "/api/actresses/portrait?name=Sample",
        f"/api/watch-order/{identifier}", "/api/appearance", "/manage/playback",
        "/manage/summary", "/manage/events", "/manage/events/export", "/manage/directories",
        "/manage/connections", f"/manage/episodes/{identifier}",
        f"/manage/library/{identifier}", f"/manage/cover/{identifier}", f"/manage/collections/{identifier}",
    ):
        expect_http(api, path, 503)
    for path, payload in [
        (f"/api/work-summary/{identifier}", [identifier]),
        ("/manage/events", dict(days=7, mib=100)), ("/manage/harvest", dict(action="list")),
        (f"/manage/episodes/{identifier}", dict(series="Test", year="2024", season=1, episode=1, action="ignore")),
        (f"/manage/library/{identifier}", dict(action="hide", version=1, item=identifier, revision=1)),
        (f"/manage/collections/{identifier}", dict(action="create", revision=0, title="Test", items=[identifier])),
    ]:
        expect_http(api, path, 503, payload)
    for path in ("/api/characters?name=%20", "/api/characters/0", "/api/characters/subject/bad",
                 "/api/watch-order/invalid"):
        expect_http(api, path, 400)
    expect_http(api, "/manage/maintenance", 400)
    expect_http(api, f"/manage/playback/{identifier}/stop", 404, {})


def check_portraits(api, db, photo):
    route = api.base + "/api/actresses/portrait"
    identifier, = db.execute("SELECT id FROM mymedia.av_actress WHERE r18_id=321").fetchone()
    for query in ("?name=Sample", f"?id={identifier}"):
        with urlopen(route + query, timeout=5) as response:
            assert json.load(response) == {"photo": photo}
    for query, code in [
        ("", 400), ("?id=bad", 400), ("?name=%20", 400), ("?name=A%00B", 400),
        ("?name=" + "a"*301, 400), (f"?name=Sample&id={identifier}", 400), ("?name=Missing", 404),
    ]:
        expect_http(api, "/api/actresses/portrait" + query, code)


def check_metadata_sync(root):
    with psycopg.connect(url, autocommit=True) as db, ThreadingHTTPServer(("127.0.0.1", 0), MetadataPeer) as peer:
        library, = db.execute("""INSERT INTO mymedia.library(id,name,kind,language,roots,watch)
            VALUES (gen_random_uuid(),'Sync','movie','zh-CN',ARRAY[%s],false) RETURNING id""",
            (str(root / "media"),)).fetchone()
        for index, key in enumerate(["tt100", "tt101", "tt102", "invalid"]):
            item, = db.execute("""INSERT INTO mymedia.catalog_item
                (library_id,root,path,fingerprint,series,season,episode,year,technical,problem,
                 provider,external_id,locked)
                VALUES (%s,%s,%s,'a','','','','','','','av','AB-123',%s) RETURNING id""",
                (library, str(root / "media"), str(root / "media" / f"{key}.mp4"),
                 ["imdbVotes"] if index == 1 else [])).fetchone()
            db.execute("INSERT INTO mymedia.catalog_identifier VALUES (%s,'imdb',%s)", (item, key))
            if index == 0:
                db.execute("""WITH person AS (
                    INSERT INTO mymedia.av_actress(library_id,display_name,name_rank,r18_id)
                    VALUES (%s,'Sample',1,321) RETURNING id)
                    INSERT INTO mymedia.av_actress_item(item_id,position,actress_id,original_name)
                    SELECT %s,1,id,'Sample' FROM person""", (library, item))
            else:
                score, votes = ("8.2", "120") if index == 2 else ("6.0", "5")
                db.execute("INSERT INTO mymedia.catalog_rating VALUES (%s,'imdb',%s,%s)", (item, score, votes))
        db.execute("UPDATE mymedia.maintenance SET ratings_due=now()")
        peer.token = secrets.token_hex(16)
        peer.queries = []
        peer.portrait = subprocess.check_output([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=blue:s=64x64",
            "-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "-",
        ], timeout=10)
        Thread(target=peer.serve_forever, daemon=True).start()
        try:
            with server(root, 1, MYMEDIA_IMDB_SYNC="1", MYMEDIA_ANIME_SYNC="1",
                        MYMEDIA_ANIME_CATALOG="0", MYMEDIA_METADATA_TOKEN=peer.token,
                        MYMEDIA_METADATA_URL=f"http://127.0.0.1:{peer.server_port}") as api:
                entry = root / "1/shared/metadata/actresses/321"
                deadline = time.monotonic() + 45
                while time.monotonic() < deadline:
                    if entry.exists() and {"Snapshot": ""} in peer.queries and db.execute("""SELECT ratings_due > now()+interval '6 days'
                            AND EXISTS (SELECT FROM mymedia.sync_log WHERE source='Bangumi')
                            FROM mymedia.maintenance""").fetchone() == (True,):
                        break
                    time.sleep(0.1)
                else:
                    raise AssertionError((peer.queries, db.execute("SELECT source,result FROM mymedia.sync_log").fetchall()))
                assert entry.read_text().startswith("/images/posters/")
                assert not entry.with_suffix(".tmp").exists()
                check_portraits(api, db, entry.read_text())
                assert [sorted(q["Ratings"]) for q in peer.queries if "Ratings" in q] == [["tt100", "tt101", "tt102"]]
                assert [q["Portrait"] for q in peer.queries if "Portrait" in q] == [["AB-123", 321]]
                rows = db.execute("""SELECT x.external_id,c.revision,r.score,r.votes
                    FROM mymedia.catalog_item c JOIN mymedia.catalog_identifier x ON x.item_id=c.id
                    JOIN mymedia.catalog_rating r ON r.item_id=c.id AND r.provider=x.provider
                    WHERE c.library_id=%s ORDER BY x.external_id""", (library,)).fetchall()
                assert rows == [
                    ("invalid", 1, "6.0", "5"), ("tt100", 2, "8.2", "120"),
                    ("tt101", 1, "6.0", "5"), ("tt102", 1, "8.2", "120"),
                ], rows
                assert {"Snapshot": ""} in peer.queries
                for action in ("sync", "ratings"):
                    assert json.loads(expect_http(api, "/manage/maintenance", 200, dict(action=action))) is True
                assert db.execute("""SELECT sync_due<=now(),ratings_due<=now()
                    FROM mymedia.maintenance""").fetchone() == (True, True)
        finally:
            peer.shutdown()


class DiscoveryPeer(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path != "/mymedia.subscriptions.v1.SubscriptionsService/Execute":
            return self.send_error(404)
        if self.headers.get("Authorization") != f"Bearer {self.server.token}":
            return self.send_error(401)
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        query = json.loads(body["parametersJson"])["query"]
        self.server.queries.append(query)
        if query == {"Episodes": [43, False]}:
            result = dict(episode_count=3, numbering=[1, 3], image="", aired=[1], sequels=[])
        elif "Feeds" in query:
            result = [[dict(ep=1, index=0, title="[Other] Active - 01 [1080p]", seeders=3,
                            url="magnet:?xt=urn:btih:" + "a" * 40)], []]
        else:
            return self.send_error(400)
        payload = json.dumps({"resultJson": json.dumps(result)}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def subscription_state(api):
    req = Request(api.base + "/api/subscriptions/state", b"{}", {"Content-Type": "application/json"})
    with urlopen(req, timeout=5) as response:
        return json.load(response)


def check_subscription_deletion(root, kind):
    folder = root / "media" / ("delete-" + kind)
    folder.mkdir()
    if kind == "movie":
        movie = folder / "Harbor (2026) [tmdbid=789].mp4"
        show = dict(kind="movie", enabled=False, ref="tmdb:789", title="Harbor",
                    year=2026, season=1, total=1, skip=[])
        other = dict(show, ref="tmdb:790")
        label = "电影 · Harbor (2026)"
    else:
        movie = folder / "Harbor [bangumiid=789]" / "Harbor.S01E01.mp4"
        movie.parent.mkdir()
        show = dict(kind="anime", enabled=False, bgm=789, title="Harbor",
                    season=1, total=1, skip=[], start=1, include=[], exclude=[], prefer=[],
                    feeds=[dict(url="https://anibt.net/rss/anime.xml?bgmId=789")])
        other = dict(show, season=2)
        label = "番剧 · Harbor · 第 1 季"
    movie.write_bytes(b"test movie")
    state = root / ("deletion-" + kind + ".json")
    state.write_text(json.dumps(dict(live=False, shows={"one": show, "other": other})))
    with server(root, 1, MYMEDIA_SUBSCRIPTIONS_STATE=str(state)) as api, psycopg.connect(url, autocommit=True) as db:
        lib = api("CreateLibrary", dict(name="Delete " + kind, roots=[str(folder)], kind=kind,
                                       provider="local", language="zh-CN"))["id"]
        wait_for(api, "completed", api("ManageTask", dict(action="scan", id=lib))["id"])
        wait_for_idle_library(db, lib)
        item, rev = db.execute("SELECT id::text,revision FROM mymedia.catalog_item WHERE library_id=%s",
                               (lib,)).fetchone()
        path = "/manage/files/" + lib
        intent = dict(action="delete", scope="version", items=[dict(id=item, revision=rev)])
        ordinary = json.loads(expect_http(api, path, 200, intent))
        assert not ordinary["subscriptions"]
        plan = json.loads(expect_http(api, path, 200, dict(intent, deleteSubscriptions=True)))
        assert plan["subscriptions"] == [label], plan
        assert movie.is_file() and len(subscription_state(api)["shows"]) == 2
        confirm = dict(token=plan["token"], confirm="确认永久删除")
        # The host must not act on a preview while another operation holds the file lease.
        with db.transaction():
            db.execute("SELECT pg_advisory_xact_lock(484917304)")
            expect_http(api, path + "/execute", 400, confirm)
        assert movie.is_file() and len(subscription_state(api)["shows"]) == 2
        receipt = json.loads(expect_http(api, path + "/execute", 200, confirm))
        assert receipt["deletedSubscriptions"] == 1 and not movie.exists(), receipt
        assert list(subscription_state(api)["shows"]) == ["other"]
        expect_http(api, path + "/execute", 400, confirm)


def check_active_inventory(root):
    library = root / "active"
    library.mkdir()
    (library / ".media-subscriptions-root").touch()
    state = root / "active.json"
    feed = "https://anibt.net/rss/anime.xml?bgmId=43"
    show = dict(feeds=[dict(url=feed + "&groupSlug=old&groupId=1")],
                kind="anime", enabled=True, title="Active", season=1, bgm=43, total=0,
                start=1, skip=[], include=[], exclude=[], prefer=[])
    state.write_text(json.dumps(dict(live=True, shows={"43": show})))
    with ThreadingHTTPServer(("127.0.0.1", 0), DiscoveryPeer) as peer:
        peer.token = secrets.token_hex(24)
        peer.queries = []
        Thread(target=peer.serve_forever, daemon=True).start()
        try:
            with server(root, 1, MYMEDIA_SUBSCRIPTIONS_STATE=str(state), LIBRARY=str(library),
                        MYMEDIA_DISCOVERY_URL=f"http://127.0.0.1:{peer.server_port}",
                        MYMEDIA_DISCOVERY_TOKEN=peer.token, MYMEDIA_SUBSCRIPTION_PREFETCH="0",
                        MYMEDIA_QB_ENABLED="0", XUNLEI_PRIMARY="0", MIN_GIB="0") as api:
                deadline = time.monotonic() + 8
                while time.monotonic() < deadline:
                    current = subscription_state(api)
                    status = current.get("status", {}).get("43", {})
                    if status.get("retryAt"):
                        assert status["errors"] == ["等待可用下载器"]
                        assert current["shows"]["43"]["total"] == 3 and not current["jobs"]
                        # State polling can interleave independent provider label requests.
                        inventory = [q for q in peer.queries if isinstance(q, dict)
                                     and ("Episodes" in q or "Feeds" in q)]
                        assert inventory[0] == {"Episodes": [43, False]}, inventory
                        assert inventory[1]["Feeds"][1]["feeds"][0]["url"] == feed, inventory
                        return
                    time.sleep(0.1)
                raise AssertionError((status, peer.queries))
        finally:
            peer.shutdown()


def check_paused_inventory(root):
    library = root / "anime"
    library.mkdir()
    (library / ".media-subscriptions-root").touch()
    state = root / "subscriptions.json"
    feed = "https://anibt.net/rss/anime.xml?bgmId=42"
    show = dict(feeds=[dict(url=feed + "&groupSlug=old&groupId=1")],
                kind="anime", enabled=False, title="Paused", season=1, bgm=42, total=3,
                start=1, skip=[2], include=[], exclude=[], prefer=[])
    state.write_text(json.dumps(dict(live=True, shows={"42": show})))
    with server(root, 1, MYMEDIA_SUBSCRIPTIONS_STATE=str(state), LIBRARY=str(library)) as api:
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            current = subscription_state(api)
            status = current.get("status", {}).get("42", {})
            if status.get("localCheck"):
                assert status["gaps"] == [1, 3] and not status["finished"]
                assert current["shows"]["42"]["feeds"][0]["url"] == feed
                assert not current["shows"]["42"]["enabled"] and not current["jobs"]
                return
            time.sleep(0.1)
        raise AssertionError("Paused subscriptions did not check local inventory")


def install_recognizer(root, env):
    model = root / "test-model.bin"
    model.write_bytes(struct.pack("<10I", 0x67676D6C, 51865, 0, 0, 0, 4, 0, 0, 0, 4))
    tool = root / "whisper-cli"
    tool.write_text("""#!/usr/bin/env python3
import json
import sys
from pathlib import Path

args = sys.argv
if "--help" in args:
    sys.exit(0)
assert Path(args[args.index("-f") + 1]).read_bytes()[:4] == b"RIFF"
assert args[args.index("-dtw") + 1] == "tiny" and "-nfa" in args
japanese = args[args.index("-l") + 1] == "ja"
token = dict(text="あ" if japanese else "你", id=1, p=0.99, t_dtw=25)
report = dict(result=dict(language="ja" if japanese else "zh"), transcription=[dict(tokens=[token])])
Path(args[args.index("-of") + 1] + ".json").write_text(json.dumps(report))
""")
    tool.chmod(0o700)
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440",
                    "-t", "2", "-c:a", "pcm_s16le", str(root / "media/review.mkv")], check=True)
    env.update(MYMEDIA_WHISPER_MODEL=str(model), MYMEDIA_SUBTITLES_EXPORT="1",
               PATH=str(root) + os.pathsep + env["PATH"])


def run_host_cases(env, cases):
    result = subprocess.run(
        ["cargo", "test", "--locked", "-p", "mymedia", "--bin", "mymedia",
         "--", "--ignored", "--test-threads=1", "--format=pretty", "--color=never", *cases],
        cwd=repo / "server", env=env, stdout=subprocess.PIPE, text=True,
    )
    print(result.stdout)
    result.check_returncode()
    for case in cases:
        if f"::{case} ... ok" not in result.stdout:
            raise RuntimeError(f"Missing host test: {case}")


def main():
    with psycopg.connect(url) as db:
        if not db.info.dbname.startswith("mymedia_test") or db.execute(
            "SELECT to_regnamespace('mymedia') IS NOT NULL"
        ).fetchone()[0]:
            raise RuntimeError("Expected a fresh disposable mymedia_test database")

    with TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        (root / "media").mkdir()
        with server(root, 1) as api:
            check_uninitialized(api)
            api("Configure", dict(serverName="Host regression", cacheGib=1, apply=True))
            expect_http(api, "/manage/events/export?from=bad", 400)
            expect_http(api, f"/manage/cover/{uuid4()}", 404)
        with psycopg.connect(url) as reset:
            reset.execute("DELETE FROM mymedia.acquisition_state")
        check_paused_inventory(root)
        with psycopg.connect(url) as reset:
            reset.execute("DELETE FROM mymedia.acquisition_state")
        check_active_inventory(root)
        with psycopg.connect(url) as reset:
            reset.execute("DELETE FROM mymedia.acquisition_state")
        check_subscription_deletion(root, "movie")
        with psycopg.connect(url) as reset:
            reset.execute("DELETE FROM mymedia.acquisition_state")
        check_subscription_deletion(root, "anime")
        check_metadata_sync(root)
        env = {k: v for k, v in os.environ.items() if not k.startswith("MYMEDIA_")}
        env.update(MYMEDIA_TEST_DATABASE_URL=url, MYMEDIA_DATA_DIR=str(root / "1"),
                   MYMEDIA_MEDIA_ROOT=str(root / "media"), MYMEDIA_SUBSCRIPTION_PREFETCH="1")
        run_host_cases(env, DATABASE_CASES)
        install_recognizer(root, env)
        sample = root / "sample.h264"
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=size=64x64:rate=25",
                        "-t", "1", "-c:v", "libx264", "-threads", "1", str(sample)], check=True)
        with ThreadingHTTPServer(("127.0.0.1", 0), ProcessingPeer) as peer:
            peer.requests = []
            peer.translations = []
            peer.token = secrets.token_hex(24)
            Thread(target=peer.serve_forever, daemon=True).start()
            base = f"http://127.0.0.1:{peer.server_port}"
            env.update(MYMEDIA_INSPECTOR_URL=base, MYMEDIA_TEST_AVC=str(sample),
                       MYMEDIA_TRANSLATION_URL=base, MYMEDIA_TRANSLATION_TOKEN=peer.token,
                       MYMEDIA_PRIVATE_AUTO_CAPTIONS="1", MYMEDIA_PRIVATE_SUBTITLECAT="1")
            try:
                run_host_cases(env, MEDIA_CASES)
            finally:
                peer.shutdown()
        assert [q["texts"] for q in peer.translations] == [["Welcome home."]], peer.translations
        assert peer.translations[0]["subtitle"]
        assert [q.get(9, 0) for q in peer.requests] == [1, 1, 0]
        for query in peer.requests:
            rate = json.loads(query[1])["streams"][0]["r_frame_rate"]
            num, den = map(int, rate.split("/"))
            assert den > 0 and num == 25 * den, rate


if __name__ == "__main__":
    main()
