"""Check public entry points without fetching external links or executing site code."""
import re
import sys
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT / "site"
REPO = "https://github.com/guangl/my-media/"


def check_link(source, link):
    for prefix in ("blob/main/", "tree/main/"):
        if link.startswith(REPO + prefix):
            source, link = ROOT / "README.md", link[len(REPO + prefix):]
    url = urlsplit(link)
    if url.scheme or url.netloc or not url.path:
        return
    path = (source.parent / unquote(url.path)).resolve()
    assert path.is_relative_to(ROOT) and path.exists(), (source, link)


class Site(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = set()
        self.links = []

    def handle_starttag(self, tag, attrs):
        data = dict(attrs)
        if "id" in data:
            assert data["id"] not in self.ids
            self.ids.add(data["id"])
        for key in ("href", "src"):
            if key in data:
                self.links.append(data[key])


def check_yaml():
    import yaml

    for path in (ROOT / ".github").rglob("*.y*ml"):
        doc = yaml.safe_load(path.read_text())
        assert isinstance(doc, dict), path
        if path.parent.name == "ISSUE_TEMPLATE" and path.name != "config.yml":
            assert doc["name"] and doc["description"] and doc["body"]
            ids = [field["id"] for field in doc["body"] if field["type"] != "markdown"]
            assert ids and len(set(ids)) == len(ids), path


if __name__ == "__main__":
    for page in [*ROOT.glob("*.md"), ROOT / ".github/RELEASING.md"]:
        if page.name == "AGENTS.md":
            continue
        for href in re.findall(r"\]\(([^)\s]+)\)", page.read_text()):
            check_link(page, href)
    assert "Apache License" in (ROOT / "LICENSE").read_text()
    assert all(not path.is_symlink() for path in SITE.rglob("*"))
    index = SITE / "index.html"
    site = Site()
    site.feed(index.read_text())
    assert "start" in site.ids
    for link in site.links:
        check_link(index, link)
        if link.startswith("#"):
            assert link[1:] in site.ids, link
    if "--yaml" in sys.argv:
        check_yaml()
    print("Community links and site OK")
