#!/bin/bash
# Packs the Rust client for Linux. Called by package_client_rs.sh.
#
#   scripts/package_client_rs_linux.sh [release|fast] [appimage|deb|arch|rpm|flatpak|snap]...
#
# Without formats: all that this computer has the tools for, but the snap,
# which takes snapcraft long and only on request.
#
# One folder with the program and its libraries (AppDir) goes into all of
# them, with the recipes of the Go client, whose package this one replaces:
# the same names, and an update from one to the other.
#
# For computers older than this one, build on Ubuntu 22.04 and set
# USBRIDGE_FFMPEG_PREFIX to what client/scripts/build_ffmpeg_linux.sh built
# (.github/workflows/client-rs-linux.yml does both).
#
# Result: client-rs/target/package/
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
KIND=release
case "${1:-}" in release|fast) KIND="$1"; shift ;; esac
OUT="$ROOT/client-rs/target/package"
APPDIR="$OUT/linux/AppDir"
RUNTIME="$ROOT/client-rs/target/onnxruntime-linux-vulkan"
VERSION="$("$ROOT/scripts/version.sh")"

has() { command -v "$1" > /dev/null 2>&1; }
FORMATS=("$@")
if [ $# -eq 0 ]; then
    FORMATS=(appimage)
    if has dpkg-deb; then FORMATS+=(deb); fi
    if has bsdtar && has zstd; then FORMATS+=(arch); fi
    if has rpmbuild; then FORMATS+=(rpm); fi
    if has flatpak; then FORMATS+=(flatpak); fi
fi

if [ -n "${USBRIDGE_FFMPEG_PREFIX:-}" ]; then
    export PKG_CONFIG_PATH="$USBRIDGE_FFMPEG_PREFIX/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
    export LD_LIBRARY_PATH="$USBRIDGE_FFMPEG_PREFIX/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export RUSTFLAGS="${RUSTFLAGS:-} -Clink-arg=-Wl,-rpath-link,$USBRIDGE_FFMPEG_PREFIX/lib"
fi
bash "$ROOT/scripts/build_client_rs.sh" "$KIND"

# ONNX Runtime for any graphics card with Vulkan, for the local models: the same
# as in client-rs/crates/vision/src/files.rs. The models themselves are
# downloaded by whoever switches them on.
if [ ! -f "$RUNTIME/libonnxruntime.so" ]; then
    mkdir -p "$RUNTIME"
    curl -fL -o "$RUNTIME/onnxruntime.whl" https://files.pythonhosted.org/packages/7a/4e/782b2457b863e1748866b82d918323e61c2d0108a01906a278e7a86a3a55/onnxruntime_webgpu-1.27.0-cp313-cp313-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl
    echo "3eb30b487d2b428d2e5c1ac538177ab6336cce9b204197135dc5a16753b0258e  $RUNTIME/onnxruntime.whl" | sha256sum --check --quiet
    unzip -p "$RUNTIME/onnxruntime.whl" onnxruntime/capi/libonnxruntime.so.1.27.0 > "$RUNTIME/libonnxruntime.so.part"
    mv "$RUNTIME/libonnxruntime.so.part" "$RUNTIME/libonnxruntime.so"
    rm "$RUNTIME/onnxruntime.whl"
fi

rm -rf "$OUT/linux"
mkdir -p "$APPDIR/usr/bin"
cp "$ROOT/client-rs/target/$KIND/usbridge-client" "$APPDIR/usr/bin/"
[ "$KIND" = release ] || strip --strip-debug "$APPDIR/usr/bin/usbridge-client"
cp -L "$RUNTIME"/*.so* "$APPDIR/usr/bin/"
cp "$ROOT/client/Icon.png" "$OUT/linux/usbridge-client.png"
cat > "$OUT/linux/usbridge-client.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=USBridge Client
Comment=Connect to your computers with USBridge
Exec=usbridge-client %u
Icon=usbridge-client
Terminal=false
Categories=Network;RemoteAccess;
MimeType=x-scheme-handler/usbridge;
DESKTOP

LINUXDEPLOY="$ROOT/client-rs/target/linuxdeploy-x86_64.AppImage"
if [ ! -x "$LINUXDEPLOY" ]; then
    curl -fL -o "$LINUXDEPLOY.part" https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage
    chmod +x "$LINUXDEPLOY.part"
    mv "$LINUXDEPLOY.part" "$LINUXDEPLOY"
fi
# It needs no FUSE this way. What loads the graphics driver, or is shared with
# it, has to be the system's: a driver may be newer than a copy packed here.
deploy() {
    local library exclude=()
    for library in libva libva-drm libva-x11 libva-wayland libvdpau libvulkan libdrm libwayland-client libwayland-cursor libwayland-egl libxkbcommon; do
        exclude+=(--exclude-library="$library.so*")
    done
    ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$LINUXDEPLOY" --appdir "$APPDIR" "${exclude[@]}" "$@"
}
deploy --executable "$APPDIR/usr/bin/usbridge-client" --desktop-file "$OUT/linux/usbridge-client.desktop" --icon-file "$OUT/linux/usbridge-client.png"

# Starts the program that was packed, not one of an earlier build.
PACKED="$("$APPDIR/usr/bin/usbridge-client" --version)"
[ "$PACKED" = "$VERSION" ] || { echo "Packed $PACKED instead of $VERSION" >&2; exit 1; }

# A preview comes before its release, which each writes in its own way. The
# program opens these libraries by itself, so no tool finds them.
export USBRIDGE_PACKAGE_DIST="$OUT"
for format in "${FORMATS[@]}"; do
    case "$format" in
        appimage)
            file="$OUT/USBridgeClient-Linux-x86_64-$VERSION.AppImage"
            rm -f "$file"
            (cd "$OUT/linux" && LDAI_OUTPUT="$file" OUTPUT="$file" deploy --output appimage)
            [ -f "$file" ] || { echo "No AppImage came out" >&2; exit 1; }
            ;;
        deb)
            USBRIDGE_PACKAGE_VERSION="${VERSION/-/\~}" \
            USBRIDGE_PACKAGE_DEPENDS="libegl1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxcursor1, libxi6, libxrandr2" \
                bash "$ROOT/client/scripts/build_deb.sh" ;;
        arch)
            USBRIDGE_PACKAGE_VERSION="${VERSION/-/}" \
            USBRIDGE_PACKAGE_DEPENDS="libxkbcommon libxkbcommon-x11 wayland libxcursor libxi libxrandr" \
                bash "$ROOT/client/scripts/build_arch.sh" ;;
        rpm)
            USBRIDGE_PACKAGE_VERSION="${VERSION/-/\~}" \
            USBRIDGE_PACKAGE_DEPENDS="libEGL.so.1()(64bit), libxkbcommon.so.0()(64bit), libxkbcommon-x11.so.0()(64bit), libwayland-client.so.0()(64bit), libwayland-cursor.so.0()(64bit), libwayland-egl.so.1()(64bit), libXcursor.so.1()(64bit), libXi.so.6()(64bit), libXrandr.so.2()(64bit)" \
                bash "$ROOT/client/scripts/build_rpm.sh" ;;
        flatpak)
            USBRIDGE_FLATPAK_SOCKETS="wayland x11" bash "$ROOT/scripts/flatpak/build_bundle.sh" "$APPDIR" "$VERSION" "$OUT/USBridgeClient-Linux-x86_64-$VERSION.flatpak" ;;
        snap)
            # The recipe takes everything from the folder it is in.
            rm -rf "$OUT/linux/snap"
            mkdir -p "$OUT/linux/snap/dist/linux"
            cp -r "$ROOT/client/snap" "$OUT/linux/snap/"
            cp -a "$APPDIR" "$OUT/linux/snap/dist/linux/"
            echo "$VERSION" > "$OUT/linux/snap/VERSION"
            # On GitHub an action packs the folder.
            [ -n "${USBRIDGE_SNAP_FOLDER_ONLY:-}" ] || (cd "$OUT/linux/snap" && snapcraft pack --output "$OUT/USBridgeClient-Linux-x86_64-$VERSION.snap")
            ;;
        *) echo "Unknown format: $format" >&2; exit 1 ;;
    esac
done
echo "=> $OUT"
ls -lh "$OUT" | grep -E '\.(AppImage|deb|zst|rpm|flatpak|snap)$'
