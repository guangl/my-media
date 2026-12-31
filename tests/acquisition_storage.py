"""Exercise the real PostgreSQL owner with a disposable database and no network peers."""

import json
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from harness import server


def check_storage(root, db):
    assert db.info.dbname.startswith("mymedia_test")
    path = root / "legacy.json"
    key = "0123456789abcdef0123456789abcdef"
    stamp = 1893456000123456789
    show = dict(kind="movie", title="Example", season=1, ref="tmdb:1", year=2025,
                total=1, skip=[], enabled=False, updated=1.0)
    job = dict(tag="job", key=key, state="下载中", n=1, progress=0.0, speed=43, kind="movie")
    receipt = dict(path="/offline/sample.mkv", identity=[1, 2, stamp])
    quality = dict(standby={"later": dict(job, progress=0.125)}, retry={"later": 1750000000},
                   unchanged={"done": dict(at=99, detail="already checked")})
    event = dict(text="retained", at=8)
    state = dict(live=False, shows={key: show}, jobs={"job": job}, history={key: {"1": receipt}},
                 events=[event, event], _quality=quality, custom={"a": [None, {}, [], 0.0]})
    original = json.dumps(state)
    path.write_text(original)
    credentials = path.with_suffix(".anibt")
    credentials.write_text(json.dumps(dict(key="private-fixture", limit=50)))
    settings = dict(MYMEDIA_SUBSCRIPTIONS_STATE=str(path), MYMEDIA_SUBSCRIPTION_PREFETCH="0",
                    MYMEDIA_AUTO_IMPORT="0", MYMEDIA_VALKEY_URL="")

    def rejected(number):
        try:
            with server(root, number, **settings):
                raise AssertionError("a conflicting or incomplete owner started")
        except RuntimeError as error:
            assert "server exited during startup" in str(error), error

    def post(action, *, owner=None, **body):
        req = Request((owner or api).base + "/api/subscriptions/" + action, json.dumps(body).encode(),
                      {"Content-Type": "application/json"})
        with urlopen(req, timeout=5) as response:
            return json.load(response)

    def rows(sql):
        return db.execute(sql).fetchall()

    db.execute("ALTER TABLE mymedia.acquisition_show ADD CONSTRAINT reject_import CHECK (false)")
    rejected(6)
    assert not rows("SELECT revision FROM mymedia.acquisition_state")
    assert not rows("SELECT id FROM mymedia.acquisition_record")
    db.execute("ALTER TABLE mymedia.acquisition_show DROP CONSTRAINT reject_import")
    with server(root, 6, **settings) as api:
        assert rows("SELECT pg_try_advisory_lock(484917341)") == [(False,)]
        rejected(7)
        assert rows("SELECT title FROM mymedia.acquisition_show") == [("Example",)]
        assert rows("""SELECT queue, progress FROM mymedia.acquisition_transfers
                       ORDER BY queue""") == [("jobs", 0), ("standby", 0.125)]
        assert rows("SELECT work_key,due_at FROM mymedia.acquisition_schedule") == [("later", 1750000000)]
        assert rows("SELECT count(*) FROM mymedia.acquisition_event WHERE text='retained'") == [(2,)]
        assert rows(f"SELECT count(*) FROM mymedia.acquisition_record WHERE number_value={stamp}") == [(1,)]
        assert rows("SELECT max_count FROM mymedia.acquisition_credential") == [(50,)]
        assert "private-fixture" not in json.dumps(post("state"))
        old = rows("SELECT xmin::text FROM mymedia.acquisition_show")
        assert post("interval", minutes=26)["ok"]
        assert old == rows("SELECT xmin::text FROM mymedia.acquisition_show")
        assert post("anibt", disconnect=True)["ok"]
        assert not rows("SELECT record_id FROM mymedia.acquisition_credential")
        assert path.read_text() == original and "private-fixture" in credentials.read_text()
        db.execute("ALTER TABLE mymedia.acquisition_control ADD CONSTRAINT reject_update CHECK(interval_minutes<>27)")
        try:
            post("interval", minutes=27)
            raise AssertionError("a rejected write was acknowledged")
        except HTTPError as error:
            assert error.code in (400, 503)
        assert rows("SELECT interval_minutes FROM mymedia.acquisition_control") == [(26,)]
        db.execute("ALTER TABLE mymedia.acquisition_control DROP CONSTRAINT reject_update")
    path.write_text("corrupt legacy file")
    credentials.write_text("corrupt old credentials")
    with server(root, 6, **settings) as api:
        assert post("state")["interval"] == 26
        assert not rows("SELECT record_id FROM mymedia.acquisition_credential")
    with server(root, 7, MYMEDIA_SUBSCRIPTIONS_ENABLED="1", MYMEDIA_SUBSCRIPTION_PREFETCH="0") as api:
        assert post("state")["interval"] == 26
        # Terminate only this disposable library's dedicated lease connection.
        pid, = rows("""SELECT pid FROM pg_locks WHERE locktype='advisory' AND granted
                       AND classid=0 AND objid=484917341 AND objsubid=1
                       AND database=(SELECT oid FROM pg_database WHERE datname=current_database())""")
        assert db.execute("SELECT pg_terminate_backend(%s, 3000)", pid).fetchone() == (True,)
        with server(root, 8, **settings) as successor:
            assert post("interval", owner=successor, minutes=32)["ok"]
            try:
                post("interval", minutes=33)
                raise AssertionError("the previous owner published after losing its lease")
            except HTTPError as error:
                assert error.code in (400, 503)
            assert post("state", owner=successor)["interval"] == 32
            assert rows("SELECT interval_minutes FROM mymedia.acquisition_control") == [(32,)]
    db.execute("DELETE FROM mymedia.acquisition_state")
    assert not rows("SELECT id FROM mymedia.acquisition_record")
    print("Acquisition import, fencing, rollback, selective writes and restart OK")
