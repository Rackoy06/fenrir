#!/usr/bin/env bash
# Windows, Git Bash: run the end-to-end test against a native server.
# Build first: the release server, the web build into $WEB, and the desktop client.
set -euo pipefail
cd "$(dirname "$0")"
TARGET="${TARGET:-$(cygpath -m "$LOCALAPPDATA")/fenrir-target}"
WEB="${WEB:-$TARGET/web}"
WORK="$(cygpath -m "$(mktemp -d)")"
npm ci --silent
export BROWSER_CHANNEL=msedge
node media.js "$WORK/media"
FENRIR_DATA="$WORK/config" FENRIR_BIND=127.0.0.1:8947 FENRIR_WEB_DIR="$WEB" \
  "$TARGET/release/fenrir-server.exe" >"$WORK/server.log" 2>&1 &
SERVER=$!
trap 'kill $SERVER' EXIT
for _ in $(seq 50); do grep -q 'setup code' "$WORK/server.log" && break; sleep 0.1; done
BASE=http://127.0.0.1:8947 MEDIA="$WORK/media" DESKTOP_EXE="$TARGET/debug/fenrir.exe" \
  SETUP_CODE="$(sed -n 's/.*setup code: //p' "$WORK/server.log" | tr -d '\r')" node run.js
