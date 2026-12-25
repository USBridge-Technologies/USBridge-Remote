#!/usr/bin/env bash
# Packages the client AppDir that build_linux.sh assembled (and linuxdeploy
# filled with the bundled libraries, found through the binary's
# $ORIGIN/../lib rpath) as a .deb:
#
#   /opt/usbridge-client/usr/...        the AppDir's usr/ tree, unchanged
#   /opt/usbridge-client/apt-upgrade    run through pkexec by the update
#                                       dialog (internal/update/apply_linux.go)
#   /usr/bin/usbridge-client            symlink
#
# plus the USBridge APT repository (../../scripts/deb/lib.sh). Recommends
# usbridge-agent, so installing the client from the repository brings the
# agent along unless --no-install-recommends.
set -euo pipefail
umask 022

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
# shellcheck source=../../scripts/deb/lib.sh
source "$REPO_ROOT/../scripts/deb/lib.sh"

# Set by scripts/package_client_rs.sh, for the Rust client.
VERSION="${USBRIDGE_PACKAGE_VERSION:-$(tr -d ' \t\n\r' < "$REPO_ROOT/VERSION")}"
DIST="${USBRIDGE_PACKAGE_DIST:-$REPO_ROOT/dist}"
APPDIR="$DIST/linux/AppDir"
OUT="$DIST/USBridgeClient-Linux-x86_64-${VERSION}.deb"
LIBDIR=/opt/usbridge-client

[[ -x "$APPDIR/usr/bin/usbridge-client" ]] || { echo "missing $APPDIR/usr/bin/usbridge-client — run build_linux.sh first" >&2; exit 1; }

ROOT="$DIST/linux/deb"
rm -rf "$ROOT"
mkdir -p "$ROOT$LIBDIR" "$ROOT/usr/bin" "$ROOT/usr/share/applications" "$ROOT/usr/share/icons/hicolor/256x256/apps"

cp -a "$APPDIR/usr" "$ROOT$LIBDIR/"
rm -rf "$ROOT$LIBDIR/usr/share/applications" "$ROOT$LIBDIR/usr/share/icons"
chmod -R u+rwX,go+rX,go-w "$ROOT$LIBDIR"
ln -s "$LIBDIR/usr/bin/usbridge-client" "$ROOT/usr/bin/usbridge-client"
deb_add_repo "$ROOT" usbridge-client "$LIBDIR"

install -m 0644 "$REPO_ROOT/Icon.png" "$ROOT/usr/share/icons/hicolor/256x256/apps/usbridge-client.png"
cat > "$ROOT/usr/share/applications/usbridge-client.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=USBridge Client
Comment=Connect to your computers with USBridge
Exec=usbridge-client %u
Icon=usbridge-client
Terminal=false
Categories=Network;RemoteAccess;
MimeType=x-scheme-handler/usbridge;
EOF

deb_build "$ROOT" "$OUT" usbridge-client "$VERSION" \
    "libc6, libgl1, libx11-6, libfontconfig1, libfreetype6, libharfbuzz0b, libfribidi0, libva2, libva-drm2, libva-x11-2, libvdpau1, libvulkan1, libdrm2${USBRIDGE_PACKAGE_DEPENDS:+, $USBRIDGE_PACKAGE_DEPENDS}" "usbridge-agent, pkexec | policykit-1" net \
    "USBridge Client - remote desktop and USB passthrough" \
    "Connects to computers running USBridge Agent: low-latency desktop
streaming, and passing this computer's USB devices through to them."
