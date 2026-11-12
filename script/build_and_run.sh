#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/script/env.sh"
MODE="${1:-run}"
case "$MODE" in run|--build-only|--verify|--debug|--logs|--telemetry) ;; *) echo "Unknown mode: $MODE" >&2; exit 2 ;; esac
PRODUCT="$(python3 "$ROOT/script/release_meta.py" --field product)"
FINAL_APP="$ROOT/dist/$PRODUCT.app"
PROFILE="${OB_PROFILE:-debug}"
ARGS=(build --manifest-path "$ROOT/openjoincut/Cargo.toml" -p openjoincut-app --features custom-protocol)
if [[ "$PROFILE" == release ]]; then ARGS+=(--release); fi
if [[ "${OB_QA:-0}" == 1 ]]; then ARGS+=(--features qa); fi
if pgrep -f "$FINAL_APP/Contents/MacOS/openjoincut-app" >/dev/null; then
  echo 'Close OpenJoinCut normally before building, preserving any unsaved project.' >&2
  exit 1
else
  PROCESS_CHECK_STATUS=$?
  if [[ "$PROCESS_CHECK_STATUS" != 1 ]]; then
    echo 'Cannot verify whether the target App is running; refusing to replace its bundle.' >&2
    exit 1
  fi
fi
cargo "${ARGS[@]}"
cargo build --manifest-path "$ROOT/openjoincut/Cargo.toml" -p openjoincut-engine --bin openjoincut-cli $([[ "$PROFILE" == release ]] && echo --release)
mkdir -p "$ROOT/dist"
BUILD_DIR="$(mktemp -d "$ROOT/dist/.app-build.XXXXXX")"
trap 'rm -rf "$BUILD_DIR"' EXIT
APP="$BUILD_DIR/$PRODUCT.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/openjoincut/target/$PROFILE/openjoincut-app" "$APP/Contents/MacOS/openjoincut-app"
cp "$ROOT/openjoincut/target/$PROFILE/openjoincut-cli" "$APP/Contents/MacOS/openjoincut-cli"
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
python3 "$ROOT/script/release_meta.py" --write-info "$APP" --minimum-macos "$MACOSX_DEPLOYMENT_TARGET"
codesign --force --sign - "$APP"
if [[ -e "$FINAL_APP" ]]; then mv "$FINAL_APP" "$BUILD_DIR/Previous.app"; fi
if ! mv "$APP" "$FINAL_APP"; then
  if [[ -d "$BUILD_DIR/Previous.app" ]]; then mv "$BUILD_DIR/Previous.app" "$FINAL_APP"; fi
  exit 1
fi
APP="$FINAL_APP"
if [[ "$MODE" == --build-only ]]; then echo "$APP"; exit 0; fi
if [[ "$MODE" == --debug ]]; then exec lldb -- "$APP/Contents/MacOS/openjoincut-app"; fi
mkdir -p "$ROOT/artifacts/runtime"
OPEN_ARGS=(-n)
for name in OPENJOINCUT_AGENT_ONLY_QA OPENJOINCUT_CONFIG_DIR OPENJOINCUT_QA_DIR OPENJOINCUT_MPV_DEBUG OPENJOINCUT_MPV_LOG OPENJOINCUT_MPV_DLL FFMPEG; do
  if [[ -n "${!name:-}" ]]; then OPEN_ARGS+=(--env "$name=${!name}"); fi
done
/usr/bin/open "${OPEN_ARGS[@]}" "$APP"
case "$MODE" in
  --verify) for _ in {1..30}; do if pgrep -f "$FINAL_APP/Contents/MacOS/openjoincut-app" >/dev/null; then echo "Running: $APP"; exit 0; fi; sleep 0.2; done; exit 1 ;;
  --logs) /usr/bin/log stream --info --style compact --predicate 'process == "openjoincut-app"' ;;
  --telemetry) /usr/bin/log stream --info --style compact --predicate 'subsystem == "com.openjoincut.desktop"' ;;
  run) echo "Opened: $APP" ;;
esac
