#!/bin/bash
# Build the static FFmpeg the Windows client links: libavcodec + libavutil +
# libswscale as .a files, holding only what moonlight_cgo_windows.go uses --
# the h264/hevc/av1 decoders (plus libdav1d, which avcodec_find_decoder picks
# for AV1 ahead of the native one, exactly as with MSYS2's FFmpeg), their
# D3D11VA and Vulkan hwaccels, and swscale.
#
# MSYS2's mingw-w64-*-ffmpeg is built with every codec library there is, so
# linking it dragged ~100 DLLs into dist/windows (x264, x265, aom, rsvg,
# cairo, gnutls, ...) for a client that only decodes, each of which would
# need its own Authenticode signature. This build has no external
# dependency but dav1d, which build_windows.sh links statically too.
#
# Vulkan is header-only here: FFmpeg loads vulkan-1.dll with LoadLibrary.
#
# Usage: ./scripts/build_ffmpeg_windows.sh <prefix>   (MSYS2 UCRT64 or CLANGARM64)
set -euo pipefail

PREFIX="${1:?usage: build_ffmpeg_windows.sh <prefix>}"
FFMPEG_VERSION="9.1"
FFMPEG_SHA256="1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433"
# The stamp covers this script too, so changing the configure line rebuilds.
STAMP="$PREFIX/.ffmpeg-$FFMPEG_VERSION-$(sha256sum "${BASH_SOURCE[0]}" | cut -c1-12)"
[ -f "$STAMP" ] && [ -f "$PREFIX/lib/libavcodec.a" ] && exit 0

case "${MSYSTEM:-}" in
    CLANGARM64) ARCH=aarch64; CC=clang; PKGS=(mingw-w64-clang-aarch64-{dav1d,vulkan-headers,pkgconf}) ;;
    UCRT64)     ARCH=x86_64;  CC=gcc;   PKGS=(mingw-w64-ucrt-x86_64-{dav1d,vulkan-headers,pkgconf,nasm}) ;;
    *) echo "build_ffmpeg_windows.sh: run from MSYS2 UCRT64 or CLANGARM64 (MSYSTEM=${MSYSTEM:-})" >&2; exit 1 ;;
esac
pacman -S --needed --noconfirm --noprogressbar make diffutils "${PKGS[@]}" >/dev/null

WORK="${FFMPEG_WORK_DIR:-$(dirname "$PREFIX")/ffmpeg-src}"
mkdir -p "$WORK"
cd "$WORK"
TARBALL="ffmpeg-$FFMPEG_VERSION.tar.xz"
if ! echo "$FFMPEG_SHA256  $TARBALL" | sha256sum -c --status 2>/dev/null; then
    curl -fsSL -o "$TARBALL" "https://ffmpeg.org/releases/$TARBALL"
    echo "$FFMPEG_SHA256  $TARBALL" | sha256sum -c --status || { echo "FFmpeg tarball checksum mismatch" >&2; exit 1; }
fi
rm -rf "ffmpeg-$FFMPEG_VERSION" && tar xf "$TARBALL"
cd "ffmpeg-$FFMPEG_VERSION"

# A Windows-style prefix: it ends up in the .pc files, and gcc/clang (native
# Windows programs) skip a POSIX -L/d/a/... path they get from there.
rm -rf "$PREFIX"
PREFIX_W="$(cygpath -m "$PREFIX")"
./configure \
    --prefix="$PREFIX_W" --arch="$ARCH" --target-os=mingw32 --cc="$CC" \
    --enable-static --disable-shared --pkg-config-flags=--static \
    --disable-autodetect --disable-everything --disable-programs --disable-doc --disable-debug \
    --disable-avdevice --disable-avformat --disable-avfilter --disable-swresample --disable-network \
    --enable-swscale --enable-w32threads --enable-d3d11va --enable-vulkan --enable-libdav1d \
    --enable-decoder=h264,hevc,av1,libdav1d \
    --enable-parser=h264,hevc,av1 \
    --enable-hwaccel=h264_d3d11va,h264_d3d11va2,hevc_d3d11va,hevc_d3d11va2,av1_d3d11va,av1_d3d11va2,h264_vulkan,hevc_vulkan,av1_vulkan
make -j"$(nproc)"
make install
touch "$STAMP"
echo "    -> $PREFIX (static FFmpeg $FFMPEG_VERSION: h264/hevc/av1 + dav1d, D3D11VA/Vulkan)"
