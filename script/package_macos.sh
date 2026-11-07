#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/dist/OpenJoinCut.app"
RELEASE="$ROOT/release"
NAME=OpenJoinCut-0.2.0-beta.4-macos-arm64
python3 "$ROOT/script/bundle_macos.py" "$APP" --verify-only
codesign --verify --deep --strict --verbose=2 "$APP"
STAGE="$RELEASE/dmg-stage"
mkdir -p "$STAGE"
ditto --noextattr --norsrc "$APP" "$STAGE/OpenJoinCut.app"
if [[ ! -L "$STAGE/Applications" ]]; then ln -s /Applications "$STAGE/Applications"; fi
cp "$ROOT/distribution/INSTALL.md" "$STAGE/安装说明.md"
COPYFILE_DISABLE=1 ditto --noextattr --norsrc -c -k --keepParent "$APP" "$RELEASE/$NAME.zip"
hdiutil create -volname "OpenJoinCut 0.2 Beta" -srcfolder "$STAGE" -ov -format UDZO "$RELEASE/$NAME.dmg"
hdiutil verify "$RELEASE/$NAME.dmg"
echo "$RELEASE/$NAME.dmg"
