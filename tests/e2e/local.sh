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
node media.js "$WORK/media/library"
# Conversion is checked only where FFmpeg is available.
CONVERT=
if command -v "${FENRIR_FFMPEG:-ffmpeg}" >/dev/null; then
  bash convert-media.sh "$WORK/media/convert"
  CONVERT="$WORK/media/convert"
fi
node fake-tmdb.js "$WORK/media/anime" &
TMDB=$!
trap 'kill $TMDB' EXIT
FENRIR_TMDB_URL=http://127.0.0.1:8948/3 FENRIR_TMDB_IMAGES=http://127.0.0.1:8948/t/p FENRIR_TMDB_KEY=test FENRIR_TVDB_URL=http://127.0.0.1:8948/tvdb FENRIR_FILLER_URL=http://127.0.0.1:8948/afl \
FENRIR_IMDB_URL=http://127.0.0.1:8948/imdb FENRIR_OMDB_URL=http://127.0.0.1:8948/omdb \
FENRIR_DATA="$WORK/config" FENRIR_BIND=127.0.0.1:8947 FENRIR_WEB_DIR="$WEB" \
  "$TARGET/release/fenrir-server.exe" >"$WORK/server.log" 2>&1 &
SERVER=$!
trap 'kill $SERVER $TMDB' EXIT
for _ in $(seq 50); do grep -q 'listening on' "$WORK/server.log" && break; sleep 0.1; done
BASE=http://127.0.0.1:8947 MEDIA="$WORK/media/library" CONVERT="$CONVERT" FILMS="$WORK/media/films" ANIME="$WORK/media/anime" SHOKO=http://127.0.0.1:8948/shoko DESKTOP_EXE="${FENRIR_TEST_DESKTOP:+$TARGET/debug/fenrir.exe}" node run.js
# What must still be there after a restart; checked here against the same server.
BASE=http://127.0.0.1:8947 PHASE=restarted node run.js
