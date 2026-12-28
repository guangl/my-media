"""Apply the same module rules as the server before SQL fixture checks."""

import subprocess
from functools import lru_cache
from pathlib import Path


def render_query(path):
    return render_statement(path.read_text())


@lru_cache(maxsize=64)
def render_statement(statement):
    if "{{" not in statement and "@{" not in statement:
        return statement
    manifest = Path(__file__).resolve().parents[1] / "server/Cargo.toml"
    return subprocess.run(
        ["cargo", "run", "--quiet", "--locked", "--manifest-path", manifest, "-p", "mymedia", "--example", "render_query"],
        input=statement, stdout=subprocess.PIPE, text=True, check=True,
    ).stdout
