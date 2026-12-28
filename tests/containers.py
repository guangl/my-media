"""Run the compiled local server against disposable Testcontainers services."""

import argparse
import os
import secrets
import subprocess
import sys
from pathlib import Path
from time import monotonic, sleep

from coverage_suites import GROUPS, database, suites

import psycopg
from psycopg import sql
from testcontainers.core.container import DockerContainer

parser = argparse.ArgumentParser()
parser.add_argument("--browser", action="store_true")
selection = parser.add_mutually_exclusive_group()
selection.add_argument("--group", choices=GROUPS)
selection.add_argument("--suite", choices=suites(None, True, True))
args = parser.parse_args()
tests = Path(__file__).resolve().parent
try:
    selected = suites(args.group, args.browser, bool(os.environ.get("MYMEDIA_DISC_HELPER")), args.suite)
except ValueError as error:
    parser.error(str(error))
password = secrets.token_hex(18)
postgres = (
    DockerContainer("postgres:17-alpine")
    .with_env("POSTGRES_PASSWORD", password)
    .with_env("POSTGRES_DB", "mymedia_test")
    .with_exposed_ports(5432)
)
valkey = DockerContainer("valkey/valkey:9-alpine").with_exposed_ports(6379)
postgres.ports["5432"] = ("127.0.0.1", None)
valkey.ports["6379"] = ("127.0.0.1", None)
with postgres, valkey:
    base = (
        f"postgresql://postgres:{password}@127.0.0.1:{postgres.get_exposed_port(5432)}"
    )
    cache = f"valkey://127.0.0.1:{valkey.get_exposed_port(6379)}"
    for _ in range(100):
        try:
            with psycopg.connect(
                base + "/mymedia_test", autocommit=True, connect_timeout=2
            ) as conn:
                for name in selected:
                    if database(name) != "mymedia_test":
                        conn.execute(sql.SQL("CREATE DATABASE {}").format(sql.Identifier(database(name))))
            break
        except psycopg.OperationalError:
            sleep(0.2)
    else:
        raise RuntimeError("PostgreSQL did not start")
    result = valkey.get_wrapped_container().exec_run(
        [
            "valkey-cli",
            "ACL",
            "SETUSER",
            "probe",
            "on",
            ">" + password,
            "~mymedia:*",
            "+@read",
            "+ping",
            "+client",
        ]
    )
    assert result.output.strip() == b"OK"
    readonly = cache.replace("valkey://", f"valkey://probe:{password}@")
    for name in selected:
        start = monotonic()
        print(f"Running {name}", flush=True)
        env = dict(
            os.environ,
            MYMEDIA_TEST_DATABASE_URL=f"{base}/{database(name)}",
            MYMEDIA_TEST_READONLY_VALKEY=readonly,
            MYMEDIA_VALKEY_URL=cache,
            MYMEDIA_TEST_VALKEY=cache,
            PYTHONDONTWRITEBYTECODE="1",
        )
        if args.browser:
            env["MYMEDIA_TEST_BROWSER"] = "1"
            env["MYMEDIA_TEST_CHROME"] = "1"
        if name == "overview_browser":
            env["MYMEDIA_LOG_CYCLES"] = "3"
        env.pop("MYMEDIA_CACHE_DIR", None)
        subprocess.run([sys.executable, tests / f"{name}.py"], check=True, env=env)
        print(f"Finished {name} in {monotonic() - start:.1f}s", flush=True)
