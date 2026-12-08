//! Playback thread: streams PCM to PipeWire (`pw-cat`), with ALSA/ffplay fallbacks (PRD A-1).
//! Writes are paced against a playback clock so position (for highlighting and resume),
//! pause and stop are accurate to within ~0.2 s.

use crate::engines::{EngineId, Speech, WordTiming, SAMPLE_RATE};
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// One synthesized chunk ready to play.
pub struct PlayItem {
    pub chunk: usize,
    /// Byte offset of the chunk in the session text.
    pub doc_offset: usize,
    pub speech: Speech,
    pub engine: EngineId,
    pub voice: String,
}

#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub chunk: Option<usize>,
    pub doc_offset: usize,
    pub words: Vec<WordTiming>,
    /// Milliseconds of the current chunk already heard.
    pub played_ms: f64,
    pub engine: Option<EngineId>,
    pub voice: String,
    pub finished: bool,
    pub error: Option<String>,
}

impl Progress {
    /// Byte offset in the session text of the word being spoken now.
    pub fn current_offset(&self) -> usize {
        let mut off = self.doc_offset;
        for w in &self.words {
            if w.start_ms <= self.played_ms {
                off = self.doc_offset + w.text_start;
            } else {
                break;
            }
        }
        off
    }

    pub fn current_word(&self) -> Option<(usize, usize)> {
        self.words
            .iter()
            .take_while(|w| w.start_ms <= self.played_ms)
            .last()
            .map(|w| (self.doc_offset + w.text_start, w.text_len))
    }
}

pub struct Shared {
    pub paused: AtomicBool,
    pub stop: AtomicBool,
    pub progress: Mutex<Progress>,
    pub volume: Mutex<f32>,
}

impl Shared {
    pub fn new(volume: f32) -> Arc<Self> {
        Arc::new(Self { paused: AtomicBool::new(false), stop: AtomicBool::new(false), progress: Mutex::new(Progress::default()), volume: Mutex::new(volume) })
    }
}

const LEAD_SECS: f64 = 0.20;
const BLOCK: usize = 480; // 20 ms

fn spawn_sink() -> anyhow::Result<Child> {
    let rate = SAMPLE_RATE.to_string();
    let candidates: Vec<(&str, Vec<String>)> = vec![
        (
            "pw-cat",
            ["--playback", "--raw", "--format", "f32", "--rate", &rate, "--channels", "1", "--media-role", "Accessibility", "--latency", "60ms", "-P", "{ media.name = \"Speak All\" application.name = \"Speak All\" }", "-"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        ),
        ("aplay", ["-q", "-t", "raw", "-f", "FLOAT_LE", "-r", &rate, "-c", "1"].iter().map(|s| s.to_string()).collect()),
        (
            "ffplay",
            ["-nodisp", "-autoexit", "-loglevel", "quiet", "-f", "f32le", "-ar", &rate, "-ch_layout", "mono", "-i", "-"].iter().map(|s| s.to_string()).collect(),
        ),
    ];
    let mut last_err = None;
    for (bin, args) in candidates {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(crate::config::cache_dir().join("audio-sink.log")).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        match Command::new(bin).args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(log).spawn() {
            Ok(mut c) => {
                // A sink that rejects its arguments exits at once: try the next one.
                std::thread::sleep(Duration::from_millis(30));
                match c.try_wait() {
                    Ok(None) => return Ok(c),
                    Ok(Some(st)) => last_err = Some(std::io::Error::other(format!("{bin} exited: {st}"))),
                    Err(e) => last_err = Some(e),
                }
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(anyhow::anyhow!("no audio output program found (pw-cat, aplay, ffplay): {:?}", last_err))
}

/// Run the playback loop on a dedicated thread until the channel closes or stop is requested.
pub fn spawn(mut rx: mpsc::Receiver<PlayItem>, shared: Arc<Shared>) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("speak-all-player".into())
        .spawn(move || {
            let mut sink: Option<Child> = None;
            let sr = SAMPLE_RATE as f64;
            let mut written: u64 = 0; // samples written to the sink
            let mut clock: f64 = 0.0; // samples heard (approximately)
            let mut last_tick = Instant::now();

            let tick = |clock: &mut f64, last: &mut Instant, paused: bool, written: u64| {
                let now = Instant::now();
                if !paused {
                    *clock += now.duration_since(*last).as_secs_f64() * sr;
                    if *clock > written as f64 {
                        *clock = written as f64; // underrun: the clock cannot run ahead of the audio
                    }
                }
                *last = now;
            };

            'items: while let Some(item) = rx.blocking_recv() {
                if shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                match item.speech {
                    Speech::Pcm { samples, words } => {
                        if sink.is_none() {
                            match spawn_sink() {
                                Ok(c) => {
                                    sink = Some(c);
                                    written = 0;
                                    clock = 0.0;
                                    last_tick = Instant::now();
                                }
                                Err(e) => {
                                    shared.progress.lock().unwrap().error = Some(e.to_string());
                                    break;
                                }
                            }
                        }
                        let chunk_start = written as f64;
                        {
                            let mut p = shared.progress.lock().unwrap();
                            p.chunk = Some(item.chunk);
                            p.doc_offset = item.doc_offset;
                            p.words = words;
                            p.played_ms = 0.0;
                            p.engine = Some(item.engine);
                            p.voice = item.voice.clone();
                        }
                        let mut i = 0;
                        while i < samples.len() {
                            if shared.stop.load(Ordering::SeqCst) {
                                break 'items;
                            }
                            let paused = shared.paused.load(Ordering::SeqCst);
                            tick(&mut clock, &mut last_tick, paused, written);
                            shared.progress.lock().unwrap().played_ms = ((clock - chunk_start).max(0.0)) / sr * 1000.0;
                            if paused || (written as f64 - clock) > LEAD_SECS * sr {
                                std::thread::sleep(Duration::from_millis(10));
                                continue;
                            }
                            let end = (i + BLOCK).min(samples.len());
                            let vol = *shared.volume.lock().unwrap();
                            let bytes: Vec<u8> = samples[i..end].iter().flat_map(|s| (s * vol).clamp(-1.0, 1.0).to_le_bytes()).collect();
                            let stdin = sink.as_mut().unwrap().stdin.as_mut().unwrap();
                            if stdin.write_all(&bytes).is_err() {
                                shared.progress.lock().unwrap().error = Some("audio output closed".into());
                                break 'items;
                            }
                            written += (end - i) as u64;
                            i = end;
                        }
                    }
                    Speech::External { text, lang } => {
                        {
                            let mut p = shared.progress.lock().unwrap();
                            p.chunk = Some(item.chunk);
                            p.doc_offset = item.doc_offset;
                            p.words.clear();
                            p.engine = Some(EngineId::System);
                        }
                        let child = Command::new("spd-say").args(["-w", "-l", &lang, "--", &text]).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
                        if let Ok(mut c) = child {
                            loop {
                                if shared.stop.load(Ordering::SeqCst) {
                                    let _ = c.kill();
                                    let _ = Command::new("spd-say").arg("-C").status();
                                    break 'items;
                                }
                                if let Ok(Some(_)) = c.try_wait() {
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(50));
                            }
                        }
                    }
                }
            }
            // Let queued audio finish unless stopped.
            while !shared.stop.load(Ordering::SeqCst) && sink.is_some() && clock < written as f64 {
                let paused = shared.paused.load(Ordering::SeqCst);
                tick(&mut clock, &mut last_tick, paused, written);
                std::thread::sleep(Duration::from_millis(20));
            }
            if let Some(mut c) = sink {
                if shared.stop.load(Ordering::SeqCst) {
                    let _ = c.kill();
                } else {
                    drop(c.stdin.take());
                    let _ = c.wait();
                }
            }
            shared.progress.lock().unwrap().finished = true;
        })
        .expect("spawn player thread")
}
