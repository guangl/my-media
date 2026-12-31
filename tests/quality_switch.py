"""Restore a real alternate cut, then replay an offline session from the newer cut."""
import json
import random
import subprocess
import tempfile
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen
from uuid import uuid4

import psycopg
from harness import server, url
from subscriptions_readiness import identity


def fixture(root, dest, samples, times):
    audio = root / "audio.raw"
    audio.write_bytes(samples)
    captions = root / "track.srt"

    def clock(seconds):
        return f"00:{seconds // 60:02}:{seconds % 60:02},000"

    captions.write_text("".join(
        f"{i}\n{clock(t)} --> {clock(t + 1)}\n对白第{i}句\n\n" for i, t in enumerate(times, 1)
    ))
    subprocess.run([
        "ffmpeg", "-v", "error", "-nostdin", "-f", "lavfi", "-i",
        f"color=s=64x64:r=1:d={len(samples) // 800}", "-f", "s16le", "-ar", "400", "-ac", "1",
        "-i", audio, "-i", captions, "-metadata:s:s:0", "language=zho", "-c:s", "srt",
        "-c:v", "mpeg4", "-c:a", "pcm_s16le", "-ar", "8000", "-f", "matroska", dest,
    ], check=True)


def main():
    with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
        if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
            "SELECT to_regnamespace('mymedia')"
        ).fetchone()[0]:
            raise RuntimeError("Requires a fresh disposable database")
        root = Path(tmp).resolve()
        area = root / "media" / "movies"
        area.mkdir(parents=True)
        (area / ".media-subscriptions-root").touch()
        path = area / "Coast.mkv"
        tag = "upgrade-" + uuid4().hex
        backup = area / f".quality-{tag}.bak"
        raw = random.Random(123).randbytes(900 * 800)
        cut = random.Random(124).randbytes(90 * 800) + raw[:400 * 800] + raw[420 * 800:]
        fixture(root, backup, raw, [12, 451, 750])
        fixture(root, path, cut, [102, 521, 820])
        before, stamp = identity(path)
        with server(root, 1) as api:
            api("Configure", dict(apply=True, serverName="换版测试", cacheGib=1))
        lib = db.execute("""INSERT INTO mymedia.library(name,kind,language,provider,roots)
            VALUES ('影片','movie','zh-CN','tmdb',%s) RETURNING id""", ([str(area)],)).fetchone()[0]
        item, key = db.execute("""INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,
            series,season,episode,year,technical,problem,provider,external_id,meta_title,probe_present,
            probe_video,probe_audio,probe_height,probe_width,probe_duration,probe_chinese,note,refreshed_at,refresh_at)
            VALUES (%s,%s,%s,%s,'','','','2025','video','','tmdb','123','Coast',true,'mpeg4',
            ARRAY['pcm_s16le'],64,64,970,'yes','已采集',now(),now()+interval '1 day')
            RETURNING id,mymedia.cut_key(library_id,path,manual_cut)""",
            (lib, str(area), str(path), stamp)).fetchone()
        session = db.execute("""INSERT INTO mymedia.play_session(file_id,item_id,duration,watch_key,position,sequence,device)
            SELECT id,%s,970,%s,820,1,'Mac' FROM mymedia.media_file WHERE path=%s RETURNING id""",
            (item, key, str(path))).fetchone()[0]
        db.execute("""INSERT INTO mymedia.resume(watch_key,item_id,session,started,position)
            VALUES (%s,%s,%s,now(),820)""", (key, item, session))
        state = root / "state.json"
        state.write_text(json.dumps(dict(live=False, shows={}, _revisions={
            str(item): [dict(tag=tag, current=before, original=identity(backup)[0], mapped=True)]
        })))
        settings = dict(MYMEDIA_SUBSCRIPTIONS_STATE=str(state), MOVIE_LIBRARY=str(area),
                        MYMEDIA_AUTO_IMPORT="0", MYMEDIA_AUTO_ORGANIZE="0", MYMEDIA_AUTO_CAPTION_REVIEW="0",
                        MYMEDIA_VALKEY_URL="", MYMEDIA_SUBSCRIPTION_PREFETCH="0")
        with server(root, 1, **settings) as api:
            def quality(op):
                request = Request(api.base + "/api/subscriptions/quality",
                                  json.dumps(dict(op=op, itemId=str(item), tag=tag)).encode(),
                                  {"Content-Type": "application/json"})
                try:
                    with urlopen(request, timeout=60) as reply:
                        return json.load(reply)
                except HTTPError as error:
                    raise AssertionError(error.read()) from error

            status = quality("status")
            assert status["mapped"] and status["restore"] == tag, status
            # The added opening scene has no counterpart in the backup.
            db.execute("UPDATE mymedia.resume SET position=30")
            try:
                quality("restore")
            except AssertionError as error:
                assert "剪辑场景缺失" in error.args[0].decode(), error
            else:
                raise AssertionError("restored despite a deleted resume scene")
            assert identity(path)[0] == before and quality("status")["restore"] == tag
            assert db.execute("SELECT position FROM mymedia.resume").fetchall() == [(30,)]
            assert not db.execute("SELECT FROM mymedia.acquisition_switch").fetchall()
            db.execute("UPDATE mymedia.resume SET position=820")
            assert quality("restore")["changed"]
            assert path.read_bytes() == backup.read_bytes()
            assert not db.execute("SELECT FROM mymedia.acquisition_switch").fetchall()
            assert db.execute("SELECT position FROM mymedia.resume").fetchall() == [(750,)]
            assert db.execute("SELECT position,superseded FROM mymedia.play_session").fetchall() == [(820, True)]
            api("WatchState", dict(action="progress", itemId=str(item), session=str(uuid4()),
                offlineSource=str(session), offlineStarted=db.execute("SELECT extract(epoch FROM clock_timestamp())::float8").fetchone()[0]+1,
                sequence=1, position=850, elapsed=10))
            assert db.execute("SELECT position FROM mymedia.resume").fetchall() == [(750,)]
            assert db.execute("SELECT count(*) FROM mymedia.play_session WHERE superseded").fetchone() == (2,)
        with server(root, 2, **settings) as api:
            assert db.execute("SELECT position FROM mymedia.resume").fetchall() == [(750,)]
            assert api("WatchState", dict(action="resume", itemId=str(item)))["records"][0]["position"] == 750
            # Read progress through the same projection the subscription play button uses.
            items = api("Catalog", dict(skipStats=True, includeProgress=True, itemIds=[str(item)]))["items"]
            assert len(items) == 1 and items[0]["progress"]["position"] == 750, items
        print("Quality restore and offline history OK", item)


if __name__ == "__main__":
    main()
