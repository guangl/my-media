"""Check source dependencies across production modules without building all platforms."""

import json
import re
import subprocess
import tempfile
import tomllib
import unittest
from graphlib import CycleError, TopologicalSorter
from pathlib import Path

if __package__:
    from .module_policy import RETIRED, check_policy
    from .service_contracts import SERVICES, verify_storage_boundary
else:
    from module_policy import RETIRED, check_policy
    from service_contracts import SERVICES, verify_storage_boundary

ROOT = Path(__file__).resolve().parents[1]


def rust_paths(source):
    """Expand nested imports, including grouped imports across domain boundaries."""
    source = re.sub(r"//[^\n]*", "", source)

    def expand(prefix, value):
        head, group, tail = value.partition("{")
        name = head.strip().split(" as ")[0].removesuffix("::")
        path = prefix + tuple(part for part in name.split("::") if part and part != "self")
        if not group:
            if path:
                yield path
            return
        start = depth = 0
        for i, ch in enumerate(tail):
            if ch in ",}" and not depth:
                if tail[start:i].strip():
                    yield from expand(path, tail[start:i])
                start = i + 1
                if ch == "}":
                    return
            depth += (ch == "{") - (ch == "}")
        raise ValueError(f"Unbalanced import {value}")

    for match in re.finditer(r"\bcrate::((?:\w+::)*\{[^;]+|\w+(?:::\w+)*)", source):
        yield from expand((), match[1])


def rust_dependencies(source):
    return {path[0] for path in rust_paths(source)}


def rust_graph(*, by_feature=False):
    src = ROOT / "server/app/src"
    modules = re.findall(r"^mod (\w+);", (src / "main.rs").read_text(), re.M)
    features = set()
    if by_feature:
        # Retain the original feature-level checks even inside a shared namespace.
        for group in ("infrastructure", "ingestion", "tasks", "user", "monitoring"):
            for name in re.findall(r"^pub\(crate\) mod (\w+);", (src / group / "mod.rs").read_text(), re.M):
                features.add((group, name))
        features.update(("library", name) for name in ("catalog", "search", "storage", "poster", "providers", "prefetch"))
        features.add(("media", "segments"))

    def owner(parts):
        if parts[:2] not in features:
            return parts[0]
        # Distinguish outgoing infrastructure::rpc calls from the public rpc handlers.
        return "::".join(parts[:2]) if parts[1] in modules else parts[1]

    graph = {name: set() for name in modules}
    graph.update({owner(feature): set() for feature in features})
    for path in src.rglob("*.rs"):
        if path.name == "main.rs":
            continue
        parts = path.relative_to(src).parts
        current = owner(parts)
        depth = len(parts) - int(path.name == "mod.rs")
        source = path.read_text().replace("super::" * depth, "crate::")
        dependencies = {owner(p) for p in rust_paths(source)}
        if "System" in dependencies:
            raise AssertionError(f"{path} must import system::System directly")
        graph[current].update((dependencies & graph.keys()) - {current})
    return graph


def web_graph(*, by_file=False):
    features = ROOT / "web/src/features"
    sources = [
        path for path in features.rglob("*.ts*")
        if path.suffix in {".ts", ".tsx"} and ".test." not in path.name
    ]

    def module(path):
        relative = path.relative_to(features)
        return str(relative.with_suffix("")) if by_file else relative.parts[0]

    graph = {module(path): set() for path in sources}
    for path in sources:
        owner = module(path)
        for name in re.findall(r"""\b(?:from\s+|import\s*\(?\s*)["'](\.[^"']+)["']""", path.read_text()):
            target = (path.parent / name).resolve()
            if target.is_relative_to(features):
                if target.suffix not in {"", ".ts", ".tsx"}:
                    continue
                dependency = module(target)
                if by_file and dependency not in graph:
                    dependency = module(target / "index")
                if dependency in graph and dependency != owner:
                    graph[owner].add(dependency)
    return graph


def verify_portable_workspace(directory):
    """Resolve workspace inheritance, package aliases, targets and real paths via Cargo."""
    root = directory.resolve()
    graph = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--format-version", "1", "--no-deps"],
        cwd=root, text=True,
    ))
    paths = [graph["workspace_root"]]
    for package in graph["packages"]:
        paths.append(package["manifest_path"])
        paths.extend(target["src_path"] for target in package["targets"])
        for dep in package["dependencies"]:
            if not dep.get("path"):
                continue
            paths.append(dep["path"])
    for path in paths:
        if not Path(path).resolve().is_relative_to(root):
            raise AssertionError(f"{root.name} requires a path outside its workspace: {path}")


class ModuleBoundaries(unittest.TestCase):
    def test_host_cannot_enable_direct_provider_transports(self):
        server = ROOT / "server"
        app = tomllib.loads((server / "app/Cargo.toml").read_text())
        for package in ("metadata-providers", "subtitle-core", "mymedia-acquisition"):
            self.assertIn("peer-only", app["dependencies"][package]["features"])
        acquisition = tomllib.loads((server / "acquisition/Cargo.toml").read_text())
        self.assertIn("mymedia-subscriptions/peer-only", acquisition["features"]["peer-only"])
        transports = {
            "app/src/infrastructure/rpc/mod.rs",
            "app/src/infrastructure/translation_client/mod.rs",
            "acquisition/src/discovery.rs",
            "acquisition/src/gateways.rs",
        }
        for root in ("app/src", "acquisition/src"):
            for file in (server / root).rglob("*.rs"):
                self.assertNotIn("MYMEDIA_METADATA_TMDB", file.read_text(), str(file))
                if file.relative_to(server).as_posix() not in transports:
                    self.assertNotRegex(file.read_text(), r"\.send\(\s*\)|reqwest::(?:blocking::)?get\(", str(file))

    def test_acquisition_is_owned_by_the_host_without_a_second_worker(self):
        server = ROOT / "server"
        def manifest(package):
            return tomllib.loads((server / package / "Cargo.toml").read_text())
        app = manifest("app")["dependencies"]
        self.assertNotIn("mymedia-subscriptions", app)
        self.assertFalse(app["mymedia-acquisition"]["default-features"])
        controller = manifest("acquisition")
        self.assertEqual(controller["dependencies"]["mymedia-subscriptions"], {"path": "../subscriptions"})
        self.assertNotIn("bin", controller)
        self.assertFalse((server / "acquisition/src/main.rs").exists())
        self.assertNotIn("compat", controller.get("features", {}))
        for file in (server / "app/src").rglob("*.rs"):
            code = file.read_text()
            self.assertNotRegex(code, r"SubscriptionsService/Execute|MYMEDIA_SUBSCRIPTIONS_TOKEN", str(file))
            if "MYMEDIA_SUBSCRIPTIONS_URL" in code:
                self.assertEqual(file, server / "app/src/subscriptions/host/mod.rs")
        self.assertNotIn("mymedia-acquisition", manifest("subscriptions")["dependencies"])
        for area in ("state", "downloads", "scheduler", "delivery", "recovery", "xunlei/mod"):
            self.assertTrue((server / "acquisition/src" / f"{area}.rs").is_file())

    def test_receipts_are_loaded_before_scans_and_automatic_intake_start(self):
        main = (ROOT / "server/app/src/main.rs").read_text()
        owner = main.index("subscriptions::host::start(")
        for worker in ("files::auto::monitor(", "system.scans.clone().worker(", "scanner::monitor("):
            with self.subTest(worker=worker):
                self.assertLess(owner, main.index(worker))

    def test_subscriptions_cannot_write_state_or_operate_downloaders(self):
        for root in ("src", "core/src"):
            for path in (ROOT / "server/subscriptions" / root).rglob("*.rs"):
                with self.subTest(path=path):
                    self.assertNotRegex(path.read_text(), (
                        r'\b(?:StateLock|Acquisition|Transfer|Qb|NamedTempFile|OpenOptions|Mutex|RwLock|RefCell|OnceLock|thread_local)\b'
                        r'|\b(?:fs|process)::|\.(?:organize|commit|try_lock)\('
                        r'|"(?:QB_\w+|XUNLEI_\w+|STATE|STAGE|LIBRARY|WEBHOOK)"'
                        r'|MYMEDIA_(?:METADATA|TRANSLATION)_|(?:Metadata|Translation)Service/'
                        r'|/api/v2/torrents/|\["(?:_swap|_rejected)"\]'
                    ))

    def test_subtitle_service_cannot_call_translation_or_receive_its_credentials(self):
        service = ROOT / "server/subtitles"
        for source in ("src", "core/src"):
            for path in (service / source).rglob("*.rs"):
                self.assertNotRegex(
                    path.read_text(),
                    r"MYMEDIA_TRANSLATION_|MYMEDIA_SUBTITLES_OUTPUT_TOKEN|TranslationService/|mymedia\.translation\.",
                    str(path),
                )
        tools = (ROOT / "deploy/compose.tools.yaml").read_text()
        subtitles = re.search(r"(?m)^  subtitles:\s*\n((?:    .*\n|\n)*)", tools)
        self.assertIsNotNone(subtitles)
        self.assertNotRegex(subtitles[1], r"MYMEDIA_(?:TRANSLATION_|SUBTITLES_OUTPUT_)")

    def test_subscription_publication_uses_the_local_organizer(self):
        source = ROOT / "server/acquisition/src"
        for name in ("delivery.rs", "quality.rs", "quality/cleanup.rs", "quality/subtitles.rs"):
            self.assertNotRegex(
                (source / name).read_text(),
                r"\b(?:hard_link|rename|renameat2?|unlinkat|remove_file|remove_dir(?:_all)?|"
                r"create_dir(?:_all)?|persist(?:_noclobber)?|fsetxattr|set_permissions)\s*\("
                r"|\b(?:fs|io)::(?:write|copy)\s*\(|\bNamedTempFile::new",
                name,
            )
        for name in ("Dockerfile", "compose.yaml", ".github/workflows/ci.yml", "ci/image.sh", "ci/release-image.sh"):
            self.assertNotRegex(
                (ROOT / "server/subscriptions" / name).read_text(),
                r"mymedia-organizer|\.\./organizer|--from=organizer|--build-context\s+organizer",
                name,
            )

    def test_cargo_resolves_only_service_targets_inside_each_repository(self):
        for service in SERVICES:
            with self.subTest(service=service):
                verify_portable_workspace(ROOT / "server" / service)

    def test_portability_check_rejects_external_target_and_renamed_optional_adapter(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            service = root / "service"
            for path in (root / "adapter", service):
                (path / "src").mkdir(parents=True)
                (path / "src/lib.rs").touch()
                (path / "Cargo.toml").write_text(
                    f'[package]\nname = "{path.name}"\nversion = "1.0.0"\nedition = "2024"\n'
                )
            manifest = service / "Cargo.toml"
            original = manifest.read_text()
            verify_portable_workspace(service)
            for extra in (
                '[lib]\npath = "../adapter/src/lib.rs"\n',
                '[dependencies]\nhelper = { package = "adapter", path = "../adapter", optional = true }\n',
            ):
                manifest.write_text(original + extra)
                with self.assertRaisesRegex(AssertionError, "outside its workspace"):
                    verify_portable_workspace(service)

    def check_graph(self, graph):
        try:
            TopologicalSorter(graph).prepare()
        except CycleError as error:
            self.fail(" -> ".join(error.args[1]))

    def test_grouped_imports(self):
        self.assertEqual(
            rust_dependencies("use crate::{db::{self, Conn}, media::probe, system::System}; crate::cache::trim();"),
            {"db", "media", "system", "cache"},
        )

    def test_nested_module_imports(self):
        self.assertEqual(
            list(rust_paths("use crate::{infrastructure::{db::{self, Conn}, cache}, tasks::jobs as scans};")),
            [("infrastructure", "db"), ("infrastructure", "db", "Conn"),
             ("infrastructure", "cache"), ("tasks", "jobs")],
        )

    def test_server_layout(self):
        src = ROOT / "server/app/src"
        self.assertEqual({p.name for p in src.glob("*.rs")}, {"main.rs"})
        for path in src.rglob("*.rs"):
            if path.name != "mod.rs":
                self.assertFalse(path.with_suffix("").is_dir(), f"Move {path} into its module directory")
            self.assertNotRegex(path.read_text(), r"(?m)^mod tests\s*\{", str(path))

    def test_server(self):
        self.check_graph(rust_graph())
        graph = rust_graph(by_feature=True)
        self.check_graph(graph)
        self.assertLessEqual(graph["leases"], {"db", "resources"})
        self.assertNotIn("background", graph["files"])
        self.assertNotIn("background", graph["subtitles"])
        self.assertFalse(graph["telemetry"])
        self.assertLessEqual(graph["resources"], {"telemetry"})
        self.assertLessEqual(graph["system"], {"db", "resources", "search", "cache", "jobs"})
        consumers = {owner for owner, deps in graph.items() if "system" in deps}
        self.assertLessEqual(consumers, {"http", "rpc"})
        # Query row types belong to db. Only WatchState RPCs need viewing.
        self.assertLessEqual({owner for owner, deps in graph.items() if "viewing" in deps}, {"rpc"})
        playback_consumers = {owner for owner, deps in graph.items() if "playback" in deps}
        self.assertLessEqual(playback_consumers, {"http", "rpc"})
        for owner in ("metadata", "subtitles"):
            self.assertNotIn("subscriptions", graph[owner])
        self.assertLessEqual(graph["prefetch"], {"db"})
        self.assertNotIn("formats", graph)
        self.assertFalse(graph["media"] & {"playback", "scanner", "files"})

    def test_rust_cores_are_independent_libraries(self):
        server = ROOT / "server"
        cores = [server / "crates" / name for name in (
            "media-format-core", "media-fingerprint-core",
        )]
        cores.extend(server / service / "core" for service in ("metadata", "inspector", "organizer", "subtitles", "subscriptions", "translation"))
        for core in cores:
            manifest = (core / "Cargo.toml").read_text()
            self.assertNotRegex(manifest, r"mymedia|path\s*=|diesel|redis|valkey")
            self.assertTrue((core / "src/lib.rs").is_file())
            tests = server / "tests/crates" / core.name if core.parent.name == "crates" else core.parent / "tests/core"
            self.assertTrue((tests / "tests.rs").is_file(), str(tests))

    def test_unit_test_layout(self):
        server = ROOT / "server"
        sources = [server / "app/src", *(server / "crates").glob("*/src")]
        registered = set()
        for src in sources:
            for path in src.rglob("*.rs"):
                text = path.read_text()
                self.assertNotEqual(path.name, "tests.rs", str(path))
                self.assertNotRegex(text, r"(?m)^\s*#\[(?:\w+::)?test(?:\(|\])", str(path))
                for name in re.findall(r'#\[cfg\(test\)\]\s*#\[path = "([^"]+)"\]\s*mod tests;', text):
                    target = (path.parent / name).resolve()
                    self.assertNotIn(target, registered)
                    registered.add(target)
        self.assertEqual(registered, set((server / "tests").rglob("tests.rs")))
        for path in (ROOT / "web/src").rglob("*.ts*"):
            self.assertNotRegex(path.name, r"\.(test|spec)\.tsx?$")
        for path in (ROOT / "apple/Sources").rglob("*.swift"):
            self.assertNotRegex(path.read_text(), r"(?m)^\s*@Test\b", str(path))

    def test_host_delegates_provider_access(self):
        host = ROOT / "server/app/src"
        owned = {
            "metadata": {"source", "providers", "wikidata", "wikipedia", "tmdb", "tvmaze", "bangumi"},
            "subtitles": {"providers", "opensubtitles", "shooter", "subtitlecat", "archive", "rate"},
        }
        for domain, names in owned.items():
            for path in (host / domain).rglob("*.rs"):
                relative = path.relative_to(host / domain).with_suffix("")
                self.assertFalse(set(relative.parts) & names, str(path))
        for path in host.rglob("*.rs"):
            self.assertNotRegex(path.read_text(), r"MYMEDIA_TMDB_API_KEY|MYMEDIA_BANGUMI_TOKEN", str(path))
            self.assertNotRegex(
                path.read_text(),
                r'(?i)https?://(?:[a-z0-9-]+\.)*(?:themoviedb\.org|tvmaze\.com|bgm\.tv|'
                r'wikidata\.org|wikipedia\.org|opensubtitles\.com|shooter\.cn|subtitlecat\.com|'
                r'introdb\.app|theintrodb\.org|deepseek\.com|imdbws\.com|javdb\.com|javdatabase\.com)'
                r'(?=[/:?"\\]|$)',
                str(path),
            )

    def test_host_never_persists_external_service_credentials(self):
        for path in (ROOT / "server/app/src").rglob("*"):
            if path.suffix in (".sql", ".rs"):
                self.assertNotRegex(path.read_text(), r"mymedia\.services\b|apprise\.json", str(path))

    def test_models_are_only_available_to_services(self):
        app = ROOT / "server/app"
        manifest = tomllib.loads((app / "Cargo.toml").read_text())
        provider = manifest["dependencies"]["metadata-providers"]
        self.assertFalse({"models", "service-tests"}.intersection(provider.get("features", [])))
        forbidden = r"MYMEDIA_DEEPSEEK_|MYMEDIA_METADATA_AI_|/chat/completions|metadata_providers::ai|/Assist"
        for path in (app / "src").rglob("*.rs"):
            self.assertNotRegex(path.read_text(), forbidden, str(path))
        service = ROOT / "server/metadata"
        features = tomllib.loads((service / "providers/Cargo.toml").read_text())["features"]
        self.assertFalse({"models", "service-tests"}.intersection(features.get("default", [])))
        self.assertNotRegex((service / "src/rpc.proto").read_text(), r"\brpc\s+Assist\b")
        for path in (ROOT / "deploy").glob("compose*.yaml"):
            host = re.search(r"(?m)^  mymedia:\s*\n((?:    .*\n|\n)*)", path.read_text())
            if host:
                self.assertNotRegex(host[1], forbidden, str(path))

    def test_services_cannot_connect_to_storage(self):
        for service in SERVICES:
            with self.subTest(service=service):
                verify_storage_boundary(ROOT / "server" / service)

    def test_host_delegates_domain_policy(self):
        src = ROOT / "server/app/src"
        # A row may carry a "bangumi" field. A provider comparison or a
        # literal argument to a provider call belongs in metadata-providers.
        for path in (src / "metadata/refresh").rglob("*.rs"):
            self.assertNotRegex(
                path.read_text(),
                r'\b(?:Plan::|metadata_providers::selection|allow_wikidata_movie|supplement_chinese_episode|'
                r'supplement_movie_summary|linked_episode|series_wikidata)\b|"(?:tmdb|bangumi|tvmaze|wikidata|av)"(?!\s*[:\]])'
                r"|AS (?:automatic|public_translation)\b",
                str(path),
            )
        for path in (src / "metadata/harvest").rglob("*.rs"):
            self.assertNotRegex(path.read_text(), r"Identifier::parse|split_search_year|MediaKind::Av|\bimdb_rating\b", str(path))
        for path in src.rglob("*.rs"):
            self.assertNotRegex(
                path.read_text(),
                r"\bfn (?:compare_candidate|token_words|matches_season|quality_candidate|service_message|"
                r"raw_picture_stream|has_dynamic_frames)\b",
                str(path),
            )

    def test_policy_is_not_reintroduced_in_host_queries(self):
        src = ROOT / "server/app/src"
        for path in src.rglob("*"):
            if path.suffix not in {".sql", ".rs"}:
                continue
            self.assertNotRegex(
                path.read_text(),
                r"mymedia\.(?:remember_work|prior_work|subtitle_needed|subtitle_timing|subtitle_chinese)\s*\(",
                str(path),
            )
        checks = {
            "ingestion/scanner/flush.sql": r":kind|ANY\(c\.locked\)|tmdbid|bangumiid|upgrade_from",
            "metadata/harvest/library.sql": r"CASE \$|WHEN 'unmatched'|WHEN 'episode'|GROUP BY",
            "metadata/harvest/submit.sql": r"coalesce\(previous|reuse_confirmation",
            "metadata/people/owned.sql": r"CASE |'tmdb'|DISTINCT ON",
            "ingestion/files/select.sql": r"preserve_stem|naming LIKE|provider='av'",
            "metadata/harvest/action.sql": r"'(?:queued|paused|cancelled|running|review|failed|retry|resume|pause|cancel)'",
            "subtitles/host/snapshot.sql": r"wikidata|bangumi|已采集",
            "subtitles/stage.sql": r"THEN '(?:queued|running|cancelled|failed|done)'",
            "subtitles/defer.sql": r"21600|900\s*\*",
            "subscriptions/readiness.sql": r"WHEN |THEN |已采集|待翻译",
            "ingestion/scanner/mod.rs": r"缺少音频轨|truehd|\.m2v",
        }
        for filename, pattern in checks.items():
            self.assertNotRegex((src / filename).read_text(), pattern, filename)

    def test_host_code_and_new_migrations_use_domain_projections(self):
        server = ROOT / "server"
        sources = [p for p in (server / "app/src").rglob("*") if p.suffix in {".rs", ".sql"}]
        sources += [p for p in (server / "migrations").glob("[0-9]*.sql") if int(p.name[:4]) > 38]
        for path in sources:
            text = path.read_text()
            check_policy(path, text)
            if "migrations" in path.parts:
                text = re.sub(r"(?is)\bDROP\s+(?:VIEW|FUNCTION|INDEX|TRIGGER)\b[^;]+;", "", text)
            for obj in re.findall(r"(?i)\bmymedia\.(\w+)", text):
                self.assertNotIn(obj.lower(), RETIRED, str(path))

    def test_detects_policy_in_inline_and_standalone_queries(self):
        for snippet in (
            """let q = sql_query("SELECT id FROM x WHERE provider='tmdb'");""",
            "CREATE INDEX x ON catalog(external_id) WHERE provider='bangumi'",
            "CREATE VIEW x AS SELECT CASE WHEN y THEN '跨季重复' END",
            "CREATE FUNCTION f() RETURNS text AS $$ SELECT '字幕处理失败' $$ LANGUAGE SQL",
            """if f.provider == "bangumi" { return true; }""",
            "GROUP BY series, year,season,episode, manual_cut",
            "CASE normalized WHEN 'newfaceno.1style' THEN '新人no.1style' END",
            "AND n.position=1 AND NOT EXISTS(SELECT FROM new_episode_target other)",
            "AND c.note<>'等待入库整理'",
            "UPDATE mymedia.harvest SET note='已应用采集结果'",
            "CASE WHEN covered THEN '已有目标字幕' END",
            "fn checked_subrip() {}",
            "疑似音画不同步",
            'retryable || self.code == "connect"',
            "旧订阅已保留待迁移",
        ):
            with self.subTest(snippet=snippet), self.assertRaises(AssertionError):
                check_policy("fixture", snippet)
        check_policy("data", "SELECT c.provider,c.external_id FROM mymedia.catalog_item c WHERE c.provider=$1")

    def test_database_access_stays_in_the_host(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lock = root / "Cargo.lock"
            for driver in ("tokio-postgres", "redis", "fred", "glide-core", "valkey"):
                lock.write_text(f'[[package]]\nname = "{driver}"')
                with self.assertRaisesRegex(SystemExit, "Database dependencies"):
                    verify_storage_boundary(root)
            lock.write_text('[[package]]\nname = "reqwest"')
            for name, contents in (
                ("tests/side_effect.rs", 'let _ = postgres::Client::connect(url);'),
                ("tests/check.py", "import psycopg"),
                ("ci/build.sh", "redis-cli get some-key"),
                ("src/cache.rs", 'TcpStream::connect("localhost:6379")'),
                ("src/query.rs", 'let q = "SELECT id FROM records";'),
                ("core/src/mixed.rs", 'let query = "SeLeCt id, title FrOm records";'),
                ("tests/schema.sql", "SELECT 1"),
                ("core/src/cache.rs", 'env::var("MYMEDIA_VALKEY_URL")'),
                ("src/lookup.rs", 'env::var("REDIS_HOST")'),
                ("src/cache.rs", 'env::var("PGHOST")'),
                ("src/cache.rs", 'Command::new("valkey-cli")'),
                ("src/cache.rs", 'env::var("VALKEY_ADDR")'),
                ("core/src/cache.rs", 'use redis::Client;'),
                ("src/rpc.proto", "message Job { string valkey_url = 1; }"),
                ("core/src/query.sql", "SELECT 1"),
                ("migrations/0001.sql", "CREATE TABLE example (id int)"),
                ("src/main.rs", 'env::var("MYMEDIA_DATABASE_URL")'),
                ("providers/src/source/mod.rs", "pub trait Store { fn read(&self); }"),
                ("core/src/discovery.rs", "trait Job { type Pool; }"),
                ("src/rpc.proto", "message Job { string database_url = 1; }"),
            ):
                with self.subTest(name=name):
                    path = root / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text(contents)
                    with self.assertRaisesRegex(SystemExit, "main service"):
                        verify_storage_boundary(root)
                    path.unlink()
            (root / "src/main.rs").write_text('fn database_url() -> String { todo!() }')
            verify_storage_boundary(root)
            (root / "Cargo.toml").write_text(
                '[target."cfg(unix)".dependencies]\ncache = { package = "redis", optional = true }'
            )
            with self.assertRaisesRegex(SystemExit, "Database dependencies"):
                verify_storage_boundary(root)

    def test_metadata_service_is_independent_of_library_state(self):
        service = ROOT / "server/metadata"
        manifest = (service / "Cargo.toml").read_text()
        self.assertIn('path = "providers"', manifest)
        self.assertNotRegex(manifest, r"diesel|mymedia-core|redis|valkey")
        providers = service / "providers"
        self.assertNotRegex((providers / "Cargo.toml").read_text(), r"mymedia|path\s*=|diesel|redis|valkey")
        self.assertTrue((service / "tests/unit/providers/tests.rs").is_file())
        for path in (service / "src").glob("*.rs"):
            self.assertNotRegex(path.read_text(), r"MYMEDIA_(DATABASE_URL|MEDIA_ROOT|DATA_DIR)")

    def test_web(self):
        graph = web_graph()
        self.check_graph(graph)
        self.assertFalse(graph["common"])
        self.assertFalse(graph["ui"])
        self.assertLessEqual(graph["libraries"], {"common", "ui"})

    def test_web_files(self):
        # Feature-level checks collapse edges between files in the same directory.
        self.check_graph(web_graph(by_file=True))

    def test_web_transport(self):
        src = ROOT / "web/src"
        for path in (src / "features").rglob("*.ts*"):
            if ".test." not in path.name:
                self.assertNotRegex(path.read_text(), r"(?<![\w.])fetch\s*\(", str(path))
        for path in (src / "api").rglob("*.ts*"):
            self.assertNotIn("../features/", path.read_text(), str(path))

    def test_apple_catalog_access(self):
        kit = ROOT / "apple/Sources/MyMediaKit"
        callers = {p.relative_to(kit).as_posix() for p in kit.rglob("*.swift")
                   if re.search(r"SystemRPC\([^;\n]+?\)\s*\.catalog\s*\(", p.read_text())}
        self.assertEqual(callers, {"Library/CatalogClient.swift"})

    def test_apple_transport(self):
        sources = ROOT / "apple/Sources"
        targets = {p.name: set() for p in sources.iterdir() if p.is_dir()}
        for path in sources.rglob("*.swift"):
            owner = path.relative_to(sources).parts[0]
            imports = re.findall(r"^\s*import (\w+)", path.read_text(), re.M)
            targets[owner].update(targets.keys() & set(imports))
        self.check_graph(targets)
        self.assertFalse(targets["MyMediaTransport"])
        self.assertEqual(targets["MyMediaUI"], {"MediaArtworkCore"})
        self.assertFalse(targets["MediaArtworkCore"])
        self.assertFalse(targets["MediaTransferCore"])
        self.assertIn("MediaTransferCore", targets["MyMediaKit"])
        self.assertFalse(targets["MediaPlayerCore"])
        self.assertIn("MediaPlayerCore", targets["MyMediaKit"])
        self.assertEqual(targets["MyMediaAPI"], {"MyMediaTransport"})
        self.assertIn("MyMediaAPI", targets["MyMediaKit"])
        self.assertTrue((sources / "MyMediaAPI/Generated/mymedia/v1/system.pb.swift").is_file())
        self.assertFalse(list((sources / "MyMediaKit").rglob("*.pb.swift")))
        files = list((sources / "MyMediaTransport").rglob("*.swift"))
        self.assertTrue(files)
        for path in files:
            self.assertNotRegex(path.read_text(), r"\b(?:Mymedia_V1_\w+|MyMediaKit|MyMediaUI|SwiftUI)\b")
        for path in (sources / "MyMediaKit").rglob("*.swift"):
            self.assertNotRegex(path.read_text(), r"\bStatusClient\.(?:client|endpoint)\(")


if __name__ == "__main__":
    unittest.main()
