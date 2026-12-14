#!/usr/bin/env python3
"""Kokoro-82M local voice helper for Speak All (PRD §8.5).

Protocol (stdin/stdout, one request at a time):
  request : one JSON line {"text": str, "voice": str, "lang": str, "speed": float}
  response: one JSON line {"ok": true, "n": <samples>} followed by n little-endian float32
            samples at 24 kHz mono, or {"ok": false, "error": str}.
Usage: kokoro_helper.py <model_dir>

Three things keep this process near its loaded size (about 230 MB, plus up to about 200 MB
while it synthesises), where it used to grow past 1 GB:
  - one espeak instance per language (see Phonemizer);
  - the daemon sends sentence-sized requests, as a long one needs working memory in
    proportion to its length;
  - the session gives its free memory back after every request.
"""
import json
import os
import sys


def load(model_dir: str):
    import onnxruntime as rt
    from kokoro_onnx import Kokoro

    model = os.path.join(model_dir, "kokoro-v1.0.int8.onnx")
    voices = os.path.join(model_dir, "voices-v1.0.bin")
    options = rt.SessionOptions()
    # Four threads synthesise as fast as all the cores do, with fewer of them.
    options.intra_op_num_threads = 4
    session = rt.InferenceSession(model, sess_options=options, providers=["CPUExecutionProvider"])

    class Releasing:
        """The same session, asked after every run to give its free memory back."""

        def __init__(self, inner):
            self._inner = inner

        def __getattr__(self, name):
            return getattr(self._inner, name)

        def run(self, *args, **kwargs):
            run = rt.RunOptions()
            run.add_run_config_entry("memory.enable_memory_arena_shrinkage", "cpu:0")
            return self._inner.run(*args, run_options=run, **kwargs)

    try:
        return Kokoro.from_session(Releasing(session), voices)
    except AttributeError:  # an older kokoro-onnx without from_session
        return Kokoro(model, voices)


class Phonemizer:
    """Text to Kokoro's phonemes, as kokoro-onnx does it, but with one espeak instance per
    language. The library's own function builds a new instance on every call (two copies of
    the library, about 4 MB) and never releases them."""

    def __init__(self, kokoro):
        from phonemizer.backend import EspeakBackend
        from phonemizer.separator import default_separator

        self._backend, self._separator = EspeakBackend, default_separator
        self.vocab = kokoro.tokenizer.vocab
        self.backends = {}

    def __call__(self, text: str, lang: str) -> str:
        if lang not in self.backends:
            self.backends[lang] = self._backend(lang, preserve_punctuation=True, with_stress=True)
        # As the library's function does for a string: its non-empty lines, joined with "\n".
        lines = [line for line in text.split("\n") if line.strip()]
        spoken = "\n".join(self.backends[lang].phonemize(lines, separator=self._separator, strip=False)) if lines else ""
        return "".join(p for p in spoken if p in self.vocab).strip()


def main() -> int:
    model_dir = sys.argv[1] if len(sys.argv) > 1 else "."
    # Keep the protocol channel clean: anything libraries print goes to stderr.
    proto = os.fdopen(os.dup(sys.stdout.fileno()), "wb", buffering=0)
    sys.stdout = sys.stderr

    import numpy as np

    kokoro = load(model_dir)
    phonemize = Phonemizer(kokoro)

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
            lang = req.get("lang", "en-us")
            samples, sr = kokoro.create(
                phonemize(text, lang),
                voice=req.get("voice", "af_heart"),
                speed=float(req.get("speed", 1.0)),
                lang=lang,
                is_phonemes=True,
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
