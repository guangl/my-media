"""Check startup validation before the HTTP listener is opened."""

import os
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

binary = os.getenv("MYMEDIA_TEST_SERVER_BIN") or Path(__file__).resolve().parents[1] / "server/target/debug/mymedia"


def rejected(message, *args, **options):
    env = {k: v for k, v in os.environ.items() if not k.startswith("MYMEDIA_")}
    result = subprocess.run(
        [binary, *args],
        check=False,
        cwd=root,
        timeout=5,
        text=True,
        capture_output=True,
        env=dict(env, MYMEDIA_BIND="127.0.0.1:0", **options),
    )
    assert result.returncode and message in result.stderr, result


with TemporaryDirectory() as tmp:
    root = Path(tmp).resolve()
    # An old translation command must never start a media server on the translation address.
    rejected("mymedia-translation", "--translation-server")
    for old in ("MYMEDIA_QBITTORRENT_URL", "QB_URL", "XUNLEI_API_KEY"):
        rejected(f"请将 {old} 迁移至集成服务", **{old: "obsolete"})
    assert not (root / "data").exists()
    rejected("未配置数据库", "--sync-layout")
    media = root / "media"
    media.mkdir()
    for invalid in ("0", "86401"):
        rejected("MYMEDIA_SCAN_TIMEOUT_SECONDS", MYMEDIA_SCAN_TIMEOUT_SECONDS=invalid)
    rejected("MYMEDIA_SCAN_RETRIES", MYMEDIA_SCAN_RETRIES="11")
    rejected("MYMEDIA_SCAN_RETRY_SECONDS", MYMEDIA_SCAN_RETRY_SECONDS="0")
    rejected(
        "缓存目录不能位于媒体目录内",
        MYMEDIA_MEDIA_ROOT=str(media),
        MYMEDIA_CACHE_DIR=str(media),
    )
    nested = root / "mymedia-derived" / "movies"
    nested.mkdir(parents=True)
    rejected("缓存与媒体目录不能重叠", MYMEDIA_MEDIA_ROOT=str(nested), MYMEDIA_CACHE_DIR=str(root))
    rejected("应用数据目录不能位于 Web 静态目录内", MYMEDIA_WEB_DIR=str(root))
    # A legacy file must never win over the configured location.
    (root / "data/database.conf").write_text("unused")
    config = root / "data/config/database.conf"
    config.write_text("postgresql://127.0.0.1:0/mymedia_test")
    rejected("资料目录同步失败", "--sync-layout")
    config.unlink()
    config.mkdir()
    rejected("Is a directory")
