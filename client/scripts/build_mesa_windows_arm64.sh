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
# Linked -static: zlib, SPIRV-Tools, regex and libc++/libunwind/winpthread
# go inside libgallium_wgl.dll instead of riding along as ~10 more DLLs,
# each of which would need its own Authenticode signature.
#
# Usage: ./scripts/build_mesa_windows_arm64.sh <output_dir>   (MSYS2 CLANGARM64)
set -euo pipefail

OUT_DIR="${1:?usage: build_mesa_windows_arm64.sh <output_dir>}"
MESA_VERSION="26.3.1"
STAMP=".mesa-$MESA_VERSION-static"
[ -f "$OUT_DIR/opengl32.dll" ] && [ -f "$OUT_DIR/libgallium_wgl.dll" ] && [ -f "$OUT_DIR/$STAMP" ] && exit 0

pacman -S --needed --noconfirm --noprogressbar \
    mingw-w64-clang-aarch64-{meson,directx-headers,python-mako,python-packaging,python-yaml,zlib,spirv-tools,libsystre,libtre,gettext-runtime,libiconv} flex bison >/dev/null

WORK="${MESA_WORK_DIR:-$(dirname "$OUT_DIR")/mesa-src}"
mkdir -p "$WORK" "$OUT_DIR"
cd "$WORK"
[ -f "mesa-$MESA_VERSION.tar.xz" ] || curl -fsSLO "https://archive.mesa3d.org/mesa-$MESA_VERSION.tar.xz"
[ -d "mesa-$MESA_VERSION" ] || tar xf "mesa-$MESA_VERSION.tar.xz"

# Mesa links regex as a bare -lregex, but MSYS2's static libsystre needs tre,
# intl and iconv after it. One merged libregex.a, found ahead of
# /clangarm64/lib, carries all four.
# Windows-style paths throughout: llvm-ar is a native program, and MSYS2 does
# not convert the POSIX paths in a script it reads from stdin.
STATIC_LIBS="$WORK/static-libs"
rm -rf "$STATIC_LIBS" && mkdir -p "$STATIC_LIBS"
STATIC_LIBS_W="$(cygpath -m "$STATIC_LIBS")"
{
    echo "CREATE $STATIC_LIBS_W/libregex.a"
    for l in systre tre intl iconv charset; do echo "ADDLIB $(cygpath -m "/clangarm64/lib/lib$l.a")"; done
    echo "SAVE"
    echo "END"
} | llvm-ar -M

cd "mesa-$MESA_VERSION"
rm -rf build
meson setup build --buildtype=release -Db_ndebug=true -Dstrip=true \
    -Dgallium-drivers=d3d12 -Dvulkan-drivers= -Dllvm=disabled -Dshared-llvm=disabled \
    -Dgles1=disabled -Dgles2=enabled -Degl=disabled -Dglx=disabled -Dplatforms=windows \
    -Dmicrosoft-clc=disabled -Dspirv-to-dxil=false -Dgallium-va=disabled \
    -Dgallium-mediafoundation=disabled -Dvideo-codecs= -Dzstd=disabled \
    -Dbuild-tests=false -Dshader-cache=disabled \
    -Dprefer_static=true -Dc_link_args="-static -L$STATIC_LIBS_W" -Dcpp_link_args="-static -L$STATIC_LIBS_W"
ninja -C build
cp build/src/gallium/targets/libgl-gdi/opengl32.dll build/src/gallium/targets/wgl/libgallium_wgl.dll "$OUT_DIR/"
for dll in "$OUT_DIR/opengl32.dll" "$OUT_DIR/libgallium_wgl.dll"; do
    # Anything from MSYS2 (lib*.dll, zlib1.dll) is what -static was meant to fold in.
    extra="$(llvm-objdump -p "$dll" | awk '/DLL Name:/ {print $3}' | grep -iE '^(lib|zlib)' | grep -viE '^libgallium_wgl\.dll$' || true)"
    [ -z "$extra" ] || { echo "$(basename "$dll") still imports: $extra" >&2; exit 1; }
done
rm -f "$OUT_DIR"/.mesa-*
touch "$OUT_DIR/$STAMP"
echo "    -> $OUT_DIR (Mesa $MESA_VERSION, d3d12 only)"
