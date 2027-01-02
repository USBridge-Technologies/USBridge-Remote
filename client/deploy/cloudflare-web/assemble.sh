#!/bin/bash
# Puts the files of the site into ./public: the page that client-rs/web/build.sh
# has built, and the light client.
#
#   assemble.sh <folder of the page>
set -euo pipefail
page=$(cd "$1" && pwd)
cd "$(dirname "$0")"
rm -rf public
mkdir public
cp "$page"/{index.html,join.html,icon.svg,usbridge-client.js,usbridge-client_bg.wasm} public/
cp ../../web/{lite.html,favicon.ico} public/
# Cloudflare takes no larger files, and packs them itself.
large=$(find public -type f -size +25M)
if [ -n "$large" ]; then
    echo "Over Cloudflare's 25 MiB for a file: $large" >&2
    exit 1
fi
