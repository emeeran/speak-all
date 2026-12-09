#!/usr/bin/env bash
# Build the desktop app (Tauri v2) and package it as a .deb in dist/.
# Needs: cargo-tauri (cargo install tauri-cli --version "^2"), libwebkit2gtk-4.1-dev,
# libgtk-3-dev, libayatana-appindicator3-dev, librsvg2-dev.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT/gui/src-tauri"
cargo tauri build --bundles deb
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/gui/src-tauri/Cargo.toml" | head -1)
ARCH=$(dpkg --print-architecture)
mkdir -p "$ROOT/dist"
OUT="$ROOT/dist/speak-all_${VERSION}_${ARCH}.deb"
cp "$ROOT/target/release/bundle/deb/Speak All_${VERSION}_${ARCH}.deb" "$OUT"
echo "Built $OUT"
echo "Install with: sudo apt install $OUT"
