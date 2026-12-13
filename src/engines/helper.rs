//! Long-running Python helper processes for the offline voices (Kokoro, Piper).
//!
//! Protocol (shared by helpers/kokoro_helper.py and helpers/piper_helper.py):
//!   request : one JSON line
//!   response: one JSON line {"ok": true, "n": <samples>} followed by n little-endian f32
//!             samples at 24 kHz mono, or {"ok": false, "error": "..."}.
//! Started lazily on first use, killed after an idle period (PRD §9.3).

use super::EngineError;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

struct Proc {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

pub struct HelperProcess {
    name: &'static str,
    python: PathBuf,
    script: PathBuf,
    args: Vec<OsString>,
    proc: Mutex<Option<Proc>>,
    last_used: Mutex<Instant>,
}

impl HelperProcess {
    pub fn new(name: &'static str, python: PathBuf, script: PathBuf, args: Vec<OsString>) -> Self {
        Self { name, python, script, args, proc: Mutex::new(None), last_used: Mutex::new(Instant::now()) }
    }

    async fn ensure(&self, guard: &mut Option<Proc>) -> Result<(), EngineError> {
        if let Some(p) = guard.as_mut() {
            if p.child.try_wait().ok().flatten().is_none() {
                return Ok(());
            }
        }
        // Model loading errors (missing files, a broken Python environment) go to a log the
        // user and `doctor` can read, instead of being thrown away.
        let log = crate::config::cache_dir().join(format!("{}-helper.log", self.name));
        let _ = std::fs::create_dir_all(crate::config::cache_dir());
        if std::fs::metadata(&log).map(|m| m.len() > 1 << 20).unwrap_or(false) {
            let _ = std::fs::remove_file(&log);
        }
        let stderr = std::fs::OpenOptions::new().create(true).append(true).open(&log).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut child = Command::new(&self.python)
            .arg(&self.script)
            .args(&self.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| EngineError::Unavailable(format!("{} helper: {e}", self.name)))?;
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        *guard = Some(Proc { child, stdin, stdout });
        Ok(())
    }

    /// Start the helper (and so load the model) ahead of need.
    pub async fn start(&self) {
        let mut g = self.proc.lock().await;
        let _ = self.ensure(&mut g).await;
    }

    /// Send one request and return the PCM samples.
    pub async fn request(&self, req: &serde_json::Value, timeout: Duration) -> Result<Vec<f32>, EngineError> {
        let mut guard = self.proc.lock().await;
        self.ensure(&mut guard).await?;
        *self.last_used.lock().await = Instant::now();
        let p = guard.as_mut().unwrap();
        let line = req.to_string() + "\n";
        let io = async {
            p.stdin.write_all(line.as_bytes()).await?;
            p.stdin.flush().await?;
            let mut header = String::new();
            if p.stdout.read_line(&mut header).await? == 0 {
                let log = crate::config::cache_dir().join(format!("{}-helper.log", self.name));
                return Err(std::io::Error::other(format!("helper exited (model failed to load? see {})", log.display())));
            }
            let v: serde_json::Value = serde_json::from_str(header.trim()).map_err(std::io::Error::other)?;
            if v["ok"] != true {
                return Err(std::io::Error::other(v["error"].as_str().unwrap_or("helper error").to_string()));
            }
            let n = v["n"].as_u64().unwrap_or(0) as usize;
            let mut buf = vec![0u8; n * 4];
            p.stdout.read_exact(&mut buf).await?;
            Ok::<_, std::io::Error>(buf)
        };
        match tokio::time::timeout(timeout, io).await {
            Ok(Ok(buf)) => Ok(buf.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()),
            Ok(Err(e)) => {
                *guard = None;
                Err(EngineError::Transient(format!("{}: {e}", self.name)))
            }
            Err(_) => {
                *guard = None;
                Err(EngineError::Transient(format!("{}: timed out", self.name)))
            }
        }
    }

    pub async fn unload_if_idle(&self, idle: Duration) {
        if self.last_used.lock().await.elapsed() >= idle {
            let mut g = self.proc.lock().await;
            if g.is_some() {
                tracing::info!("unloading idle {} model", self.name);
                *g = None;
            }
        }
    }

    /// Whether the helper process is running (a busy helper counts as loaded).
    pub fn loaded(&self) -> bool {
        self.proc.try_lock().map(|h| h.is_some()).unwrap_or(true)
    }
}
