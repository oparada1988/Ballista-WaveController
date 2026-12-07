#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

ARCH="$(uname -m)"
PLATFORM="linux-${ARCH}"
VERSION="$(python3 -c "import json; print(json.load(open('manifest.json'))['version'])")"

echo "[Ballista WaveController] Building release binary for ${PLATFORM}..."
cargo build --release

mkdir -p "bin/${PLATFORM}" dist assets
cp "target/release/ballista-wavecontroller" "bin/${PLATFORM}/ballista-wavecontroller"
chmod +x "bin/${PLATFORM}/ballista-wavecontroller"

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT
PKG_ROOT="${STAGE_DIR}/com_oparada_BallistaWaveController"
mkdir -p "${PKG_ROOT}/bin/${PLATFORM}" "${PKG_ROOT}/assets/badges"

cp manifest.json LICENSE README.md "${PKG_ROOT}/"
cp "bin/${PLATFORM}/ballista-wavecontroller" "${PKG_ROOT}/bin/${PLATFORM}/ballista-wavecontroller"
if compgen -G "assets/*.png" > /dev/null || compgen -G "assets/*.svg" > /dev/null; then
  cp assets/*.png assets/*.svg "${PKG_ROOT}/assets/" 2>/dev/null || true
fi
if compgen -G "assets/badges/*.png" > /dev/null; then
  cp assets/badges/*.png "${PKG_ROOT}/assets/badges/" 2>/dev/null || true
fi

OUT_ZIP="${SCRIPT_DIR}/dist/Ballista-WaveController-v${VERSION}-${PLATFORM}.zip"
rm -f "$OUT_ZIP"
(cd "$STAGE_DIR" && zip -qr "$OUT_ZIP" "com_oparada_BallistaWaveController")

echo "[Ballista WaveController] Built package: ${OUT_ZIP}"
