#!/bin/sh
set -eu
cd "$(dirname "$0")"
output=${1:-mymedia-disc}
if [ -z "${CFLAGS:-}" ]; then
  CFLAGS=$(pkg-config --cflags dvdnav dvdread libbluray libpng)
fi
if [ -z "${LIBS:-}" ]; then
  LIBS="$(pkg-config --libs dvdnav dvdread libbluray libpng) -lpthread"
fi

# Share the compiler and flags between clangd and the actual build.
# shellcheck disable=SC2086
set -- ${CC:-cc} -std=gnu11 -Wall -Wextra -Werror -O2 $CFLAGS
python3 - "$@" <<'PY'
import json
import os
import sys
import tempfile

commands = [
    {"directory": os.getcwd(), "file": source, "arguments": [*sys.argv[1:], "-c", source]}
    for source in ("read.c", "menu.c")
]
with tempfile.NamedTemporaryFile(mode="w", dir=".", delete=False) as db:
    json.dump(commands, db, indent=2)
    db.write("\n")
os.replace(db.name, "compile_commands.json")
PY

# shellcheck disable=SC2086
"$@" read.c menu.c $LIBS -o "$output"
