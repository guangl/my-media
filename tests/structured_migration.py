"""Compare direct installation and upgrades in M1’s disposable database."""

import json
import re
from pathlib import Path

import psycopg
from module_policy import check_schema
from render_query import render_statement


V1 = Path(__file__).parent / "fixtures/schema_v1.sql"


def upgrade_scripts(migrations):
    source = "\n".join((migrations / "legacy" / name).read_text()
                       for name in ("upgrade.sql", "upgrade_33_38.sql"))
    scripts = [V1.read_text()]
    for section in source.split("\n-- upgrade to ")[1:]:
        version, sql = section.split("\n", 1)
        assert int(version) == len(scripts) + 1
        scripts.append(sql)
    assert len(scripts) == 38
    for path in sorted(migrations.glob("[0-9]*_*.sql")):
        if path.name == "0038_initial.sql":
            continue
        assert int(path.name.split("_")[0]) == len(scripts) + 1
        scripts.append(path.read_text())
    return scripts


def structure(db):
    # Exclude physical OIDs and dropped column slots. Compare the logical
    # definitions even for objects not covered by the application fixtures.
    return db.execute("""
        SELECT 'column',c.relname,a.attname,format_type(a.atttypid,a.atttypmod),
            concat(row_number() OVER (PARTITION BY c.oid ORDER BY a.attnum), ':',
                   a.attnotnull,a.attidentity,a.attgenerated,pg_get_expr(d.adbin,d.adrelid))
        FROM pg_class c JOIN pg_attribute a ON a.attrelid=c.oid
        LEFT JOIN pg_attrdef d ON d.adrelid=c.oid AND d.adnum=a.attnum
        WHERE c.relnamespace='mymedia'::regnamespace AND c.relkind IN ('r','c','v')
          AND a.attnum>0 AND NOT a.attisdropped
        UNION ALL SELECT 'constraint',conrelid::regclass::text,conname,'',pg_get_constraintdef(oid)
            FROM pg_constraint WHERE connamespace='mymedia'::regnamespace
        UNION ALL SELECT 'index',tablename,indexname,'',indexdef FROM pg_indexes WHERE schemaname='mymedia'
        UNION ALL SELECT 'view',viewname,'','',definition FROM pg_views WHERE schemaname='mymedia'
        UNION ALL SELECT 'function',proname,'','',pg_get_functiondef(oid)
            FROM pg_proc WHERE pronamespace='mymedia'::regnamespace
        UNION ALL SELECT 'trigger',tgrelid::regclass::text,tgname,'',pg_get_triggerdef(t.oid)
            FROM pg_trigger t JOIN pg_class c ON c.oid=t.tgrelid
            WHERE NOT t.tgisinternal AND c.relnamespace='mymedia'::regnamespace
        ORDER BY 1,2,3,4,5
    """).fetchall()


def initial_data(db):
    return db.execute("""
        SELECT (SELECT s::text FROM mymedia.publish_state s),
               (SELECT p::text FROM mymedia.event_policy p),
               (SELECT a::text FROM mymedia.appearance a),
               (SELECT ordered FROM mymedia.maintenance),
               (SELECT array_agg(w::text ORDER BY kind) FROM mymedia.work_limit w)
    """).fetchone()


def check_storage_types(db, *, native=False):
    # Check the installed schema, including arrays, domains and named row
    # types. After the native query migration, include views and routines.
    offending = db.execute("""
        WITH RECURSIVE types(owner,field,typ) AS (
            SELECT c.relname,a.attname,a.atttypid
            FROM pg_class c JOIN pg_attribute a ON a.attrelid=c.oid
            WHERE c.relnamespace='mymedia'::regnamespace AND c.relkind IN ('r','p','m','c')
              AND a.attnum>0 AND NOT a.attisdropped
            UNION
            SELECT owner,field,coalesce(nullif(t.typelem,0),t.typbasetype)
            FROM types JOIN pg_type t ON t.oid=typ WHERE t.typelem<>0 OR t.typbasetype<>0
        )
        SELECT owner,field FROM types WHERE typ IN ('json'::regtype,'jsonb'::regtype)
    """).fetchall()
    assert not offending, offending
    if native:
        assert not db.execute(r"""
            SELECT proname FROM pg_proc WHERE pronamespace='mymedia'::regnamespace
              AND pg_get_functiondef(oid) ~* '\m(jsonb?(_[a-z_]+)?|to_jsonb?|row_to_json|array_to_json)\M'
            UNION ALL SELECT viewname FROM pg_views WHERE schemaname='mymedia' AND definition ~* 'json'
            UNION ALL SELECT table_name FROM information_schema.columns WHERE table_schema='mymedia'
              AND (data_type IN ('json','jsonb') OR column_default ~* 'json')
        """).fetchall()


def check_v33(db, scripts):
    with db.transaction(force_rollback=True):
        for sql in scripts[:32]:
            db.execute(sql)
        db.execute("UPDATE mymedia.schema_version SET version=32")
        library = db.execute("""INSERT INTO mymedia.library(name,kind,language,roots)
            VALUES('upgrade','movie','zh-CN','{/films}') RETURNING id""").fetchone()[0]
        item = db.execute("""INSERT INTO mymedia.catalog(library_id,root,path,fingerprint,series,
            season,episode,year,technical,problem,provider,metadata_extra,probe_extra)
            VALUES(%s,'/films','a','v','Film','','','','','','local',
                '{"_credits":[{"name":"Actor"}]}','{"tracks":[{"kind":"audio"}]}') RETURNING id""", (library,)).fetchone()[0]
        unknown = {"0": {}, "_extensions": [None, [], True, 0, {"nested": "ok"}]}
        theme = {"tint": [0.2, 0, 1], "hidden": [], "font": None, "size": 18, **unknown}
        db.execute("UPDATE mymedia.appearance SET settings=%s,revision=12", (json.dumps(theme),))
        signature = [{"video": [0, 2**64-1, 0], "audio": [], "future": unknown}]
        db.execute("""INSERT INTO mymedia.media_sample VALUES(%s,%s,'v',45,%s)""",
                   (item, library, json.dumps(signature)))
        db.execute("""INSERT INTO mymedia.subtitle_job(item_id,version,status,lease,digest,reserved_rejections)
            VALUES(%s,'v','running',gen_random_uuid(),'keep','{"source":"offset"}')""", (item,))
        paths = [{"path": "a", "target": None, "item": str(item), "bytes": 2**64-1,
                  "destination_dir": ["/films", 2, 3], "extra": unknown}, {"path": "a"}]
        manifest = {"action": "move", "roots": ["/films"], "files": paths}
        intent = {"items": [{"id": str(item), "revision": 19}], "root": 0, "scope": "work", "track": None}
        db.execute("""INSERT INTO mymedia.file_plan(library_id,intent,manifest,completed,status)
            VALUES(%s,%s,%s,%s,'interrupted')""",
                   (library, json.dumps(intent), json.dumps(manifest), json.dumps(paths[::-1])))
        request = {"query": "Film", "year": 2026, "export": {"raw": True},
                   "targets": [{"id": str(item), "revision": "19"}] * 2}
        candidates = [{"id": "42", "title": "Film", "year": None, "match_titles": []}] * 2
        result = {"fields": {"title": "Film", "original_languages": ["en"], "rating": {"value": 8.2}},
                  "sources": [{"provider": "A", "data": [unknown, i]} for i in range(20)]}
        db.execute("""INSERT INTO mymedia.harvest(library,batch,request,candidates,record,claim)
            VALUES(%s,gen_random_uuid(),%s,%s,%s,gen_random_uuid())""",
                   (library, json.dumps(request), json.dumps(candidates), json.dumps(result)))
        db.execute("INSERT INTO mymedia.metadata_response VALUES('abc',%s,now())", (json.dumps(result["sources"]),))
        state = """SELECT claim,due,(SELECT lease FROM mymedia.subtitle_job),
            (SELECT count(*) FROM mymedia.outbox),(SELECT count(*) FROM mymedia.event_log) FROM mymedia.harvest"""
        before = db.execute(state).fetchone()
        upgrade = scripts[32]
        try:
            with db.transaction():
                db.execute("CREATE TYPE mymedia.probe_supplement AS (blocker integer)")
                db.execute(upgrade)
        except psycopg.errors.DuplicateObject as error:
            assert "probe_supplement" in str(error)
        else:
            raise AssertionError("v33 failure did not roll back")
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (32,)
        assert db.execute("SELECT manifest,completed FROM mymedia.file_plan").fetchone() == (manifest, paths[::-1])
        assert db.execute(state).fetchone() == before
        db.execute(upgrade)
        check_storage_types(db)
        assert db.execute(state).fetchone() == before
        assert db.execute("SELECT revision,(settings).size,mymedia.wire(settings) FROM mymedia.appearance").fetchone() == (
            12, 18, theme)
        for legacy in ({"blur": "invalid"}, {"font": {"nested": 1}}, {"motion": "true"}):
            assert db.execute("SELECT mymedia.wire(mymedia.snapshot(NULL::mymedia.theme,%s))",
                              (json.dumps(legacy),)).fetchone() == (legacy,)
        assert db.execute("SELECT mymedia.wire_list(signature) FROM mymedia.media_sample").fetchone() == (signature,)
        assert db.execute("SELECT digest,mymedia.rejection_map(reserved_rejections) FROM mymedia.subtitle_job").fetchone() == (
            "keep", {"source": "offset"})
        assert db.execute("""SELECT mymedia.wire(intent),mymedia.wire(manifest)||jsonb_build_object('files',
            mymedia.plan_files(id,false)),mymedia.plan_files(id,true),file_count,completed_count
            FROM mymedia.file_plan""").fetchone() == (intent, manifest, paths[::-1], 2, 2)
        assert db.execute("""SELECT mymedia.wire(request),mymedia.wire_list(candidates),mymedia.wire(record),
            result_title,original_languages,target_ids FROM mymedia.harvest""").fetchone() == (
                request, candidates, result, "Film", ["en"], [item, item])
        assert db.execute("SELECT mymedia.restore(payload) FROM mymedia.metadata_response").fetchone() == (result["sources"],)
        for step in scripts[33:]:
            db.execute(step)
        assert db.execute(state).fetchone() == before
        assert db.execute("SELECT configured,revision,pref_size,pref_hidden FROM mymedia.appearance").fetchone() == (
            True, 12, 18, [])
        assert db.execute("SELECT kind FROM mymedia.appearance_property WHERE path=ARRAY['font']").fetchone() == ("null",)
        assert db.execute("SELECT video,audio FROM mymedia.sample_slice").fetchone() == ([0, 2**64-1, 0], [])
        assert db.execute("SELECT source,reason FROM mymedia.reserved_rejection").fetchone() == ("source", "offset")
        assert db.execute("""SELECT path,target_present,bytes,destination_path
            FROM mymedia.plan_path ORDER BY position""").fetchall() == [
                ("a", True, 2**64-1, "/films"), ("a", False, None, None)]
        assert db.execute("SELECT item_id,revision FROM mymedia.harvest_selection ORDER BY position").fetchall() == [
            (item, "19")] * 2
        assert db.execute("SELECT id,match_titles FROM mymedia.harvest_choice ORDER BY position").fetchall() == [
            ("42", [])] * 2
        assert db.execute("""SELECT title,original_languages,rating_value::text FROM mymedia.harvest_snapshot
            WHERE position=0""").fetchone() == ("Film", ["en"], "8.2")
        assert db.execute("SELECT count(*) FROM mymedia.harvest_snapshot WHERE position>0").fetchone() == (20,)
        db.execute("DELETE FROM mymedia.file_plan")
        for table in ("plan_path", "plan_receipt"):
            assert not db.execute(f"SELECT FROM mymedia.{table}").fetchall()


def check_v44(db, sql):
    # This fixture is isolated from the earlier video-only upgrade inventory.
    with db.transaction(force_rollback=True):
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (43,)
        library = db.execute("""INSERT INTO mymedia.library(name,kind,language,roots)
            VALUES('local progress','music','zh-CN','{/disc}') RETURNING id""").fetchone()[0]
        item = db.execute("""INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,series,
            season,episode,year,technical,problem,provider,revision,probe_duration,meta_title,locked)
            VALUES(%s,'/disc','/disc/a.flac','stamp','Disc','','','','','','local',19,12,'自定义','{title}')
            RETURNING id""", (library,)).fetchone()[0]
        unit = """INSERT INTO mymedia.catalog_content(item_id,position,title,start_ms)
            VALUES(%s,1,'曲目',0)"""
        db.execute(unit, (item,))
        insert = """INSERT INTO mymedia.local_media_progress(item_id,version,unit_index,position_ms,fraction)
            VALUES(%s,1,0,0,%s)"""
        try:
            with db.transaction():
                db.execute(sql)
                db.execute("UPDATE mymedia.schema_version SET version=44")
                db.execute(insert, (item, 1.25))
        except psycopg.errors.CheckViolation:
            pass
        else:
            raise AssertionError("invalid fraction should abort the upgrade")
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (43,)
        for table in ("local_media_progress", "local_media_source"):
            assert db.execute("SELECT to_regclass(%s)", ("mymedia." + table,)).fetchone() == (None,)
        db.execute(sql)
        assert db.execute("""SELECT s.kind,s.revision,c.meta_title,c.locked,t.start_ms
            FROM mymedia.local_media_source s JOIN mymedia.catalog_item c USING(id)
            JOIN mymedia.catalog_content t ON t.item_id=c.id WHERE c.id=%s""", (item,)).fetchone() == (
                "music", 19, "自定义", ["title"], 0)
        assert not db.execute("SELECT FROM mymedia.local_media_progress").fetchall()
        db.execute(insert, (item, 0))
        db.execute("DELETE FROM mymedia.catalog_content WHERE item_id=%s", (item,))
        db.execute(unit, (item,))
        assert db.execute("SELECT item_id,version FROM mymedia.local_media_progress").fetchall() == [(item, 1)]
        db.execute("DELETE FROM mymedia.catalog_item WHERE id=%s", (item,))
        assert not db.execute("SELECT FROM mymedia.local_media_progress").fetchall()


def check_structured_upgrade(db, migrations):
    assert db.info.dbname.startswith("mymedia_test")
    scripts = upgrade_scripts(migrations)
    check_v33(db, scripts)
    with db.transaction(force_rollback=True):
        baseline = (migrations / "0038_initial.sql").read_text()
        # A clean final catalog alone cannot detect temporary legacy structures.
        assert not re.search(r"\b(jsonb?\w*|to_jsonb?|row_to_json|array_to_json)\b|\b(unnest|row)\s*\(|"
                             r"\bCREATE\s+TYPE\b|\bDROP\s+(TYPE|TABLE|COLUMN|VIEW)\b", baseline, re.I)
        db.execute(baseline)
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (38,)
        for sql in scripts[38:]:
            db.execute(sql)
        check_storage_types(db, native=True)
        check_schema(db)
        fresh = structure(db)
        defaults = initial_data(db)
    with db.transaction(force_rollback=True):
        for sql in scripts[:27]:
            db.execute(sql)
        db.execute("UPDATE mymedia.schema_version SET version=27")
        library = db.execute("""INSERT INTO mymedia.library(name,kind,language,roots,rules)
            VALUES('archive','anime','zh-CN','{/shows}','{"watch":false,"refreshDays":14,"customRule":42}')
            RETURNING id""").fetchone()[0]
        fields = {
            "title": "手工片名", "original": "Title", "summary": "简介", "episodeAirDate": "2024-02-29",
            "_automatic": True, "_verifiedOriginal": True, "_verifiedTitle": "true",
            "_machine": {"summary": "简介"}, "_machineSource": {"summary": "Description"},
            "_machineTarget": {"summary": "zh-CN"}, "_credits": [
                {"id": "843", "name": "Actor", "role": "actors", "actors": [{"id": "1"}]},
                {"id": "843", "name": "Actor", "role": "directors", "character": None},
            ],
            "imdb": "tt1234", "tmdbScore": "8.20", "tmdbVotes": "313",
            "directors": "Actor", "tags": "日常", "unknown": {"nested": [None, False, {}]},
        }
        probe = {
            "audio": ["flac", "aac"], "video": "hevc", "width": 1920, "height": 1080, "duration": 122.5,
            "fileBytes": 5100000000, "chinese": None, "subtitleTarget": "", "captionReview": "hard",
            "tracks": [{"kind": "audio", "codec": "aac", "rate": "48000", "channels": 2},
                       {"kind": "subtitle", "language": "zh", "profile": None, "disposition": {"forced": 0}}],
            "generatedSubtitle": {"tag": "zh", "digest": "receipt"},
        }
        contents = [{"title": "a", "startMs": 0}, {"title": "a", "line": 4, "group": "卷"}]
        item = db.execute("""INSERT INTO mymedia.catalog(library_id,root,path,fingerprint,series,season,
            episode,year,technical,problem,provider,external_id,fields,locked,media_info,contents,revision,
            claim,claimed_until,refresh_hold,refresh_failures)
            VALUES(%s,'/shows','/shows/a','1:2:3:4','Show','1','2','2024','','','tmdb','7',
            %s,'{title}',%s,%s,73,gen_random_uuid(),now()+interval '1 day','paused',2) RETURNING id""",
            (library, json.dumps(fields), json.dumps(probe), json.dumps(contents))).fetchone()[0]
        db.execute("""INSERT INTO mymedia.resume(watch_key,item_id,started,position,watched)
            VALUES('custom',%s,now(),81.25,true)""", (item,))
        db.execute("""INSERT INTO mymedia.guide(provider,external_id,language,mapping,entries)
            VALUES('tmdb','7','zh-CN','','[{"season":1,"episode":2,"air":"2024-02-29"},
            {"season":1,"episode":2,"air":"2023-02-29","customAir":true}]'),('tmdb','8','zh-CN','','[]');
            INSERT INTO mymedia.anime_catalog VALUES(10,'Show','Show','TV','2024-02-29',1,
                '[{"id":12,"number":1,"air":"2024-02-29"}]','{}');
            INSERT INTO mymedia.anime_subject VALUES(10,'[{"type":"tv","id":7}]');
            INSERT INTO mymedia.anime_episode VALUES(12,10,'[{"type":"tv","id":7,"season":1,"episode":2}]'),
                (13,10,'[{"type":"tv","id":7},{"type":"tv","id":8}]');
            INSERT INTO mymedia.bangumi_relations(subject,entries)
                VALUES('10','[{"id":"13","title":"Next","relation":"续作"}]');
            INSERT INTO mymedia.collection_source(external_id,language,title,poster,backdrop,summary,parts)
                VALUES('7','zh-CN','Set','','','','[{"key":"tmdb:7","title":"Title","date":"2024"}]')""")
        db.execute("""INSERT INTO mymedia.anime_identification VALUES(%s,'1:2:3:4',12,'2024-02-29',
            '{"type":"tv","id":7,"season":1,"episode":2}')""", (item,))
        db.execute("""INSERT INTO mymedia.collection_settings(library_id,revision,edits)
            VALUES(%s,15,'{"manual:empty":{"order":[]},"manual:set":{"title":"我的合集","order":["b","a"],"added":["a","b"]}}')""",
            (library,))
        db.execute("""INSERT INTO mymedia.skip_marks VALUES(%s,'1:2:3:4',
            '{"op":null,"ed":{"start":95,"end":120,"locked":true,"source":"user"}}')""", (item,))
        db.execute("""INSERT INTO mymedia.segment_analysis(item_id,version,peer_id,peer_version,status,
            candidates,neighbors) VALUES(%s,'v',%s,'v','done','[{"kind":"op","start":1,"end":3}]',
            '[null,null,"12345678-1234-1234-1234-123456789abc","next-v2"]')""", (item, item))
        db.execute("""INSERT INTO mymedia.deep_check(item_id,fingerprint,due,findings)
            VALUES(%s,'v',now(),'[{"kind":"音轨","at":2.5,"offsetMs":-400}]')""", (item,))
        db.execute("""INSERT INTO mymedia.media_sample(item_id,library_id,fingerprint,duration,signature,peers)
            VALUES(%s,%s,'v',120,'[]',jsonb_build_array(jsonb_build_object('id',gen_random_uuid(),'stamp','old')))""",
            (item, library))
        db.execute("""INSERT INTO mymedia.file_plan(library_id,intent,manifest,completed)
            VALUES(%s,'{"scope":"intake","root":0}',
            '{"action":"move","roots":["/shows"],"files":[{"path":"a","target":"b"}]}','[{"path":"a"}]')""",
            (library,))
        db.execute("""INSERT INTO mymedia.harvest(library,batch,request)
            VALUES(%s,gen_random_uuid(),jsonb_build_object('query','Show','year',2024,
            'targets',jsonb_build_array(jsonb_build_object('id',%s::uuid))))""", (library, item))
        state = """SELECT c.fields,c.media_info,c.contents,c.revision,c.locked,c.claim,c.claimed_until,
            c.refresh_hold,c.refresh_failures,c.added_at,c.changed_at,r.watched,r.position,
            (SELECT count(*) FROM mymedia.outbox),(SELECT count(*) FROM mymedia.event_log)
            FROM mymedia.catalog c JOIN mymedia.resume r ON r.item_id=c.id"""
        before = db.execute(state).fetchone()

        def upgrade():
            for version, sql in enumerate(scripts[27:33], 28):
                db.execute(sql)
                db.execute("UPDATE mymedia.schema_version SET version=%s", (version,))

        # Force a late failure, after catalog and episode backfill.
        try:
            with db.transaction():
                db.execute("CREATE TABLE mymedia.plan_path(blocker int)")
                upgrade()
        except psycopg.errors.DuplicateTable as error:
            assert "plan_path" in str(error)
        else:
            raise AssertionError("late failure did not abort the upgrade")
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (27,)
        assert db.execute(state).fetchone() == before
        upgrade()
        assert db.execute(state).fetchone() == before
        assert db.execute("""SELECT meta_title,episode_air_date::text,meta_automatic,meta_verified_title,
            (probe).width,mymedia.restore(metadata_extra) ? 'title',mymedia.wire(probe_extra) ? 'tracks' FROM mymedia.catalog_item""").fetchone() == (
                fields["title"], "2024-02-29", True, None, 1920, False, False)
        assert db.execute("SELECT (rules).watch,(rules).\"refreshDays\" FROM mymedia.library").fetchone() == (False, 14)
        assert db.execute("SELECT mymedia.restore(rule_extensions) FROM mymedia.library").fetchone() == ({"customRule": 42},)
        assert db.execute("SELECT generated_subtitle_digest FROM mymedia.catalog_item").fetchone() == ("receipt",)
        assert db.execute("SELECT mymedia.restore(extra) FROM mymedia.guide_episode WHERE position=2").fetchone() == (
            {"air": "2023-02-29", "customAir": True},)
        assert db.execute("SELECT mymedia.collection_edits(%s)->'manual:empty'->'order'", (library,)).fetchone() == ([],)
        assert db.execute("SELECT score,votes FROM mymedia.catalog_rating").fetchone() == ("8.20", "313")
        assert db.execute("SELECT field,translated FROM mymedia.catalog_translation").fetchone() == ("summary", "简介")
        assert db.execute("SELECT external_id FROM mymedia.catalog_identifier").fetchone() == ("tt1234",)
        assert db.execute("SELECT role FROM mymedia.catalog_credit ORDER BY position").fetchall() == [("actors",), ("directors",)]
        assert db.execute("SELECT episode,air::text FROM mymedia.guide_episode ORDER BY position").fetchall() == [
            (2, "2024-02-29"), (2, None)]
        assert db.execute("SELECT count(*) FROM mymedia.guide").fetchone() == (2,)
        assert db.execute("SELECT (single_target).tmdb_id FROM mymedia.episode_mapping ORDER BY bangumi_episode").fetchall() == [(7,), (None,)]
        assert db.execute("SELECT listed FROM mymedia.anime_quarters").fetchone() == (1,)
        assert db.execute("SELECT id FROM mymedia.related_anime").fetchone() == ("13",)
        assert db.execute("SELECT released FROM mymedia.collection_part").fetchone() == ("2024",)
        assert db.execute("SELECT mymedia.collection_edits(%s)->'manual:set'->'order'", (library,)).fetchone() == (["b", "a"],)
        assert db.execute("SELECT marks->'op'='null'::jsonb,marks->'ed'->'locked' FROM mymedia.skip_marks").fetchone() == (True, True)
        assert db.execute("SELECT kind,starts,ends FROM mymedia.segment_candidate").fetchone() == ("op", 1, 3)
        assert db.execute("SELECT (findings[1]).\"offsetMs\" FROM mymedia.deep_check").fetchone() == (-400,)
        assert db.execute("SELECT fingerprint FROM mymedia.sample_match").fetchone() == ("old",)
        assert db.execute("SELECT path,target FROM mymedia.plan_path").fetchone() == ("a", "b")
        assert db.execute("SELECT target_ids FROM mymedia.harvest").fetchone() == ([item],)
        with db.transaction(force_rollback=True):
            db.execute("""UPDATE mymedia.catalog SET metadata_extra='{"episodeAirDate":"2023-02-29"}'::jsonb,
                probe_extra='{"tracks":[]}'::jsonb""")
            assert db.execute("SELECT episode_air_date,fields,media_info FROM mymedia.catalog").fetchone() == (
                None, {"episodeAirDate": "2023-02-29"}, {"tracks": []})
            for table in ("catalog_credit", "catalog_track", "catalog_rating", "catalog_translation", "catalog_identifier"):
                assert not db.execute(f"SELECT FROM mymedia.{table}").fetchall()
            db.execute("SELECT mymedia.save_guide('tmdb','7','zh-CN','','[]')")
            assert db.execute("SELECT count(*) FROM mymedia.guide_episode").fetchone() == (0,)

        # The last compatibility view disappears in v34. Compare underlying
        # table rows across failure, retry and successful removal of the view.
        def inventory():
            tables = ("catalog_item", "catalog_content", "library", "outbox", "resume",
                      "event_log", "harvest", "anime_episode", "plan_path", "file_plan")
            return {table: db.execute(f"SELECT r::text FROM mymedia.{table} r ORDER BY 1").fetchall()
                    for table in tables}

        def stable_state():
            return [db.execute("SELECT " + cols + " FROM mymedia." + name + " ORDER BY 1").fetchall()
                    for name,cols in [
                        ("catalog_item","id,revision,meta_title,episode_air_date,locked,claim,claimed_until,refresh_hold,refresh_failures,added_at,changed_at"),
                        ("catalog_content","item_id,position,title,section,line,start_ms"),
                        ("library","id,name,kind,language,roots,rules_version"),
                        ("harvest","id,batch,library,status,claim,due,created"),
                        ("file_plan","id,library_id,file_count,completed_count,status"),
                        ("outbox","*"),("event_log","*"),("anime_episode","*"),("resume","*")]]
        state_before_upgrade = stable_state()
        original = inventory()
        try:
            with db.transaction():
                for migration in scripts[33:]:
                    db.execute(migration)
                db.execute("SELECT 1/0")
        except psycopg.errors.DivisionByZero:
            pass
        assert inventory() == original
        assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (33,)
        for version, sql in enumerate(scripts[33:], 34):
            if version == 39:
                prior_guard = db.execute("SELECT mymedia.subtitle_identity(%s)", (item,)).fetchone()
                assert prior_guard and prior_guard[0]
                with db.transaction(force_rollback=True):
                    db.execute(sql)
                    check_schema(db)
                assert db.execute("SELECT mymedia.subtitle_identity(%s)", (item,)).fetchone() == prior_guard
            if version == 41:
                db.execute("""INSERT INTO mymedia.playlist(id,title,summary,items,pinned,current_id,revision)
                    VALUES(%s,'保存顺序','',ARRAY[%s::uuid],true,%s,7)""", (item, item, item))
                db.execute("""INSERT INTO mymedia.anime_catalog(subject,title,original,platform,sequels)
                    VALUES (202,'样本','','',ARRAY[12,13,12])""")

                def check_relations():
                    assert db.execute("""SELECT i.position,i.item_id,p.current_id,p.revision
                        FROM mymedia.playlist_item i JOIN mymedia.playlist p ON p.id=i.playlist_id
                        WHERE p.id=%s""", (item,)).fetchall() == [(1, item, item, 7)]
                    assert db.execute("""SELECT sequel FROM mymedia.anime_sequel
                        WHERE subject=202 ORDER BY position""").fetchall() == [(12,), (13,), (12,)]

                with db.transaction(force_rollback=True):
                    db.execute(sql)
                    check_relations()
                assert db.execute("SELECT items FROM mymedia.playlist WHERE id=%s", (item,)).fetchone() == ([item],)
                assert db.execute("SELECT to_regclass('mymedia.acquisition_state')").fetchone() == (None,)
            if version == 42:
                db.execute("INSERT INTO mymedia.acquisition_state(revision) VALUES(17)")
                db.execute("""INSERT INTO mymedia.acquisition_record(id,relation,model,shape)
                    VALUES (%s,'root','state','object')""", (item,))
                for model, fields, values in [
                    ("show", "title,enabled", ("暂停的订阅", False)),
                    ("download", "tag,state", ("video-7", "downloading")),
                    ("receipt", "tag,backup", ("video-6", ".quality-6.bak")),
                    ("revision", "tag,recorded_at", ("upgrade-6", 1234)),
                ]:
                    child = db.execute("""INSERT INTO mymedia.acquisition_record(id,parent_id,relation,model,shape)
                        VALUES (gen_random_uuid(),%s,%s,%s,'object') RETURNING id""", (item, model, model)).fetchone()[0]
                    db.execute(f"INSERT INTO mymedia.acquisition_{model}(record_id,{fields}) VALUES (%s,%s,%s)",
                               (child, *values))

                def check_switch_upgrade():
                    assert db.execute("""SELECT s.revision,h.title,h.enabled,d.tag,d.state,r.tag,r.backup,
                        v.tag,v.recorded_at,v.mapped FROM mymedia.acquisition_state s
                        CROSS JOIN mymedia.acquisition_show h CROSS JOIN mymedia.acquisition_download d
                        CROSS JOIN mymedia.acquisition_receipt r CROSS JOIN mymedia.acquisition_revision v
                    """).fetchall() == [(17,"暂停的订阅",False,"video-7","downloading","video-6",
                                          ".quality-6.bak","upgrade-6",1234,None)]
                    assert not db.execute("SELECT FROM mymedia.acquisition_switch").fetchall()
                    assert not db.execute("SELECT FROM mymedia.play_session WHERE superseded").fetchall()

                with db.transaction(force_rollback=True):
                    db.execute(sql)
                    check_switch_upgrade()
                assert db.execute("SELECT to_regclass('mymedia.acquisition_switch')").fetchone() == (None,)
                assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (41,)
            if version == 43:
                with db.transaction(force_rollback=True):
                    db.execute(sql)
                    check_switch_upgrade()
                    assert not db.execute("SELECT FROM mymedia.novel_subscription").fetchall()
                assert db.execute("SELECT to_regclass('mymedia.novel_chapter')").fetchone() == (None,)
                assert db.execute("SELECT version FROM mymedia.schema_version").fetchone() == (42,)
            if version == 44:
                check_v44(db, sql)
            db.execute(sql)
            db.execute("UPDATE mymedia.schema_version SET version=%s", (version,))
            if version in (42, 43, 44):
                check_switch_upgrade()
            if version == 43:
                assert not db.execute("SELECT FROM mymedia.novel_chapter").fetchall()
            if version == 41:
                check_relations()
            if version == 39:
                guard = render_statement("""SELECT {{reservation|c}} FROM mymedia.catalog_item c
                    JOIN mymedia.library l ON l.id=c.library_id WHERE c.id=%s""")
                assert db.execute(guard, (item,)).fetchone() == prior_guard
                assert db.execute("SELECT path FROM mymedia.catalog_card WHERE id=%s", (item,)).fetchone() == ("/shows/a",)
        assert state_before_upgrade == stable_state()
        assert db.execute("SELECT watch,refresh_days FROM mymedia.library").fetchone() == (False,14)
        assert db.execute("SELECT number_value FROM mymedia.library_property WHERE path=ARRAY['customRule']").fetchone() == (42,)
        assert db.execute("SELECT offset_ms FROM mymedia.deep_finding").fetchone() == (-400,)
        assert db.execute("SELECT action,plan_scope,target_root,plan_roots FROM mymedia.file_plan").fetchone() == ("move","intake",0,["/shows"])
        assert db.execute("SELECT path,target FROM mymedia.plan_path").fetchall() == [("a","b")]
        assert db.execute("SELECT path FROM mymedia.plan_receipt").fetchall() == [("a",)]
        assert db.execute("SELECT item_id FROM mymedia.harvest_selection").fetchall() == [(item,)]
        assert db.execute("SELECT search_query,release_year FROM mymedia.harvest").fetchone() == ("Show",2024)
        assert db.execute("SELECT probe_width,generated_subtitle_digest FROM mymedia.catalog_item").fetchone() == (1920,"receipt")
        assert not db.execute("""SELECT t.typname FROM pg_type t JOIN pg_class c ON c.oid=t.typrelid
            WHERE c.relnamespace='mymedia'::regnamespace AND c.relkind='c'""").fetchall()
        assert not db.execute(r"""SELECT proname FROM pg_proc WHERE pronamespace='mymedia'::regnamespace
            AND (prosrc ~* '\m(unnest|row)[[:space:]]*\('
                OR pg_get_function_arguments(oid) LIKE '%mymedia.%'
                OR pg_get_function_result(oid) LIKE '%mymedia.%')""").fetchall()
        check_storage_types(db, native=True)
        check_schema(db)
        assert db.execute("""SELECT previous_id, previous_version, next_id::text, next_version, status
            FROM mymedia.segment_analysis WHERE item_id=%s""", (item,)).fetchone() == (
                None, None, "12345678-1234-1234-1234-123456789abc", "next-v2", "done")
        assert structure(db) == fresh
        assert initial_data(db) == defaults
