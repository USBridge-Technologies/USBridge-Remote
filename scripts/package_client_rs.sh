#!/bin/bash
# Packs the Rust client. On Linux: see package_client_rs_linux.sh, which it
# hands over to. On Windows: the program and every library it needs,
# ready to run on a computer that has none of them.
#
#   scripts/package_client_rs.sh [release|fast]
#
# Among them is ONNX Runtime, for the local models of the MCP proxy; the models
# themselves are downloaded by whoever switches them on. Needs MSYS2 UCRT64
# (or MINGW_PREFIX set to one like it) and a Python with pip.
#
# Result: client-rs/target/package/USBridgeClient-Windows.zip
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
[ "$(uname -s)" != Linux ] || exec bash "$ROOT/scripts/package_client_rs_linux.sh" "$@"
KIND="${1:-release}"
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) ;; *) echo "This packs on Windows and on Linux." >&2; exit 1 ;; esac
# Git for Windows has a prefix as well, without the libraries.
for LIBRARIES in "${MINGW_PREFIX:-/ucrt64}/bin" /c/msys64/ucrt64/bin; do
    if [ -x "$LIBRARIES/objdump.exe" ] && [ -f "$LIBRARIES/libopus-0.dll" ]; then break; fi
done
[ -x "$LIBRARIES/objdump.exe" ] || { echo "MSYS2 UCRT64 with the client's libraries is not installed." >&2; exit 1; }
OUT="$ROOT/client-rs/target/package"
APP="$OUT/USBridge"
RUNTIME="$ROOT/client-rs/target/onnxruntime-windows"
RUNTIME_FILES=(onnxruntime.dll DirectML.dll msvcp140.dll msvcp140_1.dll vcruntime140.dll vcruntime140_1.dll)

complete() {
    local file
    for file in "${RUNTIME_FILES[@]}"; do [ -f "$1/$file" ] || return 1; done
}

# With the compiler the libraries are for, not another one on the PATH; the
# Rust of rustup goes before the one MSYS2 may have.
PATH="$HOME/.cargo/bin:$LIBRARIES:$PATH" bash "$ROOT/scripts/build_client_rs.sh" "$KIND"
complete "$RUNTIME" || bash "$ROOT/client/scripts/fetch_onnxruntime.sh" "$RUNTIME" windows
complete "$RUNTIME" || { echo "ONNX Runtime is not complete in $RUNTIME" >&2; exit 1; }

rm -rf "$APP" "$OUT/USBridgeClient-Windows.zip"
mkdir -p "$APP"
cp "$ROOT/client-rs/target/$KIND/usbridge-client.exe" "$APP/"
for file in "${RUNTIME_FILES[@]}"; do cp "$RUNTIME/$file" "$APP/"; done

# What MSYS2 does not have belongs to Windows. The Vulkan loader comes with the
# graphics driver.
QUEUE=("$APP/usbridge-client.exe")
while [ ${#QUEUE[@]} -gt 0 ]; do
    NEXT=()
    while read -r name; do
        if [ "${name,,}" != vulkan-1.dll ] && [ ! -e "$APP/$name" ] && [ -f "$LIBRARIES/$name" ]; then
            cp -L "$LIBRARIES/$name" "$APP/"
            NEXT+=("$APP/$name")
        fi
    done < <("$LIBRARIES/objdump.exe" -p "${QUEUE[@]}" | tr -d '\r' | sed -n 's/^\s*DLL Name: //p' | sort -u)
    QUEUE=(${NEXT[@]+"${NEXT[@]}"})
done

(cd "$OUT" && /c/Windows/System32/tar.exe -a -cf USBridgeClient-Windows.zip USBridge)
echo "=> $OUT/USBridgeClient-Windows.zip ($(du -h "$OUT/USBridgeClient-Windows.zip" | cut -f1), $(ls "$APP" | wc -l) files)"
