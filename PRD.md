# Speak All: Product Requirements Document

| | |
|---|---|
| **Status** | Draft v1.4 (primary voice: Edge TTS, free, for machines without a GPU. gTTS as a free secondary for language coverage. Local open-model fallback. Licenses verified 2026-12-08) |
| **Date** | 2026-12-08 |
| **Primary platform** | Linux (X11 and Wayland: GNOME, KDE Plasma, wlroots/Hyprland/niri) |
| **Later platforms** | macOS, then Windows (the architecture is portable from day one) |
| **License intent** | Open source (see §8.14 and §16 for the GPL question about the G2P/phonemizer) |

---

## 1. Summary

Speak All is a small, always-available desktop app that reads text aloud in a natural, human-sounding voice. It uses **only free resources**. Its primary voice is **Microsoft Edge's online neural voices (Edge TTS)**, which need no GPU, account, or key. It **falls back automatically to a local open-source neural voice (Kokoro)**, so it never stops speaking and never costs money. Everything except the Edge voice service is open source. It reads from four sources:

1. **Selected text in any window**, including terminals.
2. **Text from the cursor to the end** of the current document, page, or terminal buffer.
3. **Files**: PDF, EPUB, MOBI/AZW3, Markdown, and plain text, in a reader window with synced highlighting.
4. **Web pages**, through a browser extension (in-page, with highlighting) or by pasting a URL.

The product rests on three ideas:

- **Top quality for free, on any hardware, with a guaranteed fallback.** The best open models need a GPU, and the target machine has none. Edge TTS gives free, near-human neural voices in 100+ languages, with word timings for highlighting. Because it is unofficial and can break, a small local open model (Kokoro-82M) is always installed and takes over transparently for offline use, outages, protocol changes, and sensitive text (§8). An optional personal GPU server (open models) is supported for users who have one. No subscriptions, no bills.
- **The footprint fits a background utility.** The daemon is a single native binary that idles at almost zero CPU and a few tens of MB of RAM. In remote mode it holds only a network connection. The local fallback model loads only when it is needed and unloads when idle. The UI loads only when it is needed.
- **It works everywhere on the desktop.** The hard part on Linux is not speech. It is getting text out of arbitrary windows under Wayland. Speak All handles this with a layered capture system (§7) that uses accessibility APIs, selection protocols, terminal integrations, and a browser extension, with clear fallbacks.

---

## 2. Problem and opportunity

### 2.1 Problem
- Reading long text on screen is tiring. People who are dyslexic, have ADHD, have low vision, multitask, or are learning the language often take in text better by ear.
- On Linux, the current options are poor:
  - `speech-dispatcher` with eSpeak sounds robotic. Orca is a full screen reader, which is too much for "read this to me".
  - Commercial tools (Speechify, NaturalReader, ElevenReader) are cloud-first, subscription-based (Speechify Premium is reportedly about $139/yr or $29/mo), and have limited or no native Linux support.
  - Existing open-source projects solve only part of the problem. Examples: OpenReader (self-hosted web server), Readest/Foliate (ebook readers with basic TTS), Speech Note (good engines, but not a system-wide "read selection" tool), and browser add-ons such as Read Aloud, WebNarrator, and Kokoro Web (browser only).
- No single tool reads the terminal. Developers read logs, man pages, and long LLM/CLI output in terminals every day.

### 2.2 Opportunity
- Free neural voices are available without a GPU: Microsoft Edge's Read Aloud voices (Edge TTS) are used by many open-source clients (edge-tts, msedge-tts), and they stream audio with word boundaries.
- Open-weight TTS has reached near-human narration (Qwen3-TTS, VoxCPM2 under Apache-2.0) for users who do have a GPU.
- High-quality, permissively licensed TTS models that run on a CPU now exist, so the local fallback sounds good instead of robotic (§8).
- Wayland now has standard building blocks that previously did not exist: the GlobalShortcuts portal (GNOME since early 2025, KDE, Hyprland), the `ext-data-control-v1` and `wlr-data-control` protocols, and mature AT-SPI.
- Mature, permissive rendering libraries now exist: **pdf.js** for PDF, and **foliate-js** for EPUB, MOBI, KF8/AZW3, FB2, and CBZ. They let us build a high-quality reader quickly.

---

## 3. Goals and non-goals

### 3.1 Goals
| # | Goal | Measured by |
|---|---|---|
| G1 | Voice quality that sounds human, not robotic | Primary (Edge TTS neural voices): MOS ≥ 4.3. Local fallback: MOS ≥ 4.0 in internal blind listening tests. Default voice preferred over eSpeak/Piper-medium by ≥ 90% of testers |
| G2 | Speech starts instantly | Hotkey to first audio: Edge TTS ≤ 800 ms p50, ≤ 1.5 s p95 on broadband. With fast start, never worse than local (≤ 400 ms warm, ≤ 1.5 s cold) |
| G3 | Minimal footprint | See the budgets in §10.1 |
| G4 | Works in any app, including terminals | "Read selection" works in ≥ 95% of the apps in the test matrix (§7.6) on GNOME, KDE, and Hyprland |
| G5 | Transparent, controllable privacy | Secrets, private windows, and user deny-lists never go to Microsoft or other third-party hosts (§8.8). One-click local-only mode. The first-run consent screen says that text is sent to Microsoft. No telemetry |
| G7 | Never silent | 100% of read requests produce speech. Remote failures fall back to local in ≤ 1.5 s with no user action |
| G8 | Free, and open wherever possible | $0 cost to the user, enforced in code (§8.6). The app and all local models are open source. **One deliberate exception:** the primary voice service, Edge TTS, uses proprietary Microsoft voices through an unofficial endpoint (§8.4a), chosen because the user's hardware has no GPU. Every other voice is open-weight with a permissive license |
| G6 | A pleasant listening experience for long text | Synced word and sentence highlighting, resume position, speed 0.5–3× without chipmunk artifacts |

### 3.2 Non-goals (v1)
- A full screen reader that replaces Orca, with navigation of UI controls and focus tracking.
- Speech-to-text or dictation.
- Voice cloning as a headline feature. It may appear later as an engine capability (§8.10), but ethics and consent UX are out of scope for v1.
- Editing documents, or an ebook library manager competing with Calibre.
- Mobile apps.

---

## 4. Target users and personas

| Persona | Description | Main jobs |
|---|---|---|
| **Dev Dana** | Software engineer who lives in a terminal and browser | Listens to long CLI/LLM output, logs, and README files while looking elsewhere. Reads docs pages aloud |
| **Student Sam** | University student with dyslexia | Listens to PDFs and EPUB textbooks with highlighting. Reads at 1.5–2× |
| **Researcher Rae** | Reads many papers | Listens to two-column PDFs without hearing headers, footers, citations, or hyphenation artifacts |
| **Commuter Chris** | Saves articles to listen to later | Sends web pages to a queue and listens while doing chores. Exports to audio |
| **Low-vision Lee** | Has reduced vision but does not need a full screen reader | Selects text anywhere and hears it. Needs large UI and keyboard control |
| **Polyglot Pat** | Reads in English plus one or two other languages | Expects the voice language to be detected automatically per passage |

---

## 5. User stories (prioritized)

**P0 (MVP)**
0. As a user without a GPU, I get high-quality neural voices (Microsoft Edge online voices) for free with no account or key. If the service is offline, blocked, or changes, reading continues in a similar local voice (Kokoro) without my doing anything. Optionally, I can add a personal GPU server later.
1. As a user, I select text in any app and press a global hotkey (default `Super+Alt+S`). The text is read aloud immediately.
2. As a user, I press the same hotkey again (or `Super+Alt+Space`) to pause or resume, and `Esc`-like `Super+Alt+X` to stop.
3. As a terminal user, I select text in my terminal and it reads cleanly, without box-drawing characters, ANSI noise, or prompt garbage.
4. As a user, I press "Read from cursor" (`Super+Alt+R`) and it reads from my caret or the last click position to the end of the document, page, or buffer.
5. As a user, I open a PDF/EPUB/MOBI/MD/TXT file (drag and drop, `speak-all open file.pdf`, or File > Open). It reads from the start or from any paragraph I click, and the current word is highlighted.
6. As a user, I can change speed (0.5–3×), voice, and volume, and skip forward or back by sentence or paragraph.
7. As a user, media keys and my desktop's media widget (MPRIS) control playback.

**P1**
8. As a browser user, I click the extension button or press a shortcut. It reads the main article content in the page, highlights each word, and auto-scrolls.
9. As a user, I paste a URL into Speak All and it extracts and reads the article in the reader window.
10. As a user, my position in every document is remembered and reading resumes there.
11. As a user, mixed-language text is read with the right voice per language.
12. As a user, I can add pronunciation fixes (for example, "kubectl → cube control" and "nginx → engine x").
13. As a researcher, the reader skips PDF headers, footers, page numbers, and (optionally) citations such as "[12]" and "(Smith et al., 2020)".

**P2**
14. Export a document to an audiobook (M4B with chapters, or MP3/Opus).
15. OCR for scanned PDFs and for images or screenshots ("read text in a selected screen region").
16. A listening queue across documents and URLs.
17. (P1) "Prepare for offline": pre-synthesize a whole document on my personal server in the higher-quality voice, for offline listening and export.
17b. One home GPU server voices every device in the household (multi-client `speak-all-server`).
18. Expose Speak All's voices to the rest of the system as a `speech-dispatcher` output module, so that Orca, Firefox's Web Speech API, and other apps also get natural voices.
19. macOS and Windows builds.

---

## 6. Functional requirements

### 6.1 Global invocation and controls
| ID | Requirement | Priority |
|---|---|---|
| F-1 | Configurable global hotkeys: Read Selection, Read From Cursor, Play/Pause, Stop, Faster, Slower, Next/Prev Sentence | P0 |
| F-2 | On Wayland, register hotkeys through `org.freedesktop.portal.GlobalShortcuts`. Where the portal is unavailable, show copy-paste instructions to bind `speak-all <command>` in the compositor (Hyprland/Sway/niri config, GNOME custom shortcuts) | P0 |
| F-3 | On X11, grab hotkeys natively (XGrabKey via x11rb) | P0 |
| F-4 | A CLI that controls everything: `speak-all read-selection`, `speak-all read-cursor`, `speak-all say "text"`, `echo text \| speak-all say -`, `speak-all open <file\|url>`, `speak-all pause\|resume\|stop\|faster\|slower` | P0 |
| F-5 | A tray icon (StatusNotifierItem) with play state, a quick voice/speed menu, and recent documents. It can be disabled | P0 |
| F-6 | An MPRIS2 player with title = first words of the text, plus position, seek, rate, and play/pause | P0 |
| F-7 | A small, unobtrusive floating "mini player" overlay (optional, off by default) that shows the current sentence with word highlighting | P1 |
| F-8 | A D-Bus API `org.speakall.Speaker1` for scripting and integrations | P1 |

### 6.2 Read selected text
| ID | Requirement | Priority |
|---|---|---|
| S-1 | Get the current selection from the focused app using the capture chain in §7.2, with no visible side effects such as clipboard clobbering or focus stealing | P0 |
| S-2 | Never overwrite the user's CLIPBOARD. If a fallback must use simulated copy, save and restore the clipboard contents for all MIME types, and only when the user has opted in | P0 |
| S-3 | Detect the source type (terminal, code editor, browser, document) and apply the matching text-cleaning profile (§6.6) | P0 |
| S-4 | If the selection is empty or stale (unchanged since the last read and older than N seconds), give gentle feedback (a soft tone plus a notification) instead of re-reading old text | P0 |
| S-5 | Selections longer than 2,000 characters automatically offer "Open in Reader" for highlighting and navigation, while playback continues | P1 |

### 6.3 Read from cursor to end
| ID | Requirement | Priority |
|---|---|---|
| C-1 | In AT-SPI-enabled apps (GTK, Qt, LibreOffice, Firefox, Chromium with accessibility on, VTE terminals), read `CaretOffset` → `CharacterCount` of the focused `Text` object. Continue into following text objects in document order (for example, paragraphs in a browser or LibreOffice) | P0 |
| C-2 | In terminals with remote-control APIs (kitty, WezTerm, tmux), get text from the cursor row or the selection anchor to the end of the screen and scrollback (§7.4) | P0 |
| C-3 | In browsers with the extension, read from the caret position, or the last-clicked point if there is no caret, to the end of the main content | P1 |
| C-4 | Inside Speak All's own reader, "read from here" works on any click or keyboard caret | P0 |
| C-5 | Opt-in fallback: simulate `Ctrl+Shift+End` → capture the selection → collapse the selection (`Left`). Off by default, with per-app allow-listing | P2 |
| C-6 | Read incrementally. Do not wait for megabytes of text: stream chunks from the source as they are captured | P1 |

### 6.4 Files
| ID | Requirement | Priority |
|---|---|---|
| D-1 | **PDF**: render with pdf.js and extract text from its text layer in reading order. Handle multiple columns, join hyphenated words across lines, and remove repeated headers/footers/page numbers by detecting text that repeats across pages | P0 |
| D-2 | **EPUB 2/3**: follow spine order, read chapter titles, skip optional footnote/endnote reading, respect `aria-hidden` and `epub:type="pagebreak"` | P0 |
| D-3 | **MOBI / AZW3 (KF8)**: DRM-free only. Parse through foliate-js (MOBI/KF8 support) in the reader, and use a Rust parser (`mobi` crate, or `libmobi` via FFI) for headless reading and export. Show a clear message for DRM-protected files | P0 |
| D-4 | **Markdown**: render to HTML (CommonMark + GFM). Read headings with a short pause, read lists naturally, and handle code blocks with a policy of announce, skip, or read (default "announce: code block, 12 lines") | P0 |
| D-5 | **TXT**: detect encoding (UTF-8/16, Latin-1 via chardet-like detection), rebuild paragraphs from hard-wrapped text, support very large files (≥ 50 MB) through streaming | P0 |
| D-6 | Synced highlighting of the current word (karaoke-style) and sentence, with auto-scroll that can be paused by scrolling manually and resumed with a "follow" button | P0 |
| D-7 | Table-of-contents navigation, search, and click-to-read-from-here | P0 |
| D-8 | Remember position per document (keyed by content hash, so moved or renamed files still resume) | P1 |
| D-9 | Additional formats: DOCX, ODT, HTML, FB2, CBZ (via OCR) | P2 |
| D-10 | OCR fallback for image-only PDF pages (Tesseract or a small ONNX OCR model), on demand, per page | P2 |
| D-11 | Export to audio: M4B with chapter markers, MP3, or Opus. Runs in the background at a lower priority | P2 |

### 6.5 Web pages
| ID | Requirement | Priority |
|---|---|---|
| W-1 | A Manifest V3 browser extension for Chromium-family browsers and Firefox | P1 |
| W-2 | Extract the main content with Mozilla Readability.js. Users can override with "read entire page" or "read selection" | P1 |
| W-3 | Highlight words and sentences in the page using CSS Custom Highlight API ranges, so the DOM is not modified, and auto-scroll the page | P1 |
| W-4 | Speech is produced by the native daemon over **Native Messaging**. If the daemon is not installed, use a degraded mode: Web Speech API voices, with a prompt to install the daemon | P1 |
| W-5 | Context menu: "Read selection", "Read from here", "Read this page", "Add page to queue" | P1 |
| W-6 | Paste a URL into the app: the daemon fetches the page (with a normal User-Agent and no cookies), extracts it with a Rust Readability port, and opens it in the reader. Pages that need JavaScript rendering fail clearly ("open in your browser and use the extension") | P1 |
| W-7 | Support PDFs opened in the browser's built-in viewer (Firefox pdf.js, Chrome PDF viewer) by fetching the PDF URL and opening it in the reader | P2 |

### 6.6 Text processing and normalization
This is where quality is won or lost. The TTS model sounds only as good as the text it receives.

| ID | Requirement | Priority |
|---|---|---|
| N-1 | Sentence segmentation that understands abbreviations (Dr., e.g., U.S.), decimals, ellipses, and quotes (use Unicode UAX #29 plus custom rules, or the `srx`/`sentencex`-style approach) | P0 |
| N-2 | Normalize numbers, dates, times, currency, units, ordinals, Roman numerals in headings, and version strings ("v2.3.1" → "version two point three point one") | P0 |
| N-3 | URLs and emails: read as "link to github dot com" (default) or skip, configurable | P0 |
| N-4 | **Terminal profile**: strip ANSI/OSC sequences and box-drawing, block, and braille characters. Collapse repeated characters ("=====" → pause). Shorten long paths ("/home/em/code/speak-all/src/main.rs" → "src slash main dot rs" or "main.rs"). Recognize prompts and skip them. Optionally summarize stack traces and long hashes ("hash a3f9…") | P0 |
| N-5 | **Code profile**: read identifiers naturally (split camelCase and snake_case, so "getUserId" → "get user id") and read symbols only when meaningful | P1 |
| N-6 | **Document profile**: join hyphenated line breaks, remove footnote markers, skip citation patterns (configurable), and expand common abbreviations | P0 |
| N-7 | Language identification per paragraph (whatlang/lingua) to pick the voice automatically | P1 |
| N-8 | User pronunciation lexicon: regex or word → replacement or IPA. Import and export as TOML | P1 |
| N-9 | Emoji: read the short name ("thumbs up") or skip, configurable | P1 |
| N-10 | Prosody hints: a pause after headings, list items, and paragraph breaks, and a slight emphasis on `<em>`/`<strong>` where the engine supports it | P1 |
| N-11 | Keep a position map from every normalized token back to the source character offsets. This is required for highlighting and for resuming | P0 |

### 6.7 Audio and playback
| ID | Requirement | Priority |
|---|---|---|
| A-1 | Output through PipeWire (native), with a PulseAudio/ALSA fallback via `cpal` | P0 |
| A-2 | Speed 0.5–3.0×. Use the model's native speed parameter in the range it handles well (Kokoro ≈ 0.8–1.3×), and above that a pitch-preserving time stretch (Sonic/WSOLA) for clean high-speed listening | P0 |
| A-3 | Pipelined synthesis: synthesize sentence N+1 (and N+2) while N plays. Start playback after the first short chunk. Split the first sentence at a clause boundary if it is long, to get fast time-to-first-audio | P0 |
| A-4 | Gapless, click-free joins between chunks (short crossfades and natural pauses inserted by punctuation class) | P0 |
| A-5 | Duck or pause on other audio: optional. Auto-pause when a call starts (PipeWire role-based), P2 | P2 |
| A-6 | Loudness normalization across voices and engines (target −16 LUFS) | P1 |
| A-7 | Sentence-level seek and skip: ←/→ for a sentence, Shift+←/→ for a paragraph | P0 |

### 6.8 Settings and voices
| ID | Requirement | Priority |
|---|---|---|
| V-1 | Voice manager: list installed voices with sample playback, download more on demand (with checksums and a license display per voice) | P0 |
| V-2 | Default voice per language, with optional per-source overrides (for example, a different voice for terminal than for books) | P1 |
| V-3 | Routing profiles: **Best quality** (default: Edge TTS → local), **Private** (personal server if any → local, never Microsoft), **Low latency** (local first, Edge for documents), **Local only** (Kokoro) | P0 |
| V-3b | Remote setup: Edge TTS voice browser with previews (400+ voices, 100+ locales), optional personal server pairing (mDNS, QR, or URL + token), a paired local voice per remote voice | P0 |
| V-3c | Free-quota meter for any optional free hosted source (used / cap / reset time). Caps set below free limits by default (§8.6) | P1 |
| V-3d | Privacy rules: secret detection, private windows, per-app and per-domain rules, local-only toggle (§8.8) | P0 |
| V-3e | Status indicator for the active path (☁ remote / ⌂ local), with an optional switch cue | P0 |
| V-4 | Config in `~/.config/speak-all/config.toml`, editable by hand and fully reflected in the UI | P0 |

---

## 7. Text capture architecture (the hard problem)

### 7.1 Design principle
Use a **chain of capture strategies**, ordered by how reliable and non-intrusive each one is. Each strategy has a cheap `available()` probe and a `capture()` method with a timeout. The chain runs until one strategy returns non-empty text. The result records its provenance (strategy + app), which picks the cleaning profile and appears in debug logs.

### 7.2 "Read selection" chain (Linux)

| Order | Strategy | Works on | Notes |
|---|---|---|---|
| 1 | **Browser extension** (if the focused window is a browser with the extension connected) | All browsers with the extension | Best fidelity. Supports highlighting in the page |
| 2 | **Terminal integration** (kitty `kitten @ get-text --extent selection`, WezTerm `wezterm cli get-text` / Lua, tmux `show-buffer`/copy-mode) | kitty, WezTerm, tmux | Detected by focused window class or `$TERM_PROGRAM`. Needs remote control enabled. Speak All offers one-click setup |
| 3 | **PRIMARY selection** via a data-control protocol (`ext-data-control-v1` or `zwlr_data_control_manager_v1`) | KDE Plasma 6, wlroots compositors (Sway, Hyprland, river, labwc), niri, COSMIC | Reads PRIMARY without focus and without side effects. Primary selection support has had compositor bugs (for example, KDE bug 511659), so it needs a matrix test per release |
| 3b | **PRIMARY on X11** via x11rb `ConvertSelection` | All X11 sessions and XWayland apps | Reliable |
| 4 | **AT-SPI** `Text.GetSelection` + `GetText` on the focused accessible | GTK3/4, Qt5/6 with a11y bridge, LibreOffice, Firefox, Chromium (`--force-renderer-accessibility` or a11y auto-enabled), VTE terminals (GNOME Terminal, Ptyxis, Tilix), Konsole | Main path on **GNOME**, where Mutter does not expose data-control to ordinary clients. Requires `org.a11y.Status.IsEnabled`, which Speak All can toggle with consent |
| 5 | **GNOME Shell companion extension** (optional, tiny) that exposes `St.Clipboard` PRIMARY over D-Bus | GNOME Shell | Covers GNOME apps without good a11y (Electron apps, some XWayland cases) |
| 6 | **Simulated copy** (`Ctrl+C`, or `Ctrl+Shift+C` in terminals) via the RemoteDesktop portal / uinput, with full clipboard save and restore | Anywhere | **Opt-in only.** Intrusive and racy. Last resort |

Timeout budget: the whole chain must finish in ≤ 150 ms (p95). Strategies 1–4 usually take < 20 ms.

### 7.3 "Read from cursor" chain
1. Browser extension: `document.caretPositionFromPoint` / Selection `focusNode` → a Range to the end of the Readability container (or the body).
2. AT-SPI: `CaretOffset` → `GetText(caret, -1 / CharacterCount)` on the focused text object. Then walk forward through siblings and following accessibles in document order (the Collection interface `GetMatchesFrom`), so a web page or LibreOffice document continues past the current paragraph. Handle the edge cases: the caret at the end of the text, and `-1`/`-2` offset conventions that differ by toolkit.
3. Terminals (§7.4).
4. Speak All reader: native.
5. Opt-in keystroke fallback (C-5).

### 7.4 Terminal support in detail
Terminals are a first-class target. Behavior per terminal:

| Terminal | Selection | From cursor to end | Mechanism |
|---|---|---|---|
| kitty | ✔ | ✔ | `kitten @ get-text --extent all --add-cursor` (or `last_cmd_output` with shell integration), then slice at the cursor. Bonus: "read last command output" |
| WezTerm | ✔ | ✔ | `wezterm cli get-text --start-line N` with the cursor row from `wezterm cli list --format json`, or the Lua `pane:get_text_from_region` |
| tmux (any terminal) | ✔ | ✔ | `capture-pane -p -J -S <cursor_y> -E -`. Copy-mode cursor via `#{copy_cursor_y}`. `-J` joins wrapped lines |
| GNOME Terminal / Ptyxis / Tilix (VTE) | ✔ | ✔ | AT-SPI (VTE exposes a Text interface with caret) |
| Konsole | ✔ | ◐ | AT-SPI for the selection. Cursor-to-end is limited, so fall back to D-Bus `getAllDisplayedText`-style methods where available |
| Alacritty, foot, Ghostty | ✔ | ◐ | PRIMARY selection. Cursor-to-end only through tmux, or "select-to-end" keyboard flows |
| VS Code / Electron terminals | ✔ | ✗ (v1) | PRIMARY/simulated copy. Cursor-to-end via a VS Code extension later (P2) |

**Special terminal feature: "Read last command output"** (P1). With kitty/WezTerm shell integration (OSC 133 prompt marks), Speak All can read only the output of the last command. This is ideal for long build logs or LLM CLI answers.

### 7.5 Wayland realities and mitigations
- **There is no global key grabbing on Wayland** → GlobalShortcuts portal (GNOME 48+, KDE, Hyprland via xdg-desktop-portal-hyprland), with a CLI fallback that the user binds in the compositor.
- **Clipboard and PRIMARY access needs focus on GNOME** → AT-SPI first, with the optional GNOME Shell extension.
- **Synthetic input is restricted** → the RemoteDesktop portal (requires one-time user consent), used only for opt-in fallbacks.
- **Flatpak sandboxing**: AT-SPI works over the a11y bus (needs `--talk-name=org.a11y.Bus`). Terminal CLIs need `flatpak-spawn --host`. We will provide a native package (deb/rpm/AUR) as the primary channel, plus a Flatpak with documented permissions.

### 7.6 Compatibility test matrix (release gate)
Desktop environments: GNOME (latest two releases), KDE Plasma 6.x, Hyprland, Sway, X11 (XFCE/Cinnamon).
Apps: Firefox, Chromium, Chrome, VS Code, Obsidian (Electron), LibreOffice Writer, GNOME Text Editor, Kate, Evince/Papers, Okular, Thunderbird, Slack/Discord (Electron), kitty, WezTerm, Alacritty, foot, GNOME Terminal/Ptyxis, Konsole, Ghostty, tmux inside each.
Pass criterion: ≥ 95% of the cells succeed for "read selection". "Read from cursor" support is documented per cell.

---

## 8. Voice engine strategy: Edge TTS first, open-source local fallback, always free

### 8.1 Principles
1. **Open models, with one deliberate exception.** Every local voice, and every personal-server voice, comes from an **open-weight model with a published permissive license** (Apache-2.0, MIT, CC0, CC BY). **Exception, by product decision (2026-12-08):** the target hardware has no GPU, so the **primary** voice is **Edge TTS** (free Microsoft neural voices, §8.4a). Paid proprietary services (ElevenLabs, Azure Speech API, Google, Cartesia, OpenAI, Speechify) remain **not supported**.
2. **Free of cost only.** Speak All never uses an endpoint that can bill the user. The remote sources are (a) **Edge TTS**, which has no account or billing at all, (b) **the user's own hardware**, and (c) optional **free tiers**, with hard local caps that stop **before** any limit that could cause charges.
3. **Quality first, never silent.** The best-sounding free voice goes first (Edge TTS by default). The local engine is the guaranteed fallback for offline use, outages, a blocked or changed Edge endpoint, latency misses, and privacy rules.

The status indicator shows the path: "☁ Edge · en-US-AvaMultilingualNeural", "☁ Home GPU · Qwen3-TTS", or "⌂ Local · Kokoro".

### 8.2 Why remote first
Small models such as Kokoro-82M run on a laptop CPU and sound good, but the voices that sound **clearly better** for long-form narration need either a datacenter (Edge TTS) or a **GPU** (Qwen3-TTS 1.7B, VoxCPM2 2B). On a machine **without a GPU**, Edge TTS is the only free way to get that quality. It also keeps the laptop light: no inference on the CPU, so the battery stays cool.

### 8.3 Remote source landscape (open models, $0)

| Source | Models (license) | Cost | Limits | Timestamps | Quality vs local Kokoro | Verdict |
|---|---|---|---|---|---|---|
| **Edge TTS**: Microsoft Edge "Read Aloud" online voices, through an open-source client protocol (as in edge-tts / msedge-tts) | Microsoft Azure neural voices (**proprietary**) | $0. No account, no key, no billing | Undocumented. Unofficial endpoint. Throttling and blocking possible. Requires a rotating `Sec-MS-GEC` token and an Edge version string | ✔ `WordBoundary` events (offset and duration) | **Higher**: near-human, 400+ voices, 100+ locales | **Primary** (product decision: no GPU). Unofficial, so local fallback is mandatory |
| **Personal server**: user's own GPU desktop or home server, on the LAN or over Tailscale/WireGuard, running `speak-all-server` | **Qwen3-TTS** 0.6B/1.7B (Apache-2.0, ungated, verified), **VoxCPM2** (Apache-2.0, ungated, verified), Kokoro on GPU (Apache-2.0). *Opt-in only:* Orpheus 3B (see §8.16) | $0 (hardware the user already owns) | None. Limited only by the GPU | ✔ The server returns word timings (model durations or a built-in aligner) | **Higher** (0.6B–2B models) | **The only remote source in the default chain**. Best quality, private, unlimited |
| **Groq**: `canopylabs/orpheus-v1-english`, `orpheus-arabic-saudi` | **Not open**: Canopy Labs has published no weights for these "v1" models on Hugging Face (only `orpheus-3b-0.1-*`) | Free plan exists, but its TTS limits were not visible. The published table gives **Developer-plan base** limits of 10 RPM, 100 RPD, 1.2K TPM, 3.6K TPD. Paid rate $22 per 1M chars (English) | **200 characters per request**, WAV only, Preview | ✗ | Higher (English) | **Excluded**: fails the open-model rule. It would also be too small for real reading (≤ 100 short requests a day) |
| **gTTS**: Google Translate's text-to-speech endpoint, through the protocol used by the open-source `gTTS` library (MIT) | Google Translate voices (**proprietary**) | $0. No account, no key | Undocumented. Unofficial. About 100 characters per request (the library splits text). Frequent `429 Too Many Requests` under load | ✗ (MP3 only) → local alignment (§8.9) | **Lower for English** (older, flatter voice). Useful for **languages Kokoro and Piper lack** | **Secondary remote** for language coverage, after Edge (§8.4b) |
| **Cloudflare Workers AI**: MeloTTS | MeloTTS (MIT) | Free daily allocation (10,000 neurons/day shared across all models) | Daily neuron cap. Paid overage only on the Workers Paid plan | ✗ | **Lower or similar** | **Not in the default chain** (no quality gain). Listed only as an optional remote for very weak devices |
| **Hugging Face**: Inference Providers / Spaces | Kokoro, Qwen3-TTS, and others | Free credits for free accounts reportedly removed around Oct 2026 (unverified). ZeroGPU quota mainly for PRO | Unpredictable. Spaces sleep and queue | ✗ | Varies | **Excluded from v1**. Users may point a "Personal server" adapter at their **own** free CPU Space running Kokoro-FastAPI (no quality gain, but it offloads weak laptops) |
| Free notebook GPUs (Colab, Kaggle) | Any | Free | Session limits. Terms restrict running persistent servers | — | — | **Not supported** (terms and reliability) |

*Limits and licenses for free tiers change often. M0 verifies them, and the app reads each provider's live limits where an API exposes them.*

### 8.4 Decision
**Default routing chain:** `Edge TTS → local Kokoro`, with **gTTS** inserted before local **only for languages that have no good local voice** (`Edge → gTTS → local` for, say, Bengali or Swahili). If a personal GPU server is paired, the user chooses where it sits (the default puts it before Edge for privacy: `personal → edge → local`).

| Tier | Default | Why |
|---|---|---|
| **Primary: Edge TTS** | `en-US-AvaMultilingualNeural` / `en-US-AndrewMultilingualNeural` (multilingual neural voices), with per-language defaults | Best free quality without a GPU. Native word timings. Very wide language coverage |
| **Secondary: gTTS** (language coverage) | Used when Edge is unavailable **and** the text's language has no Kokoro or permissive Piper voice. The user can also make it a general second tier (`edge → gtts → local`) | Free and covers many languages, but sounds below Kokoro for English, so it is not the general fallback |
| **Optional remote: Personal server** | `speak-all-server` with **Qwen3-TTS 1.7B** (10 languages, Apache-2.0) as the default, **VoxCPM2** (30 languages, Apache-2.0) as the alternative | Best verified-open quality, unlimited, private, $0 |
| **Other free hosted** | None in the default chain (§8.3, §8.15). Optional: the user's own free CPU host (Oracle Always Free / HF CPU Space) running `speak-all-server` with Kokoro, only to offload weak devices | — |
| **Local fallback** | **Kokoro-82M int8 ONNX** (Apache-2.0). Eco: Kokoro with fewer threads and smaller chunks. Extra languages: Piper voices with **CC0 / CC BY** datasets only | Works offline, good quality, guaranteed |
| **Local "Studio"** (optional) | Qwen3-TTS / VoxCPM2 on the same machine if it has a GPU | Same quality as the personal server, without a network |

Users without a GPU get **Edge TTS** by default, and **local Kokoro** whenever Edge is unavailable or not allowed. Speak All works fully without any remote source.

### 8.4a Edge TTS adapter (primary)
**How it works.** Speak All includes its own Rust implementation of the Edge Read Aloud WebSocket protocol, following the open-source clients (edge-tts in Python, msedge-tts in Rust), whose licenses are checked before any code is reused:
- Connect to `wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1` with the public `TrustedClientToken`, a **`Sec-MS-GEC`** token (SHA-256 over the current time window plus the client token, rotating every 5 minutes), and a **`Sec-MS-GEC-Version`** that matches a current Edge release.
- Send `speech.config` (output format such as `audio-24khz-48kbitrate-mono-mp3`, and `wordBoundaryEnabled: true`), then an SSML request with one voice and `<prosody rate pitch volume>`. Microsoft limits custom SSML, so only these elements are used.
- Receive streamed MP3 audio frames and `audio.metadata` messages with `WordBoundary` offsets and durations (100-ns ticks), mapped to source offsets through the position map (N-11).

**Operating rules**
| Rule | Detail |
|---|---|
| Chunking | Split at sentence or paragraph boundaries, at most ~3,000 characters per request (well under the ~4 KB limit that clients use). The first request is a short clause, for a fast start |
| Politeness | One WebSocket at a time per user. Look-ahead of 2–3 chunks (~20–30 s of audio). No parallel bursts. Requests are cancelled on stop or seek. Backoff on errors. These rules keep the load like a single Edge browser reading aloud |
| Speed | Native `rate` up to about +50% for natural prosody. Above that, local pitch-preserving time-stretch (A-2) |
| Protocol constants | The Edge version string, client token, and endpoint are kept in a small **signed JSON file** served from the project's GitHub Pages and checked daily, so a Microsoft change can be fixed without an app release. Built-in defaults are used if the fetch fails |
| Breakage detection | HTTP 403 or 429, handshake failures, or empty audio on 2 consecutive requests → Edge is disabled for 30 minutes (circuit breaker), the router uses local Kokoro, and a one-time notice says "Online voice unavailable, using offline voice". Speak All checks for updated protocol constants immediately |
| Voice list | Fetched from the public voices-list endpoint, cached for 7 days. Each voice is paired with a local Kokoro or Piper voice (gender, locale) |
| Packaging | The Edge adapter is a separate optional module (`speak-all-edge`). Distributions that object to unofficial endpoints can ship without it, and the app still works through local Kokoro |

**Risks accepted by this decision** (see §13): the service is unofficial and undocumented, may be throttled, changed, or blocked at any time, its terms do not clearly allow third-party use, and text is processed by Microsoft. The design keeps the product fully functional without Edge.

### 8.4b gTTS adapter (secondary, language coverage)
**What it is.** gTTS is an MIT-licensed Python library that calls Google Translate's text-to-speech endpoint. Speak All does **not** embed Python: it implements the same HTTP request in Rust (`reqwest`), following gTTS's behavior. As with Edge, the voices are proprietary and the endpoint is unofficial and undocumented.

| Aspect | Detail |
|---|---|
| Quality | Clear, but older and flatter than Edge neural voices. For English, rated **below** local Kokoro in our expectation (to be confirmed in M0). Its value is **language breadth** |
| Chunking | Short requests (the library tokenizes to about 100 characters at punctuation). Speak All batches requests for one sentence and concatenates the MP3 segments with short crossfades |
| Speed | The endpoint offers normal and "slow" only. Every other rate uses local time-stretch (A-2) |
| Accents | Regional variants through the Google domain (for example, `com.au`, `co.uk`, `co.in`), as in gTTS's `tld` option |
| Timestamps | None. Use syllable-based estimation, refined by the local forced aligner (P1, §8.9) |
| Rate limiting | `429` responses are common under heavy use. Pacing: 1 request in flight, ≥ 300 ms between requests, a look-ahead of 2 sentences, a circuit breaker of 15 min after 2 consecutive 429s |
| Packaging | A separate optional module (`speak-all-gtts`), like `speak-all-edge` |
| Privacy | Same third-party rules as Edge (§8.8): no secrets, no private windows, consent at first use ("Text is sent to Google") |

### 8.5 `speak-all-server` (companion, open source)
A small server for the user's own GPU machine. It is part of the Speak All project, licensed like the app.
- Ships as a container image (CUDA / ROCm) and a native binary. One command: `speak-all-server --model qwen3-tts-1.7b`.
- API: OpenAI-compatible `POST /v1/audio/speech` (so it also works with other tools), plus a **streaming WebSocket** endpoint that returns Opus/PCM frames **with word timings**.
- **Pairing**: the desktop app finds the server through mDNS on the LAN, or the user scans a QR code or pastes a URL plus a token. Traffic uses TLS with a pinned certificate or runs over Tailscale/WireGuard. No accounts and no third parties.
- Supports multiple clients, so one home server can voice every laptop in the household.
- Also accepts any existing **OpenAI-compatible server** that runs an open model (for example, Kokoro-FastAPI, LocalAI, vLLM-Omni) through the generic adapter. Without timestamps, those get local alignment.

### 8.6 Free-only guarantee (cost safety)
| Rule | Implementation |
|---|---|
| No adapters for paid APIs | Not compiled in. The only proprietary adapter is Edge TTS, which has no account or billing mechanism at all, so it cannot cost money |
| Local quota ledger per free provider | Counts requests, tokens, and characters per minute and per day (in UTC or the provider's reset time). The default cap is **80% of the published free limit** |
| Stop before limits | At the cap, or on the first 429 or quota response, the provider is paused until reset and the router moves to the next tier |
| No path to overage | Setup tells the user to use a **free-plan** key or organization with no billing attached. If a provider API shows that billing is enabled (where detectable), Speak All warns and keeps the hard daily cap. For Cloudflare, the hard cap stays below 10,000 neurons/day |
| No hidden network use | Look-ahead for free hosted sources is limited to the next 1–2 sentences, so quota is not spent on audio the user never hears |
| Quota-aware routing | Free hosted quota is **reserved for short reads** (hotkey selections ≤ 2,000 chars). Documents and books go to the personal server or to local, so free quota is never used up in the first minutes of a book |

### 8.7 Routing and fallback policy
The router decides per *chunk* (a sentence or clause group) and is sticky per *session*.

| Trigger | Detection | Action |
|---|---|---|
| Offline or server unreachable | NetworkMonitor portal, mDNS gone, TCP/TLS failure | Next tier immediately. Personal server health is probed every 30 s while it is in use |
| gTTS rate-limited | 2 consecutive 429s | gTTS circuit breaker for 15 min. Local voice, or the closest-language local voice |
| Edge endpoint blocked or changed | 403 / handshake failure / empty audio twice (§8.4a) | Edge circuit breaker for 30 min. Fetch updated protocol constants. Local Kokoro continues |
| Slow first audio | No audio after **1,200 ms** for the first chunk (configurable. Edge usually answers in < 800 ms. A LAN server in < 300 ms) | Fast start: first sentence plays locally, remote continues with the next chunks |
| Buffer starvation | Look-ahead < 3 s and the remote is slower than real time (slow network, Edge throttling, or a GPU busy with a game) | Next chunk plays locally. Return at the next paragraph after 2 healthy chunks |
| Free quota cap reached / 429 | Local ledger or provider response | Provider paused until reset. Notification "Free quota used for today, using local voice" |
| Errors (5xx, WebSocket drop) | Backoff 0.5 s, 1 s, 2 s, then a circuit breaker for 60 s | Next tier |
| Privacy rule | §8.8 | Local (or the personal server, if marked trusted) |

**Voice continuity.** Every remote voice has a **paired local voice** (similar gender, age, accent). Switches happen only at sentence or paragraph boundaries, with loudness matching (−16 LUFS) and hysteresis.

**Look-ahead.** Edge TTS: 2–3 chunks (~20–30 s). Personal server: 20–30 s. Other free hosted: 1–2 sentences (§8.6). Requests are cancelled on stop or seek.

### 8.8 Privacy routing
| Source of text | Personal server (trusted by default, user-owned) | Edge TTS (Microsoft), gTTS (Google), and any other third-party host |
|---|---|---|
| Detected secrets (API keys, tokens, private keys, JWTs, passwords, high-entropy strings) | Allowed only if the server is marked trusted (default: yes, over LAN/VPN) | **Never**. Local, or redacted as "secret" |
| Private/incognito windows, password managers, banking domains | Allowed if trusted | **Never** |
| Terminal text | Allowed | **Allowed by default, with secret detection always on** (so terminals get the primary voice). The user can switch terminals to local in one click (see open question 8) |
| User per-app and per-domain deny-lists, local-only toggle (`Super+Alt+P`) | Respected | Respected |

The first-run consent screen says plainly: "Online voices are provided by Microsoft through the Edge Read Aloud service. Text you listen to is sent to Microsoft. Secrets and private windows are always read offline." It also offers **Private** mode (never Microsoft) as an equal choice.

### 8.9 Timestamps and highlighting
- **Edge TTS**: native `WordBoundary` events (word offset and duration), with ≤ 50 ms drift expected. Sentence boundaries come from our own segmentation.
- **Personal server**: returns word timings from model durations or a built-in CTC aligner on the GPU.
- **Free hosted (no timestamps)**: P0, estimate from syllable counts, then refine with silence detection. **P1: a tiny local forced aligner** (CTC, ONNX, ≤ 30 MB, runs in < 5% of real time on CPU) for ≤ 80 ms drift.
- **Local Kokoro**: phoneme durations.

### 8.10 Engine adapter interface
`capabilities()` (languages, voices, sample rate, speed range, timestamps, streaming, `location: local|personal|free_hosted|edge|gtts`, `model_license` (`proprietary-edge` and `proprietary-gtts` are allowed only for those two adapters), `free_limits`), `synthesize(chunk, voice, opts) → Stream<AudioFrame + WordTimings?>`, `warmup()` (remote: open the connection. Local: load the model), `unload()`, `health()`, `quota()`.
Adapter registry policy: `model_license` must be on the open-license allow-list (the Edge and gTTS adapters are the two named exceptions), and `location=free_hosted` adapters must declare free limits. Otherwise the adapter is refused at load time.

### 8.11 Text normalization by path
- Edge TTS and larger remote models (Qwen3-TTS, VoxCPM2) handle numbers and dates well. Send cleaned text (profiles, citation skipping, lexicon) and skip number expansion.
- Local small models: full normalization (N-2).
- Model control tags (for example, Orpheus `<laugh>` if the opt-in plugin is used, or instruction prompts for Qwen3-TTS) are never injected from untrusted text. Literal tags in the source text are escaped.

### 8.12 Audio cache
- Cache remote audio (Edge TTS and personal server) per `(source, model, voice, settings, chunk_hash)` as Opus in an LRU of 2 GB (`~/.cache/speak-all/audio`). Re-reads, seeks, and resumes reuse it, which saves free quota and works offline in the higher-quality voice.
- **"Prepare for offline"** (P1): pre-synthesize a whole document with **Edge TTS** (at the normal polite pace, in the background) or on the **personal server**, then listen anywhere offline in the high-quality voice. This doubles as audiobook export (D-11).
- Hotkey-read audio is cached in memory only, by default.

### 8.13 Local engines
| Model | Size | License | Role |
|---|---|---|---|
| **Kokoro-82M int8** | ~80 MB | Apache-2.0 | Default local voice and fallback. ~1.6× real time even in fp32 on CPU in one independent benchmark, faster with int8 |
| Kitten TTS 2 | 15M–1.7B | **Stellon Labs Community License** (not open source: commercial use capped at $1M revenue or funding, registration and attribution required, no training on outputs). Code is Apache-2.0 | **Excluded** |
| Piper voices | 20–60M each | Engine GPL-3.0-or-later. **No license grant for voices**: each MODEL_CARD names only its dataset license. `lessac` (and voices fine-tuned from it) is **research-only** | **Only voices whose dataset chain is CC0 / CC BY** (for example, `en_US-hifi_tts_92`, `nl_BE-rdh`). Project is seeking maintainers |
| Pocket TTS (Kyutai) | ~100M | Code MIT, **weights CC BY 4.0** (attribution required), **gated** on HF. Voices vary: CC0 / CC BY 4.0, but `expresso` and `ears` voices (for example, *cosette*, *jean*) are **CC BY-NC** | Candidate only, with **CC0/CC BY voices only**. Latency claims disputed. Benchmark in M0 |
| Supertonic 3 | ~99M | **OpenRAIL-M** (BigScience, use-based restrictions that must be passed downstream) | **Excluded**: not a permissive open license |
| Qwen3-TTS / VoxCPM2 | 0.6–2B | **Apache-2.0**, ungated (verified) | "Studio" local plugin on GPU machines, and the personal-server models |
| Chatterbox | 0.35–0.5B | MIT | **Excluded**: the GitHub README says it has been "retired research" with no maintenance since August 2026 |
| MeloTTS | small | MIT | Allowed. Quality below Kokoro, so it is not used by default |

The local model downloads in the background during first run (~100 MB), so the fallback exists before the network first fails. When a remote source is healthy, the model stays unloaded. It is pre-warmed when remote health degrades.

### 8.14 G2P / phonemization (local path)
Kokoro needs phonemes. Option (a) misaki + espeak-ng gives the best quality but is **GPL-3.0**. Option (b) a lexicon plus a small neural G2P is fully permissive. Ship (b) if it reaches quality parity in M0, otherwise license the app GPL-3.0. Either option is open source.

### 8.15 License and limits verification (checked 2026-12-08 against official pages)

| Model / service | Declared license (source) | Gated? | Findings | Status in Speak All |
|---|---|---|---|---|
| **Edge TTS voices** (Microsoft) | **Proprietary** service. Client libraries are open source (edge-tts: listings disagree between LGPL-3.0 and MIT, so check the repo. msedge-tts: check the repo) | No account | Unofficial, undocumented endpoint. No published terms that allow third-party use. Rotating `Sec-MS-GEC` token | ⚠️ **Primary, by explicit product decision** (no GPU). Separate optional module. Local fallback mandatory |
| **gTTS** (Google Translate voices) | **Proprietary** service. The `gTTS` client library is MIT (reimplemented in Rust, not bundled) | No account | Unofficial, undocumented endpoint. No published terms for third-party use. Rate-limited (429) | ⚠️ **Secondary, by explicit product decision**, for language coverage. Separate optional module |
| **Kokoro-82M** | Apache-2.0 (HF card) | No | Trained on permissive or non-copyrighted data. Some voices list CC BY training data (Japanese: Koniwa CC BY 3.0. French `ff_siwis`: SIWIS CC BY 4.0), so ship attributions | ✅ Default local voice |
| **Qwen3-TTS** (0.6B/1.7B) | Apache-2.0 (HF + GitHub) | No | No use restrictions. Built-in speakers have no separate license | ✅ Default personal-server model |
| **VoxCPM2** | Apache-2.0 (HF) | No | The card forbids impersonation and fraud and asks to label AI content (guidance, not license terms) | ✅ Personal-server alternative |
| **MeloTTS** | MIT (GitHub) | Not checked | Lower quality | ✅ Allowed, not default |
| **Orpheus 3B 0.1** (`canopylabs/orpheus-3b-0.1-ft`) | Apache-2.0 on the HF card. **Base: Llama-3.2-3B-Instruct (Llama 3.2 Community License)** | **Yes** | The card does not mention the Llama obligations: "Built with Llama" attribution, "Llama" name prefix for derived models, a license for products with more than 700M MAU. Has a misuse clause | ⚠️ Opt-in plugin only, with a notice. Needs a legal check |
| **Groq `orpheus-v1-english` / `orpheus-arabic-saudi`** | Not stated. **No published weights** (Canopy Labs' HF org lists only `orpheus-3b-0.1-*` and research releases) | — | Not open-weight. 200 chars per request, WAV only, Preview. The rate-limit table (Developer-plan base) shows 10 RPM / 100 RPD / 1.2K TPM / 3.6K TPD. Free-plan TTS limits were not visible on the page. Paid: $22 per 1M chars (EN), $40 (AR). Data: no retention by default, up to 30 days for abuse monitoring, ZDR eligible, stored in US GCP | ❌ Excluded (not open) |
| **Kitten TTS 2** | Code Apache-2.0. **Models: Stellon Labs Community License** | No | Commercial use only under $1M revenue or funding, registration, "Powered by KittenML" attribution, no training on outputs. Older 0.x model licenses not checked | ❌ Excluded |
| **Pocket TTS** | Code MIT. **Weights CC BY 4.0** | **Yes** | Per-voice licenses: CC0 / CC BY 4.0, but `expresso` and `ears` voices are **CC BY-NC** (non-commercial) | ⚠️ Candidate. CC0/CC BY voices only |
| **Piper** | Engine **GPL-3.0-or-later**. Voices: no license grant, only dataset licenses in each MODEL_CARD | No | `lessac` dataset is research-only, so it and its fine-tunes are excluded. Seeking maintainers | ⚠️ Only voices with CC0/CC BY dataset chains |
| **Chatterbox** | MIT | No | GitHub README: retired, not maintained since August 2026 | ❌ Excluded |
| **Supertonic 3** | **OpenRAIL-M** (BigScience, Aug 2022) | No | Use-based restrictions (impersonation, undisclosed machine-generated content, and more) that must be passed downstream | ❌ Excluded |

**Rule enforced in code:** a model or voice loads only if its manifest license is on the allow-list (Apache-2.0, MIT, CC0-1.0, CC-BY-4.0). For CC BY, attribution is shown in **About → Voices**. Anything else must be an explicit, user-enabled plugin with a license notice.

**Not yet verified:** Groq's Free-plan TTS limits (the page tab did not load, but this is moot because the model is excluded), Groq's Services Agreement, StyleTTS2's license (Kokoro's base, believed MIT), Kitten 0.x model licenses, and Oracle Always Free VM specs.

### 8.16 Free resources catalog (what Speak All uses, all $0)
| Need | Free resource | Notes |
|---|---|---|
| Best free voice without a GPU (primary) | **Edge TTS** (Microsoft Edge Read Aloud voices) | No account or key. Unofficial, with local fallback (§8.4a) |
| Free voices for rare languages | **gTTS** (Google Translate voices) | No account or key. Unofficial. Rate-limited (§8.4b) |
| Best-quality open voice | **User's own GPU machine** running `speak-all-server` (Qwen3-TTS, VoxCPM2) | Unlimited. Desktop gaming GPUs with ≥ 6–8 GB VRAM are probably enough for 0.6–1.7B models (verify in M0) |
| Always-on server for weak laptops (CPU, Kokoro-class quality) | **Oracle Cloud Always Free** Ampere A1 VM (reported 4 OCPU / 24 GB, verify), or a **free Hugging Face CPU Space** running Kokoro-FastAPI behind `speak-all-server` | No quality gain over local Kokoro. Offloads CPU and battery on old or low-power devices. Spaces sleep when idle (cold start) |
| Optional multilingual remote | **Cloudflare Workers AI** free daily allocation, MeloTTS (MIT) | Hard cap below the free allocation. Not in the default chain |
| Private networking to the home server | **Tailscale** free personal plan, or self-hosted **WireGuard/Headscale** | No port forwarding. End-to-end encrypted |
| Model and voice hosting (downloads) | **Hugging Face Hub** (open model repos), **GitHub Releases** | Pinned revisions and sha256 |
| Web article extraction | Local (Readability, Rust port) | No paid scraping APIs |
| OCR (P2) | **Tesseract** (Apache-2.0), or a small open ONNX OCR model, locally | No cloud OCR |
| CI, builds, releases | **GitHub Actions** (free for public repos), **Flathub**, **AUR**, **openSUSE Build Service / Launchpad PPA** | |
| Browser extension distribution | **Firefox AMO** (free). **Chrome Web Store** has a one-time $5 developer fee. Free alternative: unpacked or self-hosted install for Chromium users, or ask a community maintainer to publish | The only non-zero cost in the project. It is a developer cost, not a user cost |
| Translations | **Weblate** (free hosting for open-source projects) | |

---

## 9. System architecture

### 9.1 Component overview

```
┌────────────────────────────── user session ───────────────────────────────┐
│                                                                            │
│  Browser ──(Native Messaging)──► speak-all-nmh ─┐                          │
│  extension (MV3)                                 │ unix socket             │
│                                                  ▼                          │
│  CLI `speak-all` ─────────────► ┌──────────── speakd (Rust daemon) ──────┐ │
│  Hotkeys (portal / X11) ──────► │  Capture chain │ Text pipeline         │ │
│  Tray (SNI) / MPRIS ◄─────────► │  (AT-SPI, data-│ (clean, normalize,    │ │
│  D-Bus API ◄──────────────────► │  control, X11, │  segment, lang-ID,    │ │
│                                 │  terminals)    │  position map)        │ │
│                                 │        ▼                               │ │
│                                 │  Privacy rules → Router (health, free │ │
│                                 │  quota ledger, latency, breakers)     │ │
│                                 │     ├─► Remote adapters: Edge TTS     │ │──► Microsoft Edge
│                                 │     │   (primary), personal server    │ │    TTS / personal
│                                 │     │   (speak-all-server, optional    │ │    GPU server /
│                                 │     │                                 │ │    free tiers
│                                 │     └─► Local adapters (ONNX Runtime: │ │
│                                 │         Kokoro, Piper CC voices)     │ │
│                                 │  Audio cache (Opus LRU) │ Quota meter │ │
│                                 │        ▼                               │ │
│                                 │  Audio: time-stretch → PipeWire       │ │
│                                 └────────────────────────────────────────┘ │
│                                         ▲  events (word/sentence ticks)    │
│                                         │                                   │
│   Reader window (on-demand process: Tauri v2 / system WebView)             │
│   pdf.js │ foliate-js (EPUB/MOBI/AZW3/FB2) │ markdown │ txt │ URL view     │
└────────────────────────────────────────────────────────────────────────────┘
```

### 9.2 Technology choices
| Layer | Choice | Rationale |
|---|---|---|
| Core daemon | **Rust** (tokio) | Small static binary, no GC pauses (glitch-free audio), good Linux bindings: `zbus`, `atspi`, `ashpd` (portals), `wayland-client`, `x11rb`, `pipewire-rs`, `ort` (ONNX Runtime) |
| Edge TTS client | Own Rust implementation of the Read Aloud WebSocket protocol on `tokio-tungstenite`, `sha2` for `Sec-MS-GEC`, MP3 decode via `symphonia`. Signed protocol-constants file (minisign) | No Python. Small. Fixable without a release |
| Remote client | `reqwest` (HTTP/2, rustls) + `tokio-tungstenite` (WebSocket), `mdns-sd` for server discovery. Opus/WAV/PCM decoding via `symphonia`/`opus` | One pooled client. Pre-connect on hotkey. Streaming decode |
| Companion server | `speak-all-server`: Rust front end (axum) + Python/ONNX/vLLM model workers in a container (CUDA/ROCm) | Runs the large open models on the user's GPU. OpenAI-compatible plus a streaming endpoint with timings |
| Local inference (fallback) | **ONNX Runtime** via `ort` (CPU EP default; optional CUDA/ROCm/OpenVINO/Vulkan-capable EPs as plugins) | One runtime for all engines. int8 quantization. Thread-count control |
| Audio | PipeWire native (`pipewire-rs`), fallback `cpal` | Low latency. Correct stream metadata (`media.role=Accessibility`/`Speech`) |
| Time-stretch | Sonic (Apache-2.0) or Rubber Band (GPL, optional) | High-speed listening quality |
| Reader UI | **Tauri v2** using the system WebView (WebKitGTK on Linux), started on demand and exited when closed | Reuses pdf.js and foliate-js (mature renderers with text layers for highlighting). Binary ~10 MB. Costs no memory while closed |
| Tray / mini player | SNI via `ksni`. Mini player as a small layer-shell surface (wlroots/KDE) or a Tauri window | Low idle cost |
| Browser extension | TypeScript, MV3, Readability.js, CSS Custom Highlight API | Cross-browser |
| Document parsing (headless) | pdf: `pdfium-render` or MuPDF bindings (for export/CLI); epub: `epub`/`rbook` crates; mobi: `mobi` crate or libmobi; md: `pulldown-cmark`; web: Rust readability port (`dom_smoothie`/`readability`) | Needed for CLI, export, and queue without opening the UI |
| Packaging | deb, rpm, AUR, Flatpak, AppImage. Systemd user unit with socket activation | Daemon starts on first use, not at login |

### 9.3 Process model and footprint strategy
- **Socket activation**: `speakd` starts on the first hotkey, CLI call, or extension message (systemd `.socket`). It can exit after a long idle period (configurable, default never) and restarts in under 50 ms.
- **Remote path needs no local model**: in normal operation the daemon holds only a warm TLS/WebSocket connection (closed after 60 s idle). RSS stays near the idle budget even while speaking.
- **Lazy fallback model**: the local model is memory-mapped (`mmap`) only when the router needs it, is pre-warmed when network health degrades, and is dropped after `model_idle_unload` (default 10 min). With "Keep fallback warm" on, failover is instant.
- **Bounded threads**: an inference thread pool of `min(4, physical_cores − 1)`, with nice-level and `SCHED_IDLE` for export jobs.
- **The UI process is separate and optional**: hotkey and selection reading never start the WebView.

### 9.4 IPC
- **D-Bus** `org.speakall.Speaker1` on the session bus: methods `Speak(text, opts)`, `ReadSelection()`, `ReadFromCursor()`, `Open(uri)`, `Pause()`, `Resume()`, `Stop()`, `Seek(sentenceDelta)`, `SetRate(f)`. Signals: `StateChanged`, `WordBoundary(docId, start, end)`, `SentenceBoundary`.
- **Unix socket** (JSON-lines) for the native-messaging host and the reader UI. It carries high-frequency word-boundary events at low overhead.
- **Native Messaging host** `speak-all-nmh`: a tiny binary registered for Chrome/Chromium/Brave/Edge/Vivaldi and Firefox manifests at install time.

### 9.5 Data model (local only)
- `~/.local/share/speak-all/library.sqlite`: documents (content hash, path/URL, title, format, last position as source offset + sentence index, timestamps), queue, and bookmarks.
- `~/.local/share/speak-all/voices/<engine>/<voice>/`: models plus `manifest.json` (sha256, license, source URL).
- `~/.config/speak-all/config.toml` and `lexicon.toml`.
- `~/.cache/speak-all/audio/`: remote-voice audio cache (Opus, LRU, 2 GB default, §8.12). `quota.sqlite`: requests, tokens, and characters per free source per day.
- Free-tier keys and server pairing tokens live only in the Secret Service, never in config files.
- No history of read *text* is kept for hotkey reads (privacy). Only documents the user explicitly opens are added to the library.

---

## 10. Non-functional requirements

### 10.1 Performance and footprint budgets (reference: 4-core/8-thread x86-64 laptop, 16 GB RAM, no GPU)
| Metric | Budget |
|---|---|
| Daemon binary size (excluding models and ONNX Runtime shared library) | ≤ 15 MB |
| Default model download (Kokoro int8 + 1 voice pack) | ≤ 120 MB |
| Daemon idle RSS, model unloaded | ≤ 25 MB |
| Daemon RSS while speaking, remote path | ≤ 60 MB |
| Daemon RSS while speaking, local fallback (Kokoro int8) | ≤ 350 MB |
| Idle CPU | 0% (event-driven, no polling) |
| CPU while speaking at 1×: remote / local | ≤ 0.1 core / ≤ 1.5 cores on average |
| Hotkey → first audio, Edge TTS (broadband) | ≤ 800 ms p50, ≤ 1.5 s p95 |
| Hotkey → first audio, personal server on LAN | ≤ 500 ms p50, ≤ 1.2 s p95 |
| Hotkey → first audio, local, model warm / cold | ≤ 400 ms p50 / ≤ 1.5 s p50 |
| Remote failure detected → local audio playing | ≤ 1.5 s (warm fallback ≤ 500 ms) |
| Look-ahead buffer at steady state (personal server) | ≥ 10 s of audio |
| Network use while speaking (remote) | ~ 32–64 kbps (Opus/MP3 stream). Never re-download cached chunks |
| Local synthesis real-time factor (fallback) | ≤ 0.35 (≥ 2.8× real time), so 2× playback never starves |
| Reader window open → first page shown (100 MB PDF) | ≤ 1.5 s |
| Reader window RSS | ≤ 250 MB typical |
| Highlight drift | ≤ 80 ms mean, ≤ 200 ms p95 |
| Battery: one hour of continuous listening | remote ≤ 3%, local ≤ 8% extra energy use compared with idle (measured with powertop) |

### 10.2 Reliability
- Crash-free sessions ≥ 99.5%. Audio underruns ≤ 1 per hour at 2× speed.
- The daemon watchdog restarts the engine worker on an inference panic, without killing the daemon.
- **Never silent:** every read request produces audio. Chaos tests in CI simulate DNS failure, TLS stalls, 429/5xx bursts, mid-stream WebSocket drops, and free-quota exhaustion, and verify failover within budget with no audible gap > 1.5 s.
- Per-provider circuit breakers and backoff. No retry storms. In-flight remote requests are cancelled on stop or seek.
- Capture-chain timeouts never block the hotkey thread.

### 10.3 Privacy and security
- **Remote with consent.** Edge TTS is the default primary voice, but no text is sent to Microsoft until the user accepts the first-run consent screen (§8.8). Choosing **Private** keeps everything local or on the user's own server.
- Privacy routing (§8.8) runs **before** any network call: secret detection, private/incognito windows, password managers, per-app and per-domain deny-lists, and the local-only toggle. Free third-party hosts never receive these.
- Personal-server traffic is TLS with a pinned certificate, or runs over a VPN. Only chunks near the playback position go to third-party hosts.
- Other network use: voice downloads from pinned URLs verified by sha256, and fetching URLs the user asked for.
- The audio cache is local and user-clearable. Hotkey-read audio is kept in memory only, by default.
- No telemetry. An optional local-only diagnostics bundle for bug reports, which the user reviews before sharing.
- The native-messaging host accepts only the published extension IDs. The Unix socket is mode 0600 in `$XDG_RUNTIME_DIR`.
- AT-SPI is read-only. Speak All never calls actions or sets text in other apps, except the opt-in keystroke fallback.
- Free-tier keys and server tokens are stored in the Secret Service (GNOME Keyring/KWallet) via `oo7`/`secret-service`.

### 10.4 Accessibility of Speak All itself
- Fully keyboard-operable. The reader UI exposes a11y roles. High-contrast and large-text themes. Respects system font scaling and `prefers-reduced-motion` for auto-scroll animation.
- Highlight colors meet WCAG AA contrast. Includes a dyslexia-friendly font option (for example, OpenDyslexic, Atkinson Hyperlegible) and line focus mode.

### 10.5 Internationalization
- UI translatable (Fluent). Initial UI languages: English. Community translations welcome.
- Voices: Edge TTS covers 100+ locales (400+ voices). gTTS fills gaps in language coverage. Remote open models cover 10 (Qwen3-TTS) to 30 (VoxCPM2) languages. The local fallback covers all Kokoro languages, plus Piper for wide coverage. For a language with no local voice, fallback uses the closest language or announces "offline voice unavailable for <language>". Per-paragraph auto language detection.

---

## 11. UX specification (key flows)

### 11.1 First-run (≤ 60 seconds)
1. Welcome → "Speak All reads anything on your screen aloud in a natural voice. Open source, free, private."
2. **Choose a voice mode**: **Online voices (recommended)**: free Microsoft Edge neural voices, with the consent text from §8.8. **Private**: offline voice only (or your own GPU server). The two choices are shown as equals.
3. The local fallback voice downloads in the background (~100 MB). Setup is not blocked, because Edge works immediately.
4. Optional: **Use my GPU computer** (one-line install for `speak-all-server`, auto-discovery or QR pairing), or **Offload to a free CPU server** (for old laptops).
4b. Pick a voice from a preview gallery. Speak All picks a paired local voice automatically.
6. Hotkeys: show the defaults and register them through the portal. If the portal is unavailable, show copy-ready config snippets for the detected compositor.
7. Accessibility: "To read text from other apps, Speak All uses the accessibility bus. [Enable]" (explains what it does).
8. Optional: install the browser extension (deep links to the stores), and enable kitty/WezTerm remote control (shows the exact config line).
9. Try it: "Select this sentence and press Super+Alt+S."

### 11.2 Read selection (core loop)
Select → hotkey (pre-connects to the remote source while text is captured) → privacy check → (≤ 500–900 ms) remote open-model speech starts, or local if the remote is slow, out of free quota, or unavailable → optional mini-player toast shows the sentence → same hotkey toggles pause → speech ends → silent. No window ever takes focus.

### 11.3 Reader window
- Layout: left sidebar (TOC, bookmarks, search), central document view, bottom transport bar (play/pause, ±sentence, ±paragraph, speed slider with presets 1.0/1.25/1.5/2.0, voice picker, sleep timer, a ☁/⌂ path indicator).
- Click any word → "Play from here" (single click with a modifier, or double-click, configurable).
- Current sentence: soft background tint. Current word: stronger highlight. "Follow" toggle for auto-scroll.
- Typography settings for reflowable formats: font, size, line height, width, theme (light/sepia/dark).

### 11.4 Browser extension
- Toolbar button: play/pause the article. Long-press opens a popup with voice, speed, and "read from selection".
- Floating in-page control bar (shadow DOM, draggable, dismissible) that shows progress.
- Keyboard shortcuts through the `commands` API (`Alt+Shift+R` read page, `Alt+Shift+S` read selection).

### 11.5 Error and edge states
| Situation | Behavior |
|---|---|
| No text captured | Soft "bonk" tone plus a notification "No selected text found in <App>". The notification links to a help page about that app |
| DRM-protected ebook | "This book is DRM-protected and can't be read." |
| Scanned PDF without OCR enabled | "This page is an image. Enable OCR to read it?" |
| Offline / Edge or server down | Switches to the paired local voice at the next sentence. Small tray badge "⌂ Offline voice". Returns to the remote source at a paragraph boundary when healthy |
| Edge blocked or protocol changed | Local voice continues. One notification: "Online voice temporarily unavailable, using offline voice". Automatic retry after updated protocol constants or 30 min |
| Invalid key / free quota used up | Local voice continues. One notification: "Free quota used for today, using local voice". Never a modal during reading |
| Personal server busy (GPU in use) | Buffer starvation triggers local chunks. Returns when the server keeps up |
| Free host reports that billing is enabled on the key | Warning: "This key can be billed. Speak All will keep a hard cap, but a free-plan key is recommended" |
| Secret detected in selection | Read locally, with a subtle lock icon in the mini player. Optionally announce "secret redacted" |
| Local model missing or corrupt | Automatic re-download prompt. While a remote source works, nothing changes. If both fail, use speech-dispatcher so speech never fails silently |
| Language without an installed voice | Offer to download the matching voice, otherwise use the closest available voice |

---

## 12. Milestones and roadmap

| Milestone | Scope | Exit criteria |
|---|---|---|
| **M0 – Spikes (3 weeks)** | Remote open-model benchmark on consumer GPUs (8 GB / 12 GB / 24 GB VRAM): Qwen3-TTS 0.6B/1.7B, VoxCPM2, plus Orpheus 3B as an opt-in candidate (long-form MOS, RTF, VRAM, latency). Verify Oracle Always Free and HF Spaces as CPU hosts. Local benchmark (RTF, latency, memory) for Kokoro int8/fp32, Pocket TTS (CC0/CC BY voices), and Piper permissive voices. Permissive G2P quality test. Re-run the license audit (§8.15). Capture-chain prototype on GNOME/KDE/Hyprland/X11 | Personal-server model and local fallback decisions recorded. License audit of every default model passed. Capture success ≥ 85% on the matrix |
| **M1 – Core MVP (7 weeks)** | `speakd`, CLI, hotkeys (portal + X11), capture chain strategies 2–4, text pipeline (terminal + document profiles), **router with Edge TTS adapter (primary) + gTTS adapter (language coverage) + Kokoro local fallback + generic OpenAI-compatible remote adapter (for `speak-all-server`)**, signed protocol-constants updater, license allow-list enforcement, privacy rules, key storage, PipeWire playback with time-stretch, tray, MPRIS | P0 stories 0–4, 6, 7. Footprint budgets met. Failover chaos tests pass |
| **M2 – Reader (5 weeks)** | Tauri reader: PDF (pdf.js), EPUB/MOBI/AZW3 (foliate-js), MD, TXT. Word highlighting, TOC, resume, click-to-read | P0 story 5. Highlight drift within budget |
| **M3 – Web (4 weeks)** | MV3 extension for Chromium + Firefox, native-messaging host, in-page highlighting, URL import | P1 stories 8–9. Extensions in both stores |
| **M3b – speak-all-server (4 weeks, parallel with M3)** | Container + binary, Qwen3-TTS and VoxCPM2 workers (Orpheus as an opt-in plugin), streaming with word timings, mDNS/QR pairing, TLS pinning, multi-client | Pairs in < 1 min. ≤ 500 ms first audio on LAN with a 12 GB GPU |
| **M4 – Polish and v1.0 (4 weeks)** | Audio cache and "Prepare for offline", local forced aligner for servers that return no timings, language auto-detect, lexicon (synced to provider dictionaries), citation skipping, voice manager, first-run flow, packaging (deb/rpm/AUR/Flatpak/AppImage), docs | Compatibility matrix ≥ 95%. Beta feedback NPS ≥ 40 |
| **v1.x** | Audiobook export, OCR, queue, "read last command output", GNOME Shell companion extension, speech-dispatcher module, local GPU "Studio" plugin, Cloudflare MeloTTS adapter, more personal-server models | Per-feature |
| **v2** | macOS (AXUIElement for capture, AVAudioEngine/CoreAudio, CoreML/ONNX EP) and Windows (UI Automation TextPattern, WASAPI, DirectML EP) | Platform parity with Linux P0/P1 |

---

## 13. Risks and mitigations

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Selection capture on GNOME Wayland is unreliable for some apps (Electron, XWayland) | High | High | AT-SPI first, optional GNOME Shell companion extension, opt-in simulated copy, a public per-app compatibility table |
| AT-SPI performance or availability varies (Chromium needs a11y enabled. Some Qt apps lack the bridge) | Medium | Medium | Detect and guide the user. Set `ACCESSIBILITY_ENABLED` / `QT_LINUX_ACCESSIBILITY_ALWAYS_ON` with consent. Fall back through the chain |
| The GPL from espeak-ng in the phonemizer affects licensing | Medium | Medium | Permissive G2P path (§8.14), or adopt GPL-3.0 deliberately |
| **gTTS is rate-limited or blocked by Google** | High | Low | It is secondary and limited to languages without local voices. Strict pacing, a circuit breaker, then the closest local voice |
| **Edge TTS is blocked, throttled, or changes its protocol** (it has happened before: the `Sec-MS-GEC` token was added and broke clients with 403 errors) | High | Medium | Mandatory local fallback within 1.5 s, a remotely updatable signed constants file, circuit breaker, polite request pacing, nightly CI smoke test against the live endpoint, and the audio cache so already-heard text still plays |
| **Edge TTS terms of use**: Microsoft has not published terms that allow third-party apps to use the Read Aloud service | Medium | High | Product decision accepted by the owner. Edge ships as a separate optional module, is disclosed in the UI and README, can be removed by distributions, and the app is fully functional without it. Do a legal review before any commercial distribution |
| Text sent to Microsoft | High | Medium | Consent at first run, Private mode as an equal choice, secrets and private windows never sent, per-app and per-domain deny-lists |
| Free hosted tiers shrink, change terms, or disappear (for example, HF free credits reportedly removed in 2026) | High | Low | Nothing in the default chain depends on a free hosted tier with quotas |
| Free tiers are too small for long reading | High | Low | Quota-aware routing reserves free quota for short reads. Documents go to the personal server or local |
| A free-tier key could become billable (user upgrades the account) | Low | Medium | Hard local caps below free limits, billing warnings, docs recommend free-plan keys |
| Most users have no GPU machine | High | Low | Addressed by Edge TTS as the primary voice. Local Kokoro as the fallback is still natural |
| License ambiguity of open models | Medium | Medium | Audited on 2026-12-08 (§8.15). A manifest allow-list enforced by the adapter registry. Exclude anything unclear: Orpheus (Llama-derived), Kitten TTS 2, Supertonic, and NC voices are already excluded or opt-in |
| Sensitive text leaks to a third-party free host | Medium | High | Privacy routing before any network call (§8.8), secrets never sent to third parties, terminal text off by default for third parties, clear consent |
| Personal server exposed on the network | Low | High | Token pairing, TLS pinning, LAN/VPN only by default, no open ports guidance |
| Audible voice change on failover is jarring | High | Medium | Paired local voices, switching only at sentence or paragraph boundaries, loudness matching, hysteresis |
| Network latency makes remote start slower than local | Medium | Medium | Pre-connect on hotkey, streaming, fast start (first sentence locally), LAN-first discovery |
| Free host terms restrict this use (caching, automated use) | Low | Medium | Review each host's terms in M0. Cache only for personal playback |
| Model quality falls behind as new models appear | High | Low | Engine adapter interface and quarterly re-evaluation |
| Voice/model licenses change or are misunderstood (OpenRAIL-M, per-voice licenses) | Medium | High | Store a license per voice in the manifest, show it in the UI, keep an allow-list policy for defaults |
| CPU too slow on old machines for Kokoro at 2× | Medium | Medium | Eco preset, adaptive look-ahead, automatic downgrade prompt when underruns are detected |
| WebKitGTK memory or rendering quirks in the reader | Medium | Low | The reader is optional and separate. Electron/Chromium is not used. Test pdf.js on WebKitGTK early (M0) |
| Browser store review delays (MV3 native messaging permission) | Medium | Low | Submit early. Firefox self-distribution as a fallback |
| PDF reading order on complex layouts (tables, sidebars) | High | Medium | Column detection heuristics, a "skip tables" option, and user-adjustable reading zones (P2) |

---

## 14. Success metrics

**Product (opt-in, local-first surveys, since there is no telemetry):**
- Weekly active usage in beta cohorts. Target ≥ 60% of beta users still listening in week 4.
- Listening hours per active user per week. Target ≥ 2 h.
- Task success in usability tests: "read selection in terminal/browser/PDF" ≥ 95%.
- Perceived voice quality ≥ 4.5/5 (remote open models) and ≥ 4.0/5 (local). "Would recommend" ≥ 8/10.
- Share of listening time on the remote path ≥ 90% for users with a paired server. Failovers noticed as "annoying" by < 10% of beta users.
- User cost: $0 for 100% of users (no paid path exists). Free-tier 429s seen by users: 0 (caps stop first).

**Engineering (CI):**
- The footprint and latency budgets in §10.1 are tracked per commit on reference hardware (performance regression gate ±10%).
- Compatibility matrix pass rate per release.
- Highlight drift and normalization accuracy measured on a 500-sentence golden test set (numbers, URLs, code, terminal output).

---

## 15. Competitive landscape

| Product | Platform | Voices | Offline | System-wide selection | Terminal | Docs (PDF/EPUB/MOBI) | Web | Price |
|---|---|---|---|---|---|---|---|---|
| **Speak All** | Linux → macOS/Win | Free Edge neural voices (primary), gTTS for rare languages, open models on your GPU (optional), local Kokoro fallback | ✔ | ✔ | ✔ (first-class) | ✔ / ✔ / ✔ | Extension + URL | Free/OSS, $0 forever |
| Speechify | Web, iOS, Android, Chrome, Mac | 200–1000+ cloud | ✗ | Partial (desktop tiers) | ✗ | ✔ / ✔ / ✗ | ✔ | ~$139/yr |
| NaturalReader | Web, Win, Mac, Chrome | Cloud neural | Partial | ✔ (Win/Mac) | ✗ | ✔ / ✔ / ✗ | ✔ | Subscription |
| ElevenReader | iOS, Android, Web | Cloud (ElevenLabs) | ✗ | ✗ | ✗ | ✔ / ✔ / ✗ | ✔ | Freemium |
| Orca + speech-dispatcher | Linux | eSpeak/Piper (via Pied) | ✔ | ✔ (screen reader) | ✔ | Via apps | Via browser | Free |
| Speech Note (dsnote) | Linux | Piper, Coqui, Kokoro, etc. | ✔ | ✗ (paste into app) | ✗ | Partial | ✗ | Free |
| OpenReader | Self-hosted web | Configurable (OpenAI-compatible) | Self-hosted | ✗ | ✗ | ✔ / ✔ / ✗ | ✗ | Free |
| Readest / Foliate | Desktop readers | OS/Edge voices | Partial | ✗ | ✗ | ✔ / ✔ / ✔ | ✗ | Free |
| Read Aloud / WebNarrator / Kokoro Web | Browser | Web Speech / local Kokoro | Partial | Browser only | ✗ | ✗ | ✔ | Free |

**Differentiators:** (1) system-wide on Linux, including Wayland and terminals; (2) top-quality free voices with no GPU (Edge TTS), with an automatic open-source offline fallback, so it never goes silent and never costs money; (3) one engine and one voice across selection, files, and web; (4) a footprint that fits a background utility.

---

## 16. Open questions
1. **License:** GPL-3.0 (simplest with espeak-ng) or permissive (needs our own G2P)? To be decided after the M0 G2P quality test.
2. **Reader UI toolkit:** Tauri/WebKitGTK (fastest to build, reuses pdf.js/foliate-js) or native GTK4 + Poppler/MuPDF (lighter and more native, much more work for EPUB/MOBI)? The current recommendation is Tauri. Re-check after the M0 memory test.
3. Should the default hotkeys use `Super` combinations (these may conflict with GNOME/KDE defaults), or a `Ctrl+Alt` set? This needs a conflict scan per DE.
4. Should we ship the optional GNOME Shell extension in v1.0 or v1.x? It depends on M0 capture results on GNOME.
5. **Default personal-server model:** Qwen3-TTS 1.7B (10 languages) or VoxCPM2 (30 languages, 48 kHz)? Possibly both, chosen by language. Confirm after the M0 MOS study.
6. Should Speak All register as a speech-dispatcher module in v1.x, which gives natural voices to Orca and Firefox for free? This has strong ecosystem value but brings extra support load.
7. **Community-run free relay:** should the project run (or bless) a donation-funded GPU relay serving open models for users without GPUs? It would need sustainable funding, abuse controls, and a privacy policy. Proposed: not in v1.
8. **Terminal text and Edge:** send terminal text to Microsoft by default, with secret detection (current proposal, so terminals get the best voice), or keep terminals local by default?
9. **Orpheus 3B as an opt-in plugin?** It is the most expressive open English model, but its Apache-2.0 card sits on a Llama-3.2 base, so Llama Community License terms ("Built with Llama", naming, 700M MAU) probably apply, and the repo is gated. Proposed: an opt-in personal-server plugin with a license notice, never a default. A legal check is needed before distributing it.
10. **Edge TTS legal review:** before any commercial or store distribution, review Microsoft's terms for the Read Aloud service. Decide whether the official packages bundle `speak-all-edge` or offer it as a separate download.
11. **gTTS terms:** gTTS uses an undocumented Google Translate endpoint. Treat it the same way as Edge (a separate optional module, disclosure, legal review before commercial distribution)?

---

## 17. Appendix

### A. Default hotkeys (proposed)
| Action | Default |
|---|---|
| Read selection / toggle pause | `Super+Alt+S` |
| Read from cursor | `Super+Alt+R` |
| Stop | `Super+Alt+X` |
| Faster / Slower | `Super+Alt+=` / `Super+Alt+-` |
| Next / Previous sentence | `Super+Alt+→` / `Super+Alt+←` |
| Read last terminal command output | `Super+Alt+L` |

### B. Example `config.toml`
```toml
[voice]
profile = "best-quality"     # best-quality | low-latency | local-only
rate = 1.25
auto_language = true

[routing]
chain = ["edge", "local"]          # with a GPU server: ["personal", "edge", "local"]
first_audio_timeout = "1200ms"
fast_start = { hotkey = true, documents = false }
switch_back_at = "paragraph"
keep_fallback_warm = false

[remote.edge]                        # Microsoft Edge Read Aloud voices (free, unofficial)
enabled = true                       # set false or choose profile "private" to never use Microsoft
voice = "en-US-AvaMultilingualNeural"
per_language = { es = "es-ES-ElviraNeural", fr = "fr-FR-VivienneMultilingualNeural", hi = "hi-IN-SwaraNeural" }
output_format = "audio-24khz-48kbitrate-mono-mp3"
max_native_rate = "+50%"             # faster speeds use local time-stretch
lookahead_chunks = 3
constants_url = "https://<project>.github.io/edge-constants.json"   # signed, checked daily

[remote.gtts]                        # Google Translate voices (free, unofficial). Language coverage
enabled = true
use_for = "uncovered-languages"      # uncovered-languages | always-second
tld = "com"                          # accent: com | co.uk | com.au | co.in ...
min_interval = "300ms"

[remote.personal]                    # optional: your own GPU machine running speak-all-server
url = "https://gpu-box.local:7341"   # discovered via mDNS. Token is in the keyring
model = "qwen3-tts-1.7b"
voice = "narrator-f1"
trusted = true                       # allow secrets / terminal text to go here

[licenses]
allow = ["Apache-2.0", "MIT", "CC0-1.0", "CC-BY-4.0"]   # enforced for every local and personal-server model and voice
proprietary_exceptions = ["edge-tts", "gtts"]           # the approved exceptions (product decisions 2026-12-08)
opt_in_plugins = []                  # e.g. ["orpheus-3b"] (Llama 3.2 Community License terms)

[local]
engine = "kokoro"
paired_voice = { "en-US-AvaMultilingualNeural" = "af_heart", "en-US-AndrewMultilingualNeural" = "am_michael", "narrator-f1" = "af_heart" }
per_language = { es = "ef_dora", fr = "ff_siwis" }

[privacy]
detect_secrets = "local"     # local | redact | off
private_windows = "local"
terminal_to_third_party = true   # secrets are always detected and kept local
deny_apps = ["org.keepassxc.KeePassXC", "1password"]
deny_domains = ["*.bank.com", "mail.google.com"]

[cache]
max_size = "2GB"
cache_hotkey_reads = false

[capture]
order = ["extension", "terminal", "data-control", "x11-primary", "atspi", "gnome-shell", "simulated-copy"]
allow_simulated_copy = false

[text]
urls = "domain-only"      # read | domain-only | skip
code_blocks = "announce"  # read | announce | skip
skip_citations = true
emoji = "name"

[terminal]
strip_prompts = true
shorten_paths = true
long_hash = "abbreviate"

[performance]
local_preset = "balanced" # eco | balanced | studio
model_idle_unload = "10m"
threads = "auto"
```

### C. Text-cleaning examples (terminal profile)
| Input | Spoken |
|---|---|
| `╭─ em@box ~/code/speak-all ‹main●›` | *(skipped: prompt)* |
| `error[E0382]: borrow of moved value: \`buf\`` | "error E 0 3 8 2: borrow of moved value: buf" |
| `  --> src/audio/pipeline.rs:142:17` | "in pipeline dot r s, line 142" |
| `██████████░░░░ 72%` | "72 percent" |
| `commit 3fa9c1e8b2d4...` | "commit 3 f a 9" |

### D. Research sources
- Open-source TTS landscape 2026: [Cekura](https://www.cekura.ai/blogs/open-source-tts), [Pinggy](https://pinggy.io/blog/best_open_source_self_hosted_text_to_speech_models/), [yaps.ai](https://www.yaps.ai/blog/best-local-tts-models), [LocalAIMaster](https://localaimaster.com/blog/best-local-tts-models), [local-ai-zone](https://local-ai-zone.github.io/blog/local-voice-models-2026.html)
- Kokoro vs Supertonic CPU benchmark: [benchmark report](https://raw.githubusercontent.com/gauravvij/kokoro-tts-vs-supertonic-3-tts/main/results/benchmark_report.md); Kokoro streaming ONNX: [HF](https://huggingface.co/msgflux/Kokoro-82M-streaming-onnx)
- Kyutai Pocket TTS: [GitHub](https://github.com/kyutai-labs/pocket-tts), [Picovoice on-device TTS comparison](https://picovoice.ai/blog/on-device-tts/)
- Supertonic: [HF model card](https://huggingface.co/Supertone/supertonic), [Better Stack guide](https://betterstack.com/community/guides/ai/supertonic-3/)
- Wayland clipboard / primary selection: [Arch Wiki Clipboard](https://wiki.archlinux.org/title/Clipboard), [wl-paste(1)](https://man.archlinux.org/man/wl-paste.1.en), [primary-selection protocol](https://wayland.app/protocols/primary-selection-unstable-v1), [KDE bug 511659](https://bugs.kde.org/show_bug.cgi?id=511659), [selection-capture crate](https://docs.rs/crate/selection-capture/0.1.4/source/src/linux_shell.rs)
- GlobalShortcuts portal: [spec](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html), [This Week in GNOME #189](https://thisweek.gnome.org/posts/2025/02/twig-189), [ashpd](https://docs.rs/crate/ashpd/latest/source/src/desktop/global_shortcuts.rs)
- AT-SPI Text interface: [GNOME devel docs](https://gnome.pages.gitlab.gnome.org/at-spi2-core/devel-docs/doc-org.a11y.atspi.Text.html), [Ubuntu D-Bus reference](https://documentation.ubuntu.com/desktop/en/latest/reference/accessibility/dbus/org.a11y.atspi.Text), [atspi-proxies](https://docs.rs/atspi-proxies/0.13.0/src/atspi_proxies/text.rs.html), [Mozilla bug 411920](https://bugzilla.mozilla.org/show_bug.cgi?id=411920)
- Terminals: [kitten @ get-text](https://man.archlinux.org/man/kitten-@-get-text.1.en), [kitty RC protocol](https://sw.kovidgoyal.net/kitty/rc_protocol/), [wezterm cli get-text](https://wezterm.org/cli/cli/get-text.html), [pane:get_text_from_region](https://wezterm.org/config/lua/pane/get_text_from_region.html), [tmux scrollback](https://www.freecodecamp.org/news/tmux-in-practice-scrollback-buffer-47d5ffa71c93/)
- Ebook parsing: [mobi crate](https://docs.rs/mobi), [boko](https://docs.rs/crate/boko/0.3.0), [ebook-rs](https://docs.rs/crate/ebook-rs/0.15.3)
- Browser extensions: [Kokoro Web](https://addons.mozilla.org/el/firefox/addon/kokoro-web/), [WebNarrator](https://addons.mozilla.org/firefox/addon/webnarrator/), [Read Aloud Extension](https://addons.mozilla.org/firefox/addon/read-aloud-extension/)
- License verification (2026-12-08): [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M), [Kokoro VOICES.md](https://huggingface.co/hexgrad/Kokoro-82M/blob/main/VOICES.md), [Qwen3-TTS 1.7B](https://huggingface.co/Qwen/Qwen3-TTS-12Hz-1.7B-Base), [Qwen3-TTS GitHub](https://github.com/QwenLM/Qwen3-TTS), [VoxCPM2](https://huggingface.co/openbmb/VoxCPM2), [Orpheus 3B ft](https://huggingface.co/canopylabs/orpheus-3b-0.1-ft), [Canopy Labs models](https://huggingface.co/canopylabs/models), [Orpheus-TTS LICENSE](https://github.com/canopyai/Orpheus-TTS/blob/main/LICENSE), [Llama 3.2 3B license](https://huggingface.co/meta-llama/Llama-3.2-3B), [KittenTTS](https://github.com/KittenML/KittenTTS), [Kitten TTS 2 license](https://huggingface.co/KittenML/kitten-tts-2/blob/main/LICENSE.md), [Pocket TTS](https://huggingface.co/kyutai/pocket-tts), [Kyutai voices](https://huggingface.co/kyutai/tts-voices), [Piper LICENSING](https://github.com/OHF-Voice/piper1-gpl/blob/main/docs/LICENSING.md), [Piper lessac card](https://huggingface.co/rhasspy/piper-voices/blob/main/en/en_US/lessac/medium/MODEL_CARD), [Chatterbox](https://github.com/resemble-ai/chatterbox), [MeloTTS](https://github.com/myshell-ai/MeloTTS), [Supertonic 3 license](https://huggingface.co/Supertone/supertonic-3/blob/main/LICENSE)
- Edge TTS: [edge-tts (PyPI)](https://pypi.org/project/edge-tts/), [msedge-tts (Rust)](https://lib.rs/crates/msedge-tts), [msedge-tts protocol notes](https://docs.rs/crate/msedge-tts/latest/source/AGENTS.md), [EdgeTTS.Framework (Sec-MS-GEC notes)](https://www.nuget.org/packages/EdgeTTS.Framework), [edge-tts-go (boundary defaults)](https://github.com/difyz9/edge-tts-go), [MsEdgeTTS](https://github.com/Migushthe2nd/MsEdgeTTS)
- gTTS: [gTTS on PyPI](https://pypi.org/project/gTTS/), [gTTS documentation](https://gtts.readthedocs.io/), [gTTS GitHub](https://github.com/pndurette/gTTS)
- Free hosted (evaluated, excluded): [Groq Orpheus docs](https://console.groq.com/docs/text-to-speech/orpheus), [Groq Orpheus model page](https://console.groq.com/docs/model/canopylabs/orpheus-v1-english), [Groq your data](https://console.groq.com/docs/your-data), [Groq launch post](https://groq.com/blog/canopy-labs-orpheus-tts-is-live-on-groqcloud), [Groq Orpheus docs](https://console.groq.com/docs/text-to-speech/orpheus), [Groq rate limits](https://console.groq.com/docs/rate-limits), [Groq free-tier tracker](https://www.developersdigest.tech/rate-limits/groq), [Cloudflare Workers AI pricing](https://developers.cloudflare.com/workers-ai/platform/pricing/), [HF Inference Providers pricing](https://huggingface.co/docs/inference-providers/pricing), [HF free credits change report](https://www.usagepricing.com/blueprint/activity/hugging-face-2026-10-15-free-inference-credits-removed)
- Self-hosting open TTS: [AssemblyAI free/open TTS](https://www.assemblyai.com/blog/free-open-source-text-to-speech), [self-hosted TTS servers list](https://github.com/charetterat/self-hosted-tts-servers), [offlinetts self-hosted guide](https://offlinetts.com/blog/self-hosted-tts-guide-2026/), [QuantaCloud license/VRAM table](https://quantacloud.net/guides/open-source-tts-models)
- Competitors: [OpenReader](https://alternativeto.net/software/openreader/about/), [Readest](https://itsfoss.com/news/readest-app/), [Speechify pricing 2026](https://dev.to/techsifted/speechify-pricing-2026-free-vs-premium-vs-unlimited-what-you-actually-get-4hel), [Speechify review](https://castreader.com/blog/speechify-review-2026)

*Note: several third-party benchmark and pricing figures above come from blog or review sites and disagree with one another. M0 re-measures all remote and local engine performance, and verifies free-tier limits and licenses on our own reference hardware before any decision is final.*
