#!/usr/bin/env bash
# Start independent installs across Actions steps and propagate failures at the join.
set -euo pipefail
action=$1
shift
case "$action" in
  start)
    base="${RUNNER_TEMP:?}/$1"
    shift
    rm -f "$base.status"
    (
      status=0
      "$@" || status=$?
      echo "$status" > "$base.status.tmp"
      mv "$base.status.tmp" "$base.status"
    ) </dev/null > "$base.log" 2>&1 &
    echo "$!" > "$base.pid"
    ;;
  wait)
    failed=0
    for name in "$@"; do
      base="${RUNNER_TEMP:?}/$name"
      pid=$(cat "$base.pid")
      while [[ ! -f "$base.status" ]] && kill -0 "$pid" 2>/dev/null; do
        sleep 1
      done
      cat "$base.log"
      if [[ ! -f "$base.status" || "$(cat "$base.status")" != 0 ]]; then
        echo "::error::$name setup failed"
        failed=1
      fi
    done
    exit "$failed"
    ;;
  *) exit 2 ;;
esac
