#!/bin/bash
# Builds the client as a page, into client-rs/target/page: any static file
# server can serve that folder.
#
#   web/build.sh                  the smallest and quickest page
#   web/build.sh --fast           quick to build again, for trying things out
#   web/build.sh --serve [port]   builds, then serves it on http://localhost:8765
#
# Needs a Rust toolchain with the target wasm32-unknown-unknown, wasm-bindgen of
# the version in Cargo.lock, and wasm-opt (binaryen); brotli and gzip if there.
set -euo pipefail
cd "$(dirname "$0")/.."

profile=web
serve=
while [ $# -gt 0 ]; do
    case "$1" in
        --fast) profile=fast ;;
        --serve) serve=8765; case "${2:-}" in [0-9]*) serve=$2; shift ;; esac ;;
        *) echo "unknown: $1" >&2; exit 2 ;;
    esac
    shift
done

target=wasm32-unknown-unknown
# A Rust from Homebrew or a distribution has no such target; one of rustup may.
if [ ! -d "$(rustc --print sysroot)/lib/rustlib/$target" ]; then
    for toolchain in "${RUSTUP_HOME:-$HOME/.rustup}"/toolchains/*; do
        if [ -d "$toolchain/lib/rustlib/$target" ]; then
            export PATH="$toolchain/bin:$PATH" RUSTC="$toolchain/bin/rustc"
        fi
    done
fi

wanted=$(sed -n '/^name = "wasm-bindgen"$/{n;s/version = "\(.*\)"/\1/p;}' Cargo.lock)
if [ "$(wasm-bindgen --version | cut -d' ' -f2)" != "$wanted" ]; then
    echo "wasm-bindgen $wanted is needed: cargo install wasm-bindgen-cli --version $wanted" >&2
    exit 1
fi

cargo build --locked --profile "$profile" --target "$target" -p usbridge-client --bin usbridge-client
out=target/page
rm -rf "$out"
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" "target/$target/$profile/usbridge-client.wasm"
page="$out/usbridge-client_bg.wasm"
if [ "$profile" = web ]; then
    wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue "$page" -o "$page.small"
    mv "$page.small" "$page"
fi
cp web/index.html web/icon.svg "$out/"
# Each build's files have names of their own for the browser, which else may put
# the program of this one and the script of the last one together.
version=$(cat "$page" "$out/usbridge-client.js" | cksum | cut -d' ' -f1)
sed -i.old "s/usbridge-client_bg\.wasm/&?v=$version/" "$out/usbridge-client.js"
sed -i.old -e "s/usbridge-client_bg\.wasm/&?v=$version/" -e "s/usbridge-client\.js/&?v=$version/" "$out/index.html"
rm "$out"/*.old
if [ "$profile" = web ]; then
    gzip -k -9 "$page" "$out/usbridge-client.js"
    if command -v brotli >/dev/null 2>&1; then brotli -k -q 11 "$page" "$out/usbridge-client.js"; fi
fi
ls -lh "$out"

if [ -n "$serve" ]; then
    echo "http://localhost:$serve"
    # Never from the cache, or it would be the page of the last build.
    exec python3 - "$out" "$serve" <<'PY'
import http.server, sys

class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *args):
        super().__init__(*args, directory=sys.argv[1])

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[2])), Handler).serve_forever()
PY
fi
