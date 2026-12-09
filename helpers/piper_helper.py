#!/usr/bin/env python3
"""Piper local voice helper for Speak All (offline provider, PRD §8.5).

Protocol (stdin/stdout, one request at a time):
  request : one JSON line {"text": str, "voice": str, "speed": float}
  response: one JSON line {"ok": true, "n": <samples>} followed by n little-endian float32
            samples at 24 kHz mono, or {"ok": false, "error": str}.
Usage: piper_helper.py <voices_dir>     (voices: <dir>/<name>.onnx + <name>.onnx.json)
"""
import json
import os
import sys

TARGET_SR = 24000


def main() -> int:
    voices_dir = sys.argv[1] if len(sys.argv) > 1 else "."
    proto = os.fdopen(os.dup(sys.stdout.fileno()), "wb", buffering=0)
    sys.stdout = sys.stderr  # keep the protocol channel clean

    import numpy as np
    try:
        from piper_tts import PiperVoice, SynthesisConfig
    except ImportError:  # piper-tts < 1.9
        from piper import PiperVoice, SynthesisConfig

    loaded = {}

    def voice(name):
        if name not in loaded:
            loaded.clear()  # keep one model in memory
            loaded[name] = PiperVoice.load(os.path.join(voices_dir, name + ".onnx"))
        return loaded[name]

    def reply(obj, payload=b""):
        proto.write((json.dumps(obj) + "\n").encode() + payload)

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            text = req["text"]
            if not text.strip():
                reply({"ok": True, "n": 0})
                continue
            v = voice(req["voice"])
            speed = max(0.5, min(2.0, float(req.get("speed", 1.0))))
            cfg = SynthesisConfig(length_scale=1.0 / speed)
            parts, sr = [], TARGET_SR
            for chunk in v.synthesize(text, syn_config=cfg):
                parts.append(np.asarray(chunk.audio_float_array, dtype=np.float32))
                sr = chunk.sample_rate
            pcm = np.concatenate(parts) if parts else np.zeros(0, dtype=np.float32)
            if sr != TARGET_SR and len(pcm):
                x = np.linspace(0, len(pcm) - 1, int(len(pcm) * TARGET_SR / sr))
                pcm = np.interp(x, np.arange(len(pcm)), pcm).astype(np.float32)
            pcm = pcm.astype("<f4")
            reply({"ok": True, "n": int(len(pcm))}, pcm.tobytes())
        except Exception as e:  # report and keep serving
            reply({"ok": False, "error": f"{type(e).__name__}: {e}"})
    return 0


if __name__ == "__main__":
    sys.exit(main())
