#!/bin/bash
# Builds OpenSSL and Opus for iOS, for phones and for the simulator, where
# crates/stream/build.rs looks for them:
#   client/moonlight-common-c/build/ios       (iphoneos, as the Go client's)
#   client/moonlight-common-c/build/ios-sim   (iphonesimulator)
#
#   client-rs/ios/build_deps.sh [device|simulator|both]
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$ROOT/client/moonlight-common-c"
OPENSSL_VERSION=3.5.9
OPUS_VERSION=1.5.2
MIN_IOS=16.0
NCPU="$(sysctl -n hw.ncpu)"
WHICH="${1:-both}"

fetch() {
    local url="$1" tarball="$WORK/$(basename "$1")"
    [ -f "$tarball" ] || curl -fsSL "$url" -o "$tarball"
    tar xzf "$tarball" -C "$WORK"
}

build() {
    local sdk="$1" out="$2" openssl_target="$3" cmake_sysroot="$4"
    mkdir -p "$out"
    if [ ! -f "$out/openssl/lib/libssl.a" ]; then
        local src="$WORK/openssl-$OPENSSL_VERSION-$sdk"
        rm -rf "$src"; fetch "https://github.com/openssl/openssl/releases/download/openssl-$OPENSSL_VERSION/openssl-$OPENSSL_VERSION.tar.gz"
        mv "$WORK/openssl-$OPENSSL_VERSION" "$src"
        # Without the oldest system the compiler takes the newest, and uses
        # instructions that older devices do not have. `make` needs it too.
        (cd "$src" && export IPHONEOS_DEPLOYMENT_TARGET=$MIN_IOS && ./Configure "$openssl_target" --prefix="$out/openssl" --openssldir="$out/openssl" no-shared no-tests no-apps -fPIC >/dev/null \
            && make -j"$NCPU" >/dev/null && make install_dev >/dev/null)
        rm -rf "$src"
        echo "OpenSSL for $sdk: $out/openssl"
    fi
    if [ ! -f "$out/opus/lib/libopus.a" ]; then
        local src="$WORK/opus-$OPUS_VERSION" build="$WORK/opus-build-$sdk"
        [ -d "$src" ] || fetch "https://downloads.xiph.org/releases/opus/opus-$OPUS_VERSION.tar.gz"
        rm -rf "$build"
        cmake "$src" -B "$build" -DCMAKE_SYSTEM_NAME=iOS -DCMAKE_OSX_SYSROOT="$cmake_sysroot" -DCMAKE_OSX_ARCHITECTURES=arm64 \
            -DCMAKE_OSX_DEPLOYMENT_TARGET=$MIN_IOS -DBUILD_SHARED_LIBS=OFF -DCMAKE_BUILD_TYPE=Release \
            -DOPUS_BUILD_TESTING=OFF -DOPUS_BUILD_PROGRAMS=OFF -DCMAKE_INSTALL_PREFIX="$out/opus" >/dev/null
        cmake --build "$build" -j"$NCPU" >/dev/null && cmake --install "$build" >/dev/null
        rm -rf "$build"
        echo "Opus for $sdk: $out/opus"
    fi
}

case "$WHICH" in device|both) build iphoneos "$WORK/build/ios" ios64-xcrun iphoneos ;; esac
case "$WHICH" in simulator|both) build iphonesimulator "$WORK/build/ios-sim" iossimulator-arm64-xcrun iphonesimulator ;; esac
