#!/bin/bash
# The preview owns only the private cluster under this directory.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
for required in initdb pg_ctl createdb psql ffprobe ffmpeg vips; do
  command -v "$required" >/dev/null || { echo "找不到 $required，请检查 PostgreSQL、FFmpeg 和 libvips。" >&2; exit 1; }
done
test -x ./mymedia && test -f web/dist/index.html || { echo "请在解压后的服务端目录内启动。" >&2; exit 1; }
unset PGHOST PGPORT PGUSER PGPASSWORD PGDATABASE PGSERVICE PGOPTIONS MYMEDIA_REDIS_URL
if [[ -x ./mymedia-disc ]]; then export MYMEDIA_DISC_HELPER="${MYMEDIA_DISC_HELPER:-$PWD/mymedia-disc}"; fi
if [[ -z "${LIBBLURAY_CP:-}" ]]; then
  for jar in "$PWD"/libbluray-j2se-*.jar; do
    if [[ -f "$jar" ]]; then export LIBBLURAY_CP="$jar"; break; fi
  done
fi
if [[ -z "${JAVA_HOME:-}" && -d /opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home ]]; then
  export JAVA_HOME=/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home
fi
export MYMEDIA_BIND=127.0.0.1:8787
export MYMEDIA_DATA_DIR="$PWD/runtime/data"
export MYMEDIA_CACHE_DIR="$MYMEDIA_DATA_DIR/cache"
export MYMEDIA_WEB_DIR="$PWD/web/dist"
export MYMEDIA_MEDIA_ROOT="${MYMEDIA_MEDIA_ROOT:-$PWD/media}"
if /usr/sbin/lsof -nP -iTCP:8787 -sTCP:LISTEN >/dev/null; then
  echo "8787 端口已被占用，本次未启动。" >&2
  exit 1
fi
mkdir -p runtime
if [[ "$MYMEDIA_MEDIA_ROOT" == "$PWD/media" ]]; then mkdir -p media/movies; fi
test -d "$MYMEDIA_MEDIA_ROOT" || { echo "媒体根目录不存在。" >&2; exit 1; }
cluster="$PWD/runtime/postgres"
if [[ ! -f "$cluster/PG_VERSION" ]]; then
  initdb --auth-local=trust --auth-host=reject --no-locale -E UTF8 -U mymedia -D "$cluster" >runtime/init.log
fi
socket=$(mktemp -d /tmp/mymedia-local.XXXXXXXX)
started=0
pid=
cleanup() {
  trap - EXIT INT TERM HUP
  if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then
    kill -TERM "$pid" 2>/dev/null || true
    wait "$pid" || true
  fi
  if [[ $started == 1 ]]; then pg_ctl -D "$cluster" -m fast -w stop; fi
  rmdir "$socket"
}
trap cleanup EXIT
trap 'exit 0' INT TERM HUP
pg_ctl -D "$cluster" -l "$PWD/runtime/postgres.log" -o "-c listen_addresses='' -k $socket -p 5432" -w start
started=1
export PGHOST="$socket" PGPORT=5432 PGUSER=mymedia
if [[ $(psql -XAt -d postgres -c "SELECT count(*) FROM pg_database WHERE datname='mymedia'") == 0 ]]; then
  createdb mymedia
fi
export MYMEDIA_DATABASE_URL="host=$socket port=5432 user=mymedia dbname=mymedia sslmode=disable"
./mymedia &
pid=$!
for ((i=0; i<100; i++)); do
  kill -0 "$pid" 2>/dev/null || { echo "服务启动失败。" >&2; exit 1; }
  if curl --noproxy '*' -fsS http://127.0.0.1:8787/healthz >/dev/null 2>&1; then break; fi
  sleep 0.1
done
/usr/sbin/lsof -nP -a -p "$pid" -iTCP:8787 -sTCP:LISTEN >/dev/null || exit 1
if [[ $(psql -XAt -d mymedia -c "SELECT to_regclass('mymedia.settings') IS NULL") == t ]]; then
  curl --noproxy '*' -fsS -H 'Content-Type: application/json' -H 'Connect-Protocol-Version: 1' \
    -d '{"apply":true,"cacheGib":2,"serverName":"MyMedia Mac"}' \
    http://127.0.0.1:8787/mymedia.v1.SystemService/Configure >/dev/null
fi
printf '\n管理页面和客户端地址  http://127.0.0.1:8787\n媒体根目录  %s\n按 Control-C 停止本次服务和专用数据库。\n' "$MYMEDIA_MEDIA_ROOT"
wait "$pid"
