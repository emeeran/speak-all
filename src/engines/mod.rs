//! Speech engines (PRD §8): Edge TTS (primary), gTTS (language coverage), and the natural
//! offline voices Kokoro and Piper. No robotic formant voices are used.

pub mod edge;
pub mod edge_gec;
pub mod gtts;
pub mod helper;
pub mod kokoro;
pub mod router;

use serde::Serialize;

pub const SAMPLE_RATE: u32 = 24_000;

/// Word timing relative to the start of a chunk's audio; `start`/`len` are byte offsets in the chunk text.
#[derive(Debug, Clone, Serialize)]
pub struct WordTiming {
    pub start_ms: f64,
    pub dur_ms: f64,
    pub text_start: usize,
    pub text_len: usize,
}

/// Synthesized audio for one chunk.
#[derive(Debug, Clone)]
pub enum Speech {
    /// Mono f32 PCM at `SAMPLE_RATE`.
    Pcm { samples: Vec<f32>, words: Vec<WordTiming> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineId {
    Edge,
    Gtts,
    Kokoro,
    Piper,
}

impl EngineId {
    #[allow(dead_code)]
    pub fn third_party(self) -> bool {
        matches!(self, EngineId::Edge | EngineId::Gtts)
    }
    pub fn name(self) -> &'static str {
        match self {
            EngineId::Edge => "edge",
            EngineId::Gtts => "gtts",
            EngineId::Kokoro => "kokoro",
            EngineId::Piper => "piper",
        }
    }
}

/// Estimate word timings when an engine returns none: spread the voiced duration over the
/// words in proportion to their length (plus a small per-word constant). PRD §8.9 (P0 path).
pub fn estimate_word_timings(text: &str, samples: &[f32]) -> Vec<WordTiming> {
    let sr = SAMPLE_RATE as f64;
    let thresh = 0.01f32;
    let first = samples.iter().position(|s| s.abs() > thresh).unwrap_or(0);
    let last = samples.iter().rposition(|s| s.abs() > thresh).unwrap_or(samples.len());
    let (t0, t1) = (first as f64 / sr * 1000.0, last as f64 / sr * 1000.0);
    let words: Vec<(usize, &str)> = word_spans(text);
    let weight: Vec<f64> = words.iter().map(|(_, w)| w.chars().count() as f64 + 2.0).collect();
    let total: f64 = weight.iter().sum::<f64>().max(1.0);
    let span = (t1 - t0).max(0.0);
    let mut t = t0;
    words
        .iter()
        .zip(weight)
        .map(|((start, w), wt)| {
            let d = span * wt / total;
            let wt = WordTiming { start_ms: t, dur_ms: d, text_start: *start, text_len: w.len() };
            t += d;
            wt
        })
        .collect()
}

pub fn word_spans(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                out.push((s, &text[s..i]));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    out
}

/// Map engine word texts (in order) onto byte offsets of `text`.
pub fn align_words(text: &str, items: &[(f64, f64, String)]) -> Vec<WordTiming> {
    let mut cursor = 0usize;
    let mut out = Vec::with_capacity(items.len());
    for (start_ms, dur_ms, word) in items {
        let w = word.trim();
        if w.is_empty() {
            continue;
        }
        if let Some(pos) = text[cursor..].find(w) {
            let s = cursor + pos;
            out.push(WordTiming { start_ms: *start_ms, dur_ms: *dur_ms, text_start: s, text_len: w.len() });
            cursor = s + w.len();
        }
    }
    out
}

#[derive(Debug)]
pub enum EngineError {
    /// Blocked, throttled, or protocol changed: open the circuit breaker.
    Blocked(String),
    /// Transient failure (network, timeout).
    Transient(String),
    /// Engine not installed or language not supported.
    Unavailable(String),
    /// The engine works but produced nothing for this particular text (for example a voice
    /// that cannot speak its script). Says nothing about the engine's health.
    Rejected(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Blocked(s) => write!(f, "blocked: {s}"),
            EngineError::Transient(s) => write!(f, "transient: {s}"),
            EngineError::Unavailable(s) => write!(f, "unavailable: {s}"),
            EngineError::Rejected(s) => write!(f, "rejected: {s}"),
        }
    }
}

impl std::error::Error for EngineError {}
