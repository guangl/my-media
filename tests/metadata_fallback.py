"""Check automatic and bound metadata recovery using loopback-only providers."""

import json
import shutil
import subprocess
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event, Thread
from urllib.parse import parse_qs, urlparse
from urllib.request import Request, urlopen

import psycopg
import translation_rpc
from metadata_service import metadata_service
from service_egress import TOKEN, peer
from harness import server, url, wait_for, wait_for_idle_library

MOVIES = {
    "Shore",
    "Moon",
    "Fog",
    "Old",
    "Twin",
    "Travel",
    "Wrong",
    "Access",
    "Mismatch",
    "Rate",
    "Later",
    "Rebound",
    "Retrying",
    "Picked",
    "Locked",
    "Selected",
}
WIKI = {"Moon": ["Q15"], "Shore": ["Q11"], "Fog": ["Q12", "Q13"], "Old": ["Q14"], "Retrying": []}


def entity(qid):
    def claim(value):
        return [{"mainsnak": {"datavalue": {"value": value}}}]

    title = next(title for title, ids in WIKI.items() if qid in ids)
    year = "2011" if qid == "Q14" else "2010"
    result = {
        "id": qid,
        "labels": {"en": {"value": title}, "zh-hant": {"value": "海岸線"}},
        "descriptions": {"zh-hant": {"value": "沿著海岸線啟程。"}},
        "claims": {
            "P31": claim({"id": "Q11424"}),
            "P577": claim({"time": f"+{year}-01-01T00:00:00Z", "precision": 11}),
        },
    }
    if qid == "Q15":
        result["claims"]["P4947"] = claim("37")
        result["labels"]["zh-hant"]["value"] = "月亮"
        result["descriptions"]["zh-hant"]["value"] = "2010年動畫電影"
    return result


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        req = urlparse(self.path)
        query = parse_qs(req.query)
        if req.path == "/tmdb/search/movie":
            title = query["query"][0]
            self.server.calls.append(("search", title))
            assert query["language"] == ["zh-TW"] and query["year"] == ["2010"]
            if title == "Moon":
                return self.reply({"results": []})
            if title == "Rebound" and not self.server.recovered.is_set():
                return self.reply({"success": False, "status_code": 7, "results": []})
            hits = {"Twin": [20, 21], "Travel": [30], "Wrong": [31], "Rebound": [32], "Mismatch": [35]}
            if self.server.recovered.is_set():
                hits["Retrying"] = [34]
            if title in hits:
                return self.reply(
                    {
                        "results": [
                            {"id": key, "title": title, "release_date": "2010-01-01"} for key in hits[title]
                        ]
                    }
                )
            self.send_response({"Access": 403, "Rate": 429}.get(title, 503))
            if title == "Later":
                self.send_header("Retry-After", "60")
            self.end_headers()
            return
        if req.path.startswith("/tmdb/movie/"):
            key = int(req.path.split("/")[-1])
            assert query["language"] == ["zh-TW"]
            expanded = "append_to_response" in query
            self.server.calls.append(("expanded" if expanded else "basic", key))
            if key == 37:
                return self.reply({
                    "id": key, "title": "月亮", "original_title": "Moon",
                    "overview": "少女踏上了穿越星空尋找月亮的旅程。",
                    "release_date": "2010-01-01", "external_ids": {"wikidata_id": "Q15"},
                })
            if expanded and key not in (32, 34, 35):
                return self.send_error(502)
            return self.reply(
                {
                    "id": 99 if key in (31, 35) else key,
                    "title": "旅程",
                    "overview": "A long journey." if key == 30 else "遠行的故事。",
                    "release_date": "2010-01-01",
                }
            )
        # Search and the harvest adapter use distinct fixture prefixes.
        if req.path in ("/wikidata/wiki/Special:EntityData/Q15.json", "/Wikidata/wiki/Special:EntityData/Q15.json"):
            return self.reply({"entities": {"Q15": entity("Q15")}})
        if req.path in ("/wikidata/w/api.php", "/Wikidata/w/api.php"):
            if query["action"] == ["query"]:
                title = query["srsearch"][0].split('"')[1]
                self.server.calls.append(("wiki", title))
                return self.reply({"query": {"search": [{"title": q} for q in WIKI.get(title, [])]}})
            assert query["action"] == ["wbgetentities"]
            if self.headers["User-Agent"].startswith("MediaSubscriptions/"):
                assert query["languages"] == ["zh-cn|zh-hans|zh|en|ja"]
                assert query["props"] == ["labels|claims|descriptions"]
            else:
                assert "zh-hant" in query["languages"][0] and query["sitefilter"] == ["enwiki"]
            ids = query["ids"][0].split("|")
            self.server.calls.append(("entities", tuple(ids)))
            return self.reply({"entities": {qid: entity(qid) for qid in ids}})
        self.server.calls.append(("unexpected", req.path))
        self.send_error(404)

    def do_POST(self):
        data = translation_rpc.request(self)
        self.server.calls.append(("translator", self.path))
        assert data["target_language"] == "zh-TW" and not data.get("subtitle")
        if self.path == translation_rpc.TRANSLATE:
            assert self.headers["Authorization"] == "Bearer primary"
            return self.send_error(503)
        assert self.path == "/standby" + translation_rpc.TRANSLATE
        assert self.headers["Authorization"] == "Bearer secondary"
        translation_rpc.reply(self, [
            "遠行的故事。" if text == "A long journey." else text for text in data["texts"]
        ])

    def reply(self, data):
        payload = json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def completed(db):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        rows = {
            title: (provider, external, dict(title=name, summary=summary, _machineSource={"summary": original},
                                             _machineTarget={"summary": target}), failures, note)
            for title, provider, external, name, summary, original, target, failures, note in db.execute("""
                SELECT series,provider,external_id,meta_title,meta_summary,t.source_text,t.target_language,refresh_failures,note
                FROM mymedia.catalog_item c LEFT JOIN mymedia.catalog_translation t ON t.item_id=c.id AND t.field='summary'
                WHERE claim IS NULL AND refreshed_at IS NOT NULL
                AND refresh_at > now()
            """)
        }
        if rows.keys() == MOVIES:
            return rows
        time.sleep(0.15)
    raise AssertionError(
        db.execute("SELECT series,provider,year,problem,note FROM mymedia.catalog").fetchall()
    )


def exercise(db, api, folder, fixture, remote):
    api("Configure", {"serverName": "Metadata fallback", "cacheGib": 1, "apply": True})
    db.execute("UPDATE mymedia.work_limit SET slots=0,retries=2,delay=600 WHERE kind='metadata'")
    library = api(
        "CreateLibrary",
        {
            "name": "Films",
            "kind": "movie",
            "roots": [str(folder)],
            "language": "zh-TW",
            "provider": "auto",
        },
    )["id"]
    wait_for(api, "completed")
    wait_for_idle_library(db, library)
    assert (
        db.execute("""
        UPDATE mymedia.catalog SET locked=ARRAY['summary'],meta_summary='手工簡介'
        WHERE series IN ('Locked','Picked')
    """).rowcount
        == 2
    )
    assert (
        db.execute("""
        UPDATE mymedia.catalog SET provider='tmdb',
        external_id=CASE WHEN series='Picked' THEN '33' ELSE '' END
        WHERE series IN ('Picked','Selected')
    """).rowcount
        == 2
    )
    db.execute("UPDATE mymedia.work_limit SET slots=2 WHERE kind='metadata'")
    rows = completed(db)
    assert rows["Moon"][:2] == ("wikidata", "Q15"), rows["Moon"]
    assert rows["Moon"][2]["summary"] == "少女踏上了穿越星空尋找月亮的旅程。", rows["Moon"]
    assert rows["Shore"][:2] == ("wikidata", "Q11")
    assert rows["Shore"][2]["title"] == "海岸線"
    assert rows["Shore"][2]["summary"] == "沿著海岸線啟程。"
    assert rows["Travel"][:2] == ("tmdb", "30")
    assert rows["Travel"][2]["summary"] == "遠行的故事。"
    assert rows["Travel"][2]["_machineSource"]["summary"] == "A long journey."
    assert rows["Travel"][2]["_machineTarget"]["summary"] == "zh-TW"
    assert [arg for kind, arg in fixture.calls if kind == "translator"][:2] == [
        translation_rpc.TRANSLATE,
        "/standby" + translation_rpc.TRANSLATE,
    ]
    assert rows["Picked"][:2] == ("tmdb", "33")
    assert rows["Picked"][2]["summary"] == rows["Locked"][2]["summary"] == "手工簡介"
    assert rows["Selected"][:2] == ("tmdb", "")
    assert rows["Twin"][3:] == (0, "未找到唯一匹配")
    assert sorted(arg for kind, arg in fixture.calls if kind == "wiki") == sorted(WIKI)
    assert sorted(arg for kind, arg in fixture.calls if kind == "basic") == [30, 31, 33]
    for title in MOVIES - {"Moon", "Shore", "Travel", "Picked", "Twin"}:
        assert not rows[title][1] and rows[title][3] == 1 and "稍后重试" in rows[title][4], rows[title]
    assert not db.execute("""
        SELECT FROM mymedia.metadata_response_property
            WHERE (path=ARRAY['id'] AND number_value=99) OR (path=ARRAY['success'] AND NOT boolean_value)
    """).fetchall()
    # The shortest supported queue delay must allow a real new request even
    # though duplicate requests from the first batch share a 60-second cooldown.
    fixture.recovered.set()
    db.execute("UPDATE mymedia.catalog SET refresh_at=now() WHERE series='Rebound'")
    db.execute("""UPDATE mymedia.catalog SET refresh_at=now()+interval '5 seconds',refreshed_at=NULL
                  WHERE series='Retrying'""")
    recovered = completed(db)
    assert recovered["Rebound"][:2] == ("tmdb", "32") and recovered["Rebound"][3] == 0
    assert fixture.calls.count(("search", "Rebound")) == 2
    assert fixture.calls.count(("search", "Retrying")) == 2, recovered["Retrying"]
    assert recovered["Retrying"][:2] == ("tmdb", "34") and recovered["Retrying"][3] == 0
    assert not [entry for entry in fixture.calls if entry[0] == "unexpected"], fixture.calls
    # Subscription details must use the same public lookup path without
    # publishing the preview or disclosing its library root.
    (folder / ".media-subscriptions-root").touch()

    def subscription(action, payload):
        request = Request(
            api.base + "/api/subscriptions/" + action,
            json.dumps(payload).encode(),
            {"Content-Type": "application/json"},
        )
        with urlopen(request, timeout=10) as response:
            return json.load(response)

    # Search goes through the real discovery process, then metadata supplies details.
    if remote:
        labels = subscription("state", {"compact": True})["sources"]
        assert labels["movie"].startswith("Wikidata · ") and labels["series"].startswith("TVmaze · "), labels
        [result] = subscription("discover", {"kind": "movie", "q": "Moon"})
        assert result["ref"] == "wikidata:Q15", result
    details = subscription("details", {"kind": "movie", "ref": "wikidata:Q15"})
    if remote:
        assert result["details"] == details
    assert subscription("details", {"kind": "movie", "ref": "wikidata:Q15"}) == details
    assert details["summary"] == rows["Moon"][2]["summary"]
    assert not any(key.startswith("_") for key in details)

    request = Request(
        api.base + "/api/subscriptions/details",
        json.dumps({"kind": "movie", "ref": "tmdb:36"}).encode(),
        {"Content-Type": "application/json"},
    )
    for _ in range(2):
        with urlopen(request, timeout=10) as response:
            preview = json.load(response)
            assert preview["title"] == "旅程" and str(folder) not in str(preview), preview
    assert fixture.calls.count(("basic", 36)) == 1
    assert not db.execute("SELECT FROM mymedia.catalog WHERE external_id='36'").fetchall()
    print("Metadata fallback, retry and subscription preview passed for", len(rows), "movies")


if __name__ == "__main__":
    with (
        psycopg.connect(url, autocommit=True) as db,
        TemporaryDirectory() as tmp,
        ThreadingHTTPServer(("127.0.0.1", 0), Provider) as fixture,
    ):
        if (
            not __debug__
            or not db.info.dbname.startswith("mymedia_test")
            or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
        ):
            raise RuntimeError("Requires a fresh disposable mymedia_test database")
        root = Path(tmp).resolve()
        folder = root / "media" / "movies"
        folder.mkdir(parents=True)
        clip = root / "clip.mp4"
        subprocess.run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=160x90:d=1",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=d=1",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
                str(clip),
            ],
            check=True,
            timeout=20,
        )
        for title in MOVIES:
            shutil.copyfile(clip, folder / f"{title} (2010).mp4")
        fixture.calls = []
        fixture.recovered = Event()
        Thread(target=fixture.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{fixture.server_port}"
        try:
            with peer("discovery", TOKEN=TOKEN, MYMEDIA_TEST_WIKI_PORT=str(fixture.server_port)) as discovery, metadata_service(fixture.server_port) as metadata, server(
                root,
                1,
                **metadata,
                MYMEDIA_DISCOVERY_URL=discovery, MYMEDIA_DISCOVERY_TOKEN=TOKEN,
                MYMEDIA_METADATA_TMDB="1",  # Stale host setting cannot select a different source.
                MYMEDIA_TMDB_API_KEY="" if metadata["MYMEDIA_METADATA_URL"] else "dummy",
                MYMEDIA_FIXTURE_PORT=str(fixture.server_port),
                MYMEDIA_SUBSCRIPTION_PREFETCH="1",
                MYMEDIA_SUBSCRIPTIONS_STATE=str(root / "state.json"),
                MYMEDIA_AUTO_AI_LIBRARIES="",
                MYMEDIA_AUTO_TRANSLATE_LIBRARIES="*",
                MYMEDIA_METADATA_TRANSLATION_URL="",
                MYMEDIA_METADATA_TRANSLATION_TOKEN="",
                MYMEDIA_TRANSLATION_URL=base,
                MYMEDIA_TRANSLATION_TOKEN="primary",
                MYMEDIA_TRANSLATION_FALLBACK_URL=base + "/standby",
                MYMEDIA_TRANSLATION_FALLBACK_TOKEN="secondary",
            ) as api:
                exercise(db, api, folder, fixture, bool(metadata["MYMEDIA_METADATA_URL"]))
        finally:
            fixture.shutdown()
