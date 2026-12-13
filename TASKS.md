# Speak All: Task List

Derived from `PRD.md` v1.4 (2026-12-08). Requirement IDs (F-, S-, C-, D-, W-, N-, A-, V-) and sections (§) refer to the PRD.

**Legend**
- `[ ]` open · `[~]` in progress · `[x]` done
- **P0** MVP · **P1** v1.0 · **P2** later
- **Est** = ideal engineering days
- **Dep** = tasks that must be done first
- **AC** = acceptance criteria

**Ordering note:** the development machine has **no GPU**. Edge TTS + gTTS + local Kokoro therefore come first. GPU work (`speak-all-server`, M3b) is optional and scheduled last.

---

## Implementation status (2026-12-09)

A working core MVP exists (`cargo build --release`, 6.9 MB binary, ~12 MB daemon RSS, 29 unit tests). Done: 12 tasks. Partial: 38. Everything else is open, including the reader window (M2 UI), browser extension (M3), tray/MPRIS/D-Bus, portal hotkeys, chaos/perf/golden test suites, packaging and M3b.

| Task | Status | Note |
|---|---|---|
| M0-02 | done | Rust WS client; v2 Sec-MS-GEC token (edge_gec.rs) verified live |
| M0-03 | done | edge-tts is LGPL-3.0 (srt.py MIT); token port attributed, compatible with GPL-3.0 app |
| M0-04 | done | batchexecute client, ≤100-char pieces, crossfaded concat; verified live |
| M1-03 | done | JSON-lines Unix socket, mode 0600 |
| M1-05 | done | all listed commands + next/prev/rate/voices/local-only/doctor/setup/capture-probe/clear-cache |
| M1-09 | done | GNOME gsettings --apply; Hyprland/Sway/niri/KDE snippets |
| M1-24 | done | §17-C examples pass as unit tests |
| M1-42 | done | symphonia MP3 decode + resample to 24 kHz |
| M1-46 | done | sentence and paragraph seek, verified end-to-end |
| M2-07 | done | pulldown-cmark; "Code block, N lines" default (headless, no reader UI) |
| M4-05 | done | [text.lexicon] in config, applied before all engines |
| M4-15 | done | README states Edge/gTTS are unofficial with offline fallback |
| B-01 | partial | `speak-all export <doc> <out>`: WAV directly, MP3/Ogg/Opus/M4A/FLAC through ffmpeg; no chapters, runs in the foreground |
| B-04 | partial | DOCX and ODT added (main text; no footnotes, headers or tables layout); FB2 and CBZ open |
| M0-01 | partial | workspace of two crates (core + GUI); CI builds, tests and lints the core (`.github/workflows/ci.yml`); no release job yet |
| M0-08 | partial | capture-probe exists; Wayland PRIMARY verified live; AT-SPI/kitty/WezTerm/tmux not verified |
| M1-01 | partial | daemon, logging, config loader; `speak-all reload` instead of file-watch hot reload |
| M1-02 | partial | .service unit + CLI auto-spawns daemon; no socket activation/idle-exit |
| M1-12 | partial | AT-SPI and wl-paste run concurrently, configured order, provenance; no 150 ms budget measurement |
| M1-13 | partial | Python gi helper (selection/caret/focus); not run against the app matrix |
| M1-14 | partial | via wl-paste (verified on GNOME Wayland), not native data-control |
| M1-15 | partial | via xclip |
| M1-16 | partial | kitty/WezTerm/tmux code paths written; untested (tools not installed) |
| M1-17 | partial | AT-SPI caret → end incl. following siblings; untested live |
| M1-18 | partial | tmux copy-mode cursor and WezTerm; untested |
| M1-20 | partial | notification on empty/stale selection; no tone |
| M1-22 | partial | offsets are kept in cleaned text (not mapped back to raw source) |
| M1-23 | partial | abbreviation-aware rules; no golden set |
| M1-25 | partial | citation/footnote-marker skipping; no golden set |
| M1-26 | partial | English numbers/currency/versions/ordinals/years; URLs → "link to domain" |
| M1-28 | partial | app-name + content heuristics; matrix untested |
| M1-30 | partial | works live (~0.6 s first audio, word timings); no voice-list cache, 1h soak not run |
| M1-32 | partial | 2 failures → 30 min breaker + offline fallback; no chaos test, no constants refresh |
| M1-33 | partial | pacing ≥300 ms, 429 breaker 15 min, tld; Hindi/Bengali 2,000-char test not run |
| M1-34 | partial | kokoro-onnx int8 via Python helper (not `ort`); lazy load, idle unload, pre-warm; cold first audio ~4.5 s misses AC |
| M1-35 | partial | scripts/install-local-voice.sh (uv or venv), resumable via curl; no sha256 pinning |
| M1-36 | partial | edge → gtts (uncovered languages) → kokoro → spd-say, breakers, consent gate; no hysteresis/starvation switch |
| M1-37 | partial | whatlang per chunk; mixed-language document not tested |
| M1-38 | partial | paired-voice map + RMS normalisation (not LUFS) |
| M1-39 | partial | secret rules + entropy, deny-apps, private windows, local-only toggle, terminal setting; verified with 1 fixture, not 50 |
| M1-41 | partial | pw-cat (media.role Accessibility) with aplay/ffplay fallback; not native PipeWire |
| M1-43 | partial | bounded look-ahead channel; seek/stop cancel by restart |
| M1-44 | partial | crossfades inside gTTS, 160/450 ms sentence/paragraph pauses |
| M1-45 | partial | WSOLA instead of Sonic; listening test not done |
| M1-52 | partial | raw f32 LRU disk cache (not Opus); hotkey reads not cached by default |
| M2-04 | partial | repeated header/footer + page-number removal on pdftotext output (headless) |
| M2-11 | partial | resume positions by content hash in positions.json (no SQLite, no bookmarks) |
| M2-12 | partial | headless: pdftotext, zip/OPF EPUB, mobi crate, pulldown-cmark, TXT encodings |
| M3-11 | partial | `speak-all open URL`: reqwest (no cookies) + dom_smoothie readability; no reader UI |
| M4-01 | partial | CLI `speak-all setup`: consent text, offline voice install, hotkeys |
| M4-09 | partial | notify-send for synthesis failure, empty/stale selection, cursor unsupported, local-only |
| M4-14 | partial | README only |
| M4-11 | partial | .deb via Tauri bundler (scripts/build-deb.sh); no rpm/AUR/AppImage; Edge/gTTS not split into packages |
| M4-10 | partial | path badge (☁/⌂) in the window and CLI status; no tray |
| M4-02 | partial | Settings tab: consent, Edge voice browser with filter and preview, offline voice, volume, local-only, terminal |
| M2-14 | done | .desktop MimeType + `speak-all-gui FILE`; drag and drop onto the window |
| M2-01 | partial | Tauri v2 window (controller, not the reader view); IPC over the Unix socket |

---

## Summary

| Milestone | Goal | Tasks | Est (days) |
|---|---|---|---|
| M0 | Spikes, benchmarks, decisions | 12 | ~15 |
| M1 | Core daemon MVP (selection, cursor, Edge/gTTS/Kokoro, playback) | 52 | ~70 |
| M2 | Reader window (PDF/EPUB/MOBI/MD/TXT) | 18 | ~30 |
| M3 | Browser extension + URL reading | 14 | ~20 |
| M4 | Polish, packaging, v1.0 release | 23 | ~25 |
| M3b | Optional: `speak-all-server` for GPU owners | 9 | ~18 |
| v1.x / v2 | Backlog | 18 | — |

---

## M0: Spikes and decisions (3 weeks)

**Exit criteria:**
- Edge TTS, gTTS, and Kokoro all work from Rust.
- The capture prototype reaches ≥ 85% on the test matrix.
- The license and G2P decisions are recorded in `docs/decisions/`.

| ID | Task | Pri | Est | Dep | AC |
|---|---|---|---|---|---|
| [~] M0-01 | Set up repo: Cargo workspace (`speakd`, `speak-all` CLI, `core`, `capture`, `engines/*`, `audio`, `text`), CI (GitHub Actions: fmt, clippy, test), `docs/decisions/` ADR template | P0 | 1 | — | CI green on an empty workspace. ADR-0001 "Architecture" committed |
| [x] M0-02 | **Edge TTS protocol spike** (§8.4a): Rust WebSocket client with `Sec-MS-GEC` generation, `speech.config`, SSML, MP3 stream, `WordBoundary` metadata | P0 | 3 | M0-01 | `cargo run --example edge "Hello world"` plays audio and prints word offsets. Survives a 30-minute soak test with chunked text |
| [x] M0-03 | Check licenses of the edge-tts / msedge-tts reference clients before reusing any logic. Record the result in ADR | P0 | 0.5 | — | ADR states each license and what may be reused |
| [x] M0-04 | **gTTS spike** (§8.4b): Rust HTTP client for the Google Translate TTS endpoint, ~100-char tokenization, MP3 concatenation | P0 | 2 | M0-01 | Reads one paragraph in 3 languages. 429 behavior documented (requests/min before throttling) |
| [ ] M0-05 | **Kokoro-82M benchmark** via `ort`: int8 vs fp32 RTF, first-audio latency, RSS on the dev machine | P0 | 2 | M0-01 | Table in ADR. RTF ≤ 0.35 with int8, or a fallback plan recorded |
| [ ] M0-06 | **G2P decision** (§8.14): compare misaki + espeak-ng (GPL) with a lexicon + neural G2P (permissive) on 300 sentences | P0 | 2 | M0-05 | ADR-0002 "License: GPL-3.0 vs permissive" decided |
| [ ] M0-07 | Listening test: Edge (3 voices), gTTS, Kokoro (3 voices) on narration, terminal output, and numbers. 5+ listeners, blind | P0 | 1.5 | M0-02, M0-04, M0-05 | MOS table. Confirms the chain order and gTTS's role (language coverage vs general second tier) |
| [~] M0-08 | **Capture prototype**: AT-SPI selection + caret, X11 PRIMARY, `ext/wlr-data-control` PRIMARY, kitty/WezTerm/tmux | P0 | 4 | M0-01 | CLI `capture-probe` prints the selection and its source. Matrix (§7.6) filled for GNOME, KDE, Hyprland, X11 at ≥ 85% |
| [ ] M0-09 | GlobalShortcuts portal spike (`ashpd`) on GNOME and KDE. X11 XGrabKey | P0 | 1 | M0-01 | A hotkey triggers a callback on each desktop. Fallback instructions drafted for others |
| [ ] M0-10 | Re-run the license audit (§8.15): StyleTTS2 base, Pocket TTS voices, Piper permissive voices list | P1 | 1 | — | §8.15 updated. Allow-list manifest `licenses.toml` drafted |
| [ ] M0-11 | WebKitGTK memory check: pdf.js and foliate-js in a Tauri v2 window | P1 | 1 | — | RSS with a 100 MB PDF and a 1 MB EPUB recorded. Go/no-go on Tauri (open question 2) |
| [ ] M0-12 | Hotkey conflict scan for GNOME and KDE default bindings (open question 3) | P1 | 0.5 | — | Final default hotkey set in an ADR |

---

## M1: Core MVP daemon (7 weeks)

**Exit criteria:**
- P0 stories 0–4, 6, and 7 work.
- The footprint budgets in §10.1 are met.
- The failover chaos tests pass.

### M1.1 Daemon foundation
| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [~] M1-01 | `speakd` skeleton: tokio runtime, structured logging, config loader (`config.toml`, §17-B), hot reload | V-4 | P0 | 2 | M0-01 | Config changes apply without a restart. Invalid config gives a clear error |
| [~] M1-02 | systemd user units: `.socket` activation and `.service`. Idle-exit option | §9.3 | P0 | 1 | M1-01 | The first CLI call starts the daemon. Restart takes < 50 ms |
| [x] M1-03 | Unix socket IPC (JSON-lines, 0600 in `$XDG_RUNTIME_DIR`) | §9.4 | P0 | 1.5 | M1-01 | Round trip < 2 ms. Permission test passes |
| [ ] M1-04 | D-Bus API `org.speakall.Speaker1` (methods and signals in §9.4) via `zbus` | F-8 | P1 | 2 | M1-03 | `busctl` can Speak, Pause, and Seek. WordBoundary signals are emitted |
| [x] M1-05 | CLI `speak-all`: `say`, `say -` (stdin), `read-selection`, `read-cursor`, `open`, `pause`, `resume`, `stop`, `faster`, `slower`, `status` | F-4 | P0 | 2 | M1-03 | All commands work. `--help` is complete. Exit codes are documented |
| [ ] M1-06 | Secret Service storage (`oo7`) for tokens and keys | §10.3 | P0 | 1 | M1-01 | No secrets are written to config or logs (test greps the logs) |

### M1.2 Hotkeys, tray, MPRIS
| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [ ] M1-07 | Global hotkeys via the GlobalShortcuts portal, with rebinding | F-1, F-2 | P0 | 2 | M0-09 | All §17-A actions bound on GNOME and KDE |
| [ ] M1-08 | X11 hotkeys via XGrabKey | F-3 | P0 | 1 | M0-09 | Works on XFCE and Cinnamon |
| [x] M1-09 | Compositor fallback: generate config snippets for Hyprland, Sway, niri, and GNOME custom shortcuts | F-2 | P0 | 1 | M1-05 | `speak-all setup-hotkeys` prints a correct snippet for the detected compositor |
| [ ] M1-10 | Tray icon (SNI, `ksni`): state, voice/speed menu, recent docs, local-only toggle, ☁/⌂ path badge | F-5, V-3e | P0 | 2 | M1-01 | Shows on KDE, GNOME (AppIndicator extension), and waybar |
| [ ] M1-11 | MPRIS2 player: metadata, play/pause, seek, rate, position | F-6 | P0 | 1.5 | M1-30 | Media keys and the GNOME/KDE media widgets control playback |

### M1.3 Text capture
| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [~] M1-12 | Capture-chain framework: strategies with `available()` and `capture()`, a 150 ms total budget, provenance tagging | §7.1 | P0 | 2 | M0-08 | Chain p95 ≤ 150 ms. Provenance appears in debug logs |
| [~] M1-13 | AT-SPI strategy: selection, a11y enable with consent, Chromium/Qt hints | S-1, §7.2-4 | P0 | 3 | M1-12 | GTK, Qt, LibreOffice, Firefox, and VTE terminals pass |
| [~] M1-14 | Wayland data-control PRIMARY strategy (`ext-data-control-v1`, `wlr-data-control`) | §7.2-3 | P0 | 2 | M1-12 | Works on KDE 6, Sway, Hyprland, and niri without stealing focus |
| [~] M1-15 | X11 PRIMARY strategy (x11rb) | §7.2-3b | P0 | 1 | M1-12 | Works on X11 and for XWayland apps |
| [~] M1-16 | Terminal strategies: kitty (`kitten @ get-text`), WezTerm (`wezterm cli get-text`), tmux (`capture-pane`, `show-buffer`) | §7.4 | P0 | 3 | M1-12 | Selection works in all three. One-click setup for kitty and WezTerm remote control |
| [~] M1-17 | Read from cursor: AT-SPI `CaretOffset` → end, walking following accessibles (Collection) | C-1, §7.3 | P0 | 3 | M1-13 | Reads to the end of a LibreOffice doc and a Firefox page from the caret |
| [~] M1-18 | Read from cursor in terminals (kitty, WezTerm, tmux row math) | C-2 | P0 | 2 | M1-16 | Reads from the cursor row to the end of the buffer in each terminal |
| [ ] M1-19 | Incremental capture streaming for huge ranges | C-6 | P1 | 1.5 | M1-17 | Speech starts before a 5 MB capture finishes |
| [~] M1-20 | Empty/stale selection feedback (tone and notification with a help link) | S-4, §11.5 | P0 | 0.5 | M1-12 | Never re-reads stale text silently |
| [ ] M1-21 | Opt-in simulated-copy fallback via the RemoteDesktop portal, with full clipboard save and restore | S-2, §7.2-6 | P2 | 2 | M1-12 | Off by default. The clipboard is restored for all MIME types (test) |

### M1.4 Text pipeline
| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [~] M1-22 | Position map: normalized tokens ↔ source offsets | N-11 | P0 | 2 | M0-01 | Round-trip property tests pass |
| [~] M1-23 | Sentence segmentation (UAX #29 + abbreviation rules) | N-1 | P0 | 1.5 | M1-22 | ≥ 98% accuracy on the golden set (500 sentences) |
| [x] M1-24 | Terminal profile: ANSI/OSC strip, box/braille removal, prompt detection, path shortening, hash abbreviation | N-4 | P0 | 3 | M1-22 | All §17-C examples pass as tests |
| [~] M1-25 | Document profile: de-hyphenation, footnote markers, citation skipping | N-6 | P0 | 1.5 | M1-22 | Golden tests on 20 paper paragraphs |
| [~] M1-26 | URL/email handling and the local normalization pipeline (numbers, dates, units, versions) for Kokoro | N-2, N-3, §8.11 | P0 | 3 | M1-22 | Golden normalization set ≥ 95% |
| [ ] M1-27 | Code profile (camelCase/snake_case splitting) | N-5 | P1 | 1 | M1-22 | Identifiers read naturally in tests |
| [~] M1-28 | Source-type detection → profile selection | S-3 | P0 | 1 | M1-12, M1-24 | Terminal, browser, editor, and document are detected correctly in the matrix |

### M1.5 Engines and router
| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [ ] M1-29 | Engine adapter trait (`capabilities`, `synthesize`, `warmup`, `unload`, `health`, `quota`) + license allow-list registry (Edge and gTTS as named exceptions) | §8.10 | P0 | 2 | M0-01 | A non-allow-listed model fails to load (test) |
| [~] M1-30 | **Edge TTS adapter** (production): chunking ≤ 3,000 chars, politeness (1 socket, look-ahead 2–3 chunks), native rate ≤ +50%, WordBoundary → position map, voice-list fetch and cache (7 days) | §8.4a | P0 | 4 | M0-02, M1-29, M1-22 | First audio ≤ 800 ms p50. Word timings drift ≤ 50 ms. 1 h of continuous reading without errors |
| [ ] M1-31 | Signed protocol-constants updater (minisign-signed JSON on GitHub Pages, checked daily, built-in defaults) | §8.4a | P0 | 1.5 | M1-30 | A tampered file is rejected. Changing the constants fixes a simulated 403 without a release |
| [~] M1-32 | Edge breakage detection: 403/429/handshake/empty audio ×2 → 30-min circuit breaker + constants refresh + notice | §8.7 | P0 | 1 | M1-30, M1-36 | Chaos test: blocked endpoint → local audio within 1.5 s |
| [~] M1-33 | **gTTS adapter**: ~100-char tokenization, MP3 concat with crossfades, `tld` accents, pacing (≥ 300 ms, 1 in flight), 429 breaker (15 min) | §8.4b | P0 | 2.5 | M0-04, M1-29 | Reads a 2,000-char paragraph in Hindi/Bengali without 429s at the default pacing |
| [~] M1-34 | **Kokoro local adapter** (`ort`, int8, mmap, lazy load, idle unload, pre-warm on remote degradation, phoneme-duration timings) | §8.13 | P0 | 4 | M0-05, M0-06, M1-29 | Cold first audio ≤ 1.5 s, warm ≤ 400 ms. RSS ≤ 350 MB while speaking. Unloads after 10 min |
| [~] M1-35 | Local voice download manager: pinned URLs, sha256, resume, background download at first run | V-1 | P0 | 1.5 | M1-34 | A corrupted file is detected and re-downloaded |
| [~] M1-36 | **Router**: chain `edge → gtts (uncovered languages) → local`, sticky sessions, fast start, buffer-starvation fallback, hysteresis back at paragraph, backoff, circuit breakers | §8.4, §8.7 | P0 | 4 | M1-30, M1-33, M1-34 | All §8.7 triggers covered by tests |
| [~] M1-37 | Language identification per paragraph (whatlang/lingua) → voice choice, and "uncovered language" detection for gTTS | N-7 | P1 | 1.5 | M1-36 | A mixed EN/ES/HI document uses the correct voices |
| [~] M1-38 | Voice pairing (remote ↔ local) and loudness matching (−16 LUFS) | §8.7, A-6 | P0 | 1.5 | M1-36, M1-41 | A failover mid-paragraph has no loudness jump > 1 LU |
| [~] M1-39 | **Privacy router**: secret detection (gitleaks-style rules + entropy), private windows, password managers, per-app/domain deny-lists, local-only toggle (`Super+Alt+P`), terminal-to-third-party setting | §8.8, V-3d | P0 | 3 | M1-36, M1-12 | Secrets never reach the Edge/gTTS adapters (test with 50 secret fixtures). Toggle works from the tray and hotkey |
| [ ] M1-40 | Generic OpenAI-compatible remote adapter (for a future personal server or Kokoro-FastAPI) | §8.5 | P1 | 1.5 | M1-29 | Works against Kokoro-FastAPI in Docker |

### M1.6 Audio
| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [~] M1-41 | Audio output: PipeWire native (`media.role=Accessibility`), with a `cpal` fallback | A-1 | P0 | 2 | M0-01 | Plays on PipeWire and PulseAudio systems |
| [x] M1-42 | MP3/Opus streaming decode (`symphonia`) and resampling to the device rate | §9.2 | P0 | 1 | M1-41 | Edge and gTTS streams play gaplessly |
| [~] M1-43 | Pipelined synthesis scheduler (N+1/N+2 look-ahead, cancellation on seek/stop) | A-3 | P0 | 2 | M1-36, M1-41 | No underruns at 2× on the dev machine |
| [~] M1-44 | Gapless joins: crossfades and punctuation-class pauses | A-4 | P0 | 1 | M1-43 | No audible clicks (automated check plus listening) |
| [~] M1-45 | Time-stretch (Sonic) for 0.5–3× beyond native rate | A-2 | P0 | 1.5 | M1-41 | 2.5× is intelligible. Pitch is preserved |
| [x] M1-46 | Sentence/paragraph seek and skip | A-7 | P0 | 1 | M1-43, M1-23 | ←/→ and Shift+←/→ work during playback |

### M1.7 Quality gates for M1
| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [ ] M1-47 | Failover chaos test suite: DNS fail, TLS stall, 403/429 bursts, WS drop mid-stream, gTTS throttling | §10.2 | P0 | 2 | M1-36 | Every scenario → audio continues, gap ≤ 1.5 s |
| [ ] M1-48 | Nightly live smoke tests against the Edge and gTTS endpoints (GitHub Actions cron), with an alert on failure | §8.4a | P0 | 0.5 | M1-30, M1-33 | A failure opens an issue automatically |
| [ ] M1-49 | Performance harness on reference hardware: RSS, CPU, first audio, RTF, battery (powertop). ±10% regression gate | §10.1 | P0 | 2 | M1-43 | Budgets reported per commit |
| [ ] M1-50 | Golden test sets: normalization (500 sentences), segmentation, terminal profile | §14 | P0 | 1.5 | M1-24, M1-26 | Tests run in CI |
| [ ] M1-51 | Compatibility matrix automation (manual checklist + scripted where possible) | §7.6 | P0 | 1.5 | M1-17 | Matrix report generated per release |
| [~] M1-52 | Audio cache (Opus LRU, 2 GB) for remote voices. Hotkey reads cached in memory only | §8.12 | P1 | 1.5 | M1-43 | Re-reading a cached paragraph makes zero network requests |

---

## M2: Reader window (5 weeks)

**Exit criteria:**
- P0 story 5 works.
- Highlight drift ≤ 80 ms mean.
- Reader RSS ≤ 250 MB.

| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [~] M2-01 | Tauri v2 shell: on-demand process, IPC to `speakd` over the Unix socket, exits on close | §9.2 | P0 | 2 | M0-11, M1-03 | Opening and closing leaves no resident process |
| [ ] M2-02 | Reader layout: sidebar (TOC/bookmarks/search), document view, transport bar (speed presets, voice picker, sleep timer, ☁/⌂ indicator) | §11.3 | P0 | 3 | M2-01 | Fully keyboard-operable |
| [ ] M2-03 | PDF via pdf.js: text-layer extraction in reading order, column detection | D-1 | P0 | 3 | M2-01 | Two-column papers read in the correct order |
| [~] M2-04 | PDF header/footer/page-number removal (repeated-text detection) and de-hyphenation | D-1 | P0 | 1.5 | M2-03 | 10 sample papers have no header or footer speech |
| [ ] M2-05 | EPUB 2/3 via foliate-js: spine order, chapter titles, footnote policy, page-break skipping | D-2 | P0 | 2 | M2-01 | 5 sample books read correctly |
| [ ] M2-06 | MOBI/AZW3 (KF8) via foliate-js. DRM detection message | D-3 | P0 | 1 | M2-05 | DRM-free files open. DRM files show the §11.5 message |
| [x] M2-07 | Markdown (CommonMark + GFM): headings, lists, code-block policy | D-4 | P0 | 1.5 | M2-01 | Code blocks are announced as "code block, N lines" by default |
| [ ] M2-08 | TXT: encoding detection, paragraph rebuilding, streaming for files ≥ 50 MB | D-5 | P0 | 1.5 | M2-01 | A 50 MB file opens in ≤ 1.5 s |
| [ ] M2-09 | Word and sentence highlighting (CSS Highlight API) driven by WordBoundary events, follow mode / manual-scroll pause | D-6 | P0 | 3 | M2-03, M1-30 | Drift ≤ 80 ms mean, ≤ 200 ms p95 |
| [ ] M2-10 | Click-to-read-from-here, TOC navigation, search | D-7, C-4 | P0 | 2 | M2-09 | Works in all formats |
| [~] M2-11 | Library DB (`library.sqlite`): content-hash keys, resume position, bookmarks | D-8, §9.5 | P1 | 2 | M2-01 | Moved or renamed files resume at the right sentence |
| [~] M2-12 | Headless parsers for the CLI and export: pdfium or MuPDF, epub crate, mobi crate/libmobi, pulldown-cmark | §9.2 | P1 | 3 | M1-05 | `speak-all open book.epub --no-ui` reads aloud |
| [ ] M2-13 | Typography settings (font, size, line height, width, themes, dyslexia fonts, line focus) | §10.4 | P1 | 1.5 | M2-02 | WCAG AA highlight contrast |
| [x] M2-14 | Drag-and-drop and file associations (`.desktop` MIME types) | story 5 | P0 | 0.5 | M2-01 | "Open with Speak All" appears in file managers |
| [ ] M2-15 | "Open in Reader" offer for selections > 2,000 chars, with playback continuing | S-5 | P1 | 1 | M2-09 | Position carries over seamlessly |
| [ ] M2-16 | Accessibility of the reader UI (roles, focus order, reduced motion) | §10.4 | P1 | 1 | M2-02 | Orca can navigate the reader |
| [ ] M2-17 | Optional mini-player overlay (layer-shell or a small window) showing the current sentence | F-7 | P1 | 2 | M2-09 | Off by default. Never takes focus |
| [ ] M2-18 | Reader performance tests (first page time, RSS) | §10.1 | P0 | 1 | M2-03 | 100 MB PDF ≤ 1.5 s. RSS ≤ 250 MB |

---

## M3: Web (4 weeks)

**Exit criteria:**
- P1 stories 8–9 work.
- The extension is published on AMO; Chrome distribution is decided.

| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [ ] M3-01 | MV3 extension scaffold (TypeScript, shared code for Chromium + Firefox) | W-1 | P1 | 1 | — | Loads in Firefox and Chromium |
| [ ] M3-02 | Native messaging host `speak-all-nmh` and manifest installation for Chrome/Chromium/Brave/Edge/Vivaldi/Firefox | W-4, §9.4 | P1 | 2 | M1-03 | Accepts only the published extension IDs |
| [ ] M3-03 | Readability.js extraction with "entire page" and "selection" overrides | W-2 | P1 | 1 | M3-01 | 20 news and blog pages extract cleanly |
| [ ] M3-04 | In-page word/sentence highlighting via the CSS Custom Highlight API, with auto-scroll | W-3 | P1 | 2.5 | M3-02, M1-30 | The DOM is not mutated. Drift ≤ 80 ms |
| [ ] M3-05 | Floating control bar (shadow DOM), toolbar popup, `commands` shortcuts | §11.4 | P1 | 2 | M3-01 | Works on pages with strict CSP |
| [ ] M3-06 | Context menu: read selection / from here / page / add to queue | W-5 | P1 | 1 | M3-02 | All four actions work |
| [ ] M3-07 | Read from caret or last click to the end of the main content | C-3 | P1 | 1.5 | M3-03 | Starts at the clicked paragraph |
| [ ] M3-08 | Extension as capture strategy #1 for "read selection" when a browser is focused | §7.2-1 | P1 | 1 | M3-02, M1-12 | The hotkey in the browser uses the extension path |
| [ ] M3-09 | Incognito flag → privacy router (local only) | §8.8 | P1 | 0.5 | M3-02, M1-39 | Private tabs never reach Edge or gTTS |
| [ ] M3-10 | Degraded mode without the daemon (Web Speech API) + install prompt | W-4 | P1 | 1 | M3-01 | Works without the daemon |
| [~] M3-11 | URL import in the app: fetch (no cookies), Rust readability port, open in the reader | W-6 | P1 | 2 | M2-01 | JavaScript-only pages fail with the §6.5 message |
| [ ] M3-12 | PDFs in the browser viewer → fetch → reader | W-7 | P2 | 1 | M3-11 | Works for Firefox pdf.js |
| [ ] M3-13 | Store submission: Firefox AMO (free). Decide Chrome Web Store ($5 developer fee) vs self-hosted install | §8.16 | P1 | 1 | M3-05 | Listed on AMO. Chrome path documented |
| [ ] M3-14 | Extension end-to-end tests (Playwright for Firefox and Chromium) | — | P1 | 2 | M3-04 | Runs in CI |

---

## M4: Polish and v1.0 (4 weeks)

**Exit criteria:**
- Compatibility matrix ≥ 95%.
- Beta NPS ≥ 40.
- Packages published.

| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [~] M4-01 | First-run flow: welcome → voice mode (Online/Private, with Microsoft/Google consent text) → background Kokoro download → hotkeys → a11y consent → extension/terminal setup → "try it" | §11.1, §8.8 | P0 | 3 | M1-36, M1-39 | Finishes in ≤ 60 s. No text is sent to Microsoft/Google before consent (test) |
| [~] M4-02 | Settings UI: routing profiles (Best quality / Private / Low latency / Local only), voice browser with previews, voice pairing | V-3, V-3b | P0 | 3 | M2-01 | Every config key is reachable in the UI |
| [ ] M4-03 | Voice manager: installed local voices, licenses, attributions (About → Voices) | V-1, §8.15 | P0 | 1.5 | M1-35 | Shows CC BY attributions (Kokoro ff_siwis, JA voices) |
| [ ] M4-04 | Per-language and per-source default voices | V-2 | P1 | 1 | M1-37 | Terminal and book voices can differ |
| [x] M4-05 | Pronunciation lexicon (TOML import/export), applied before all engines | N-8 | P1 | 1.5 | M1-22 | "kubectl → cube control" works on every engine |
| [ ] M4-06 | Emoji handling and prosody hints (heading/list pauses, emphasis) | N-9, N-10 | P1 | 1 | M1-22 | Golden tests |
| [ ] M4-07 | Local forced aligner (CTC, ONNX ≤ 30 MB) for gTTS/no-timing audio | §8.9 | P1 | 3 | M1-33 | gTTS highlight drift ≤ 80 ms mean |
| [ ] M4-08 | "Prepare for offline": background pre-synthesis of a document via Edge (polite pace), stored in the cache | §8.12 | P1 | 1.5 | M1-52 | A whole book plays offline afterwards |
| [~] M4-09 | Error and edge-state notifications (§11.5 table) | §11.5 | P0 | 1 | M1-36 | Every row is covered by a test or a manual check |
| [~] M4-10 | Status indicator and optional switch cue (☁/⌂) in tray, reader, and mini-player | V-3e | P0 | 0.5 | M1-10 | Path is always visible |
| [~] M4-11 | Packaging: deb, rpm, AUR, AppImage. Edge and gTTS as separate optional packages (`speak-all-edge`, `speak-all-gtts`) | §8.4a, §9.2 | P0 | 3 | all M1 | Install and uninstall are clean on Ubuntu, Fedora, and Arch |
| [ ] M4-12 | Flatpak with documented permissions (a11y bus, `flatpak-spawn --host` for terminals) and a Flathub submission | §7.5 | P1 | 2 | M4-11 | Capture works inside Flatpak on GNOME and KDE |
| [ ] M4-13 | Translations setup (Fluent + Weblate) | §10.5 | P2 | 1 | M4-02 | Strings extracted. Weblate project live |
| [~] M4-14 | Documentation: user guide, per-app compatibility table, terminal setup, privacy page (what goes to Microsoft/Google), troubleshooting | §7.6, §10.3 | P0 | 2 | — | Published on GitHub Pages |
| [x] M4-15 | README disclosure: Edge TTS and gTTS are unofficial, proprietary, and optional. Open-source fallback | §8.4a, §8.15 | P0 | 0.5 | — | Wording reviewed |
| [ ] M4-16 | Legal review of Edge Read Aloud and Google Translate TTS terms before store or commercial distribution (open questions 10–11) | §13 | P0 | 1 | — | Decision recorded. Packaging adjusted if needed |
| [ ] M4-17 | Final license compliance: SPDX headers, third-party notices, model/voice attributions, app license per ADR-0002 | §8.14 | P0 | 1 | M0-06 | `cargo deny` / reuse lint passes |
| [ ] M4-18 | Security review: socket permissions, native-messaging ID check, constants-file signature, URL fetcher (SSRF to localhost blocked) | §10.3 | P0 | 1.5 | M3-02, M1-31 | Findings fixed |
| [ ] M4-19 | Beta program (20–50 users): opt-in surveys, compatibility reports | §14 | P0 | 2 | M4-11 | NPS ≥ 40. Matrix ≥ 95% |
| [ ] M4-20 | Accessibility audit of all UI (keyboard, Orca, contrast, font scaling) | §10.4 | P0 | 1 | M4-02 | No blockers |
| [ ] M4-21 | Performance and battery sign-off against §10.1 on reference hardware | §10.1 | P0 | 1 | M1-49 | All budgets met or waived in an ADR |
| [ ] M4-22 | "Read last command output" for kitty/WezTerm (OSC 133) — pulled into v1.0 if time allows | §7.4 | P1 | 1.5 | M1-16 | Reads only the last command's output |
| [ ] M4-23 | v1.0 release: changelog, tags, signed artifacts, announcement | — | P0 | 1 | all | Released |

---

## M3b: Optional `speak-all-server` for GPU owners (4 weeks, any time after M1)

Needs access to a GPU machine for testing. **Not required for the dev machine**, which has no GPU.

| ID | Task | Req | Pri | Est | Dep | AC |
|---|---|---|---|---|---|---|
| [ ] M3b-01 | GPU benchmark: Qwen3-TTS 0.6B/1.7B, VoxCPM2 on 8/12/24 GB VRAM (MOS, RTF, VRAM, latency) | §8.4 | P2 | 2 | — | Default server model chosen (open question 5) |
| [ ] M3b-02 | Server front end (Rust, axum): OpenAI-compatible `/v1/audio/speech` + streaming WebSocket with word timings | §8.5 | P2 | 3 | M3b-01 | Works with the generic adapter (M1-40) |
| [ ] M3b-03 | Model workers (Qwen3-TTS, VoxCPM2) in CUDA/ROCm containers | §8.5 | P2 | 4 | M3b-02 | First audio ≤ 500 ms on LAN with a 12 GB GPU |
| [ ] M3b-04 | Built-in CTC aligner for word timings | §8.9 | P2 | 1.5 | M3b-03 | Drift ≤ 80 ms |
| [ ] M3b-05 | Pairing: mDNS discovery, QR/URL + token, TLS with a pinned certificate | §8.5 | P2 | 2 | M3b-02 | Pairs in < 1 min |
| [ ] M3b-06 | Multi-client support and fair queuing | §8.5 | P2 | 1.5 | M3b-03 | 3 clients read at the same time without starvation |
| [ ] M3b-07 | Router integration: `personal` tier, trusted-server privacy rules, Private profile | §8.7, §8.8 | P2 | 1 | M3b-05, M1-36 | Private mode never touches Edge or gTTS |
| [ ] M3b-08 | CPU-host guides: Oracle Always Free / HF CPU Space running Kokoro behind the server | §8.16 | P2 | 1 | M3b-02 | Guide verified end to end |
| [ ] M3b-09 | Orpheus 3B opt-in plugin, with a Llama license notice (only after the legal check, open question 9) | §8.15 | P2 | 2 | M3b-03, M4-16 | Disabled unless explicitly enabled |

---

## Backlog: v1.x and v2

| ID | Task | Req | Pri |
|---|---|---|---|
| [ ] B-01 | Audiobook export (M4B with chapters, MP3, Opus) in the background | D-11 | P2 |
| [~] B-02 | OCR for scanned PDF pages and screen regions (Tesseract or ONNX OCR, local) — done for PDFs (scanned pages, and fonts that garble Indic text) and image-only EPUB pages; screen regions not yet | D-10, story 15 | P2 |
| [ ] B-03 | Listening queue across documents and URLs | story 16 | P2 |
| [ ] B-04 | Additional formats: DOCX, ODT, HTML, FB2, CBZ | D-9 | P2 |
| [ ] B-05 | GNOME Shell companion extension (PRIMARY over D-Bus) | §7.2-5 | P1 |
| [ ] B-06 | speech-dispatcher output module (natural voices for Orca and Firefox) | story 18 | P2 |
| [ ] B-07 | Opt-in "select to end" keystroke fallback for read-from-cursor | C-5 | P2 |
| [ ] B-08 | Duck or pause on other audio and calls | A-5 | P2 |
| [ ] B-09 | Local GPU "Studio" plugin (Qwen3-TTS/VoxCPM2 on the same machine) | §8.4 | P2 |
| [ ] B-10 | Cloudflare Workers AI MeloTTS adapter (free allocation, hard cap) | §8.3 | P2 |
| [ ] B-11 | Pocket TTS local adapter (CC0/CC BY voices only) | §8.13 | P2 |
| [ ] B-12 | Permissive Piper voices for languages without Kokoro | §8.13 | P1 |
| [ ] B-13 | VS Code extension for terminal read-from-cursor | §7.4 | P2 |
| [ ] B-14 | User-adjustable PDF reading zones | §13 | P2 |
| [ ] B-15 | Community-run free relay (open question 7) | §16 | P2 |
| [ ] B-16 | macOS port: AXUIElement capture, CoreAudio, CoreML/ONNX EP | v2 | P2 |
| [ ] B-17 | Windows port: UI Automation TextPattern, WASAPI, DirectML EP | v2 | P2 |
| [ ] B-18 | Edge/gTTS alternatives watch: re-evaluate free voice sources every quarter | §8 | P2 |

---

## Critical path

```
M0-01 → M0-02 (Edge spike) → M1-29 → M1-30 (Edge adapter) → M1-36 (router) → M1-43 (pipeline)
     → M0-05 (Kokoro bench) → M0-06 (G2P/license) → M1-34 (Kokoro adapter) ─┘
     → M0-08 (capture) → M1-12 → M1-13/14/16 → M1-17 (read from cursor)
M1-43 + M1-17 → M1-47 (chaos tests) → M2-09 (highlighting) → M3-04 → M4-01 → M4-11 → M4-23 (v1.0)
```

## Decisions to make early (from PRD §16)
| # | Decision | Blocking task |
|---|---|---|
| 1 | App license (GPL-3.0 vs permissive G2P) | M0-06 → M4-17 |
| 2 | Reader toolkit (Tauri vs GTK4) | M0-11 → M2-01 |
| 3 | Default hotkeys | M0-12 → M1-07 |
| 8 | Terminal text to Edge by default? | M1-39 |
| 10–11 | Edge and gTTS legal review | M4-16 → M4-11 packaging |
