#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/script/env.sh"
QA="${OPENJOINCUT_QA_DIR:-$ROOT/artifacts/macos-smoke}"
mkdir -p "$QA" "$QA/ssd-work" "$QA/config/agent-control"
if [[ -f "$ROOT/docs/handoff-sha256.json" && -d "$ROOT/openbandicut-handoff-2026.11.04" ]]; then python3 "$ROOT/script/verify_handoff.py"; fi
ffmpeg -hide_banner -v error -y -f lavfi -i 'testsrc2=s=640x360:r=30:d=4' \
  -f lavfi -i 'sine=f=440:r=48000:d=4' -c:v libx264 -preset fast -g 60 -keyint_min 60 -sc_threshold 0 \
  -pix_fmt yuv420p -c:a aac -ac 2 "$QA/素材 A.mp4"
ffmpeg -hide_banner -v error -y -f lavfi -i 'testsrc2=s=640x360:r=30:d=4' \
  -f lavfi -i 'sine=f=880:r=48000:d=4' -vf hue=h=45 -c:v libx264 -preset fast -g 60 -keyint_min 60 -sc_threshold 0 \
  -pix_fmt yuv420p -c:a aac -ac 2 "$QA/素材 B.mp4"
ffmpeg -hide_banner -v error -y -f lavfi -i 'testsrc2=s=360x640:r=25:d=2' \
  -c:v libx264 -preset fast -pix_fmt yuv420p "$QA/竖屏 无音轨.mp4"
ffmpeg -hide_banner -v error -y -i "$QA/素材 A.mp4" -map 0:v:0 -map 0:a:0 -c copy \
  -bsf:v 'setts=pts=DTS' "$QA/B帧时间戳异常.mp4"
ffmpeg -hide_banner -v error -y -i "$QA/B帧时间戳异常.mp4" -map 0:v:0 -map 0:a:0 -c copy \
  -bsf:a "setts=pts='PTS-gte(N,100)*448':dts='DTS-gte(N,100)*448'" "$QA/AAC 中途短包.mp4"
ffmpeg -hide_banner -v error -y -i "$QA/B帧时间戳异常.mp4" -map 0:v:0 -map 0:a:0 -c copy \
  -bsf:a "setts=pts='PTS+gte(N,100)*768':dts='DTS+gte(N,100)*768'" "$QA/AAC 中途延长包.mp4"
ffmpeg -hide_banner -v error -y -i "$QA/B帧时间戳异常.mp4" -map 0:v:0 -map 0:a:0 -c:v copy -c:a pcm_alaw "$QA/PCM 音轨异常.mov"
ffmpeg -hide_banner -v error -y -f lavfi -i 'testsrc2=s=320x180:r=2997/50:d=4' \
  -f lavfi -i 'sine=f=440:r=48000:d=4' -c:v libx264 -bf 3 -g 60 -pix_fmt yuv420p \
  -video_track_timescale 11988 -c:a aac -ac 2 "$QA/head-edit-reference.mp4"
ffmpeg -hide_banner -v error -y -i "$QA/head-edit-reference.mp4" -map 0:v:0 -map 0:a:0 -c copy \
  -bsf:v "setts=pts='DTS-if(eq(N,0),52,0)':dts='DTS-if(eq(N,0),52,0)'" \
  -bsf:a 'setts=pts=PTS-1600:dts=DTS-1600' -video_track_timescale 11988 "$QA/head-edit-flat.mp4"
ffmpeg -hide_banner -v error -y -i "$QA/素材 A.mp4" -map 0:v:0 -map 0:a:0 \
  -c:v copy -bsf:v 'setts=pts=DTS' -c:a aac_at -profile:a 4 -ar 44100 -ac 2 -b:a 48k "$QA/HE-AAC 时间戳异常.mp4"
ffmpeg -hide_banner -v error -y -f lavfi -i 'testsrc2=s=160x90:r=30:d=1' \
  -c:v libx265 -preset ultrafast -x265-params 'log-level=error:pools=2' -tag:v hvc1 "$QA/HEVC 检测范围外.mp4"
ffmpeg -hide_banner -v error -y -i "$QA/素材 A.mp4" -f lavfi -i 'sine=f=660:r=48000:d=4' \
  -map 0:v:0 -map 0:v:0 -map 0:a:0 -map 1:a:0 -c:v copy -c:a aac \
  -metadata:s:a:0 language=eng -metadata:s:a:1 language=jpn "$QA/多轨道.mp4"
ffmpeg -hide_banner -v error -y -display_rotation -90 -i "$QA/素材 A.mp4" -c copy "$QA/phone-rotation.mp4"
ffmpeg -hide_banner -v error -y -f lavfi -i 'testsrc2=s=320x180:r=30:d=8' \
  -f lavfi -i 'sine=f=880:r=48000:d=8' -c:v libx264 -profile:v baseline -bf 0 -g 30 -keyint_min 30 -sc_threshold 0 \
  -pix_fmt yuv420p -c:a aac -ac 2 "$QA/smart-cut-baseline.mp4"
ffmpeg -hide_banner -v error -y -i "$QA/素材 A.mp4" -map 0 -c copy \
  -bsf:v "setts=pts='DTS+gte(N,30)*128':dts='DTS+gte(N,30)*128'" "$QA/Unsupported clock.mp4"
# Remove only the previous report, never user media.
rm -f "$QA/report.json"
# Recovery fixtures are isolated from the real user's preferences and projects.
if [[ -d "$QA/project-state" ]]; then
  find "$QA/project-state" -maxdepth 1 -type f -name 'session-*.json' -delete
fi
export OPENJOINCUT_QA_DIR="$QA"
export OPENJOINCUT_MPV_DEBUG=1
export OPENJOINCUT_MPV_LOG="$QA/mpv.log"
if [[ "${OJC_DISTRIBUTION_QA:-0}" == 1 ]]; then
  if [[ "${OJC_SKIP_BUILD:-0}" != 1 ]]; then OB_QA=1 "$ROOT/script/build_and_run.sh" --build-only; fi
  APP="$ROOT/dist/$(python3 "$ROOT/script/release_meta.py" --field product).app"
  python3 "$ROOT/script/bundle_macos.py" "$APP" --overrides "$ROOT/release/overrides"
  bash "$ROOT/script/sign_macos.sh" "$APP"
  export OPENJOINCUT_CONFIG_DIR="$QA/config"
  # Validate native preview and exports with all Homebrew reads blocked.
  cat > "$QA/standalone.sb" <<'SANDBOX'
(version 1)
(allow default)
(deny file-read* process-exec (subpath "/opt/homebrew") (subpath "/usr/local"))
SANDBOX
  PATH=/usr/bin:/bin:/usr/sbin:/sbin /usr/bin/sandbox-exec -f "$QA/standalone.sb" \
    "$APP/Contents/MacOS/openjoincut-app" > "$QA/standalone.log" 2>&1 &
  QA_PID=$!
  trap 'kill "$QA_PID" 2>/dev/null || true; wait "$QA_PID" 2>/dev/null || true' EXIT
else
  OB_QA=1 "$ROOT/script/build_and_run.sh" --verify
fi
python3 - "$QA/report.json" <<'PY'
import json,sys,time
from pathlib import Path
p=Path(sys.argv[1]);deadline=time.monotonic()+420
while time.monotonic()<deadline:
    try:
        data=json.loads(p.read_text())
        if data.get('complete'):
            print(json.dumps(data,ensure_ascii=False,indent=2))
            raise SystemExit(any(r['status']!='PASS' for r in data['results']))
    except (FileNotFoundError,json.JSONDecodeError): pass
    time.sleep(1)
raise SystemExit('Mac smoke suite timed out; inspect report.json and runtime logs')
PY
if [[ "${OJC_DISTRIBUTION_QA:-0}" == 1 ]]; then
  export PATH="$APP/Contents/Resources/bin:$PATH"
fi
python3 "$ROOT/script/verify_outputs.py" "$QA"
