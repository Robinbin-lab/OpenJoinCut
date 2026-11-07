#!/usr/bin/env bash
if [[ -n "${BASH_VERSION:-}" ]]; then
  _ojc_release_file="${BASH_SOURCE[0]}"
elif [[ -n "${ZSH_VERSION:-}" ]]; then
  _ojc_release_file="${(%):-%x}"
else
  echo 'Source this file from Bash or Zsh.' >&2
  return 1
fi
source "$(dirname "$_ojc_release_file")/env.sh"
export MACOSX_DEPLOYMENT_TARGET="$(python3 "$OB_ROOT/script/release_meta.py" --field minimum_macos)"
export OB_PROFILE=release
# Use encoded flags so paths containing spaces remain a single compiler argument.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$OB_ROOT=/source/openjoincut"$'\x1f'"--remap-path-prefix=$HOME=/source/user"
export CFLAGS="-ffile-prefix-map='$OB_ROOT'=/source/openjoincut -ffile-prefix-map='$HOME'=/source/user"
export CXXFLAGS="$CFLAGS"
export CC_SHELL_ESCAPED_FLAGS=1
