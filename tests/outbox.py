"""Run against a NEW test database only. Requires psycopg 3."""

import os
from pathlib import Path
from uuid import uuid4

import psycopg

url = os.environ["MYMEDIA_TEST_DATABASE_URL"]
migrations = Path(__file__).resolve().parents[1] / "server/migrations"


def insert(db, event):
    db.execute(
        "INSERT INTO mymedia.outbox(event_id,object_id,revision,operation) VALUES(%s,%s,1,'upsert')",
        (event, event),
    )


def publish(db):
    return db.execute("SELECT mymedia.publish_batch(10)").fetchone()[0]


with psycopg.connect(url) as a, psycopg.connect(url) as b:
    if not a.info.dbname.startswith("mymedia_test") or not __debug__:
        raise RuntimeError("Use an empty mymedia_test database and enable assertions")
    for migration in sorted(migrations.glob("[0-9]*_*.sql")):
        a.execute(migration.read_text())
    a.commit()
    x, y, z = uuid4(), uuid4(), uuid4()
    insert(a, x)
    insert(b, y)
    b.commit()
    assert publish(b) == 1
    b.commit()
    a.commit()
    assert publish(b) == 2
    b.rollback()
    assert publish(a) == 2
    a.commit()
    insert(b, z)
    b.rollback()
    assert publish(a) == 2
    assert a.execute(
        "SELECT event_id,published FROM mymedia.outbox ORDER BY published"
    ).fetchall() == [(y, 1), (x, 2)]
# CREATE SCHEMA above succeeded in this disposable database. Leave it empty for M1.
with psycopg.connect(url) as db:
    db.execute("DROP SCHEMA mymedia CASCADE")
print("Outbox OK: reversed commits, rolled back publication, retry, rolled back event")
