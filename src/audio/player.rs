//! Playback thread: streams PCM to PipeWire (`pw-cat`), with ALSA/ffplay fallbacks (PRD A-1).
//! Writes are paced against a playback clock so position (for highlighting and resume),
//! pause and stop are accurate to within ~0.2 s.

use crate::engines::{EngineId, Speech, WordTiming, SAMPLE_RATE};
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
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
    paused: AtomicBool,
    stop: AtomicBool,
    pub progress: Mutex<Progress>,
    pub volume: Mutex<f32>,
    /// Wakes the player when pause or stop changes, so it can sleep instead of polling.
    signal: (Mutex<()>, Condvar),
}

impl Shared {
    pub fn new(volume: f32) -> Arc<Self> {
        Arc::new(Self {
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            progress: Mutex::new(Progress::default()),
            volume: Mutex::new(volume),
            signal: (Mutex::new(()), Condvar::new()),
        })
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub fn set_paused(&self, paused: bool) {
        // Changed under the lock, so a player between its check and its wait still wakes.
        let _g = self.signal.0.lock().unwrap();
        self.paused.store(paused, Ordering::SeqCst);
        self.signal.1.notify_all();
    }

    pub fn request_stop(&self) {
        let _g = self.signal.0.lock().unwrap();
        self.stop.store(true, Ordering::SeqCst);
        self.signal.1.notify_all();
    }

    /// Sleep for up to `timeout` while `waiting` holds; pause and stop changes wake it early.
    fn wait_while(&self, timeout: Duration, mut waiting: impl FnMut(&Self) -> bool) {
        let g = self.signal.0.lock().unwrap();
        let _ = self.signal.1.wait_timeout_while(g, timeout, |_| waiting(self));
    }
}

/// Audio written ahead of what has been heard: the most, and the level at which the player
/// wakes to top it up again. Topping up in 80 ms steps wakes it about 12 times a second
/// while playing, where one 20 ms block at a time took 50.
const LEAD_SECS: f64 = 0.20;
const REFILL_SECS: f64 = 0.12;
const BLOCK: usize = 480; // 20 ms
/// A pause longer than this closes the audio output, so PipeWire can suspend the device
/// and the output program does not wait on in the background.
const RELEASE_AFTER: Duration = Duration::from_secs(3);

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
            let mut bytes: Vec<u8> = Vec::with_capacity(BLOCK * 4);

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
                if shared.stopped() {
                    break;
                }
                let Speech::Pcm { samples, words } = item.speech;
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
                    if shared.stopped() {
                        break 'items;
                    }
                    if shared.paused() {
                        tick(&mut clock, &mut last_tick, true, written);
                        // Wait for resume; after a while, give the audio output back.
                        let until = Instant::now() + RELEASE_AFTER;
                        while sink.is_some() && shared.paused() && !shared.stopped() && Instant::now() < until {
                            shared.wait_while(until - Instant::now(), |s| s.paused() && !s.stopped());
                        }
                        if shared.paused() && !shared.stopped() {
                            if let Some(mut c) = sink.take() {
                                let _ = c.kill();
                                let _ = c.wait();
                                // What it had not played yet is written again on resume.
                                let back = ((written as f64 - clock).max(0.0) as usize).min(i);
                                i -= back;
                                written -= back as u64;
                                clock = clock.min(written as f64);
                            }
                            while shared.paused() && !shared.stopped() {
                                shared.wait_while(Duration::from_secs(3600), |s| s.paused() && !s.stopped());
                            }
                        }
                        last_tick = Instant::now(); // a pause is not time heard
                        continue;
                    }
                    if sink.is_none() {
                        match spawn_sink() {
                            Ok(c) => {
                                sink = Some(c);
                                last_tick = Instant::now();
                            }
                            Err(e) => {
                                shared.progress.lock().unwrap().error = Some(e.to_string());
                                break 'items;
                            }
                        }
                    }
                    tick(&mut clock, &mut last_tick, false, written);
                    shared.progress.lock().unwrap().played_ms = ((clock - chunk_start).max(0.0)) / sr * 1000.0;
                    let ahead = written as f64 - clock;
                    if ahead > LEAD_SECS * sr {
                        // Sleep until the lead falls to the refill level.
                        let secs = (ahead - REFILL_SECS * sr) / sr;
                        shared.wait_while(Duration::from_secs_f64(secs.clamp(0.005, 0.1)), |s| !s.paused() && !s.stopped());
                        continue;
                    }
                    let end = (i + BLOCK).min(samples.len());
                    let vol = *shared.volume.lock().unwrap();
                    bytes.clear();
                    bytes.extend(samples[i..end].iter().flat_map(|s| (s * vol).clamp(-1.0, 1.0).to_le_bytes()));
                    let stdin = sink.as_mut().unwrap().stdin.as_mut().unwrap();
                    if stdin.write_all(&bytes).is_err() {
                        shared.progress.lock().unwrap().error = Some("audio output closed".into());
                        break 'items;
                    }
                    written += (end - i) as u64;
                    i = end;
                }
            }
            // Let queued audio finish unless stopped.
            while !shared.stopped() && sink.is_some() && clock < written as f64 {
                let paused = shared.paused();
                tick(&mut clock, &mut last_tick, paused, written);
                let left = Duration::from_secs_f64(((written as f64 - clock) / sr).clamp(0.005, 0.1));
                shared.wait_while(if paused { Duration::from_secs(1) } else { left }, |s| s.paused() == paused && !s.stopped());
            }
            if let Some(mut c) = sink {
                if shared.stopped() {
                    let _ = c.kill();
                    let _ = c.wait(); // or it stays behind as a dead entry in the process table
                } else {
                    drop(c.stdin.take());
                    let _ = c.wait();
                }
            }
            shared.progress.lock().unwrap().finished = true;
        })
        .expect("spawn player thread")
}
