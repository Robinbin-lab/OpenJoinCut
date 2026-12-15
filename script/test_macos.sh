#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
source "$ROOT/script/env.sh"
mkdir -p "$ROOT/artifacts/macos-tests"
export OPENJOINCUT_TEST_DIR="${OPENJOINCUT_TEST_DIR:-$ROOT/artifacts/macos-tests/media}"
mkdir -p "$OPENJOINCUT_TEST_DIR"
for tool in cargo ffmpeg ffprobe node rg; do command -v "$tool" >/dev/null; done
ffmpeg -hide_banner -v error -f lavfi -i 'testsrc2=s=128x72:r=30:d=0.1' -c:v libx264 -f null -
node --test "$ROOT/openjoincut/tools/task-presentation.test.mjs"
cargo test --manifest-path "$ROOT/openjoincut/Cargo.toml" --workspace --locked --no-fail-fast -- --nocapture \
  2>&1 | tee "$ROOT/artifacts/macos-tests/rust-tests.log"
if rg -n '跳过：|跳过:|SKIP' "$ROOT/artifacts/macos-tests/rust-tests.log"; then
  echo 'Integration tests skipped; validation is incomplete.' >&2
  exit 1
fi
if [[ -f "$ROOT/docs/handoff-sha256.json" && -d "$ROOT/openbandicut-handoff-2026.11.04" ]]; then python3 "$ROOT/script/verify_handoff.py"; fi
