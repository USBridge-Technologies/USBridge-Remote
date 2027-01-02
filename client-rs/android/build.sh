#!/bin/bash
# Builds the Android app.
#
#   client-rs/android/build.sh [debug|fast|release] [--install]
#
#   fast       quick to build again, and quick enough to stream with
#   --install  puts it on the phone that adb is connected to; a release, which
#              is not signed here, gets this computer's debug key for that
#
# Needs an Android SDK with NDK 27 or newer, a JDK, and the libraries of
# client/scripts/build_moonlight.sh.
set -euo pipefail
cd "$(dirname "$0")"
source ../../client/scripts/android_env.sh
source ../../scripts/rust_for.sh

KIND=debug; INSTALL=0
for arg in "$@"; do
    case "$arg" in
        debug|fast|release) KIND="$arg" ;;
        --install) INSTALL=1 ;;
        *) echo "unknown: $arg" >&2; exit 2 ;;
    esac
done
TARGET=aarch64-linux-android
rust_for "$TARGET"

SDK="${ANDROID_HOME:-${LOCALAPPDATA:-$HOME}/Android/Sdk}"
[ -d "$HOME/Library/Android/sdk" ] && SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
SDK="$(cygpath -m "$SDK" 2>/dev/null || echo "$SDK")"
export ANDROID_HOME="$SDK"
if [ -z "${JAVA_HOME:-}" ] && is_windows_env; then
    JAVA_HOME="$(resolve_windows_jdk_home)"
fi
JAVA_HOME="$(cygpath -m "$JAVA_HOME" 2>/dev/null || echo "$JAVA_HOME")"
export JAVA_HOME

NDK="${ANDROID_NDK_HOME:-}"
# Skia comes built with a newer one than the Go client takes.
VERSION="$(basename "$NDK")"
case "${VERSION%%.*}" in ''|*[!0-9]*|1?|2[0-6]) NDK="$(ls -d "$SDK"/ndk/* | sort -V | tail -1)" ;; esac
BIN="$(ls -d "$NDK"/toolchains/llvm/prebuilt/*/bin | head -1)"
export ANDROID_NDK_HOME="$NDK" ANDROID_NDK="$NDK"
EXE=""; CMD=""
if is_windows_env; then EXE=".exe"; CMD=".cmd"; fi
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$BIN/aarch64-linux-android26-clang$CMD"
export CC_aarch64_linux_android="$BIN/clang$EXE"
export CXX_aarch64_linux_android="$BIN/clang++$EXE"
export AR_aarch64_linux_android="$BIN/llvm-ar$EXE"
export CFLAGS_aarch64_linux_android="--target=aarch64-linux-android26"
export CXXFLAGS_aarch64_linux_android="--target=aarch64-linux-android26"

PROFILE="$KIND"; FOLDER="$KIND"; APK=debug; TASK=assembleDebug
if [ "$KIND" = debug ]; then PROFILE=dev; fi
if [ "$KIND" = release ]; then APK=release; TASK=assembleRelease; fi
(cd .. && cargo build -p usbridge-android --target "$TARGET" --target-dir target/cross --profile "$PROFILE")
mkdir -p app/src/main/jniLibs/arm64-v8a
"$BIN/llvm-strip$EXE" --strip-debug -o app/src/main/jniLibs/arm64-v8a/libusbridge.so "../target/cross/$TARGET/$FOLDER/libusbridge.so"
USBRIDGE_APP_VERSION="$(bash ../../scripts/version.sh)" bash ./gradlew --console=plain -q "$TASK"
command -v python3 >/dev/null && python3 ../../scripts/tidy_builds.py
APK="$(ls app/build/outputs/apk/"$APK"/*.apk | grep -v -- -installed)"
ls -lh "$APK"

if [ "$INSTALL" = 1 ]; then
    if [ "$KIND" = release ]; then
        SIGNED="${APK%.apk}-installed.apk"
        "$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android --out "$SIGNED" "$APK"
        APK="$SIGNED"
    fi
    adb install -r "$APK"
fi
