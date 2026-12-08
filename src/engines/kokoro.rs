//! Local Kokoro-82M fallback (PRD §8.13) and the speech-dispatcher last resort.
//!
//! MVP implementation: Kokoro runs in a lazily started Python helper (kokoro-onnx, int8 model)
//! that the daemon talks to over stdin/stdout and kills after an idle period (lazy load and
//! idle unload, PRD §9.3). A native Rust (`ort`) port is planned (TASKS M1-34).

use super::{estimate_word_timings, EngineError, Speech};
use crate::config::{data_dir, LocalCfg};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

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

struct Helper {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

pub struct KokoroEngine {
    helper: Mutex<Option<Helper>>,
    last_used: Mutex<Instant>,
    python: PathBuf,
    script: PathBuf,
    model_dir: PathBuf,
}

pub fn default_python() -> PathBuf {
    data_dir().join("venv/bin/python")
}

pub fn default_model_dir() -> PathBuf {
    data_dir().join("models")
}

pub fn helper_script() -> PathBuf {
    // Installed layout first, then the source tree (development).
    let installed = data_dir().join("helpers/kokoro_helper.py");
    if installed.exists() {
        return installed;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("helpers/kokoro_helper.py")
}

impl KokoroEngine {
    pub fn new(cfg: &LocalCfg) -> Self {
        Self {
            helper: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            python: cfg.python.clone().map(PathBuf::from).unwrap_or_else(default_python),
            script: helper_script(),
            model_dir: cfg.model_dir.clone().map(PathBuf::from).unwrap_or_else(default_model_dir),
        }
    }

    pub fn installed(&self) -> bool {
        self.python.exists() && self.model_dir.join("kokoro-v1.0.int8.onnx").exists() && self.model_dir.join("voices-v1.0.bin").exists()
    }

    async fn ensure(&self) -> Result<(), EngineError> {
        let mut h = self.helper.lock().await;
        if let Some(helper) = h.as_mut() {
            if helper.child.try_wait().ok().flatten().is_none() {
                return Ok(());
            }
        }
        if !self.installed() {
            return Err(EngineError::Unavailable("kokoro not installed (run scripts/install-local-voice.sh)".into()));
        }
        let mut child = Command::new(&self.python)
            .arg(&self.script)
            .arg(&self.model_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| EngineError::Unavailable(format!("kokoro helper: {e}")))?;
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        *h = Some(Helper { child, stdin, stdout });
        Ok(())
    }

    /// Start loading the model ahead of need (PRD §8.13: pre-warm when remote health degrades).
    pub async fn prewarm(&self) {
        if self.installed() {
            let _ = self.ensure().await;
        }
    }

    pub async fn synthesize(&self, text: &str, voice: &str, lang: &str, speed: f32) -> Result<Speech, EngineError> {
        let klang = kokoro_lang(lang).ok_or_else(|| EngineError::Unavailable(format!("kokoro: no voice for '{lang}'")))?;
        self.ensure().await?;
        *self.last_used.lock().await = Instant::now();
        let spoken = if lang == "en" { crate::text::normalize::normalize_en(text) } else { text.to_string() };
        let mut guard = self.helper.lock().await;
        let h = guard.as_mut().unwrap();
        let req = serde_json::json!({"text": spoken, "voice": voice, "lang": klang, "speed": speed}).to_string() + "\n";
        let io = async {
            h.stdin.write_all(req.as_bytes()).await?;
            h.stdin.flush().await?;
            let mut header = String::new();
            h.stdout.read_line(&mut header).await?;
            let v: serde_json::Value = serde_json::from_str(header.trim()).map_err(std::io::Error::other)?;
            if v["ok"] != true {
                return Err(std::io::Error::other(v["error"].as_str().unwrap_or("kokoro error").to_string()));
            }
            let n = v["n"].as_u64().unwrap_or(0) as usize;
            let mut buf = vec![0u8; n * 4];
            h.stdout.read_exact(&mut buf).await?;
            Ok::<_, std::io::Error>(buf)
        };
        let buf = match tokio::time::timeout(Duration::from_secs(60), io).await {
            Ok(Ok(b)) => b,
            Ok(Err(e)) => {
                *guard = None;
                return Err(EngineError::Transient(format!("kokoro: {e}")));
            }
            Err(_) => {
                *guard = None;
                return Err(EngineError::Transient("kokoro: timed out".into()));
            }
        };
        let samples: Vec<f32> = buf.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        // Numbers were expanded for synthesis; timings are estimated over the original text.
        let words = estimate_word_timings(text, &samples);
        Ok(Speech::Pcm { samples, words })
    }

    /// Kill the helper when idle (PRD §9.3 lazy model loading).
    pub async fn unload_if_idle(&self, idle: Duration) {
        if self.last_used.lock().await.elapsed() >= idle {
            let mut h = self.helper.lock().await;
            if h.is_some() {
                tracing::info!("unloading idle local voice model");
                *h = None;
            }
        }
    }

    /// Whether the model process is running (a busy helper counts as loaded).
    pub async fn loaded(&self) -> bool {
        self.helper.try_lock().map(|h| h.is_some()).unwrap_or(true)
    }
}

/// Last resort: speech-dispatcher via `spd-say` (plays audio itself).
pub fn system_available() -> bool {
    which("spd-say")
}

pub fn which(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}
