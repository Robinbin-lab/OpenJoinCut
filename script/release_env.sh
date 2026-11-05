#!/usr/bin/env bash
source "$(dirname "${BASH_SOURCE[0]}")/env.sh"
export MACOSX_DEPLOYMENT_TARGET=27.0
export OB_PROFILE=release
# Use encoded flags so paths containing spaces remain a single compiler argument.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$OB_ROOT=/source/openjoincut"$'\x1f'"--remap-path-prefix=$HOME=/source/user"
export CFLAGS="-ffile-prefix-map='$OB_ROOT'=/source/openjoincut -ffile-prefix-map='$HOME'=/source/user"
export CXXFLAGS="$CFLAGS"
export CC_SHELL_ESCAPED_FLAGS=1
