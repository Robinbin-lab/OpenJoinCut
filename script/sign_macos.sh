#!/usr/bin/env bash
set -euo pipefail
APP="${1:?app bundle required}"
for folder in "$APP/Contents/Frameworks" "$APP/Contents/Resources/bin" "$APP/Contents/MacOS"; do
  while IFS= read -r -d '' binary; do
    /usr/bin/codesign --force --sign - --timestamp=none "$binary"
  done < <(find "$folder" -type f -maxdepth 1 -print0)
done
/usr/bin/codesign --force --sign - --timestamp=none "$APP"
/usr/bin/codesign --verify --deep --strict --verbose=2 "$APP"
