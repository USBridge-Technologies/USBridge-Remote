#!/bin/bash
# Build Mesa's OpenGL-on-D3D12 (opengl32.dll + libgallium_wgl.dll) for the
# Windows ARM64 client, with the d3d12 Gallium driver only.
#
# MSYS2's mingw-w64-clang-aarch64-mesa works too, but it also carries
# llvmpipe and lavapipe, which pull in libLLVM (~150 MB) for a software
# fallback the client never wants on a GPU that has D3D12. This build has no
# LLVM: ~20 MB. build_windows.sh falls back to the MSYS2 package when this
# script fails.
#
# Usage: ./scripts/build_mesa_windows_arm64.sh <output_dir>   (MSYS2 CLANGARM64)
set -euo pipefail

OUT_DIR="${1:?usage: build_mesa_windows_arm64.sh <output_dir>}"
MESA_VERSION="26.3.1"
[ -f "$OUT_DIR/opengl32.dll" ] && [ -f "$OUT_DIR/libgallium_wgl.dll" ] && [ -f "$OUT_DIR/.mesa-$MESA_VERSION" ] && exit 0

pacman -S --needed --noconfirm --noprogressbar \
    mingw-w64-clang-aarch64-{meson,directx-headers,python-mako,python-packaging,python-yaml,zlib,spirv-tools} flex bison >/dev/null

WORK="${MESA_WORK_DIR:-$(dirname "$OUT_DIR")/mesa-src}"
mkdir -p "$WORK" "$OUT_DIR"
cd "$WORK"
[ -f "mesa-$MESA_VERSION.tar.xz" ] || curl -fsSLO "https://archive.mesa3d.org/mesa-$MESA_VERSION.tar.xz"
[ -d "mesa-$MESA_VERSION" ] || tar xf "mesa-$MESA_VERSION.tar.xz"
cd "mesa-$MESA_VERSION"
rm -rf build
meson setup build --buildtype=release -Db_ndebug=true -Dstrip=true \
    -Dgallium-drivers=d3d12 -Dvulkan-drivers= -Dllvm=disabled -Dshared-llvm=disabled \
    -Dgles1=disabled -Dgles2=enabled -Degl=disabled -Dglx=disabled -Dplatforms=windows \
    -Dmicrosoft-clc=disabled -Dspirv-to-dxil=false -Dgallium-va=disabled \
    -Dgallium-mediafoundation=disabled -Dvideo-codecs= -Dzstd=disabled \
    -Dbuild-tests=false -Dshader-cache=disabled
ninja -C build
cp build/src/gallium/targets/libgl-gdi/opengl32.dll build/src/gallium/targets/wgl/libgallium_wgl.dll "$OUT_DIR/"
touch "$OUT_DIR/.mesa-$MESA_VERSION"
echo "    -> $OUT_DIR (Mesa $MESA_VERSION, d3d12 only)"
