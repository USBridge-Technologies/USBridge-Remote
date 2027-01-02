#!/bin/bash
# Builds the Rust desktop client (client-rs, package usbridge-client).
#
#   scripts/build_client_rs.sh [debug|release|fast|design] [--run [args...]]
#
#   release  to ship: smallest and quickest, slow to build
#   fast     to try things out: only what changed is built again
#   design   as fast, and reads the .slint files from the sources while it runs:
#            colours, sizes and layout change as soon as a file is saved. New
#            properties and callbacks need a build.
#
# Prints where the binary is. Linux needs, with their headers: FFmpeg, Opus,
# OpenSSL, PulseAudio, VA-API, Vulkan, EGL and GL, X11 and Xext, Wayland; and
# cmake for PyroWave.
# Android has its own script: client-rs/android/build.sh.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

KIND=release
case "${1:-}" in debug|release|fast|design) KIND="$1"; shift ;; esac
PROFILE="$KIND"; [ "$KIND" = debug ] && PROFILE=dev
TARGET="$ROOT/client-rs/target"; FOLDER="$KIND"; EXTRA=()
if [ "$KIND" = design ]; then
    # A folder of its own: the other kinds would build the window anew each time.
    PROFILE=fast; FOLDER=fast; TARGET="$TARGET/design"
    export SLINT_LIVE_PREVIEW=1
    EXTRA=(--features slint/live-preview)
fi

EXE=""; case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) EXE=".exe" ;; esac
BIN="$TARGET/$FOLDER/usbridge-client$EXE"

# The codec is a library of its own; built once.
[ "$(uname -s)" = Linux ] && "$ROOT/client/scripts/build_pyrowave.sh" >&2

(cd "$ROOT/client-rs" && cargo build -p usbridge-client --profile "$PROFILE" --target-dir "$TARGET" ${EXTRA[@]+"${EXTRA[@]}"})
command -v python3 >/dev/null && python3 "$ROOT/scripts/tidy_builds.py" >&2
echo "=> $BIN"

if [ "${1:-}" = --run ]; then
    shift
    exec "$BIN" "$@"
fi
