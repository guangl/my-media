"""Check source dependencies across production modules without building all platforms."""

import re
import unittest
from graphlib import CycleError, TopologicalSorter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def rust_dependencies(source):
    """Read direct crate paths and the outer names in grouped imports."""
    source = re.sub(r"//[^\n]*", "", source)
    names = set(re.findall(r"\bcrate::(\w+)", source))
    for group in re.findall(r"\bcrate::\{([^;]+);", source):
        # Nested groups name symbols in the parent module, not extra modules.
        while "{" in group:
            reduced = re.sub(r"\{[^{}]*\}", "", group)
            if reduced == group:
                raise ValueError(f"Unbalanced import {group}")
            group = reduced
        names.update(re.findall(r"(?:^|,)\s*(\w+)", group))
    return names


def rust_graph():
    src = ROOT / "server/app/src"
    modules = re.findall(r"^mod (\w+);", (src / "main.rs").read_text(), re.M)
    graph = {name: set() for name in modules}
    for path in src.rglob("*.rs"):
        if path.name in {"main.rs", "tests.rs"}:
            continue
        parts = path.relative_to(src).parts
        owner = Path(parts[0]).stem
        depth = len(parts) - int(path.name == "mod.rs")
        source = path.read_text().replace("super::" * depth, "crate::")
        dependencies = rust_dependencies(source)
        if "System" in dependencies:
            raise AssertionError(f"{path} must import system::System directly")
        graph[owner].update((dependencies & graph.keys()) - {owner})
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


class ModuleBoundaries(unittest.TestCase):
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

    def test_server_layout(self):
        src = ROOT / "server/app/src"
        self.assertEqual({p.name for p in src.glob("*.rs")}, {"main.rs"})
        for path in src.rglob("*.rs"):
            if path.name != "mod.rs":
                self.assertFalse(path.with_suffix("").is_dir(), f"Move {path} into its module directory")
            self.assertNotRegex(path.read_text(), r"(?m)^mod tests\s*\{", str(path))

    def test_server(self):
        graph = rust_graph()
        self.check_graph(graph)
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
        self.assertNotIn("subtitles", graph["subscriptions"])
        self.assertLessEqual(
            {owner for owner, deps in graph.items() if "subscription_prefetch" in deps},
            {"http"},
        )
        self.assertNotIn("formats", graph)
        self.assertFalse(graph["media"] & {"playback", "scanner", "files"})

    def test_rust_cores_are_independent_libraries(self):
        server = ROOT / "server"
        cores = [server / "crates" / name for name in (
            "media-format-core", "media-fingerprint-core", "metadata-core",
        )]
        cores.extend(server / service / "core" for service in ("inspector", "organizer", "subtitles"))
        for core in cores:
            manifest = (core / "Cargo.toml").read_text()
            self.assertNotRegex(manifest, r"mymedia|path\s*=|diesel|connectrpc")
            self.assertTrue((core / "src/lib.rs").is_file())
            tests = core / "src" if core.parent.name == "crates" else core.parent / "tests/core"
            self.assertTrue((tests / "tests.rs").is_file(), str(tests))

    def test_metadata_service_is_independent_of_library_state(self):
        service = ROOT / "server/metadata"
        manifest = (service / "Cargo.toml").read_text()
        self.assertIn('path = "providers"', manifest)
        self.assertNotRegex(manifest, r"diesel|connectrpc|mymedia-core|redis")
        providers = service / "providers"
        self.assertNotRegex((providers / "Cargo.toml").read_text(), r"mymedia|path\s*=|diesel|connectrpc")
        self.assertTrue((providers / "src/tests.rs").is_file())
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
