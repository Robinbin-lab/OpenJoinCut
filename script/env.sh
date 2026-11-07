#!/usr/bin/env bash
# Shared by builds and validation. Finder does not inherit the shell PATH.
if [[ -n "${BASH_VERSION:-}" ]]; then
  _ojc_env_file="${BASH_SOURCE[0]}"
elif [[ -n "${ZSH_VERSION:-}" ]]; then
  _ojc_env_file="${(%):-%x}"
else
  echo 'Source this file from Bash or Zsh.' >&2
  return 1
fi
OB_ROOT="$(cd "$(dirname "$_ojc_env_file")/.." && pwd)"
if [[ -x "$OB_ROOT/.tools/cargo/bin/cargo" ]]; then
  export CARGO_HOME="$OB_ROOT/.tools/cargo"
  export RUSTUP_HOME="$OB_ROOT/.tools/rustup"
fi
export PATH="$OB_ROOT/.tools/cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"
