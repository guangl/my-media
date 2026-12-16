#!/bin/bash
# Produce a clean, local-only macOS server archive. Never include runtime data.
set -euo pipefail
cd "$(dirname "$0")/.."
dest=${1:?usage: package-local-server.sh OUTPUT_DIRECTORY}
mkdir -p "$dest"
dest=$(cd "$dest" && pwd -P)
revision=$(git rev-parse HEAD)
git diff --quiet HEAD -- server contracts deploy web
stage=$(mktemp -d "$dest/.server-XXXXXXXX")
trap 'rm -r "$stage"' EXIT
bundle="$stage/MyMedia-Server"
mkdir -p "$bundle/web" "$bundle/media/movies"
(cd web && bun run build)
(cd server && MYMEDIA_REVISION="$revision" cargo build --locked --release -p mymedia)
ditto web/dist "$bundle/web/dist"
install -m 755 server/target/release/mymedia deploy/start-local-macos.command "$bundle/"
if [[ "${MYMEDIA_BUILD_DISC:-}" == 1 ]] || pkg-config --exists dvdnav dvdread libbluray libpng 2>/dev/null; then
  CFLAGS="${MYMEDIA_DISC_CFLAGS:-}" LIBS="${MYMEDIA_DISC_LIBS:-}" sh server/disc/build.sh "$bundle/mymedia-disc"
  if [[ -n "${MYMEDIA_BDJ_JAR:-}" ]]; then
    name=$(basename "$MYMEDIA_BDJ_JAR")
    [[ "$name" == libbluray-j2se-*.jar ]] || exit 1
    install -m 644 "$MYMEDIA_BDJ_JAR" "$(dirname "$MYMEDIA_BDJ_JAR")/${name/libbluray-/libbluray-awt-}" "$bundle/"
  fi
  install -m 644 docs/原盘服务.md "$bundle/"
fi
install -m 644 deploy/local-macos.md "$bundle/README.md"
printf '%s\n' "$revision" >"$bundle/REVISION"
"$bundle/mymedia" --check-images
zipfile="$dest/MyMedia-Server-macOS-$(uname -m)-${revision:0:12}.zip"
ditto -c -k --keepParent "$bundle" "$zipfile"
(cd "$dest" && shasum -a 256 "$(basename "$zipfile")" >"$(basename "$zipfile").sha256")
