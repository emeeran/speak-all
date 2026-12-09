//! `speak-all daemon` (speakd): owns capture, the text pipeline, the router and playback.

use crate::audio::{self, player, stretch::time_stretch};
use crate::capture;
use crate::config::{data_dir, Config};
use crate::docs;
use crate::engines::router::{ChunkRequest, Router};
use crate::engines::{Speech, SAMPLE_RATE};
use crate::ipc::{socket_path, Request, Response};
use crate::text::{self, clean, lang, secrets, segment, Profile};
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

/// Text prepared for reading: already cleaned, so offsets are stable for seek/resume.
#[derive(Clone)]
struct Prepared {
    text: Arc<String>,
    title: String,
    #[allow(dead_code)]
    profile: Profile,
    doc_key: Option<String>,
    source: String,
    app: String,
    cacheable: bool,
    /// Why third-party engines are not allowed for this text, if so.
    local_reason: Option<String>,
}

struct Session {
    id: u64,
    prepared: Prepared,
    sentences: Arc<Vec<segment::Sentence>>,
    shared: Arc<player::Shared>,
    producer: tokio::task::JoinHandle<()>,
}

#[derive(Default, Serialize, Deserialize)]
struct Positions(BTreeMap<String, Position>);

#[derive(Serialize, Deserialize, Clone)]
struct Position {
    offset: usize,
    title: String,
    updated: i64,
}

pub struct Daemon {
    cfg: Arc<RwLock<Config>>,
    router: Arc<Router>,
    session: tokio::sync::Mutex<Option<Session>>,
    last_capture: Mutex<Option<(String, Instant)>>,
    rate: Arc<Mutex<f32>>,
    next_id: AtomicU64,
}

fn positions_path() -> std::path::PathBuf {
    data_dir().join("positions.json")
}

fn load_positions() -> Positions {
    std::fs::read(positions_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_position(key: &str, title: &str, offset: usize) {
    let mut p = load_positions();
    p.0.insert(key.to_string(), Position { offset, title: title.to_string(), updated: chrono::Utc::now().timestamp() });
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(positions_path(), serde_json::to_vec_pretty(&p).unwrap_or_default());
}

pub fn notify(title: &str, body: &str) {
    let _ = std::process::Command::new("notify-send")
        .args(["-a", "Speak All", "-i", "audio-speakers", "-t", "4000", title, body])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// Short title for status/notifications; never echoes secrets.
fn title_of(text: &str) -> String {
    let head: String = text.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
    if secrets::contains_secret(&head) { secrets::redact(&head) } else { head }
}

fn apply_lexicon(text: &str, lexicon: &BTreeMap<String, String>) -> String {
    let mut t = text.to_string();
    for (from, to) in lexicon {
        if let Ok(re) = RegexBuilder::new(&format!(r"\b{}\b", regex::escape(from))).case_insensitive(true).build() {
            t = re.replace_all(&t, to.as_str()).into_owned();
        }
    }
    t
}

impl Daemon {
    pub fn new(cfg: Config) -> Arc<Self> {
        let rate = cfg.voice.rate;
        let cfg = Arc::new(RwLock::new(cfg));
        Arc::new(Self {
            router: Arc::new(Router::new(cfg.clone())),
            cfg,
            session: tokio::sync::Mutex::new(None),
            last_capture: Mutex::new(None),
            rate: Arc::new(Mutex::new(rate)),
            next_id: AtomicU64::new(1),
        })
    }

    fn cfg(&self) -> Config {
        self.cfg.read().unwrap().clone()
    }

    fn prepare(&self, raw: &str, profile: Profile, title: String, source: String, app: String, doc_key: Option<String>, cacheable: bool) -> Prepared {
        let cfg = self.cfg();
        let cleaned = clean::clean(raw, profile, &cfg.clean_options());
        let cleaned = apply_lexicon(&cleaned, &cfg.text.lexicon);
        let app_l = app.to_lowercase();
        let local_reason = if cfg.privacy.deny_apps.iter().any(|d| !d.is_empty() && app_l.contains(&d.to_lowercase())) {
            Some(format!("app '{app}' is on the privacy deny-list"))
        } else if profile == Profile::Terminal && !cfg.privacy.terminal_to_third_party {
            Some("terminal text is set to read locally".into())
        } else if app_l.contains("private") || app_l.contains("incognito") {
            Some("private browsing window".into())
        } else {
            None
        };
        Prepared { text: Arc::new(cleaned), title, profile, doc_key, source, app, cacheable, local_reason }
    }

    async fn stop_session(&self) -> Option<Session> {
        let s = self.session.lock().await.take();
        if let Some(s) = &s {
            s.shared.stop.store(true, Ordering::SeqCst);
            s.producer.abort();
            self.save_session_position(s);
        }
        s
    }

    fn save_session_position(&self, s: &Session) {
        if let Some(key) = &s.prepared.doc_key {
            let p = s.shared.progress.lock().unwrap();
            let off = if p.finished && p.error.is_none() { 0 } else { p.current_offset() };
            save_position(key, &s.prepared.title, off);
        }
    }

    fn current_offset(s: &Session) -> usize {
        s.shared.progress.lock().unwrap().current_offset()
    }

    fn sentence_at(sentences: &[segment::Sentence], offset: usize) -> usize {
        sentences.iter().position(|s| s.end > offset).unwrap_or(sentences.len().saturating_sub(1))
    }

    /// Start reading `prep` at byte `offset` (snapped to the sentence containing it).
    async fn start(self: &Arc<Self>, prep: Prepared, offset: usize) -> Response {
        self.stop_session().await;
        let sentences = segment::sentences(&prep.text);
        if sentences.is_empty() {
            return Response::err("Nothing to read");
        }
        let cfg = self.cfg();
        let first_idx = Self::sentence_at(&sentences, offset);
        let mut chunks = segment::chunks(&prep.text, &sentences[first_idx..], cfg.routing.first_chunk_chars, cfg.routing.chunk_chars);
        for c in chunks.iter_mut() {
            c.first_sentence += first_idx;
        }
        // Expand into pieces no longer than ~2,900 bytes (Edge request limit) and mark paragraph ends.
        let mut pieces: Vec<(usize, usize, bool)> = Vec::new();
        for c in &chunks {
            let para_end = sentences[c.first_sentence + c.sentence_count - 1].para_end;
            let max = if pieces.is_empty() { cfg.routing.first_chunk_chars.max(120) } else { 2900 };
            let parts = segment::split_long(&prep.text[c.start..c.end], max);
            let n = parts.len();
            for (k, (a, b)) in parts.into_iter().enumerate() {
                pieces.push((c.start + a, c.start + b, para_end && k + 1 == n));
            }
        }

        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let shared = player::Shared::new(cfg.voice.volume);
        // Until audio starts, the position is the start sentence (so seek/status/resume are right).
        shared.progress.lock().unwrap().doc_offset = sentences[first_idx].start;
        let (tx, rx) = tokio::sync::mpsc::channel(cfg.routing.lookahead_chunks.max(1));
        let _player = player::spawn(rx, shared.clone());

        let router = self.router.clone();
        let text = prep.text.clone();
        let rate = self.rate.clone();
        let sh = shared.clone();
        let local_reason = prep.local_reason.clone();
        let cacheable = prep.cacheable;
        let producer = tokio::spawn(async move {
            let mut warned_local = false;
            for (i, (a, b, para_end)) in pieces.into_iter().enumerate() {
                if sh.stop.load(Ordering::SeqCst) {
                    break;
                }
                let cfg = router.cfg.read().unwrap().clone();
                let chunk_text = &text[a..b];
                let secret = cfg.privacy.detect_secrets != "off" && secrets::contains_secret(chunk_text);
                // Tokens and keys skew language identification: detect on the redacted text.
                let lang_text = if secret { secrets::redact(chunk_text) } else { chunk_text.to_string() };
                let lang = if cfg.voice.auto_language { lang::detect(&lang_text, &cfg.voice.default_language) } else { cfg.voice.default_language.clone() };
                let redact = secret && cfg.privacy.detect_secrets == "redact";
                let synth_text = if redact { secrets::redact(chunk_text) } else { chunk_text.to_string() };
                let local_only = local_reason.is_some() || (secret && !redact);
                if secret && !warned_local {
                    tracing::info!("secret detected: reading chunk {i} locally");
                    warned_local = true;
                }
                let r = *rate.lock().unwrap();
                let req = ChunkRequest { text: &synth_text, lang: &lang, rate: r, local_only, first: i == 0, cacheable: cacheable && !secret };
                match router.synthesize(&req).await {
                    Ok(s) => {
                        let speech = match s.speech {
                            Speech::Pcm { samples, mut words } => {
                                let lead_trim = samples.iter().position(|x| x.abs() > 0.004).unwrap_or(0).saturating_sub((SAMPLE_RATE / 50) as usize);
                                let trimmed = audio::trim_silence(&samples, 20).to_vec();
                                let shift_ms = lead_trim as f64 / SAMPLE_RATE as f64 * 1000.0;
                                let mut pcm = if (s.stretch - 1.0).abs() > 0.02 { time_stretch(&trimmed, SAMPLE_RATE, s.stretch) } else { trimmed };
                                audio::normalize_loudness(&mut pcm, 0.1);
                                let f = s.stretch.max(0.1) as f64;
                                for w in words.iter_mut() {
                                    w.start_ms = ((w.start_ms - shift_ms).max(0.0)) / f;
                                    w.dur_ms /= f;
                                }
                                if redact {
                                    words.clear();
                                }
                                pcm.extend(audio::silence(if para_end { 450 } else { 160 }));
                                Speech::Pcm { samples: pcm, words }
                            }
                        };
                        let item = player::PlayItem { chunk: i, doc_offset: a, speech, engine: s.engine, voice: s.voice };
                        if tx.send(item).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        tracing::error!("synthesis failed: {e}");
                        notify("Speak All could not speak", &e);
                        sh.progress.lock().unwrap().error = Some(e);
                        break;
                    }
                }
            }
        });

        let title = prep.title.clone();
        let local_note = prep.local_reason.clone();
        *self.session.lock().await = Some(Session { id, prepared: prep, sentences: Arc::new(sentences), shared, producer });

        // Monitor: persist document position, clear the session when finished.
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let mut guard = me.session.lock().await;
                let Some(s) = guard.as_ref() else { break };
                if s.id != id {
                    break;
                }
                me.save_session_position(s);
                let finished = s.shared.progress.lock().unwrap().finished;
                if finished {
                    *guard = None;
                    break;
                }
            }
        });
        let mut msg = format!("Reading: {}", title);
        if let Some(n) = local_note {
            msg.push_str(&format!(" (offline voice: {n})"));
        }
        Response::ok(msg)
    }

    async fn restart_at(self: &Arc<Self>, target: impl FnOnce(&Session, usize) -> usize) -> Response {
        let (prep, off) = {
            let g = self.session.lock().await;
            let Some(s) = g.as_ref() else { return Response::err("Not reading") };
            let cur = Self::sentence_at(&s.sentences, Self::current_offset(s));
            let idx = target(s, cur).min(s.sentences.len() - 1);
            (s.prepared.clone(), s.sentences[idx].start)
        };
        self.start(prep, off).await
    }

    async fn status(&self) -> Response {
        let cfg = self.cfg();
        let g = self.session.lock().await;
        let rate = *self.rate.lock().unwrap();
        let common = serde_json::json!({
            "rate": rate,
            "local_only": cfg.privacy.local_only,
            "online_only": cfg.routing.online_only,
            "profile": cfg.routing.profile,
            "consent_third_party": cfg.privacy.consent_third_party,
            "local_voice_installed": self.router.kokoro.installed() || self.router.piper.installed(),
            "local_voice_loaded": self.router.kokoro.loaded() || self.router.piper.loaded(),
            "offline": {
                "engine": cfg.local.engine,
                "kokoro": {"installed": self.router.kokoro.installed(), "loaded": self.router.kokoro.loaded()},
                "piper": {"installed": self.router.piper.installed(), "loaded": self.router.piper.loaded(), "voices": self.router.piper.voices()},
            },
            "breakers": self.router.breaker_report(),
        });
        let Some(s) = g.as_ref() else {
            return Response::ok("idle").with(serde_json::json!({"state": "idle", "info": common}));
        };
        let p = s.shared.progress.lock().unwrap().clone();
        let paused = s.shared.paused.load(Ordering::SeqCst);
        let off = p.current_offset();
        let idx = Self::sentence_at(&s.sentences, off);
        let sent = s.sentences.get(idx).map(|x| s.prepared.text[x.start..x.end].to_string()).unwrap_or_default();
        let word = p.current_word().map(|(a, l)| s.prepared.text[a..(a + l).min(s.prepared.text.len())].to_string());
        let total = s.prepared.text.len().max(1);
        let state = if p.finished { "idle" } else if paused { "paused" } else { "playing" };
        Response::ok(state).with(serde_json::json!({
            "state": state,
            "title": s.prepared.title,
            "source": s.prepared.source,
            "app": s.prepared.app,
            "engine": p.engine,
            "voice": p.voice,
            "offset": off,
            "percent": (off as f64 * 100.0 / total as f64).round(),
            "sentence_index": idx,
            "sentence_count": s.sentences.len(),
            "sentence": sent,
            "word": word,
            "offline_reason": s.prepared.local_reason,
            "error": p.error,
            "info": common,
        }))
    }

    async fn toggle(&self) -> Option<bool> {
        let g = self.session.lock().await;
        let s = g.as_ref()?;
        if s.shared.progress.lock().unwrap().finished {
            return None;
        }
        let now = !s.shared.paused.load(Ordering::SeqCst);
        s.shared.paused.store(now, Ordering::SeqCst);
        Some(now)
    }

    async fn is_active(&self) -> bool {
        let g = self.session.lock().await;
        g.as_ref().map(|s| !s.shared.progress.lock().unwrap().finished).unwrap_or(false)
    }

    async fn set_rate(self: &Arc<Self>, rate: f32) -> Response {
        let rate = (rate * 100.0).round() / 100.0;
        let rate = rate.clamp(0.5, 3.0);
        *self.rate.lock().unwrap() = rate;
        {
            let mut c = self.cfg.write().unwrap();
            c.voice.rate = rate;
            let _ = c.save();
        }
        if self.is_active().await {
            // Apply immediately from the current sentence.
            let r = self.restart_at(|_, cur| cur).await;
            if !r.ok {
                return r;
            }
        }
        Response::ok(format!("Speed {rate:.2}×"))
    }

    async fn read_selection(self: &Arc<Self>, c: capture::Captured, cfg: &Config) -> Response {
        let same = {
            let last = self.last_capture.lock().unwrap();
            last.as_ref().map(|(t, at)| (t == &c.text, at.elapsed())).unwrap_or((false, Duration::ZERO))
        };
        if same.0 {
            if let Some(paused) = self.toggle().await {
                return Response::ok(if paused { "Paused" } else { "Resumed" });
            }
            if same.1 > Duration::from_secs(cfg.capture.stale_after_secs) {
                *self.last_capture.lock().unwrap() = Some((c.text.clone(), Instant::now()));
                notify("Selection unchanged", "Select new text, or press the shortcut again to re-read it.");
                return Response::err("Selection unchanged since the last read");
            }
        }
        *self.last_capture.lock().unwrap() = Some((c.text.clone(), Instant::now()));
        let profile = c.profile();
        let title = title_of(&c.text);
        let prep = self.prepare(&c.text, profile, title, c.strategy.clone(), c.app.clone(), None, cfg.cache.cache_hotkey_reads);
        self.start(prep, 0).await
    }

    async fn read_cursor(self: &Arc<Self>, cfg: &Config) -> Response {
        let c = match capture::from_cursor(cfg).await {
            Ok(c) => c,
            Err(hint) => {
                notify("Can't read from the cursor here", &hint);
                return Response::err(hint);
            }
        };
        let profile = c.profile();
        let title = title_of(&c.text);
        let prep = self.prepare(&c.text, profile, title, c.strategy.clone(), c.app.clone(), None, cfg.cache.cache_hotkey_reads);
        self.start(prep, 0).await
    }

    pub async fn handle(self: &Arc<Self>, req: Request) -> Response {
        // Command name only: never log the text being read.
        tracing::debug!("request: {}", serde_json::to_value(&req).ok().and_then(|v| v["cmd"].as_str().map(String::from)).unwrap_or_default());
        match req {
            Request::Say { text, profile, lang: _, local } => {
                let profile = profile.unwrap_or_else(|| text::guess_profile(&text));
                let cfg = self.cfg();
                let title = title_of(&text);
                let mut prep = self.prepare(&text, profile, title, "cli".into(), String::new(), None, cfg.cache.cache_hotkey_reads);
                if local {
                    prep.local_reason = Some("offline voice requested".into());
                }
                self.start(prep, 0).await
            }
            Request::ReadSelection => {
                let cfg = self.cfg();
                let Some(c) = capture::selection(&cfg).await else {
                    notify("No selected text found", "Select some text, then press the shortcut again.");
                    return Response::err("No selected text found");
                };
                self.read_selection(c, &cfg).await
            }
            Request::ReadCursor => self.read_cursor(&self.cfg()).await,
            Request::Read => {
                let cfg = self.cfg();
                let sel = capture::current_selection(&cfg).await;
                let last = self.last_capture.lock().unwrap().as_ref().map(|(t, _)| t.clone());
                match sel {
                    // A new selection: read it.
                    Some(c) if last.as_deref() != Some(c.text.as_str()) => self.read_selection(c, &cfg).await,
                    // Nothing new selected while reading: pause/resume.
                    _ if self.is_active().await => match self.toggle().await {
                        Some(paused) => Response::ok(if paused { "Paused" } else { "Resumed" }),
                        None => self.read_cursor(&cfg).await,
                    },
                    // The same text is still highlighted (AT-SPI sees it): read it again.
                    Some(c) if c.strategy == "atspi" => {
                        *self.last_capture.lock().unwrap() = None;
                        self.read_selection(c, &cfg).await
                    }
                    // No selection, or only a leftover PRIMARY selection: from the cursor.
                    _ => self.read_cursor(&cfg).await,
                }
            }
            Request::Open { target, from_start } => {
                let cfg = self.cfg();
                let doc = match docs::load(&target, &cfg.text.code_blocks).await {
                    Ok(d) => d,
                    Err(e) => return Response::err(e.to_string()),
                };
                let offset = if from_start { 0 } else { load_positions().0.get(&doc.key).map(|p| p.offset).unwrap_or(0) };
                let prep = self.prepare(&doc.text, doc.profile, doc.title, "document".into(), String::new(), Some(doc.key), true);
                let resumed = offset > 0;
                let mut r = self.start(prep, offset).await;
                if resumed && r.ok {
                    r.message.push_str(" (resumed)");
                }
                r
            }
            Request::Pause => {
                let g = self.session.lock().await;
                match g.as_ref() {
                    Some(s) => {
                        s.shared.paused.store(true, Ordering::SeqCst);
                        Response::ok("Paused")
                    }
                    None => Response::err("Not reading"),
                }
            }
            Request::Resume => {
                let g = self.session.lock().await;
                match g.as_ref() {
                    Some(s) => {
                        s.shared.paused.store(false, Ordering::SeqCst);
                        Response::ok("Resumed")
                    }
                    None => Response::err("Not reading"),
                }
            }
            Request::Toggle => match self.toggle().await {
                Some(true) => Response::ok("Paused"),
                Some(false) => Response::ok("Resumed"),
                None => Response::err("Not reading"),
            },
            Request::Stop => match self.stop_session().await {
                Some(_) => Response::ok("Stopped"),
                None => Response::ok("Not reading"),
            },
            Request::Faster => {
                let r = *self.rate.lock().unwrap();
                self.set_rate(r + 0.25).await
            }
            Request::Slower => {
                let r = *self.rate.lock().unwrap();
                self.set_rate(r - 0.25).await
            }
            Request::SetRate { rate } => self.set_rate(rate).await,
            Request::Seek { sentences } => self.restart_at(|_, cur| (cur as i64 + sentences).max(0) as usize).await,
            Request::SeekParagraph { paragraphs } => {
                self.restart_at(|s, cur| {
                    let sents = &s.sentences;
                    // Paragraph starts: index 0 and every sentence after a paragraph end.
                    let starts: Vec<usize> = std::iter::once(0).chain(sents.iter().enumerate().filter(|(_, x)| x.para_end).map(|(i, _)| i + 1)).filter(|&i| i < sents.len()).collect();
                    let here = starts.iter().rposition(|&i| i <= cur).unwrap_or(0) as i64;
                    let target = (here + paragraphs).clamp(0, starts.len() as i64 - 1) as usize;
                    starts[target]
                })
                .await
            }
            Request::Status => self.status().await,
            Request::Voices { lang } => match self.router.edge.list_voices().await {
                Ok(v) => {
                    let v: Vec<_> = v.into_iter().filter(|x| lang.as_ref().map(|l| x.locale.to_lowercase().starts_with(&l.to_lowercase())).unwrap_or(true)).collect();
                    Response::ok(format!("{} Edge voices", v.len())).with(serde_json::to_value(v).unwrap_or_default())
                }
                Err(e) => Response::err(format!("Could not list Edge voices: {e}")),
            },
            Request::LocalOnly { mode } => {
                let on = {
                    let mut c = self.cfg.write().unwrap();
                    c.privacy.local_only = match mode.as_str() {
                        "on" => true,
                        "off" => false,
                        _ => !c.privacy.local_only,
                    };
                    if c.privacy.local_only {
                        c.routing.online_only = false;
                    }
                    let _ = c.save();
                    c.privacy.local_only
                };
                notify("Speak All", if on { "Local-only mode: text stays on this computer" } else { "Online voices enabled" });
                Response::ok(if on { "Local-only mode on" } else { "Local-only mode off" })
            }
            Request::OnlineOnly { mode } => {
                let on = {
                    let mut c = self.cfg.write().unwrap();
                    c.routing.online_only = match mode.as_str() {
                        "on" => true,
                        "off" => false,
                        _ => !c.routing.online_only,
                    };
                    if c.routing.online_only {
                        c.privacy.local_only = false;
                    }
                    let _ = c.save();
                    c.routing.online_only
                };
                notify("Speak All", if on { "Online voices only: no offline fallback" } else { "Offline voice fallback enabled" });
                Response::ok(if on { "Online-only mode on" } else { "Online-only mode off" })
            }
            Request::Reload => match Config::load() {
                Ok(c) => {
                    *self.rate.lock().unwrap() = c.voice.rate;
                    *self.cfg.write().unwrap() = c;
                    Response::ok("Configuration reloaded")
                }
                Err(e) => Response::err(e.to_string()),
            },
            Request::GetConfig => Response::ok("config").with(serde_json::to_value(self.cfg()).unwrap_or_default()),
            Request::Configure { patch } => {
                let mut v = serde_json::to_value(self.cfg()).unwrap_or_default();
                crate::config::merge_json(&mut v, &patch);
                match serde_json::from_value::<Config>(v) {
                    Ok(c) => {
                        if let Err(e) = c.save() {
                            return Response::err(format!("could not save configuration: {e}"));
                        }
                        *self.rate.lock().unwrap() = c.voice.rate;
                        *self.cfg.write().unwrap() = c.clone();
                        Response::ok("Settings saved").with(serde_json::to_value(c).unwrap_or_default())
                    }
                    Err(e) => Response::err(format!("invalid setting: {e}")),
                }
            }
            Request::Shutdown => {
                self.stop_session().await;
                tokio::spawn(async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let _ = std::fs::remove_file(socket_path());
                    std::process::exit(0);
                });
                Response::ok("Shutting down")
            }
        }
    }
}

pub async fn run() -> anyhow::Result<()> {
    let cfg = Config::load()?;
    let idle = Duration::from_secs(cfg.local.idle_unload_minutes * 60);
    let daemon = Daemon::new(cfg);
    let path = socket_path();
    if path.exists() {
        if tokio::net::UnixStream::connect(&path).await.is_ok() {
            // Another daemon already serves the socket: nothing to do. Exiting cleanly keeps
            // systemd's Restart=on-failure from retrying every two seconds.
            eprintln!("daemon already running ({})", path.display());
            return Ok(());
        }
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    tracing::info!("listening on {}", path.display());

    // Browsers and Electron apps only share their text with accessibility on (and Electron
    // only with --force-renderer-accessibility), so turn both on by default.
    if daemon.cfg.read().map(|c| c.capture.accessibility).unwrap_or(true) {
        tokio::task::spawn_blocking(|| {
            let apps = crate::setup::ensure_accessibility();
            tracing::info!("accessibility on; Electron launchers: {}", apps.join(", "));
        });
    }

    // Files right-click "Read aloud with Speak All".
    tokio::task::spawn_blocking(|| {
        if let Some(kind) = crate::setup::ensure_files_menu() {
            tracing::info!("Files right-click menu: {kind}");
        }
        let browsers = crate::setup::ensure_browser_host();
        if !browsers.is_empty() {
            tracing::info!("browser right-click host registered: {}", browsers.join(", "));
        }
    });

    // Idle unload of the local model (PRD §9.3).
    let d = daemon.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            d.router.kokoro.unload_if_idle(idle).await;
            d.router.piper.unload_if_idle(idle).await;
        }
    });

    let d = daemon.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        d.stop_session().await;
        let _ = std::fs::remove_file(socket_path());
        std::process::exit(0);
    });

    loop {
        let (stream, _) = listener.accept().await?;
        let d = daemon.clone();
        tokio::spawn(async move {
            let (r, mut w) = stream.into_split();
            let mut lines = BufReader::new(r).lines();
            if let Ok(Some(line)) = lines.next_line().await {
                let resp = match serde_json::from_str::<Request>(&line) {
                    Ok(req) => d.handle(req).await,
                    Err(e) => Response::err(format!("bad request: {e}")),
                };
                let mut out = serde_json::to_vec(&resp).unwrap_or_default();
                out.push(b'\n');
                let _ = w.write_all(&out).await;
            }
        });
    }
}
