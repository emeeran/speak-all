#!/usr/bin/env bash
# Install the offline voice (Kokoro-82M, Apache-2.0) for Speak All (PRD §8.5, TASKS M1).
# Creates a private Python venv with kokoro-onnx (MIT) and downloads the int8 model (~90 MB)
# and voice pack (~27 MB) into $XDG_DATA_HOME/speak-all. Safe to re-run.
set -euo pipefail

DATA="${XDG_DATA_HOME:-$HOME/.local/share}/speak-all"
VENV="$DATA/venv"
MODELS="$DATA/models"
BASE="https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0"
SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

mkdir -p "$MODELS" "$DATA/helpers"
PKGS=("kokoro-onnx>=0.4,<1" soundfile)
if command -v uv >/dev/null; then
  # uv needs no python3-venv/ensurepip; falls back to a uv-managed Python if the system one
  # has no onnxruntime wheels.
  [ -x "$VENV/bin/python" ] || uv venv --quiet "$VENV"
  echo "Installing kokoro-onnx (CPU)…"
  if ! uv pip install --quiet --python "$VENV/bin/python" "${PKGS[@]}"; then
    echo "Retrying with a uv-managed Python 3.12…"
    rm -rf "$VENV"; uv venv --quiet --python 3.12 "$VENV"
    uv pip install --quiet --python "$VENV/bin/python" "${PKGS[@]}"
  fi
else
  command -v python3 >/dev/null || { echo "python3 is required" >&2; exit 1; }
  python3 -c 'import ensurepip' 2>/dev/null || {
    echo "Need python3-venv (sudo apt install python3-venv) or uv (https://docs.astral.sh/uv/)" >&2; exit 1; }
  [ -x "$VENV/bin/python" ] || python3 -m venv "$VENV"
  echo "Installing kokoro-onnx (CPU)…"
  "$VENV/bin/pip" install --quiet --upgrade pip
  "$VENV/bin/pip" install --quiet "${PKGS[@]}"
fi

fetch() {
  local name="$1"
  if [ -s "$MODELS/$name" ]; then echo "✔ $name already present"; return; fi
  echo "Downloading $name…"
  curl -fL --retry 3 --progress-bar -o "$MODELS/$name.part" "$BASE/$name"
  mv "$MODELS/$name.part" "$MODELS/$name"
}
fetch kokoro-v1.0.int8.onnx
fetch voices-v1.0.bin

install -m 0644 "$SRC/helpers/kokoro_helper.py" "$DATA/helpers/kokoro_helper.py"

echo "Testing the offline voice…"
printf '{"text":"Offline voice ready.","voice":"af_heart","lang":"en-us","speed":1.0}\n' \
  | "$VENV/bin/python" "$DATA/helpers/kokoro_helper.py" "$MODELS" | head -1
echo "Done. Offline voice installed in $DATA"
