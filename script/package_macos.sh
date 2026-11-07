#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/dist/OpenJoinCut.app"
RELEASE="$ROOT/release"
NAME="$(python3 "$ROOT/script/release_meta.py" --stem)"
VERSION="$(python3 "$ROOT/script/release_meta.py" --field version)"
python3 "$ROOT/script/verify_macos_release.py" "$APP"
mkdir -p "$RELEASE"
STAGE="$(mktemp -d "$RELEASE/.dmg-stage.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
ditto --noextattr --norsrc "$APP" "$STAGE/OpenJoinCut.app"
if [[ ! -L "$STAGE/Applications" ]]; then ln -s /Applications "$STAGE/Applications"; fi
cp "$ROOT/distribution/INSTALL.md" "$STAGE/安装说明.md"
COPYFILE_DISABLE=1 ditto --noextattr --norsrc -c -k --keepParent "$APP" "$RELEASE/$NAME.zip"
python3 "$ROOT/script/verify_macos_release.py" "$STAGE/OpenJoinCut.app"
hdiutil create -volname "OpenJoinCut $VERSION" -srcfolder "$STAGE" -ov -format UDZO "$RELEASE/$NAME.dmg"
python3 "$ROOT/script/verify_macos_release.py" "$APP" --zip "$RELEASE/$NAME.zip" --dmg "$RELEASE/$NAME.dmg" \
  --report "$RELEASE/$NAME-verification.json"
echo "$RELEASE/$NAME.dmg"
