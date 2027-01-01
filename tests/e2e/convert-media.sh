#!/usr/bin/env bash
# A film whose sound browsers cannot play (AC3 in MKV): convert-media.sh <dir>
set -euo pipefail
mkdir -p "$1"
"${FENRIR_FFMPEG:-ffmpeg}" -loglevel error -y \
  -f lavfi -i testsrc=size=320x180:rate=25 -f lavfi -i sine -t 30 \
  -c:v libx264 -pix_fmt yuv420p -g 50 -c:a ac3 "$1/Surround Film.mkv"
