"""Check a stable or RC tag against every product version and generate local release notes."""
import json
import re
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[1]


def version(tag, base=root):
    manifest = (base / "server/Cargo.toml").read_text()
    section = manifest.split("[workspace.package]", 1)[-1].split("[", 1)[0]
    versions = re.findall(r'^version\s*=\s*"([0-9.]+(?:-rc\.[1-9][0-9]*)?)"\s*$', section, re.M)
    if len(versions) != 1:
        raise ValueError("Expected one workspace version")
    expected = versions[0]
    web = json.loads((base / "web/package.json").read_text())["version"]
    apple = (base / "apple/Phone/App.xcconfig").read_text()
    fields = re.findall(r"^MARKETING_VERSION\s*=\s*([\d.]+)\s*$", apple, re.M)
    if not re.fullmatch(r"v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}(?:-rc\.[1-9][0-9]*)?", tag):
        raise ValueError("Expected vMAJOR.MINOR.PATCH with optional -rc.N")
    if tag != f"v{expected}" or web != expected or fields != [expected.split("-")[0]]:
        raise ValueError("Release tag and server, Web or Apple version disagree")
    return expected


def git(*args):
    return subprocess.check_output(["git", *args], cwd=root, text=True).strip()


def release_section(text, current):
    for section in re.split(r"^## ", text, flags=re.M):
        title, _, body = section.partition("\n")
        if title.startswith(f"[{current}]("):
            return body.strip()
    return ""


def notes(tag):
    current = version(tag)
    changelog = root / "CHANGELOG.md"
    if changelog.exists():
        summary = release_section(changelog.read_text(), current)
        if summary:
            link = f"https://github.com/guangl/my-media/blob/{tag}/"
            return (f"## MyMedia {current}\n\n构建提交 `{git('rev-parse', 'HEAD')}`\n\n"
                    + summary.replace("](docs/", f"]({link}docs/") + "\n")
    previous = next((t for t in git("tag", "--merged", "HEAD", "--sort=-version:refname").splitlines()
                     if re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", t) and t != tag
                     and tuple(map(int, t[1:].split("."))) < tuple(map(int, current.split("-")[0].split(".")))), None)
    changes = git("log", "--no-merges", "--format=- %s (%h)", f"{previous}..HEAD" if previous else "HEAD")
    return (f"## MyMedia {current}\n\n构建提交 `{git('rev-parse', 'HEAD')}`\n\n"
            "手动替换 NAS 镜像前请备份数据库和应用数据。macOS 磁盘映像采用本地签名，未公证，使用系统播放器。\n\n"
            f"### 更新记录\n\n{changes[:90000]}\n")


if __name__ == "__main__":
    print(notes(sys.argv[1]))
