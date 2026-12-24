#!/bin/bash
# Builds the Rust desktop client (client-rs, package usbridge-client).
#
#   scripts/build_client_rs.sh [debug|release] [--run [args...]]
#
# The binary lands in client-rs/target/<profile>/usbridge-client.
# Android has its own script: client-rs/android/build.sh.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

KIND=release
case "${1:-}" in debug|release) KIND="$1"; shift ;; esac
PROFILE="$KIND"; [ "$KIND" = debug ] && PROFILE=dev

EXE=""; case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) EXE=".exe" ;; esac
BIN="$ROOT/client-rs/target/$KIND/usbridge-client$EXE"

(cd "$ROOT/client-rs" && cargo build -p usbridge-client --profile "$PROFILE")
echo "=> $BIN"

if [ "${1:-}" = --run ]; then
    shift
    exec "$BIN" "$@"
fi
