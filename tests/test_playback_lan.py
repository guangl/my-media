"""Exercise the exact NAS fixture writer on disposable files, without SSH."""

import hashlib
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import Mock

from playback_lan import REFRESH, check_libraries


class FixtureTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.batch = self.root / "media/Batch"
        self.batch.mkdir(parents=True)
        self.first = self.batch / "Batch.1.mp4"
        clip = self.root / "media/Load/Load.2025.mp4"
        clip.parent.mkdir()
        clip.write_bytes(b"clip")
        (self.root / "small.mp4").write_bytes(b"batch")

    def transfer(self, action="refresh", data=b"batch"):
        return subprocess.run(
            [
                sys.executable,
                "-",
                str(self.root),
                action,
                hashlib.sha256(data).hexdigest(),
            ],
            check=False,
            input=REFRESH,
            capture_output=True,
            text=True,
        )

    def test_read_only_preflight_and_repeatable_refresh(self):
        self.assertNotEqual(self.transfer("check", b"wrong").returncode, 0)
        self.assertEqual(self.transfer("check", b"clip").returncode, 0)
        self.assertFalse(list(self.batch.iterdir()))
        for _ in range(2):
            result = self.transfer()
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(len(list(self.batch.iterdir())), 12)
            self.assertEqual(self.first.read_bytes(), b"batch")

    def test_rejects_links_foreign_files_and_changed_sources_before_writes(self):
        original = self.root / "small.mp4"
        self.first.symlink_to(original)
        self.assertNotEqual(self.transfer().returncode, 0)
        self.first.unlink()
        self.first.hardlink_to(original)
        self.assertNotEqual(self.transfer().returncode, 0)
        self.first.unlink()
        self.first.write_bytes(b"other")
        self.assertNotEqual(self.transfer().returncode, 0)
        self.assertEqual(self.first.read_bytes(), b"other")
        self.first.unlink()
        self.assertNotEqual(self.transfer(data=b"changed").returncode, 0)
        self.assertFalse(list(self.batch.iterdir()))

    def test_rejects_non_test_database_before_contacting_service(self):
        api = Mock()
        with self.assertRaises(ValueError):
            check_libraries(api, "postgresql://localhost/library")
        api.assert_not_called()


if __name__ == "__main__":
    unittest.main()
