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
| 3 | Offline provider (choose in the window or `[local] engine`): **Kokoro-82M** (Apache-2.0, most natural) or **Piper** (GPL-3.0 code, public-domain LJSpeech voice, lighter/faster) | **offline**, CPU | `scripts/install-local-voice.sh kokoro` / `… piper [voice]` |

Online voices are used only after you agree in `speak-all setup`. Secrets (tokens, keys,
passwords), private browser windows, apps on the deny-list and (by default) terminal text
are always read offline. `speak-all local-only on` keeps everything on this computer.
The Edge and Google endpoints are unofficial and may change or stop working; Speak All
then switches to the offline voice automatically (circuit breaker). Robotic formant voices
(speech-dispatcher/eSpeak) are never used: without an offline voice installed, an outage
is reported instead.

## Install

### Desktop app (.deb)

```sh
scripts/build-deb.sh                                   # → dist/speak-all_0.3.1_amd64.deb
sudo apt install ./dist/speak-all_0.3.1_amd64.deb
```

The package installs the **Speak All** window (`speak-all-gui`, in the app menu and in
"Open with" for PDF/EPUB/MOBI/Markdown/text files), the `speak-all` command, helpers in
`/usr/share/speak-all` and a systemd user unit (`systemctl --user enable --now speak-all`,
optional: the window and CLI start the daemon on demand). The window controls the same
daemon as the shortcuts: transport, speed, current sentence with the spoken word
highlighted, open file/URL, drag and drop, and settings (online-voice consent, voices,
local-only, offline voice install, shortcuts, diagnostics). Build needs `cargo-tauri` and
`libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev`.

### From source (CLI only)

```sh
scripts/install.sh            # builds release, installs ~/.local/bin/speak-all + systemd user service
speak-all setup               # consent for online voices, offline voice, keyboard shortcuts
speak-all doctor --online     # check dependencies and engines
```

Runtime dependencies (Debian/Ubuntu names): `pipewire-bin` (pw-cat; or alsa-utils/ffmpeg),
`wl-clipboard` (Wayland) or `xclip` (X11), `python3-gi gir1.2-atspi-2.0` (read from cursor),
`poppler-utils` (PDF), `libnotify-bin`. The offline voice
installer uses `uv` if present, otherwise `python3-venv`.

## Use

| Shortcut (GNOME, via `setup-hotkeys --apply`) | Command |
|---|---|
| Super+Alt+A | `speak-all read`: the selection if you just selected text, otherwise from the cursor to the end (press again: pause/resume) |
| (unassigned) | `speak-all read-selection`: the selection only |
| Super+Alt+R | `speak-all read-cursor` |
| Super+Alt+Space | `speak-all menu`: a small pop-up menu — Speak selection, Speak from cursor, Pause/resume, Stop (keys 1–5, Esc closes) |
| Super+Alt+X | `speak-all stop` |
| Super+Alt+] / [ | `speak-all faster` / `slower` |
| Super+Alt+. / , | `speak-all next` / `prev` (`-p` for paragraphs) |
| Super+Alt+P | `speak-all local-only toggle` |

The same choices are in the top-bar icon's menu while the app is open (needs the AppIndicator
extension, on by default in Ubuntu), and on the app's dock icon (right-click). In Files, documents get
**Read aloud with Speak All** on right-click (top level with `python3-nautilus`, otherwise under
Scripts). Linux has no way to add items to other apps' own right-click menus, so there are two more:

- **Chrome** (and Chromium, Brave, Edge, Vivaldi): the Speak All extension adds *Speak selection*,
  *Speak from here*, *Speak whole page*, *Pause / resume*, *Stop* and *Speak menu…* to every page's
  right-click menu. Add it once: app → Shortcuts → **Add to Chrome**, then in Chrome turn on
  Developer mode, click **Load unpacked** and pick `/usr/share/speak-all/chrome-extension`. The
  daemon registers the native messaging host by itself. Private windows are read with the offline voice.
- **A mouse button**: `sudo apt install input-remapper`, then `speak-all mouse-button` (or app →
  Shortcuts → **Choose button**) and press the button to use. It opens the Speak menu.
  `speak-all mouse-button off` removes it.

The app can start at login, optionally minimized to the top-bar icon (General → Startup). Its
close button hides the window to the top-bar icon; quit from the icon's menu.
`speak-all online-only on` uses online voices only, with no offline fallback (text the privacy
rules keep local, such as secrets, still uses the offline voice); it and `local-only` turn each other off.

Change any of them on the app's Shortcuts page or with
`speak-all hotkeys set read-cursor Ctrl+Alt+R`; `speak-all hotkeys` lists them with the previous
binding and any clash with a desktop shortcut, and `speak-all hotkeys undo|reset <action>` goes back.
The defaults avoid GNOME's own Super+Alt shortcuts (S is the screen reader, = / − the magnifier,
← / → switch workspaces). Read from cursor in browsers and Electron apps needs desktop
accessibility on: `speak-all setup-accessibility` (it also adds `--force-renderer-accessibility` to
Electron app launchers such as Obsidian and VS Code). In Obsidian the rest of the note is read
from its Markdown file, since the editor only exposes the lines on screen. In terminals, select the word to start from first.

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
gui/src-tauri/         desktop window (Tauri v2): thin client of the daemon socket
gui/dist/              window UI (plain HTML/CSS/JS, no build step)
packaging/deb/         .desktop template and systemd unit for the .deb
helpers/               atspi_helper.py, kokoro_helper.py
```

## Licence

GPL-3.0-or-later. `src/engines/edge_gec.rs` is a port of token code from
[edge-tts](https://github.com/rany2/edge-tts) (LGPL-3.0). Kokoro-82M weights: Apache-2.0.
