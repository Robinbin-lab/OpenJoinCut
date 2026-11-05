#!/usr/bin/env bash
# Shared by builds and validation. Finder does not inherit the shell PATH.
OB_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ -x "$OB_ROOT/.tools/cargo/bin/cargo" ]]; then
  export CARGO_HOME="$OB_ROOT/.tools/cargo"
  export RUSTUP_HOME="$OB_ROOT/.tools/rustup"
fi
export PATH="$OB_ROOT/.tools/cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"
