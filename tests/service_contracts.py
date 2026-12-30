"""Build or check the independent service descriptors and the server's client bindings."""

import argparse
import os
import re
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SERVER = ROOT / "server"
SERVICES = ("integrations", "inspector", "metadata", "organizer", "subscriptions", "subtitles", "translation")
DATABASE_DRIVERS = {
    "diesel", "diesel-async", "postgres", "tokio-postgres", "pq-sys", "redis", "valkey",
    "fred", "redis-rs", "redis-cluster-async", "deadpool-redis", "bb8-redis", "valkey-glide",
    "glide-core", "glide-rs", "sqlx", "sqlx-core", "rusqlite", "libsqlite3-sys", "sea-orm", "mysql",
    "mysql_async", "mongodb", "rocksdb", "redb", "sled",
    "tokio-postgres-rustls", "postgres-native-tls", "pgwire", "libsql", "sqlite",
    "tiberius", "bb8-postgres", "deadpool-postgres", "sea-query", "diesel_migrations",
    "redis-module", "redis-async", "redis_cluster_async", "redis-macros", "glide", "r2d2_redis",
    "sqlx-postgres", "sqlx-mysql", "sqlx-sqlite", "sqlx-macros", "duckdb", "surrealdb",
}
DATABASE_API = re.compile(
    r"\b(?:(?:MYMEDIA_)?(?:DATABASE|REDIS|VALKEY)_(?:URL|HOST|ADDR|PORT|DSN|PASSWORD)|PG(?:HOST|PORT|DATABASE|PASSWORD|USER)|AsyncPgConnection|PgPool|SqlitePool|"
    r"sql_query|db::Db|type\s+Pool|Self::Pool|trait\s+Store)\b"
    r"|\b(?:postgres(?:ql)?|rediss?|valkeys?|sqlite)://"
    r"|\b(?:redis|valkey|fred|glide_core|glide_rs|tokio_postgres|sqlx|diesel|rusqlite)::"
    r'|Command::new\(\s*"(?:psql|redis-cli|valkey-cli|sqlite3)"'
    r"|(?i:\b(?:FROM|JOIN|UPDATE|INTO|TABLE)\s+mymedia\.)"
)


STORAGE_CODE = re.compile(
    r"(?i:\b(?:psql|pg_dump|pg_restore|redis-cli|valkey-cli|sqlite3|mysql|mongosh)\b"
    r"|\b(?:postgresql?|postgres|mysql|redis[s]?|valkeys?|sqlite|mongodb)(?:\+\w+)?://"
    r"|\b(?:import|from|require|use)\s*[\('\"]*\s*(?:psycopg\d?|asyncpg|redis|valkey|sqlalchemy|postgres|diesel|sqlx|tokio_postgres|ioredis|rusqlite)\b"
    r"|(?:localhost|127\.0\.0\.1|\[::1\]|[a-z0-9._-]+):(?:5432|6379)\b"
    r"|\b(?:SELECT\s+(?:\*|[\w.]+(?:\s*,\s*[\w.]+)*|count\(\*\))\s+FROM|INSERT\s+INTO|DELETE\s+FROM|CREATE\s+TABLE|UPDATE\s+\w+\s+SET)\s+[\w\".]+)"
    r"|\b(?:PGSERVICE|PGPASSFILE|PGHOSTADDR|(?:REDIS|VALKEY|DATABASE)_(?:URI|ENDPOINT|CONNECTION_STRING))\b"
    r"|\b(?:postgres|tokio_postgres|redis|valkey|glide|sqlx|diesel|sqlite|rusqlite|mysql|mongodb)\s*::"
)


def manifest_drivers(document):
    """Include renamed, optional, target-specific and workspace dependencies."""
    for key, table in document.items():
        if not isinstance(table, dict):
            continue
        if key in {"dependencies", "dev-dependencies", "build-dependencies"}:
            for alias, spec in table.items():
                package = spec.get("package", alias) if isinstance(spec, dict) else alias
                if package in DATABASE_DRIVERS:
                    yield package
        else:
            yield from manifest_drivers(table)


def verify_storage_boundary(service):
    """Check the resolved dependency graph and the code shipped by each service."""
    lock = tomllib.loads((service / "Cargo.lock").read_text())
    drivers = DATABASE_DRIVERS.intersection(package["name"] for package in lock["package"])
    if drivers:
        raise SystemExit(f"Database dependencies in {service}: {sorted(drivers)}")
    for root, folders, files in os.walk(service):
        folders[:] = sorted(set(folders) - {".git", "coverage", "target", "node_modules", "__pycache__", ".venv"})
        for name in files:
            path = Path(root) / name
            if path.suffix.lower() == ".sql":
                raise SystemExit(f"SQL belongs in the main service: {path}")
            if name == "Cargo.toml":
                found = set(manifest_drivers(tomllib.loads(path.read_text())))
                if found:
                    raise SystemExit(f"Database dependencies in {path}: {sorted(found)}")
            if path.suffix.lower() not in {
                ".rs", ".proto", ".py", ".sh", ".ts", ".js", ".mjs", ".c", ".h", ".cpp", ".go",
                ".toml", ".yaml", ".yml", ".bash", ".zsh", ".rb", ".lua", ".java", ".swift",
            } and name not in {"Dockerfile", "Makefile"}:
                continue
            source = path.read_text()
            if path.suffix == ".rs" and "tests" not in path.relative_to(service).parts:
                # No process-wide mutable records, memoized responses, or provider cooldowns.
                # Connection pools, immutable dictionaries and concurrency guards are allowed.
                if re.search(r"\bstatic\s+(?:mut\s+)?\w+\s*:[^;=]*(?:Mutex|RwLock|RefCell|DashMap|Atomic\w+|Limit\b|Recent\b)", source):
                    raise SystemExit(f"Shared state belongs in the main service: {path}")
                if path.is_relative_to(service / "src") and re.search(
                    r"NamedTempFile|persist_noclobber|MYMEDIA_SUBTITLES_OUTPUT_DIR|\bfs::(?:write|rename|create_dir_all)|File::create", source
                ):
                    raise SystemExit(f"Service RPCs must not publish files: {path}")
            # Workflow step titles can read like SQL ("Select checks from the ...").
            # Commands, environments and dependency declarations are still checked.
            code = source
            if path.suffix in {".yml", ".yaml"} and ".github" in path.parts:
                code = re.sub(r"(?m)^[ \t]*-?[ \t]*name:[ \t]+[^\n$]*$", "", code)
            if DATABASE_API.search(source) or STORAGE_CODE.search(code) or (
                path.suffix == ".proto"
                and re.search(r"\b(?:(?:database|redis|valkey)_(?:url|host|port|dsn|password)|db_pool|sql_query|db_dsn)\b", source)
            ):
                raise SystemExit(f"Database access belongs in the main service: {path}")


def generate(write=False):
    buf = os.getenv("BUF") or shutil.which("buf") or ROOT / "web/node_modules/.bin/buf"
    with tempfile.TemporaryDirectory() as tmp:
        staging = Path(tmp)
        for name in SERVICES:
            verify_storage_boundary(SERVER / name)
            source = SERVER / name / "src" / "rpc.proto"
            # Independent services expose only Connect methods and optional liveness.
            for path in source.parent.rglob("*.rs"):
                for route in re.findall(r'\.(?:route|nest)\(\s*"([^"]+)"', path.read_text()):
                    if route != "/health":
                        raise SystemExit(f"Business route {route} in {path}. Define an RPC instead.")
            subprocess.run([buf, "build", "rpc.proto", "--as-file-descriptor-set", "-o",
                            staging / "rpc.bin"], cwd=source.parent, check=True)
            check(staging / "rpc.bin", source.with_suffix(".bin"), write)
            if name != "metadata":  # Its own provider crate includes the client.
                shutil.copyfile(source, staging / f"{name}.proto")
        subprocess.run([buf, "build", ".", "--as-file-descriptor-set", "-o", "services.bin"],
                       cwd=staging, check=True)
        check(staging / "services.bin", SERVER / "app/services.bin", write)


def check(source, target, write):
    if write:
        shutil.copyfile(source, target)
    elif not target.exists() or target.read_bytes() != source.read_bytes():
        raise SystemExit(f"Stale descriptor {target}. Run python3 tests/service_contracts.py --write")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--write", action="store_true")
    generate(parser.parse_args().write)
