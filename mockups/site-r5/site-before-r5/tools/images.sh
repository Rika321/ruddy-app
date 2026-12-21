#!/bin/sh
# Rebuilds public/images/shots from Ruddy's docs/images: a PNG and an AVIF of each.
#   sh tools/images.sh [path to ruddy-app]
# sips writes a blank AVIF when a side is odd, so every picture is cut to even sides.
set -e
APP=${1:-../ruddy-app}
OUT=public/images/shots
mkdir -p "$OUT"

shot() { # name, source file, longest side
  sips -Z "$3" "$APP/docs/images/$2" --out "$OUT/$1.png" >/dev/null
  w=$(sips -g pixelWidth "$OUT/$1.png" | awk '/pixelWidth/ { print $2 }')
  h=$(sips -g pixelHeight "$OUT/$1.png" | awk '/pixelHeight/ { print $2 }')
  sips -c $((h / 2 * 2)) $((w / 2 * 2)) "$OUT/$1.png" >/dev/null
  sips -s format avif -s formatOptions 72 "$OUT/$1.png" --out "$OUT/$1.avif" >/dev/null
  echo "$1: $((w / 2 * 2))x$((h / 2 * 2))"
}

shot team-talk team.png 1400
