#!/usr/bin/env python3
"""Kokoro-82M local voice helper for Speak All (PRD §8.5).

Protocol (stdin/stdout, one request at a time):
  request : one JSON line {"text": str, "voice": str, "lang": str, "speed": float}
  response: one JSON line {"ok": true, "n": <samples>} followed by n little-endian float32
            samples at 24 kHz mono, or {"ok": false, "error": str}.
Usage: kokoro_helper.py <model_dir>
"""
import json
import os
import sys


def main() -> int:
    model_dir = sys.argv[1] if len(sys.argv) > 1 else "."
    # Keep the protocol channel clean: anything libraries print goes to stderr.
    proto = os.fdopen(os.dup(sys.stdout.fileno()), "wb", buffering=0)
    sys.stdout = sys.stderr

    import numpy as np
    from kokoro_onnx import Kokoro

    kokoro = Kokoro(
        os.path.join(model_dir, "kokoro-v1.0.int8.onnx"),
        os.path.join(model_dir, "voices-v1.0.bin"),
    )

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
            samples, sr = kokoro.create(
                text,
                voice=req.get("voice", "af_heart"),
                speed=float(req.get("speed", 1.0)),
                lang=req.get("lang", "en-us"),
            )
            pcm = np.asarray(samples, dtype="<f4")
            if sr != 24000 and len(pcm):
                # Linear resample to the 24 kHz the daemon expects.
                x = np.linspace(0, len(pcm) - 1, int(len(pcm) * 24000 / sr))
                pcm = np.interp(x, np.arange(len(pcm)), pcm).astype("<f4")
            reply({"ok": True, "n": int(len(pcm))}, pcm.tobytes())
        except Exception as e:  # report and keep serving
            reply({"ok": False, "error": f"{type(e).__name__}: {e}"})
    return 0


if __name__ == "__main__":
    sys.exit(main())
