"""Exercise Git submodules and Cargo path dependencies outside the MyMedia workspace."""

import json
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "tests/fixtures/rust_modules"
MODULES = ("inspector", "metadata", "organizer", "subscriptions", "subtitles", "translation")


def git(root, *args):
    return subprocess.check_output(["git", *args], cwd=root, text=True).strip()


def cargo(root, *args):
    return subprocess.check_output(["cargo", *args], cwd=root, text=True)


def checkout_modules(project, modules):
    # Use the host's Git links and local repositories, never a moving upstream branch.
    git(project, "init", "--quiet", "--object-format=sha256")
    for name in modules:
        source = ROOT / "server" / name
        if not (source / ".git").exists():
            raise RuntimeError("Run git submodule update --init --recursive first")
        pin = git(ROOT, "rev-parse", f"HEAD:server/{name}")
        path = f"vendor/{name}"
        git(project, "-c", "protocol.file.allow=always", "submodule", "add", "--quiet", str(source), path)
        git(project / path, "checkout", "--quiet", "--detach", pin)
        git(project, "add", path)


class RustModules(unittest.TestCase):
    def test_external_workspace(self):
        with tempfile.TemporaryDirectory() as tmp:
            project = Path(tmp) / "client"
            shutil.copytree(FIXTURE, project)
            checkout_modules(project, MODULES)
            cargo(project, "generate-lockfile")
            graph = json.loads(cargo(project, "metadata", "--locked", "--no-deps", "--format-version", "1"))
            self.assertEqual(len(graph["workspace_members"]), 1)
            deps = graph["packages"][0]["dependencies"]
            paths = {dep["name"]: Path(dep["path"]) for dep in deps if dep.get("path")}
            self.assertEqual(len(paths), 8)
            self.assertTrue(all(path.resolve().is_relative_to(project.resolve() / "vendor") for path in paths.values()))
            cargo(project, "fmt", "--check", "-p", "media-client")
            cargo(project, "clippy", "--locked", "--no-deps", "--", "-D", "warnings")
            self.assertIn("Moon (2009)", cargo(project, "run", "--locked"))

    def test_single_dependency(self):
        with tempfile.TemporaryDirectory() as tmp:
            client = Path(tmp)
            checkout_modules(client, ["translation"])
            (client / "src").mkdir()
            (client / "src/main.rs").write_text("fn main() { assert!(translation_core::BATCH > 0); }")
            (client / "Cargo.toml").write_text(
                '[workspace]\nexclude = ["vendor"]\n'
                '[package]\nname = "existing"\nversion = "0.1.0"\nedition = "2024"\n'
                '[dependencies]\ntranslation-core = { path = "vendor/translation/core" }\n'
            )
            cargo(client, "run")
            lock = tomllib.loads((client / "Cargo.lock").read_text())
            self.assertEqual({p["name"] for p in lock["package"]}, {"existing", "translation-core"})


if __name__ == "__main__":
    unittest.main()
