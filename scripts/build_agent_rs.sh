#!/bin/bash
# Builds the Rust agent (agent-rs, package usbridge-agent).
#
#   scripts/build_agent_rs.sh [debug|release] [--web] [--run [args...]]
#
# --web  first builds the browser client (client/scripts/build_web.sh) and
#        puts it into the agent through USBRIDGE_WEB_CLIENT; without it the
#        agent serves no web client. USBRIDGE_WEB_CLIENT set beforehand is
#        used as is.
#
# The binary lands in client-rs/target/<profile>/usbridge-agent (agent-rs
# shares the client-rs workspace).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

KIND=release
case "${1:-}" in debug|release) KIND="$1"; shift ;; esac
PROFILE="$KIND"; [ "$KIND" = debug ] && PROFILE=dev

if [ "${1:-}" = --web ]; then
    shift
    "$ROOT/client/scripts/build_web.sh"
    export USBRIDGE_WEB_CLIENT="$ROOT/client/web"
fi

EXE=""; case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) EXE=".exe" ;; esac
BIN="$ROOT/client-rs/target/$KIND/usbridge-agent$EXE"

(cd "$ROOT/client-rs" && cargo build -p usbridge-agent --profile "$PROFILE")
echo "=> $BIN"

if [ "${1:-}" = --run ]; then
    shift
    exec "$BIN" "$@"
fi
