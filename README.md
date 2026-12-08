# Speak All

Reads any text on your Linux desktop aloud in a natural voice: the selection in any window
(terminals included), from the text cursor to the end, documents (PDF, EPUB, MOBI/AZW3,
Markdown, TXT, HTML) and web pages by URL. A single small Rust binary plus a background
daemon. See [PRD.md](PRD.md) for the full design and [TASKS.md](TASKS.md) for status.

## Voices (all free of cost)

| Tier | Engine | Where | Notes |
|---|---|---|---|
| 1 (primary) | Microsoft Edge online neural voices (Edge TTS) | online | best quality, word timings; unofficial endpoint |
| 2 | Google Translate voices (gTTS) | online | only for languages without an offline voice; unofficial endpoint |
| 3 | Kokoro-82M (Apache-2.0) | **offline**, CPU | installed by `scripts/install-local-voice.sh` |
| 4 | speech-dispatcher (`spd-say`) | offline | last resort, so it is never silent |

Online voices are used only after you agree in `speak-all setup`. Secrets (tokens, keys,
passwords), private browser windows, apps on the deny-list and (by default) terminal text
are always read offline. `speak-all local-only on` keeps everything on this computer.
The Edge and Google endpoints are unofficial and may change or stop working; Speak All
then switches to the offline voice automatically (circuit breaker), without going silent.

## Install

```sh
scripts/install.sh            # builds release, installs ~/.local/bin/speak-all + systemd user service
speak-all setup               # consent for online voices, offline voice, keyboard shortcuts
speak-all doctor --online     # check dependencies and engines
```

Runtime dependencies (Debian/Ubuntu names): `pipewire-bin` (pw-cat; or alsa-utils/ffmpeg),
`wl-clipboard` (Wayland) or `xclip` (X11), `python3-gi gir1.2-atspi-2.0` (read from cursor),
`poppler-utils` (PDF), `libnotify-bin`, optional `speech-dispatcher`. The offline voice
installer uses `uv` if present, otherwise `python3-venv`.

## Use

| Shortcut (GNOME, via `setup-hotkeys --apply`) | Command |
|---|---|
| Super+Alt+S | `speak-all read-selection` (press again: pause/resume) |
| Super+Alt+R | `speak-all read-cursor` |
| Super+Alt+X | `speak-all stop` |
| Super+Alt+= / − | `speak-all faster` / `slower` |
| Super+Alt+→ / ← | `speak-all next` / `prev` (`-p` for paragraphs) |
| Super+Alt+P | `speak-all local-only toggle` |

```sh
speak-all say "Hello there"              # or: some-command | speak-all say -
speak-all open book.epub                 # resumes where you stopped; --from-start to restart
speak-all open https://example.com/article
speak-all status                         # title, %, engine (☁ online / ⌂ offline), sentence
speak-all rate 1.5
speak-all voices en-GB                   # list Edge voices
speak-all clear-cache
```

Other desktops: `speak-all setup-hotkeys` prints snippets for Hyprland, Sway, niri and KDE.

## Configuration

`~/.config/speak-all/config.toml` (print the effective config with `speak-all config`,
apply edits with `speak-all reload`). Examples:

```toml
[edge]
voice = "en-GB-SoniaNeural"

[voice]
rate = 1.25

[privacy]
terminal_to_third_party = true   # allow online voices for terminal text
deny_apps = ["keepassxc", "bitwarden"]

[text.lexicon]
"kubectl" = "cube control"
```

## Layout

```
src/main.rs            CLI (auto-starts the daemon)
src/daemon.rs          sessions, look-ahead synthesis, seek/rate, resume positions, IPC server
src/engines/           router (tiers, breakers, privacy), edge (+ edge_gec token), gtts, kokoro
src/audio/             MP3 decode, WSOLA time-stretch, paced PipeWire playback
src/capture/           selection / from-cursor capture (AT-SPI, Wayland/X11 PRIMARY, kitty, tmux, wezterm)
src/text/              cleaning (terminal/code/doc profiles), segmentation, number normalisation, secrets, language ID
src/docs.rs            PDF, EPUB, MOBI, Markdown, TXT, HTML, URL (Readability)
helpers/               atspi_helper.py, kokoro_helper.py
```

## Licence

GPL-3.0-or-later. `src/engines/edge_gec.rs` is a port of token code from
[edge-tts](https://github.com/rany2/edge-tts) (LGPL-3.0). Kokoro-82M weights: Apache-2.0.
