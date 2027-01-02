#!/usr/bin/env bash
# A film whose sound browsers cannot play (AC3 in MKV), with English and
# Japanese sound and English subtitles: convert-media.sh <dir>
set -euo pipefail
mkdir -p "$1"
subs="$(mktemp --suffix=.srt)"
styled="$(mktemp --suffix=.ass)"
font="$(cd "$(dirname "$0")/../.." && pwd)/crates/ui/web/octopus/default.woff2"
printf '1\n00:00:00,000 --> 00:00:29,000\nHello there\n' > "$subs"
"${FENRIR_FFMPEG:-ffmpeg}" -loglevel error -y -i "$subs" "$styled"
command -v cygpath >/dev/null && font="$(cygpath -m "$font")"
"${FENRIR_FFMPEG:-ffmpeg}" -loglevel error -y \
  -f lavfi -i testsrc=size=320x180:rate=25 -f lavfi -i sine=frequency=440 \
  -f lavfi -i sine=frequency=880 -i "$styled" -t 30 \
  -map 0:v -map 1:a -map 2:a -map 3:s \
  -c:v libx264 -pix_fmt yuv420p -g 50 -c:a ac3 -c:s ass -attach "$font" -metadata:s:t mimetype=font/woff2 \
  -metadata:s:a:0 language=eng -metadata:s:a:1 language=jpn -metadata:s:s:0 language=eng \
  -disposition:a:0 default -disposition:a:1 0 -disposition:s:0 0 \
  "$1/Surround Film.mkv"
# A separate file beside the film is offered too.
cp "$subs" "$1/Surround Film.fr.srt"
rm -f "$subs" "$styled"

# A picture no browser decodes (MPEG-2), which has to be converted.
"${FENRIR_FFMPEG:-ffmpeg}" -loglevel error -y \
  -f lavfi -i testsrc=size=320x180:rate=25 -f lavfi -i sine -t 30 \
  -c:v mpeg2video -c:a aac "$1/Old Disc Film.mkv"

# A film whose chapters name its opening and credits, for the skip button.
chapters="$(mktemp --suffix=.txt)"
{
  echo ';FFMETADATA1'
  for part in '0 5000 Prologue' '5000 15000 OP' '15000 45000 Film' '45000 60000 Credits'; do
    read -r from to title <<< "$part"
    printf '[CHAPTER]\nTIMEBASE=1/1000\nSTART=%s\nEND=%s\ntitle=%s\n' "$from" "$to" "$title"
  done
} > "$chapters"
"${FENRIR_FFMPEG:-ffmpeg}" -loglevel error -y \
  -f lavfi -i testsrc=size=320x180:rate=25 -f lavfi -i sine -i "$chapters" -t 60 \
  -map 0:v -map 1:a -map_chapters 2 \
  -c:v libx264 -pix_fmt yuv420p -g 25 -c:a aac "$1/Chapter Film.mp4"
rm -f "$chapters"
