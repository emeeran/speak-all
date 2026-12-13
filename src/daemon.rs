//! `speak-all daemon` (speakd): owns capture, the text pipeline, the router and playback.

use crate::audio::{self, player, stretch::time_stretch};
use crate::capture;
use crate::config::{data_dir, Config};
use crate::books;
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
    /// File path or address of the document, for the recent-documents list.
    doc_target: Option<String>,
    source: String,
    app: String,
    /// Language to speak in, when the caller chose one (otherwise detected per chunk).
    lang: Option<String>,
    cacheable: bool,
    /// Why third-party engines are not allowed for this text, if so.
    local_reason: Option<String>,
    /// Where page markers were in the text: (page index, offset). See `books`.
    page_marks: Vec<(usize, usize)>,
    /// Pages of a document: (label, offset where it starts), and whether they are the
    /// document's own (printed or PDF pages) rather than estimated.
    pages: Vec<(String, usize)>,
    pages_exact: bool,
    /// Identifies one reading of one text: kept when a seek or speed change restarts it
    /// (each restart is a new session id), so the window can tell a jump from a new text.
    reading: u64,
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
    /// File path or address, so the document can be opened again from the recent list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    /// Length of the document's text in bytes (for the percentage read).
    #[serde(default)]
    len: usize,
}

/// Where a text came from, for the privacy rules.
#[derive(Default)]
struct Origin {
    source: String,
    app: String,
    window: String,
    url: Option<String>,
    /// Where a fetched page really came from, after redirects (a short link, say).
    fetched_url: Option<String>,
}

impl Origin {
    fn of(source: &str) -> Self {
        Self { source: source.into(), ..Default::default() }
    }

    fn capture(c: &capture::Captured) -> Self {
        Self { source: c.strategy.clone(), app: c.app.clone(), window: c.title.clone(), url: None, fetched_url: None }
    }
}

/// Positions kept in `positions.json`; the least recently read are dropped beyond this.
const MAX_POSITIONS: usize = 300;

pub struct Daemon {
    cfg: Arc<RwLock<Config>>,
    router: Arc<Router>,
    session: tokio::sync::Mutex<Option<Session>>,
    last_capture: Mutex<Option<(String, Instant)>>,
    rate: Arc<Mutex<f32>>,
    next_id: AtomicU64,
    /// Bumped by every start and stop: a document still loading checks it before it starts.
    activity: AtomicU64,
}

fn positions_path() -> std::path::PathBuf {
    data_dir().join("positions.json")
}

fn load_positions() -> Positions {
    std::fs::read(positions_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn prune_positions(p: &mut Positions) {
    if p.0.len() > MAX_POSITIONS {
        let mut by_age: Vec<(i64, String)> = p.0.iter().map(|(k, v)| (v.updated, k.clone())).collect();
        by_age.sort();
        for (_, k) in by_age.into_iter().take(p.0.len() - MAX_POSITIONS) {
            p.0.remove(&k);
        }
    }
}

/// Where to resume a document: its own saved position, or, when its content changed since
/// (a web page's ads and tokens, an edited file), the newest position saved for the same
/// file or address.
fn saved_offset(p: &Positions, key: &str, target: &str) -> usize {
    if let Some(pos) = p.0.get(key) {
        return pos.offset;
    }
    p.0.values().filter(|v| v.target.as_deref() == Some(target)).max_by_key(|v| v.updated).map(|v| v.offset).unwrap_or(0)
}

/// positions.json is read, changed and rewritten by the reading monitor, by stopping and by
/// clearing the list, possibly at once on different threads: one at a time, or one's change
/// is lost (and both would share the same temporary file).
static POSITIONS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn save_position(key: &str, pos: Position) {
    let _g = POSITIONS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut p = load_positions();
    // One position per file or address: the content key changes whenever the content does.
    if let Some(t) = &pos.target {
        p.0.retain(|k, v| k == key || v.target.as_ref() != Some(t));
    }
    p.0.insert(key.to_string(), pos);
    prune_positions(&mut p);
    write_positions(&p);
}

/// Forget documents in the recent list: one (by file or address), or all of them.
fn clear_positions(target: Option<&str>) -> usize {
    let _g = POSITIONS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut p = load_positions();
    let n = forget(&mut p, target);
    write_positions(&p);
    n
}

/// Positions without a file or address (text read from a window) aren't in the list and stay.
fn forget(p: &mut Positions, target: Option<&str>) -> usize {
    let before = p.0.len();
    p.0.retain(|_, v| match (target, v.target.as_deref()) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(t), Some(v)) => t != v,
    });
    before - p.0.len()
}

fn write_positions(p: &Positions) {
    let Ok(data) = serde_json::to_vec_pretty(p) else { return };
    let _ = std::fs::create_dir_all(data_dir());
    // Write beside the file and rename: a crash mid-write must not lose every position.
    let tmp = data_dir().join(format!("positions.json.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, data).is_err() || std::fs::rename(&tmp, positions_path()).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Browsers mark private windows in the window title: "… — Mozilla Firefox Private Browsing",
/// "… - Google Chrome (Incognito)", "… - Microsoft Edge [InPrivate]", "… - Brave (Private)".
fn is_private_window(app: &str, window: &str) -> bool {
    let (a, w) = (app.to_lowercase(), window.trim().to_lowercase());
    a.contains("private") || a.contains("incognito") || a.contains("tor browser")
        || ["(incognito)", "[inprivate]", "(inprivate)", "(private)", "(private browsing)"].iter().any(|m| w.contains(m))
        || w.ends_with("private browsing")
        || w.ends_with("private window")
}

/// The host of an address, in the form deny-list entries are compared in: lowercase, punycode
/// for international names, no port, no trailing dot, no leading "www.".
fn host_of(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    let h = u.host_str()?.trim_end_matches('.').to_lowercase();
    let h = h.strip_prefix("www.").unwrap_or(&h).to_string();
    Some(h).filter(|h| !h.is_empty())
}

/// A `privacy.deny_domains` entry as a host: "https://www.Bank.com:443/login", "bank.com/",
/// "*.bank.com" and "bank.com" all become "bank.com"; "bücher.de" becomes its punycode form.
fn deny_host(entry: &str) -> Option<String> {
    let e = entry.trim();
    let e = e.strip_prefix("*.").unwrap_or(e);
    if e.is_empty() {
        return None;
    }
    if e.contains("://") { host_of(e) } else { host_of(&format!("http://{e}")) }
}

/// The `privacy.deny_domains` entry that covers this address ("example.com" also covers
/// "mail.example.com").
fn denied_domain(deny: &[String], url: &str) -> Option<String> {
    let host = host_of(url)?;
    deny.iter().filter_map(|d| deny_host(d)).find(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// Why this text must stay on this computer (PRD §8.8), if it must.
fn local_reason(cfg: &Config, profile: Profile, o: &Origin) -> Option<String> {
    let app_l = o.app.to_lowercase();
    if cfg.privacy.deny_apps.iter().any(|d| !d.is_empty() && app_l.contains(&d.to_lowercase())) {
        Some(format!("app '{}' is on the privacy deny-list", o.app))
    } else if let Some(d) = [&o.url, &o.fetched_url].into_iter().flatten().find_map(|u| denied_domain(&cfg.privacy.deny_domains, u)) {
        Some(format!("site '{d}' is on the privacy deny-list"))
    } else if profile == Profile::Terminal && !cfg.privacy.terminal_to_third_party {
        Some("terminal text is set to read locally".into())
    } else if is_private_window(&o.app, &o.window) {
        Some("private browsing window".into())
    } else {
        None
    }
}

/// Synthesis pieces `(start, end, paragraph_end)` from sentence `first_idx` on: no piece is
/// longer than ~2,900 bytes (Edge request limit) and the first is short for a fast start.
fn pieces_from(text: &str, sentences: &[segment::Sentence], first_idx: usize, cfg: &Config) -> Vec<(usize, usize, bool)> {
    let mut chunks = segment::chunks(text, &sentences[first_idx..], cfg.routing.first_chunk_chars, cfg.routing.chunk_chars);
    for c in chunks.iter_mut() {
        c.first_sentence += first_idx;
    }
    let mut pieces: Vec<(usize, usize, bool)> = Vec::new();
    for c in &chunks {
        let para_end = sentences[c.first_sentence + c.sentence_count - 1].para_end;
        let max = if pieces.is_empty() { cfg.routing.first_chunk_chars.max(120) } else { 2900 };
        let parts = segment::split_long(&text[c.start..c.end], max);
        let n = parts.len();
        for (k, (a, b)) in parts.into_iter().enumerate() {
            pieces.push((c.start + a, c.start + b, para_end && k + 1 == n));
        }
    }
    pieces
}

/// One piece of text turned into audio ready to play or write to a file.
struct Rendered {
    samples: Vec<f32>,
    words: Vec<crate::engines::WordTiming>,
    engine: crate::engines::EngineId,
    voice: String,
}

struct RenderOpts<'a> {
    /// Language chosen by the caller; detected when `None`.
    lang: Option<&'a str>,
    /// The privacy rules keep this text on this computer.
    keep_local: bool,
    rate: f32,
    first: bool,
    cacheable: bool,
    para_end: bool,
}

/// Synthesize one piece: secret handling, language, engine choice, then trim, stretch,
/// loudness and the pause that follows it.
async fn render(router: &Router, chunk_text: &str, o: RenderOpts<'_>) -> Result<Rendered, String> {
    let cfg = router.cfg.read().unwrap().clone();
    let secret = cfg.privacy.detect_secrets != "off" && secrets::contains_secret(chunk_text);
    // Tokens and keys skew language identification: detect on the redacted text.
    let lang = match o.lang {
        Some(l) => l.to_string(),
        None if cfg.voice.auto_language => {
            let lang_text = if secret { secrets::redact(chunk_text) } else { chunk_text.to_string() };
            lang::detect(&lang_text, &cfg.voice.default_language)
        }
        None => cfg.voice.default_language.clone(),
    };
    let redact = secret && cfg.privacy.detect_secrets == "redact";
    let synth_text = if redact { secrets::redact(chunk_text) } else { chunk_text.to_string() };
    let local_only = o.keep_local || (secret && !redact);
    if secret {
        tracing::debug!("secret detected: {}", if redact { "redacted before synthesis" } else { "read with the offline voice" });
    }
    let req = ChunkRequest { text: &synth_text, lang: &lang, rate: o.rate, local_only, first: o.first, cacheable: o.cacheable && !secret };
    let s = router.synthesize(&req).await?;
    let Speech::Pcm { samples, mut words } = s.speech;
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
    pcm.extend(audio::silence(if o.para_end { 450 } else { 160 }));
    Ok(Rendered { samples: pcm, words, engine: s.engine, voice: s.voice })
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
            activity: AtomicU64::new(0),
        })
    }

    fn cfg(&self) -> Config {
        self.cfg.read().unwrap().clone()
    }

    /// `doc` is the resume key and the path or address of a document.
    fn prepare(&self, raw: &str, profile: Profile, title: String, origin: Origin, doc: Option<(String, String)>, cacheable: bool) -> Prepared {
        let cfg = self.cfg();
        let cleaned = clean::clean(raw, profile, &cfg.clean_options());
        let cleaned = apply_lexicon(&cleaned, &cfg.text.lexicon);
        // Page markers came through cleaning in place; take them out before anything is read.
        let (cleaned, page_marks) = books::take_page_marks(&cleaned);
        let local_reason = local_reason(&cfg, profile, &origin);
        let (doc_key, doc_target) = doc.map(|(k, t)| (Some(k), Some(t))).unwrap_or_default();
        Prepared {
            text: Arc::new(cleaned),
            title,
            profile,
            doc_key,
            doc_target,
            source: origin.source,
            app: origin.app,
            lang: None,
            cacheable,
            local_reason,
            page_marks,
            pages: Vec::new(),
            pages_exact: false,
            reading: 0,
        }
    }

    /// Open a document and start reading it, unless the user started or stopped something
    /// else since `before` (a slow OCR'd book arriving late must not interrupt).
    async fn open(self: &Arc<Self>, target: String, from_start: bool, page: Option<String>, before: u64) -> Response {
        let cfg = self.cfg();
        let mut doc = match docs::load(&target, &cfg.text).await {
            Ok(d) => d,
            Err(e) => return Response::err(e.to_string()),
        };
        let saved = if from_start { 0 } else { saved_offset(&load_positions(), &doc.key, &target) };
        let origin = Self::doc_origin("document", &target, &doc);
        let labels = std::mem::take(&mut doc.pages);
        let title = doc.title.clone();
        let mut prep = self.prepare(&doc.text, doc.profile, doc.title, origin, Some((doc.key, target)), true);
        (prep.pages, prep.pages_exact) = books::paginate(&prep.text, &prep.page_marks, &labels);
        let (offset, note) = match page.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            Some(want) => match books::page_offset(&prep.pages, want) {
                Ok(o) => (o, format!(" (from page {want}{})", if prep.pages_exact { "" } else { ", estimated" })),
                Err(e) => return Response::err(e),
            },
            None => {
                let o = saved.min(prep.text.len());
                (o, if o > 0 { " (resumed)".to_string() } else { String::new() })
            }
        };
        if self.activity.load(Ordering::SeqCst) != before {
            notify("Speak All", &format!("{title} is ready · open it again to read"));
            return Response::ok(format!("{title} is ready"));
        }
        let (count, exact) = (prep.pages.len(), prep.pages_exact);
        let mut r = self.start(prep, offset).await;
        if r.ok {
            r.message.push_str(&note);
            r = r.with(serde_json::json!({"pages": count, "pages_exact": exact}));
        }
        r
    }

    /// Stop on the user's request: a document still loading must not start afterwards.
    async fn stop_and_mark(&self) -> Option<Session> {
        self.activity.fetch_add(1, Ordering::SeqCst);
        self.stop_session().await
    }

    async fn stop_session(&self) -> Option<Session> {
        let s = self.session.lock().await.take();
        if let Some(s) = &s {
            s.shared.stop.store(true, Ordering::SeqCst);
            s.producer.abort();
            self.save_session_position(s, None);
        }
        s
    }

    /// Save where a document session is, unless it is still at `last_saved`. Returns the
    /// offset now on disk.
    fn save_session_position(&self, s: &Session, last_saved: Option<usize>) -> Option<usize> {
        let key = s.prepared.doc_key.as_ref()?;
        let off = {
            let p = s.shared.progress.lock().unwrap();
            if p.finished && p.error.is_none() { 0 } else { p.current_offset() }
        };
        if last_saved != Some(off) {
            let pos = Position { offset: off, title: s.prepared.title.clone(), updated: chrono::Utc::now().timestamp(), target: s.prepared.doc_target.clone(), len: s.prepared.text.len() };
            save_position(key, pos);
        }
        Some(off)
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
        let pieces = pieces_from(&prep.text, &sentences, first_idx, &cfg);

        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut prep = prep;
        if prep.reading == 0 {
            prep.reading = id;
        }
        self.activity.fetch_add(1, Ordering::SeqCst);
        let shared = player::Shared::new(cfg.voice.volume);
        // Until audio starts, the position is the start sentence (so seek/status/resume are right).
        shared.progress.lock().unwrap().doc_offset = sentences[first_idx].start;
        let (tx, rx) = tokio::sync::mpsc::channel(cfg.routing.lookahead_chunks.max(1));
        let _player = player::spawn(rx, shared.clone());

        let router = self.router.clone();
        let text = prep.text.clone();
        let rate = self.rate.clone();
        let sh = shared.clone();
        let keep_local = prep.local_reason.is_some();
        let forced_lang = prep.lang.clone();
        let cacheable = prep.cacheable;
        let producer = tokio::spawn(async move {
            for (i, (a, b, para_end)) in pieces.into_iter().enumerate() {
                if sh.stop.load(Ordering::SeqCst) {
                    break;
                }
                let r = *rate.lock().unwrap();
                let opts = RenderOpts { lang: forced_lang.as_deref(), keep_local, rate: r, first: i == 0, cacheable, para_end };
                match render(&router, &text[a..b], opts).await {
                    Ok(r) => {
                        let item = player::PlayItem { chunk: i, doc_offset: a, speech: Speech::Pcm { samples: r.samples, words: r.words }, engine: r.engine, voice: r.voice };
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
            let mut saved = None;
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let mut guard = me.session.lock().await;
                let Some(s) = guard.as_ref() else { break };
                if s.id != id {
                    break;
                }
                // Only written when the position moved (not while paused).
                saved = me.save_session_position(s, saved);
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

    fn doc_origin(source: &str, target: &str, doc: &docs::Doc) -> Origin {
        let url = Some(target.to_string()).filter(|t| t.starts_with("http://") || t.starts_with("https://"));
        Origin { url, fetched_url: doc.final_url.clone(), ..Origin::of(source) }
    }

    /// Read a document into an audio file. WAV is written directly; other formats (mp3, ogg,
    /// opus, m4a, flac) are converted with ffmpeg when it is installed.
    async fn export(self: &Arc<Self>, target: &str, out: &str, rate: Option<f32>) -> Response {
        let cfg = self.cfg();
        let out_path = std::path::PathBuf::from(out);
        let ext = out_path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let convert = match ext.as_str() {
            "wav" => false,
            "mp3" | "ogg" | "opus" | "m4a" | "flac" => {
                if !crate::engines::kokoro::which("ffmpeg") {
                    return Response::err(format!("writing .{ext} needs ffmpeg (sudo apt install ffmpeg); .wav works without it"));
                }
                true
            }
            _ => return Response::err("the output file must end in .wav, .mp3, .ogg, .opus, .m4a or .flac"),
        };
        let doc = match docs::load(target, &cfg.text).await {
            Ok(d) => d,
            Err(e) => return Response::err(e.to_string()),
        };
        let origin = Self::doc_origin("export", target, &doc);
        let prep = self.prepare(&doc.text, doc.profile, doc.title, origin, None, true);
        let sentences = segment::sentences(&prep.text);
        if sentences.is_empty() {
            return Response::err("Nothing to read");
        }
        let pieces = pieces_from(&prep.text, &sentences, 0, &cfg);
        let rate = rate.unwrap_or_else(|| *self.rate.lock().unwrap()).clamp(0.5, 3.0);
        let wav_path = if convert { out_path.with_extension(format!("{}.part.wav", std::process::id())) } else { out_path.clone() };
        let mut wav = match audio::wav::Writer::create(&wav_path, SAMPLE_RATE) {
            Ok(w) => w,
            Err(e) => return Response::err(format!("cannot write {}: {e}", wav_path.display())),
        };
        let keep_local = prep.local_reason.is_some();
        for (a, b, para_end) in pieces {
            let opts = RenderOpts { lang: None, keep_local, rate, first: false, cacheable: true, para_end };
            let written = match render(&self.router, &prep.text[a..b], opts).await {
                Ok(r) => wav.write(&r.samples).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            if let Err(e) = written {
                drop(wav);
                let _ = std::fs::remove_file(&wav_path);
                return Response::err(format!("export stopped at {}%: {e}", a * 100 / prep.text.len().max(1)));
            }
        }
        let secs = wav.seconds();
        if let Err(e) = wav.finish() {
            let _ = std::fs::remove_file(&wav_path);
            return Response::err(format!("cannot finish {}: {e}", wav_path.display()));
        }
        if convert {
            let done = tokio::process::Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(&wav_path)
                .arg(&out_path)
                .stdin(std::process::Stdio::null())
                .output()
                .await;
            let _ = std::fs::remove_file(&wav_path);
            match done {
                Ok(o) if o.status.success() => {}
                Ok(o) => return Response::err(format!("ffmpeg failed: {}", String::from_utf8_lossy(&o.stderr).trim())),
                Err(e) => return Response::err(format!("ffmpeg failed: {e}")),
            }
        }
        let (m, s) = ((secs / 60.0) as u64, (secs % 60.0) as u64);
        Response::ok(format!("Wrote {} ({m} min {s:02} s of audio)", out_path.display())).with(serde_json::json!({"out": out, "seconds": secs.round(), "title": prep.title}))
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
            // Whether the top-bar icon is showing (the window relies on it to start hidden).
            "tray": crate::tray::SHOWN.load(Ordering::SeqCst),
            "local_voice_installed": self.router.kokoro.installed() || self.router.piper.installed(),
            "local_voice_loaded": self.router.kokoro.loaded() || self.router.piper.loaded(),
            "offline": {
                "engine": cfg.local.engine,
                "kokoro": {"installed": self.router.kokoro.installed(), "loaded": self.router.kokoro.loaded()},
                "piper": {"installed": self.router.piper.installed(), "loaded": self.router.piper.loaded(), "voices": self.router.piper.voices()},
            },
            "breakers": self.router.breaker_report(),
            "ocr": crate::ocr::progress(),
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
            "session": s.id,
            "reading": s.prepared.reading,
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
            "target": s.prepared.doc_target,
            "page": books::page_at(&s.prepared.pages, off),
            "pages": s.prepared.pages.len(),
            "pages_exact": s.prepared.pages_exact,
            "page_range": books::page_range(&s.prepared.pages),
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
        let prep = self.prepare(&c.text, profile, title, Origin::capture(&c), None, cfg.cache.cache_hotkey_reads);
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
        let prep = self.prepare(&c.text, profile, title, Origin::capture(&c), None, cfg.cache.cache_hotkey_reads);
        self.start(prep, 0).await
    }

    pub async fn handle(self: &Arc<Self>, req: Request) -> Response {
        // Command name only: never log the text being read.
        tracing::debug!("request: {}", serde_json::to_value(&req).ok().and_then(|v| v["cmd"].as_str().map(String::from)).unwrap_or_default());
        match req {
            Request::Say { text, profile, lang, local, url } => {
                let profile = profile.unwrap_or_else(|| text::guess_profile(&text));
                let cfg = self.cfg();
                let title = title_of(&text);
                let origin = Origin { source: if url.is_some() { "browser".into() } else { "cli".into() }, url, ..Default::default() };
                let mut prep = self.prepare(&text, profile, title, origin, None, cfg.cache.cache_hotkey_reads);
                prep.lang = lang.map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty());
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
            Request::Open { target, from_start, page } => {
                // A book that needs OCR takes minutes the first time: answer now, finish in
                // the background, and start reading when it's ready, unless something else
                // was started or stopped meanwhile.
                let before = self.activity.load(Ordering::SeqCst);
                let me = self.clone();
                let t = target.clone();
                let mut task = tokio::spawn(async move { me.open(t, from_start, page, before).await });
                match tokio::time::timeout(std::time::Duration::from_secs(4), &mut task).await {
                    Ok(r) => r.unwrap_or_else(|e| Response::err(e.to_string())),
                    Err(_) => {
                        let name = target.rsplit('/').next().unwrap_or(&target).to_string();
                        let failed = name.clone();
                        tokio::spawn(async move {
                            if let Ok(r) = task.await {
                                if !r.ok {
                                    notify("Speak All", &format!("Could not read {failed}: {}", r.message));
                                }
                            }
                        });
                        let what = match crate::ocr::progress() {
                            Some(p) => format!("Recognising the text of {} ({} pages, OCR)", p.title, p.total),
                            None => format!("Preparing {name}"),
                        };
                        Response::ok(format!("{what} · reading starts when it's ready"))
                    }
                }
            }
            Request::ClearRecent { target } => {
                // The document being read would be saved again within seconds (and on stop):
                // forget it for this reading too.
                let mut g = self.session.lock().await;
                if let Some(s) = g.as_mut() {
                    if s.prepared.doc_target.is_some() && (target.is_none() || s.prepared.doc_target == target) {
                        s.prepared.doc_key = None;
                    }
                }
                let n = clear_positions(target.as_deref());
                drop(g);
                Response::ok(match (target.is_some(), n) {
                    (true, 0) => "Not in the list".to_string(),
                    (true, _) => "Removed from the list".to_string(),
                    (false, 0) => "The list is already empty".to_string(),
                    (false, n) => format!("Cleared {n} document{}", if n == 1 { "" } else { "s" }),
                })
            }
            Request::Recent => {
                let mut list: Vec<Position> = load_positions().0.into_values().filter(|p| p.target.is_some()).collect();
                list.sort_by_key(|p| std::cmp::Reverse(p.updated));
                // Positions written before one-per-document was enforced: keep the newest.
                let mut seen = std::collections::HashSet::new();
                list.retain(|p| seen.insert(p.target.clone()));
                let rows: Vec<_> = list
                    .iter()
                    .map(|p| {
                        let percent = if p.len > 0 { (p.offset as f64 * 100.0 / p.len as f64).round().min(100.0) } else { 0.0 };
                        serde_json::json!({"title": p.title, "target": p.target, "percent": percent, "updated": p.updated})
                    })
                    .collect();
                Response::ok(format!("{} recent document{}", rows.len(), if rows.len() == 1 { "" } else { "s" })).with(serde_json::Value::Array(rows))
            }
            Request::Export { target, out, rate } => self.export(&target, &out, rate).await,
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
            Request::Stop => match self.stop_and_mark().await {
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
            Request::SeekTo { sentence } => self.restart_at(move |s, _| sentence.min(s.sentences.len().saturating_sub(1))).await,
            Request::Sentences { from, count } => {
                let g = self.session.lock().await;
                let Some(s) = g.as_ref() else { return Response::err("Not reading") };
                let end = from.saturating_add(count.min(2000)).min(s.sentences.len());
                let items: Vec<_> = s.sentences[from.min(end)..end]
                    .iter()
                    .map(|x| serde_json::json!({"text": &s.prepared.text[x.start..x.end], "para_end": x.para_end}))
                    .collect();
                Response::ok(format!("{} sentences", items.len())).with(serde_json::json!({"session": s.id, "reading": s.prepared.reading, "from": from, "total": s.sentences.len(), "items": items}))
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
                    self.router.apply(&c);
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
                        self.router.apply(&c);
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

    // Top-bar icon (opens the window on demand; the window is not kept running).
    if daemon.cfg().ui.tray {
        tokio::spawn(crate::tray::spawn(daemon.clone()));
    }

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
            // Read each time, so a changed setting applies without a restart.
            let idle = Duration::from_secs(d.cfg().local.idle_unload_minutes * 60);
            d.router.kokoro.unload_if_idle(idle).await;
            d.router.piper.unload_if_idle(idle).await;
        }
    });

    let d = daemon.clone();
    tokio::spawn(async move {
        // SIGTERM is what systemd and logout send; Ctrl+C is SIGINT. Both save the reading
        // position and remove the socket.
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
        d.stop_session().await;
        let _ = std::fs::remove_file(socket_path());
        std::process::exit(0);
    });

    loop {
        // A failed accept (out of file descriptors, say) must not end the daemon.
        let stream = match listener.accept().await {
            Ok((s, _)) => s,
            Err(e) => {
                tracing::warn!("accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_windows_by_title() {
        assert!(is_private_window("Firefox", "Example Domain — Mozilla Firefox Private Browsing"));
        assert!(is_private_window("Google Chrome", "New Tab - Google Chrome (Incognito)"));
        assert!(is_private_window("Microsoft Edge", "News - Microsoft Edge [InPrivate]"));
        assert!(is_private_window("Tor Browser", "About Tor"));
        assert!(!is_private_window("Firefox", "Private equity explained — Mozilla Firefox"));
        assert!(!is_private_window("Firefox", "How incognito mode works — Mozilla Firefox"));
        assert!(!is_private_window("", ""));
    }

    #[test]
    fn deny_domains_cover_subdomains_only() {
        let deny = vec!["example.com".to_string(), "*.bank.test".to_string(), " ".to_string()];
        assert_eq!(denied_domain(&deny, "https://mail.example.com/inbox?x=1").as_deref(), Some("example.com"));
        assert_eq!(denied_domain(&deny, "https://www.example.com:8443/").as_deref(), Some("example.com"));
        assert_eq!(denied_domain(&deny, "http://my.bank.test/").as_deref(), Some("bank.test"));
        assert_eq!(denied_domain(&deny, "https://notexample.com/"), None);
        assert_eq!(denied_domain(&deny, "https://example.com.evil.org/"), None);
        assert_eq!(denied_domain(&deny, "not a url"), None);
    }

    #[test]
    fn privacy_reasons() {
        let mut cfg = Config::default();
        cfg.privacy.deny_domains = vec!["example.com".into()];
        let web = Origin { source: "browser".into(), url: Some("https://example.com/a".into()), ..Default::default() };
        assert!(local_reason(&cfg, Profile::Plain, &web).unwrap().contains("example.com"));
        let private = Origin { source: "atspi".into(), app: "Firefox".into(), window: "x — Mozilla Firefox Private Browsing".into(), ..Default::default() };
        assert_eq!(local_reason(&cfg, Profile::Plain, &private).as_deref(), Some("private browsing window"));
        let plain = Origin { source: "atspi".into(), app: "Firefox".into(), window: "x — Mozilla Firefox".into(), ..Default::default() };
        assert_eq!(local_reason(&cfg, Profile::Plain, &plain), None);
        let vault = Origin { app: "KeePassXC".into(), ..Origin::of("atspi") };
        assert!(local_reason(&cfg, Profile::Plain, &vault).unwrap().contains("deny-list"));
    }

    #[test]
    fn deny_entries_match_in_any_written_form() {
        let deny = |e: &str| vec![e.to_string()];
        for e in ["mybank.com", "https://mybank.com", "mybank.com/", "mybank.com:443", "https://www.MyBank.com/login?x=1", "*.mybank.com", "mybank.com."] {
            assert_eq!(denied_domain(&deny(e), "https://mail.mybank.com/inbox").as_deref(), Some("mybank.com"), "{e}");
            assert!(denied_domain(&deny(e), "https://www.mybank.com.:8443/").is_some(), "{e}");
        }
        assert!(denied_domain(&deny("bücher.de"), "https://xn--bcher-kva.de/").is_some());
        assert!(denied_domain(&deny("xn--bcher-kva.de"), "https://bücher.de/").is_some());
        assert!(denied_domain(&deny("mybank.com"), "https://notmybank.com/").is_none());
        assert!(denied_domain(&deny(" "), "https://mybank.com/").is_none());
    }

    #[test]
    fn a_redirect_to_a_denied_site_keeps_the_text_local() {
        let mut cfg = Config::default();
        cfg.privacy.deny_domains = vec!["mybank.com".into()];
        let o = Origin { url: Some("https://t.co/abc".into()), fetched_url: Some("https://mybank.com/statement".into()), ..Origin::of("document") };
        assert!(local_reason(&cfg, Profile::Plain, &o).is_some());
    }

    #[test]
    fn a_changed_document_resumes_from_its_last_position() {
        let pos = |offset, updated, target: &str| Position { offset, title: "t".into(), updated, target: Some(target.into()), len: 100 };
        let mut p = Positions::default();
        p.0.insert("old".into(), pos(10, 1, "https://news.example/a"));
        p.0.insert("newer".into(), pos(40, 2, "https://news.example/a"));
        p.0.insert("other".into(), pos(70, 3, "/home/x/b.md"));
        assert_eq!(saved_offset(&p, "newer", "https://news.example/a"), 40);
        assert_eq!(saved_offset(&p, "changed", "https://news.example/a"), 40);
        assert_eq!(saved_offset(&p, "changed", "/home/x/c.md"), 0);
    }

    #[test]
    fn clearing_the_list_forgets_documents_only() {
        let pos = |target: Option<&str>| Position { offset: 5, title: "t".into(), updated: 1, target: target.map(String::from), len: 10 };
        let fill = || {
            let mut p = Positions::default();
            p.0.insert("a".into(), pos(Some("/books/a.epub")));
            p.0.insert("b".into(), pos(Some("https://example.org/b")));
            p.0.insert("c".into(), pos(None));
            p
        };
        let mut p = fill();
        assert_eq!(forget(&mut p, Some("/books/a.epub")), 1);
        assert!(!p.0.contains_key("a") && p.0.contains_key("b"));
        let mut p = fill();
        assert_eq!(forget(&mut p, None), 2);
        assert_eq!(p.0.keys().collect::<Vec<_>>(), vec!["c"]);
    }

    #[test]
    fn old_positions_are_dropped_first() {
        let mut p = Positions::default();
        for i in 0..(MAX_POSITIONS + 5) {
            p.0.insert(format!("k{i}"), Position { offset: 1, title: String::new(), updated: i as i64, target: None, len: 10 });
        }
        prune_positions(&mut p);
        assert_eq!(p.0.len(), MAX_POSITIONS);
        assert!(!p.0.contains_key("k0") && !p.0.contains_key("k4") && p.0.contains_key("k5"));
    }

    #[test]
    fn positions_from_older_versions_still_load() {
        let p: Positions = serde_json::from_str(r#"{"abc": {"offset": 12, "title": "Book", "updated": 5}}"#).unwrap();
        assert_eq!((p.0["abc"].offset, p.0["abc"].len, p.0["abc"].target.clone()), (12, 0, None));
    }

    #[test]
    fn pieces_cover_text_from_the_start_sentence() {
        let cfg = Config::default();
        let text = "One two three. Four five six.\n\nSeven eight. Nine ten.";
        let s = segment::sentences(text);
        let all = pieces_from(text, &s, 0, &cfg);
        assert_eq!(all.first().unwrap().0, 0);
        assert_eq!(all.last().unwrap().1, text.len());
        assert!(all.last().unwrap().2);
        let later = pieces_from(text, &s, 2, &cfg);
        assert_eq!(&text[later[0].0..later[0].0 + 5], "Seven");
    }
}
