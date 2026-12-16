"""Run the compiled local server against disposable Testcontainers services."""

import argparse
import os
import secrets
import subprocess
import sys
from pathlib import Path
from time import sleep

import psycopg
from testcontainers.core.container import DockerContainer

parser = argparse.ArgumentParser()
parser.add_argument("--browser", action="store_true")
args = parser.parse_args()
tests = Path(__file__).resolve().parent
password = secrets.token_hex(18)
postgres = (
    DockerContainer("postgres:17-alpine")
    .with_env("POSTGRES_PASSWORD", password)
    .with_env("POSTGRES_DB", "mymedia_test")
    .with_exposed_ports(5432)
)
redis = DockerContainer("redis:7-alpine").with_exposed_ports(6379)
postgres.ports["5432"] = ("127.0.0.1", None)
redis.ports["6379"] = ("127.0.0.1", None)
with postgres, redis:
    base = (
        f"postgresql://postgres:{password}@127.0.0.1:{postgres.get_exposed_port(5432)}"
    )
    cache = f"redis://127.0.0.1:{redis.get_exposed_port(6379)}"
    for _ in range(100):
        try:
            with psycopg.connect(
                base + "/mymedia_test", autocommit=True, connect_timeout=2
            ) as conn:
                conn.execute("CREATE DATABASE mymedia_test_files")
                conn.execute("CREATE DATABASE mymedia_test_redis_benchmark")
                conn.execute("CREATE DATABASE mymedia_test_ops")
                conn.execute("CREATE DATABASE mymedia_test_search")
                conn.execute("CREATE DATABASE mymedia_test_search_quality")
                conn.execute("CREATE DATABASE mymedia_test_catalog")
                conn.execute("CREATE DATABASE mymedia_test_segments")
                conn.execute("CREATE DATABASE mymedia_test_subtitles")
                conn.execute("CREATE DATABASE mymedia_test_versions")
                conn.execute("CREATE DATABASE mymedia_test_sets")
                conn.execute("CREATE DATABASE mymedia_test_works")
                conn.execute("CREATE DATABASE mymedia_test_discs")
                conn.execute("CREATE DATABASE mymedia_test_optical")
                conn.execute("CREATE DATABASE mymedia_test_playback")
                conn.execute("CREATE DATABASE mymedia_test_local_media")
                if args.browser:
                    conn.execute("CREATE DATABASE mymedia_test_web")
                    conn.execute("CREATE DATABASE mymedia_test_overview")
                    conn.execute("CREATE DATABASE mymedia_test_paging")
            break
        except psycopg.OperationalError:
            sleep(0.2)
    else:
        raise RuntimeError("PostgreSQL did not start")
    result = redis.get_wrapped_container().exec_run(
        [
            "redis-cli",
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
    readonly = cache.replace("redis://", f"redis://probe:{password}@")
    for name in ["redis_benchmark", "discs", *(["optical"] if os.environ.get("MYMEDIA_DISC_HELPER") else []), "operations", "file_actions", "segments", "subtitles", "versions", "movie_sets", "works", "m2", "m3", "local_media", "search", "search_quality", "outbox", "m1"] + (
        ["catalog_paging", "browser", "overview_browser"] if args.browser else []
    ):
        env = dict(
            os.environ,
            MYMEDIA_TEST_DATABASE_URL=base
            + (
                "/mymedia_test_redis_benchmark" if name == "redis_benchmark" else
                "/mymedia_test_files" if name=="file_actions" else "/mymedia_test_ops"
                if name == "operations"
                else "/mymedia_test_search"
                if name == "search"
                else "/mymedia_test_search_quality"
                if name == "search_quality"
                else "/mymedia_test_segments" if name == "segments"
                else "/mymedia_test_subtitles" if name == "subtitles"
                else "/mymedia_test_versions" if name == "versions"
                else "/mymedia_test_sets" if name == "movie_sets"
                else "/mymedia_test_works" if name == "works"
                else "/mymedia_test_optical" if name == "optical"
                else "/mymedia_test_discs" if name == "discs"
                else "/mymedia_test_catalog"
                if name == "m2"
                else "/mymedia_test_playback"
                if name == "m3"
                else "/mymedia_test_local_media"
                if name == "local_media"
                else "/mymedia_test_paging"
                if name == "catalog_paging"
                else "/mymedia_test_overview"
                if name == "overview_browser"
                else "/mymedia_test_web"
                if name == "browser"
                else "/mymedia_test"
            ),
            MYMEDIA_TEST_READONLY_REDIS=readonly,
            MYMEDIA_REDIS_URL=cache,
            MYMEDIA_TEST_REDIS=cache,
            PYTHONDONTWRITEBYTECODE="1",
        )
        if name in ("file_actions", "segments", "subtitles", "versions", "movie_sets", "m2", "m3", "local_media", "catalog_paging", "search") and args.browser:
            env["MYMEDIA_TEST_BROWSER"] = "1"
        if name == "overview_browser":
            env["MYMEDIA_LOG_CYCLES"] = "3"
        env.pop("MYMEDIA_CACHE_DIR", None)
        subprocess.run([sys.executable, tests / f"{name}.py"], check=True, env=env)
