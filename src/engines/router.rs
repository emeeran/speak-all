//! Router (PRD §8.4, §8.7): picks an engine per chunk from the configured chain, with
//! circuit breakers, privacy routing and voice pairing. The last tier is the offline
//! neural voices (Kokoro, Piper); if none is installed the error is reported, not spoken
//! by a robotic voice.

use super::edge::EdgeEngine;
use super::gtts::GttsEngine;
use super::kokoro::{KokoroEngine, PiperEngine};
use super::{EngineError, EngineId, Speech};
use crate::cache::AudioCache;
use crate::config::Config;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

pub struct ChunkRequest<'a> {
    pub text: &'a str,
    pub lang: &'a str,
    pub rate: f32,
    /// Privacy: this text must not go to third-party services (PRD §8.8).
    pub local_only: bool,
    pub first: bool,
    pub cacheable: bool,
}

pub struct Synthesized {
    pub speech: Speech,
    pub engine: EngineId,
    pub voice: String,
    /// Remaining speed-up to apply with local time-stretch.
    pub stretch: f32,
}

/// Consecutive empty answers (across different texts) that open the circuit breaker.
const REJECTED_LIMIT: u32 = 3;

#[derive(Debug, Clone, Default, Serialize)]
pub struct BreakerState {
    pub failures: u32,
    /// Texts refused in a row (empty audio). One refusal is about the text; a run of them,
    /// across different texts, means the service is failing quietly.
    pub rejected: u32,
    #[serde(skip)]
    pub open_until: Option<Instant>,
    pub last_error: Option<String>,
}

pub struct Router {
    pub cfg: Arc<RwLock<Config>>,
    pub edge: EdgeEngine,
    pub gtts: GttsEngine,
    pub kokoro: KokoroEngine,
    pub piper: PiperEngine,
    pub cache: AudioCache,
    breakers: Mutex<HashMap<&'static str, BreakerState>>,
}

impl Router {
    pub fn new(cfg: Arc<RwLock<Config>>) -> Self {
        let c = cfg.read().unwrap().clone();
        Self {
            edge: EdgeEngine::new(&c.edge),
            gtts: GttsEngine::new(&c.gtts.tld, c.gtts.min_interval_ms),
            kokoro: KokoroEngine::new(&c.local),
            piper: PiperEngine::new(&c.local),
            cache: AudioCache::new(c.cache.max_mb),
            breakers: Mutex::new(HashMap::new()),
            cfg,
        }
    }

    /// Apply changed settings that the engines copied at start-up (Reload / Configure).
    pub fn apply(&self, cfg: &Config) {
        self.edge.apply(&cfg.edge);
        self.cache.set_max_mb(cfg.cache.max_mb);
    }

    fn open(&self, id: EngineId) -> bool {
        let b = self.breakers.lock().unwrap();
        b.get(id.name()).and_then(|s| s.open_until).map(|t| Instant::now() < t).unwrap_or(false)
    }

    fn record(&self, id: EngineId, result: Result<(), &EngineError>, blocked_minutes: u64) {
        let mut b = self.breakers.lock().unwrap();
        let s = b.entry(id.name()).or_default();
        match result {
            Ok(()) => {
                s.failures = 0;
                s.rejected = 0;
                s.open_until = None;
            }
            Err(EngineError::Blocked(e)) => {
                s.failures += 1;
                s.last_error = Some(e.clone());
                // Edge: 2 consecutive blocks open the breaker (PRD §8.4a); gTTS likewise for 429s.
                if s.failures >= 2 {
                    s.open_until = Some(Instant::now() + Duration::from_secs(blocked_minutes * 60));
                    tracing::warn!("{}: circuit breaker open for {blocked_minutes} min: {e}", id.name());
                }
            }
            Err(EngineError::Transient(e)) => {
                s.failures += 1;
                s.last_error = Some(e.clone());
                if s.failures >= 2 {
                    s.open_until = Some(Instant::now() + Duration::from_secs(60));
                }
            }
            Err(EngineError::Rejected(e)) => {
                s.rejected += 1;
                s.last_error = Some(e.clone());
                // Empty audio on consecutive requests is a breakage signal (PRD §8.4a/§8.7).
                if s.rejected >= REJECTED_LIMIT {
                    s.open_until = Some(Instant::now() + Duration::from_secs(blocked_minutes * 60));
                    tracing::warn!("{}: circuit breaker open for {blocked_minutes} min after {} empty answers: {e}", id.name(), s.rejected);
                }
            }
            // Not installed: says nothing about whether the engine is down.
            Err(EngineError::Unavailable(e)) => s.last_error = Some(e.clone()),
        }
    }

    pub fn breaker_report(&self) -> HashMap<String, serde_json::Value> {
        let b = self.breakers.lock().unwrap();
        b.iter()
            .map(|(k, v)| {
                let open_secs = v.open_until.map(|t| t.saturating_duration_since(Instant::now()).as_secs()).unwrap_or(0);
                (k.to_string(), serde_json::json!({"failures": v.failures, "open_for_secs": open_secs, "last_error": v.last_error}))
            })
            .collect()
    }

    fn edge_voice(cfg: &Config, lang: &str) -> String {
        cfg.edge.per_language.get(lang).cloned().unwrap_or_else(|| cfg.edge.voice.clone())
    }

    fn local_voice(cfg: &Config, lang: &str) -> String {
        if let Some(v) = cfg.local.per_language.get(lang) {
            return v.clone();
        }
        if lang == "en" {
            // Voice continuity: the local voice paired with the primary remote voice (PRD §8.7).
            if let Some(v) = cfg.local.paired_voice.get(&cfg.edge.voice) {
                return v.clone();
            }
        }
        cfg.local.voice.clone()
    }

    /// Load the preferred offline model ahead of need (PRD §8.13: remote health degraded).
    pub async fn prewarm_local(&self, cfg: &Config) {
        match cfg.local.engine.as_str() {
            "piper" => self.piper.prewarm().await,
            _ => self.kokoro.prewarm().await,
        }
    }

    pub async fn synthesize(&self, req: &ChunkRequest<'_>) -> Result<Synthesized, String> {
        let cfg = self.cfg.read().unwrap().clone();
        let third_party_ok = cfg.third_party_allowed() && cfg.privacy.consent_third_party && !req.local_only;
        let timeout = Duration::from_millis(if req.first { cfg.routing.first_audio_timeout_ms } else { cfg.routing.chunk_timeout_ms });
        let mut errors = Vec::new();
        let local_covers = self.kokoro.supports(req.lang) || self.piper.voice_for(&cfg.local, req.lang).is_some();

        for tier in &cfg.routing.chain {
            match tier.as_str() {
                "edge" if third_party_ok && cfg.edge.enabled && !self.open(EngineId::Edge) => {
                    let voice = Self::edge_voice(&cfg, req.lang);
                    let pct = (((req.rate - 1.0) * 100.0).round() as i32).clamp(-50, cfg.edge.max_native_rate_pct);
                    let stretch = req.rate / (1.0 + pct as f32 / 100.0);
                    let key = AudioCache::key(&["edge", &voice, &pct.to_string(), req.text]);
                    let use_cache = req.cacheable && cfg.cache.enabled;
                    if use_cache {
                        if let Some(sp) = self.cache.get(&key) {
                            return Ok(Synthesized { speech: sp, engine: EngineId::Edge, voice, stretch });
                        }
                    }
                    let got = match self.edge.synthesize_mp3(req.text, &voice, pct, timeout).await {
                        Ok((mp3, words)) => match crate::audio::decode::decode_mp3(&mp3) {
                            Ok(samples) => Ok((mp3, samples, words)),
                            Err(e) => Err(EngineError::Transient(format!("edge decode: {e}"))),
                        },
                        Err(e) => Err(e),
                    };
                    match got {
                        Ok((mp3, samples, words)) => {
                            self.record(EngineId::Edge, Ok(()), cfg.edge.breaker_minutes);
                            if use_cache {
                                self.cache.put_mp3(&key, &mp3, &words);
                            }
                            return Ok(Synthesized { speech: Speech::Pcm { samples, words }, engine: EngineId::Edge, voice, stretch });
                        }
                        Err(e) => {
                            tracing::warn!("edge failed: {e}");
                            self.record(EngineId::Edge, Err(&e), cfg.edge.breaker_minutes);
                            errors.push(format!("edge: {e}"));
                            // Remote health degraded: load the local model now (PRD §8.13).
                            if !cfg.routing.online_only {
                                self.prewarm_local(&cfg).await;
                            }
                        }
                    }
                }
                "gtts" if third_party_ok && cfg.gtts.enabled && !self.open(EngineId::Gtts) => {
                    if cfg.gtts.use_for == "uncovered-languages" && local_covers {
                        continue;
                    }
                    let key = AudioCache::key(&["gtts", req.lang, &cfg.gtts.tld, req.text]);
                    if req.cacheable && cfg.cache.enabled {
                        if let Some(sp) = self.cache.get(&key) {
                            return Ok(Synthesized { speech: sp, engine: EngineId::Gtts, voice: format!("gtts-{}", req.lang), stretch: req.rate });
                        }
                    }
                    match self.gtts.synthesize(req.text, req.lang).await {
                        Ok((sp, mp3s)) => {
                            self.record(EngineId::Gtts, Ok(()), cfg.gtts.breaker_minutes);
                            if req.cacheable && cfg.cache.enabled {
                                let Speech::Pcm { words, .. } = &sp;
                                self.cache.put_mp3_pieces(&key, &mp3s, words);
                            }
                            return Ok(Synthesized { speech: sp, engine: EngineId::Gtts, voice: format!("gtts-{}", req.lang), stretch: req.rate });
                        }
                        Err(e) => {
                            tracing::warn!("gtts failed: {e}");
                            self.record(EngineId::Gtts, Err(&e), cfg.gtts.breaker_minutes);
                            errors.push(format!("gtts: {e}"));
                        }
                    }
                }
                // Online only: no offline fallback, except for text that must stay local.
                "local" if cfg.routing.online_only && !req.local_only => {
                    errors.push("offline voice skipped (online voices only)".into());
                }
                "local" => {
                    // Preferred offline provider first, then the others that are installed.
                    let mut order = vec![cfg.local.engine.as_str()];
                    order.extend(["kokoro", "piper"].into_iter().filter(|e| *e != cfg.local.engine));
                    for engine in order {
                        match engine {
                            "kokoro" if self.kokoro.supports(req.lang) => {
                                let voice = Self::local_voice(&cfg, req.lang);
                                let speed = req.rate.clamp(0.8, 1.3);
                                match self.kokoro.synthesize(req.text, &voice, req.lang, speed).await {
                                    Ok(sp) => return Ok(Synthesized { speech: sp, engine: EngineId::Kokoro, voice, stretch: req.rate / speed }),
                                    Err(e) => errors.push(format!("kokoro: {e}")),
                                }
                            }
                            "piper" => {
                                if let Some(voice) = self.piper.voice_for(&cfg.local, req.lang) {
                                    let speed = req.rate.clamp(0.8, 1.5);
                                    match self.piper.synthesize(req.text, &voice, req.lang, speed).await {
                                        Ok(sp) => return Ok(Synthesized { speech: sp, engine: EngineId::Piper, voice, stretch: req.rate / speed }),
                                        Err(e) => errors.push(format!("piper: {e}")),
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if self.kokoro.installed() || self.piper.installed() {
                        errors.push(format!("local: no offline voice for language '{}'", req.lang));
                    } else {
                        errors.push("local: no offline voice installed (install Kokoro or Piper)".into());
                    }
                }
                _ => {}
            }
        }
        Err(if errors.is_empty() { "no engine available (check consent, privacy settings and local voice)".into() } else { errors.join("; ") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn router() -> Router {
        Router::new(Arc::new(RwLock::new(Config::default())))
    }

    #[test]
    fn two_blocks_open_the_breaker() {
        let r = router();
        let e = EngineError::Blocked("HTTP 403".into());
        r.record(EngineId::Edge, Err(&e), 30);
        assert!(!r.open(EngineId::Edge));
        r.record(EngineId::Edge, Err(&e), 30);
        assert!(r.open(EngineId::Edge));
        r.record(EngineId::Edge, Ok(()), 30);
        assert!(!r.open(EngineId::Edge));
    }

    #[test]
    fn a_refused_text_does_not_open_the_breaker_but_a_run_does() {
        let r = router();
        let e = EngineError::Rejected("no audio".into());
        // Refusals between successes: each is about its own text.
        for _ in 0..5 {
            r.record(EngineId::Edge, Err(&e), 30);
            r.record(EngineId::Edge, Ok(()), 30);
        }
        assert!(!r.open(EngineId::Edge));
        // Nothing but empty answers: the service is failing quietly.
        for _ in 0..REJECTED_LIMIT - 1 {
            r.record(EngineId::Edge, Err(&e), 30);
        }
        assert!(!r.open(EngineId::Edge));
        r.record(EngineId::Edge, Err(&e), 30);
        assert!(r.open(EngineId::Edge));
    }
}
