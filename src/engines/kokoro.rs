//! Offline voices (PRD §8.5, §8.13): Kokoro-82M (default, best quality) and Piper (lighter,
//! faster). Robotic formant voices (speech-dispatcher/eSpeak) are deliberately not used.
//!
//! Kokoro and Piper run in lazily started Python helpers (see `helper.rs`), killed after an
//! idle period. A native Rust (`ort`) port is planned (TASKS M1-34).

use super::helper::HelperProcess;
use super::{estimate_word_timings, EngineError, Speech};
use crate::config::{data_dir, LocalCfg};
use std::path::PathBuf;
use std::time::Duration;

/// Languages Kokoro v1.0 supports, mapped to kokoro-onnx language codes.
pub fn kokoro_lang(lang: &str) -> Option<&'static str> {
    Some(match lang {
        "en" => "en-us",
        "es" => "es",
        "fr" => "fr-fr",
        "hi" => "hi",
        "it" => "it",
        "ja" => "ja",
        "pt" => "pt-br",
        "zh" => "cmn",
        _ => return None,
    })
}

pub fn default_python() -> PathBuf {
    data_dir().join("venv/bin/python")
}

pub fn default_model_dir() -> PathBuf {
    data_dir().join("models")
}

pub fn default_piper_dir() -> PathBuf {
    data_dir().join("piper")
}

fn python_of(cfg: &LocalCfg) -> PathBuf {
    cfg.python.clone().map(PathBuf::from).unwrap_or_else(default_python)
}

// ───────────────────────────────────────────────────────── Kokoro

pub struct KokoroEngine {
    helper: HelperProcess,
    python: PathBuf,
    model_dir: PathBuf,
}

impl KokoroEngine {
    pub fn new(cfg: &LocalCfg) -> Self {
        let python = python_of(cfg);
        let model_dir = cfg.model_dir.clone().map(PathBuf::from).unwrap_or_else(default_model_dir);
        let script = crate::config::resource_path("helpers/kokoro_helper.py");
        Self { helper: HelperProcess::new("kokoro", python.clone(), script, vec![model_dir.clone().into()]), python, model_dir }
    }

    pub fn installed(&self) -> bool {
        self.python.exists() && self.model_dir.join("kokoro-v1.0.int8.onnx").exists() && self.model_dir.join("voices-v1.0.bin").exists()
    }

    pub fn supports(&self, lang: &str) -> bool {
        self.installed() && kokoro_lang(lang).is_some()
    }

    pub async fn prewarm(&self) {
        if self.installed() {
            self.helper.start().await;
        }
    }

    pub async fn synthesize(&self, text: &str, voice: &str, lang: &str, speed: f32) -> Result<Speech, EngineError> {
        let klang = kokoro_lang(lang).ok_or_else(|| EngineError::Unavailable(format!("kokoro: no voice for '{lang}'")))?;
        if !self.installed() {
            return Err(EngineError::Unavailable("kokoro not installed".into()));
        }
        let spoken = if lang == "en" { crate::text::normalize::normalize_en(text) } else { text.to_string() };
        let req = serde_json::json!({"text": spoken, "voice": voice, "lang": klang, "speed": speed});
        let samples = self.helper.request(&req, Duration::from_secs(60)).await?;
        // Numbers were expanded for synthesis; timings are estimated over the original text.
        let words = estimate_word_timings(text, &samples);
        Ok(Speech::Pcm { samples, words })
    }

    pub async fn unload_if_idle(&self, idle: Duration) {
        self.helper.unload_if_idle(idle).await
    }

    pub fn loaded(&self) -> bool {
        self.helper.loaded()
    }
}

// ───────────────────────────────────────────────────────── Piper

/// Piper (GPL-3.0 code) with public-domain/permissively licensed voices. Voices are named
/// like `en_US-ljspeech-medium` and stored as `<dir>/<name>.onnx` + `.onnx.json`.
pub struct PiperEngine {
    helper: HelperProcess,
    python: PathBuf,
    dir: PathBuf,
}

impl PiperEngine {
    pub fn new(cfg: &LocalCfg) -> Self {
        let python = python_of(cfg);
        let dir = cfg.piper_dir.clone().map(PathBuf::from).unwrap_or_else(default_piper_dir);
        let script = crate::config::resource_path("helpers/piper_helper.py");
        Self { helper: HelperProcess::new("piper", python.clone(), script, vec![dir.clone().into()]), python, dir }
    }

    pub fn voice_installed(&self, voice: &str) -> bool {
        self.python.exists() && self.dir.join(format!("{voice}.onnx")).exists() && self.dir.join(format!("{voice}.onnx.json")).exists()
    }

    /// Installed voice names.
    pub fn voices(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.dir)
            .map(|d| {
                d.flatten()
                    .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".onnx")).map(String::from))
                    .filter(|n| self.voice_installed(n))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    pub fn installed(&self) -> bool {
        !self.voices().is_empty()
    }

    /// The voice to use for `lang`: the configured one if installed, else any installed
    /// voice of that language (`en_US-…` → "en").
    pub fn voice_for(&self, cfg: &LocalCfg, lang: &str) -> Option<String> {
        if let Some(v) = cfg.piper_voices.get(lang) {
            if self.voice_installed(v) {
                return Some(v.clone());
            }
        }
        self.voices().into_iter().find(|v| v.split(['_', '-']).next() == Some(lang))
    }

    pub async fn prewarm(&self) {
        if self.installed() {
            self.helper.start().await;
        }
    }

    pub async fn synthesize(&self, text: &str, voice: &str, lang: &str, speed: f32) -> Result<Speech, EngineError> {
        if !self.voice_installed(voice) {
            return Err(EngineError::Unavailable(format!("piper voice {voice} not installed")));
        }
        let spoken = if lang == "en" { crate::text::normalize::normalize_en(text) } else { text.to_string() };
        let req = serde_json::json!({"text": spoken, "voice": voice, "speed": speed});
        let samples = self.helper.request(&req, Duration::from_secs(60)).await?;
        let words = estimate_word_timings(text, &samples);
        Ok(Speech::Pcm { samples, words })
    }

    pub async fn unload_if_idle(&self, idle: Duration) {
        self.helper.unload_if_idle(idle).await
    }

    pub fn loaded(&self) -> bool {
        self.helper.loaded()
    }
}

pub fn which(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}
