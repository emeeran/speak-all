#!/usr/bin/env bash
# Install an offline voice provider for Speak All (PRD §8.5). Safe to re-run.
#
#   install-local-voice.sh                 Kokoro-82M (Apache-2.0; ~120 MB; best quality)
#   install-local-voice.sh kokoro
#   install-local-voice.sh piper [VOICE]   Piper (GPL-3.0 code) + a voice (default
#                                          en_US-ljspeech-medium, public-domain data; ~60 MB)
#
# Everything goes into a private Python venv and $XDG_DATA_HOME/speak-all.
set -euo pipefail

PROVIDER="${1:-kokoro}"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/speak-all"
VENV="$DATA/venv"
SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

case "$PROVIDER" in
  kokoro) PKGS=("kokoro-onnx>=0.4,<1" soundfile) ;;
  piper)
    PKGS=("piper-tts>=1.3,<2")
    VOICE="${2:-en_US-ljspeech-medium}"
    [[ "$VOICE" =~ ^[a-z]{2,3}_[A-Z]{2}-[A-Za-z0-9_]+-(x_low|low|medium|high)$ ]] || { echo "invalid Piper voice name: $VOICE" >&2; exit 2; }
    ;;
  *) echo "unknown provider '$PROVIDER' (use kokoro or piper)" >&2; exit 2 ;;
esac

mkdir -p "$DATA/helpers"
if command -v uv >/dev/null; then
  # uv needs no python3-venv/ensurepip; retries with a uv-managed Python if the system one
  # has no wheels for the packages.
  [ -x "$VENV/bin/python" ] || uv venv --quiet "$VENV"
  echo "Installing $PROVIDER (CPU)…"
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
  echo "Installing $PROVIDER (CPU)…"
  "$VENV/bin/pip" install --quiet --upgrade pip
  "$VENV/bin/pip" install --quiet "${PKGS[@]}"
fi

fetch() { # url dest
  if [ -s "$2" ]; then echo "✔ $(basename "$2") already present"; return; fi
  echo "Downloading $(basename "$2")…"
  curl -fL --retry 3 --progress-bar -o "$2.part" "$1"
  mv "$2.part" "$2"
}

if [ "$PROVIDER" = kokoro ]; then
  MODELS="$DATA/models"; mkdir -p "$MODELS"
  BASE="https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0"
  fetch "$BASE/kokoro-v1.0.int8.onnx" "$MODELS/kokoro-v1.0.int8.onnx"
  fetch "$BASE/voices-v1.0.bin" "$MODELS/voices-v1.0.bin"
  install -m 0644 "$SRC/helpers/kokoro_helper.py" "$DATA/helpers/kokoro_helper.py"
  echo "Testing the offline voice…"
  printf '{"text":"Offline voice ready.","voice":"af_heart","lang":"en-us","speed":1.0}\n' \
    | "$VENV/bin/python" "$DATA/helpers/kokoro_helper.py" "$MODELS" | head -1
else
  DIR="$DATA/piper"; mkdir -p "$DIR"
  # en_US-ljspeech-medium → en/en_US/ljspeech/medium/
  LANG_REGION="${VOICE%%-*}"; REST="${VOICE#*-}"; NAME="${REST%-*}"; QUALITY="${REST##*-}"
  BASE="https://huggingface.co/rhasspy/piper-voices/resolve/main/${LANG_REGION%%_*}/$LANG_REGION/$NAME/$QUALITY"
  fetch "$BASE/$VOICE.onnx" "$DIR/$VOICE.onnx"
  fetch "$BASE/$VOICE.onnx.json" "$DIR/$VOICE.onnx.json"
  fetch "$BASE/MODEL_CARD" "$DIR/$VOICE.MODEL_CARD"
  grep -i "license" "$DIR/$VOICE.MODEL_CARD" | sed 's/^/  voice data /' || true
  install -m 0644 "$SRC/helpers/piper_helper.py" "$DATA/helpers/piper_helper.py"
  echo "Testing the offline voice…"
  printf '{"text":"Offline voice ready.","voice":"%s","speed":1.0}\n' "$VOICE" \
    | "$VENV/bin/python" "$DATA/helpers/piper_helper.py" "$DIR" | head -1
fi
echo "Done. $PROVIDER installed in $DATA"
