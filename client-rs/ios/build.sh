#!/bin/bash
# Builds the Rust client for iPhone and iPad as an .app, and on the simulator
# installs and starts it.
#
#   client-rs/ios/build.sh [simulator|device] [fast|release] [--run]
#
# The simulator build is signed for this Mac only. A device build is signed
# with $IOS_SIGN_IDENTITY and $IOS_PROFILE (a .mobileprovision) when they are
# set, as for TestFlight; without them it is left unsigned.
# Needs the iOS targets of rustup and client-rs/ios/build_deps.sh once.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WHERE=simulator; PROFILE=fast; RUN=0
for arg in "$@"; do
    case "$arg" in
        simulator|device) WHERE="$arg" ;;
        fast|release) PROFILE="$arg" ;;
        --run) RUN=1 ;;
        *) echo "unknown: $arg" >&2; exit 2 ;;
    esac
done
TARGET=aarch64-apple-ios; [ "$WHERE" = simulator ] && TARGET=aarch64-apple-ios-sim

# Homebrew's Rust has no iOS; rustup's has, beside it.
if ! rustc --print target-list >/dev/null 2>&1 || [ ! -d "$(rustc --print sysroot)/lib/rustlib/$TARGET" ]; then
    for toolchain in "$HOME"/.rustup/toolchains/*; do
        if [ -d "$toolchain/lib/rustlib/$TARGET" ]; then export PATH="$toolchain/bin:$PATH"; break; fi
    done
fi
[ -d "$(rustc --print sysroot)/lib/rustlib/$TARGET" ] || { echo "No Rust for $TARGET: rustup target add $TARGET" >&2; exit 1; }

DEPS="$ROOT/client/moonlight-common-c/build/ios"; [ "$WHERE" = simulator ] && DEPS="$DEPS-sim"
[ -f "$DEPS/openssl/lib/libssl.a" ] || "$ROOT/client-rs/ios/build_deps.sh" "$WHERE"

export IPHONEOS_DEPLOYMENT_TARGET=16.0
(cd "$ROOT/client-rs" && cargo build -p usbridge-client --bin usbridge-client --target "$TARGET" --target-dir target/ios --profile "$PROFILE")

VERSION="$(cat "$ROOT/client/VERSION")"
BUILD="$(git -C "$ROOT" rev-list --count HEAD)"
APP="$ROOT/client-rs/target/ios/$TARGET/$PROFILE/USBridge.app"
rm -rf "$APP"; mkdir -p "$APP"
cp "$ROOT/client-rs/target/ios/$TARGET/$PROFILE/usbridge-client" "$APP/USBridge"
for size in 120 152 167 180; do sips -z $size $size "$ROOT/client/Icon.png" --out "$APP/Icon-$size.png" >/dev/null; done

PLATFORM=iPhoneOS; [ "$WHERE" = simulator ] && PLATFORM=iPhoneSimulator
cat > "$APP/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>USBridge</string>
    <key>CFBundleIdentifier</key><string>io.usbridge.client</string>
    <key>CFBundleName</key><string>USBridge</string>
    <key>CFBundleDisplayName</key><string>USBridge</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$BUILD</string>
    <key>CFBundleSupportedPlatforms</key><array><string>$PLATFORM</string></array>
    <key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict>
        <key>CFBundleIconFiles</key><array><string>Icon-120</string><string>Icon-152</string><string>Icon-167</string><string>Icon-180</string></array>
    </dict></dict>
    <key>MinimumOSVersion</key><string>16.0</string>
    <key>LSRequiresIPhoneOS</key><true/>
    <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
    <!-- The whole screen, at its own size, with no storyboard. -->
    <key>UILaunchScreen</key><dict/>
    <key>UIRequiresFullScreen</key><true/>
    <key>UIStatusBarHidden</key><false/>
    <key>UISupportedInterfaceOrientations</key><array>
        <string>UIInterfaceOrientationPortrait</string><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string>
    </array>
    <key>UISupportedInterfaceOrientations~ipad</key><array>
        <string>UIInterfaceOrientationPortrait</string><string>UIInterfaceOrientationPortraitUpsideDown</string><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string>
    </array>
    <key>UIApplicationSupportsIndirectInputEvents</key><true/>
    <key>NSLocalNetworkUsageDescription</key><string>USBridge streams from computers and KVMs on this network.</string>
    <key>NSCameraUsageDescription</key><string>Scan QR code to connect to your USBridge device</string>
    <key>NSMicrophoneUsageDescription</key><string>Use this microphone as the microphone of the remote PC</string>
    <key>ITSAppUsesNonExemptEncryption</key><false/>
    <key>CFBundleURLTypes</key><array><dict>
        <key>CFBundleURLName</key><string>USBridge link</string>
        <key>CFBundleURLSchemes</key><array><string>usbridge</string></array>
    </dict></array>
</dict>
</plist>
PLIST

if [ "$WHERE" = simulator ]; then
    codesign --force --sign - "$APP" >/dev/null
elif [ -n "${IOS_SIGN_IDENTITY:-}" ] && [ -n "${IOS_PROFILE:-}" ]; then
    cp "$IOS_PROFILE" "$APP/embedded.mobileprovision"
    ENTITLEMENTS="$(mktemp)"
    security cms -D -i "$IOS_PROFILE" | plutil -extract Entitlements xml1 -o "$ENTITLEMENTS" -
    codesign --force --sign "$IOS_SIGN_IDENTITY" --entitlements "$ENTITLEMENTS" "$APP"
    rm -f "$ENTITLEMENTS"
fi
echo "=> $APP"

if [ "$RUN" = 1 ] && [ "$WHERE" = simulator ]; then
    DEVICE="$(xcrun simctl list devices booted | grep -oE '[0-9A-F-]{36}' | head -1 || true)"
    if [ -z "$DEVICE" ]; then
        DEVICE="$(xcrun simctl list devices available | grep -E 'iPhone' | grep -oE '[0-9A-F-]{36}' | head -1 || true)"
        xcrun simctl boot "$DEVICE"
    fi
    open -a Simulator
    xcrun simctl install "$DEVICE" "$APP"
    xcrun simctl launch --console-pty "$DEVICE" io.usbridge.client
fi
