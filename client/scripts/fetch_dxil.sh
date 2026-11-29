#!/bin/bash
# Fetch dxil.dll (DXIL validator/signer, Microsoft DirectXShaderCompiler
# release, redistributable) for one Windows architecture.
#
# The Windows ARM64 client bundles Mesa's OpenGL-on-D3D12 (no Snapdragon GPU
# ships a native OpenGL driver), and D3D12 rejects every shader Mesa compiles
# unless dxil.dll signs it: without this DLL the first draw makes Mesa exit
# the process with E_INVALIDARG.
#
# Usage: ./scripts/fetch_dxil.sh <output_dir> <arm64|x64>
set -euo pipefail

OUT_DIR="${1:?usage: fetch_dxil.sh <output_dir> <arm64|x64>}"
ARCH="${2:?usage: fetch_dxil.sh <output_dir> <arm64|x64>}"
DXC_TAG="v1.9.2609"
DXC_ZIP="dxc_2026_09_29.zip"

[ -f "$OUT_DIR/dxil.dll" ] && exit 0
mkdir -p "$OUT_DIR"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
curl -fsSL -o "$WORK/dxc.zip" "https://github.com/microsoft/DirectXShaderCompiler/releases/download/$DXC_TAG/$DXC_ZIP"
unzip -q -o "$WORK/dxc.zip" "bin/$ARCH/dxil.dll" -d "$WORK"
cp "$WORK/bin/$ARCH/dxil.dll" "$OUT_DIR/dxil.dll"
echo "    -> $OUT_DIR/dxil.dll ($DXC_TAG, $ARCH)"
