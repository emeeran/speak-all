#!/usr/bin/env bash
# Build and install Speak All for the current user (no root needed).
#   scripts/install.sh            build release, install binary + helpers + systemd user unit
#   scripts/install.sh --no-service   skip the systemd unit
set -euo pipefail
SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="$HOME/.local/bin"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/speak-all"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
SERVICE=1
[ "${1:-}" = "--no-service" ] && SERVICE=0

echo "Building (release)…"
cargo build --release --manifest-path "$SRC/Cargo.toml"

mkdir -p "$BIN" "$DATA/helpers" "$DATA/scripts"
install -m 0755 "$SRC/target/release/speak-all" "$BIN/speak-all"
install -m 0644 "$SRC/helpers/atspi_helper.py" "$SRC/helpers/kokoro_helper.py" "$SRC/helpers/piper_helper.py" "$DATA/helpers/"
install -m 0755 "$SRC/scripts/install-local-voice.sh" "$DATA/scripts/"
install -m 0644 "$SRC/README.md" "$DATA/README.md"
# Chrome extension, for "Load unpacked" (chrome://extensions, Developer mode).
mkdir -p "$DATA/chrome-extension"
install -m 0644 "$SRC"/extensions/chrome/* "$DATA/chrome-extension/"
echo "Installed $BIN/speak-all"

if [ "$SERVICE" = 1 ] && command -v systemctl >/dev/null; then
  mkdir -p "$UNIT_DIR"
  install -m 0644 "$SRC/packaging/systemd/speak-all.service" "$UNIT_DIR/"
  systemctl --user daemon-reload
  systemctl --user enable --now speak-all.service
  echo "Started systemd user service speak-all.service"
fi

case ":$PATH:" in *":$BIN:"*) ;; *) echo "Note: add $BIN to your PATH";; esac
echo
"$BIN/speak-all" doctor || true
echo
echo "Next: run 'speak-all setup' (online-voice consent, offline voice, keyboard shortcuts)."
echo "Chrome right-click menu: load $DATA/chrome-extension as an unpacked extension."
