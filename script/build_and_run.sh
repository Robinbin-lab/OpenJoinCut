#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/script/env.sh"
MODE="${1:-run}"
case "$MODE" in run|--build-only|--verify|--debug|--logs|--telemetry) ;; *) echo "Unknown mode: $MODE" >&2; exit 2 ;; esac
APP="$ROOT/dist/OpenJoinCut.app"
PROFILE="${OB_PROFILE:-debug}"
ARGS=(build --manifest-path "$ROOT/openjoincut/Cargo.toml" -p openjoincut-app)
if [[ "$PROFILE" == release ]]; then ARGS+=(--release --features custom-protocol); fi
if [[ "${OB_QA:-0}" == 1 ]]; then ARGS+=(--features qa); fi
if pgrep -x openjoincut-app >/dev/null; then
  pkill -TERM -x openjoincut-app || true
  for _ in {1..50}; do pgrep -x openjoincut-app >/dev/null || break; sleep 0.1; done
  if pgrep -x openjoincut-app >/dev/null; then echo 'Existing app did not stop; refusing to replace a running bundle.' >&2; exit 1; fi
fi
cargo "${ARGS[@]}"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/openjoincut/target/$PROFILE/openjoincut-app" "$APP/Contents/MacOS/openjoincut-app"
ICON="$ROOT/openjoincut/app/src-tauri/icons/icon.png"
ICNS="$ROOT/artifacts/OpenJoinCut.icns"
if [[ ! -f "$ICNS" || "$ICON" -nt "$ICNS" ]]; then
  ICONSET="$ROOT/artifacts/OpenJoinCut.iconset"
  mkdir -p "$ICONSET"
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$ICON" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$ICON" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$ICONSET" -o "$ICNS"
fi
cp "$ICNS" "$APP/Contents/Resources/OpenJoinCut.icns"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>OpenJoinCut</string>
<key>CFBundleDisplayName</key><string>OpenJoinCut</string>
<key>CFBundleExecutable</key><string>openjoincut-app</string>
<key>CFBundleIconFile</key><string>OpenJoinCut.icns</string>
<key>CFBundleIdentifier</key><string>com.openjoincut.desktop</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.2.0</string>
<key>CFBundleVersion</key><string>4</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
codesign --force --sign - "$APP"
if [[ "$MODE" == --build-only ]]; then echo "$APP"; exit 0; fi
if [[ "$MODE" == --debug ]]; then exec lldb -- "$APP/Contents/MacOS/openjoincut-app"; fi
mkdir -p "$ROOT/artifacts/runtime"
OPEN_ARGS=(-n)
for name in OPENJOINCUT_QA_DIR OPENJOINCUT_MPV_DEBUG OPENJOINCUT_MPV_LOG OPENJOINCUT_MPV_DLL FFMPEG; do
  if [[ -n "${!name:-}" ]]; then OPEN_ARGS+=(--env "$name=${!name}"); fi
done
/usr/bin/open "${OPEN_ARGS[@]}" "$APP"
case "$MODE" in
  --verify) for _ in {1..30}; do if pgrep -x openjoincut-app >/dev/null; then echo "Running: $APP"; exit 0; fi; sleep 0.2; done; exit 1 ;;
  --logs) /usr/bin/log stream --info --style compact --predicate 'process == "openjoincut-app"' ;;
  --telemetry) /usr/bin/log stream --info --style compact --predicate 'subsystem == "com.openjoincut.desktop"' ;;
  run) echo "Opened: $APP" ;;
esac
