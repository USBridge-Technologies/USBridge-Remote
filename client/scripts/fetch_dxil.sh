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
# Microsoft packs dxc.zip with Windows backslashes (bin\arm64\dxil.dll), which
# Info-ZIP unzip on MSYS2 does not match against bin/arm64/dxil.dll.
PY="$(command -v python3 || command -v python)"
"$PY" - "$WORK/dxc.zip" "$ARCH" "$OUT_DIR/dxil.dll" <<'PY'
import sys, zipfile
zip_path, arch, out_path = sys.argv[1], sys.argv[2].lower(), sys.argv[3]
target = f"bin/{arch}/dxil.dll"
with zipfile.ZipFile(zip_path) as zf:
    match = next((n for n in zf.namelist() if n.replace("\\", "/").lower() == target), None)
    if not match:
        raise SystemExit(f"dxil.dll not found for {arch} in {zip_path}")
    with zf.open(match) as src, open(out_path, "wb") as dst:
        dst.write(src.read())
PY
echo "    -> $OUT_DIR/dxil.dll ($DXC_TAG, $ARCH)"
