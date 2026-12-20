import json
import tempfile
import unittest
from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path

spec = spec_from_file_location("release_notes", Path(__file__).resolve().parents[1] / "deploy/release.py")
release = module_from_spec(spec)
spec.loader.exec_module(release)


class ReleaseTests(unittest.TestCase):
    def test_changelog_uses_only_exact_version(self):
        text = "## 未发布\nnext\n## [0.1.0](url)\n### Added\nvideo\n## [0.0.1](url)\nold"
        self.assertEqual(release.release_section(text, "0.1.0"), "### Added\nvideo")
        self.assertEqual(release.release_section(text, "0.1"), "")

    def test_stable_tag_and_all_products_must_agree(self):
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            for directory in ["server", "web", "apple/Phone"]:
                (base / directory).mkdir(parents=True)
            (base / "server/Cargo.toml").write_text('[workspace.package]\nversion="1.2.3"')
            (base / "web/package.json").write_text(json.dumps({"version": "1.2.3"}))
            apple = base / "apple/Phone/App.xcconfig"
            apple.write_text("MARKETING_VERSION = 1.2.3\n")
            self.assertEqual(release.version("v1.2.3", base), "1.2.3")
            for tag in ["main", "v1.2.4", "v1.2.3-beta", "1.2.3", "v01.2.3"]:
                with self.assertRaises(ValueError):
                    release.version(tag, base)
            for name in ("server/Cargo.toml", "web/package.json"):
                path = base / name
                path.write_text(path.read_text().replace("1.2.3", "1.2.3-rc.1"))
            self.assertEqual(release.version("v1.2.3-rc.1", base), "1.2.3-rc.1")
            for invalid in ("v1.2.3", "v1.2.3-rc.0", "v1.2.3-rc.01", "v1.2.3-rc.2"):
                with self.assertRaises(ValueError):
                    release.version(invalid, base)
            apple.write_text("MARKETING_VERSION = 1.0.0\n")
            with self.assertRaises(ValueError):
                release.version("v1.2.3", base)


if __name__ == "__main__":
    unittest.main()
