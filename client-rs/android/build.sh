#!/bin/bash
# Builds the Android app: build.sh [debug|release]. Needs an Android SDK with
# NDK, a JDK, and the libraries of client/scripts/build_moonlight.sh.
set -euo pipefail
cd "$(dirname "$0")"
source ../../client/scripts/android_env.sh

KIND="${1:-debug}"
SDK="${ANDROID_HOME:-${LOCALAPPDATA:-$HOME}/Android/Sdk}"
SDK="$(cygpath -m "$SDK" 2>/dev/null || echo "$SDK")"
export ANDROID_HOME="$SDK"
if [ -z "${JAVA_HOME:-}" ] && is_windows_env; then
    JAVA_HOME="$(resolve_windows_jdk_home)"
fi
JAVA_HOME="$(cygpath -m "$JAVA_HOME" 2>/dev/null || echo "$JAVA_HOME")"
export JAVA_HOME

NDK="${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* | sort -V | tail -1)}"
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

PROFILE=dev; FOLDER=debug; TASK=assembleDebug
if [ "$KIND" = release ]; then PROFILE=release; FOLDER=release; TASK=assembleRelease; fi
(cd .. && cargo build -p usbridge-android --target aarch64-linux-android --target-dir target/mobile --profile "$PROFILE")
mkdir -p app/src/main/jniLibs/arm64-v8a
"$BIN/llvm-strip$EXE" --strip-debug -o app/src/main/jniLibs/arm64-v8a/libusbridge.so "../target/mobile/aarch64-linux-android/$FOLDER/libusbridge.so"
bash ./gradlew --console=plain -q "$TASK"
ls app/build/outputs/apk/"$KIND"/*.apk
