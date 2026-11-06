#!/usr/bin/env bash
# Synthetic, non-personal media for documentation and manual UI validation.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/script/env.sh"
OUT="${1:-$ROOT/artifacts/readme-demo}"
mkdir -p "$OUT"
swift -module-cache-path "$OUT/swift-cache" "$ROOT/script/demo_overlay.swift" "$OUT"
for n in 1 2 3; do
  case "$n" in
    1) COLORS='c0=0x172554:c1=0x7c3aed'; LABEL='CUT';;
    2) COLORS='c0=0x083344:c1=0x14b8a6'; LABEL='JOIN';;
    3) COLORS='c0=0x701a75:c1=0xf43f5e'; LABEL='CREATE';;
  esac
  ffmpeg -v error -y -f lavfi -i "gradients=s=1920x1080:r=30:d=4:$COLORS:x0=0:y0=0:x1=1920:y1=1080:speed=0.05:seed=$n" \
    -f lavfi -i "sine=f=$((220*n)):r=48000:d=4" \
    -loop 1 -i "$OUT/overlay-$n.png" \
    -filter_complex '[0:v][2:v]overlay=shortest=1[v];[1:a]volume=0.1[a]' -map '[v]' -map '[a]' \
    -c:v libx264 -preset ultrafast -bf 3 -g 60 -pix_fmt yuv420p -c:a aac -ac 2 "$OUT/base-$n.mp4"
  ffmpeg -v error -y -stream_loop 29 -i "$OUT/base-$n.mp4" -c copy -t 120 "$OUT/演示片段 0$n.mp4"
done
