//! Unix-socket IPC between the CLI (and later the reader/extension host) and the daemon
//! (PRD §9.4). One JSON request line → one JSON response line. Socket mode 0600.

use crate::text::Profile;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Say {
        text: String,
        profile: Option<Profile>,
        lang: Option<String>,
        /// Force the offline voice (e.g. previewing it).
        #[serde(default)]
        local: bool,
        /// Page the text came from (browser extension), for `privacy.deny_domains`.
        #[serde(default)]
        url: Option<String>,
    },
    ReadSelection,
    ReadCursor,
    /// Read the selection if there is a new one, otherwise from the cursor; pressed again
    /// while reading, pause/resume.
    Read,
    Open {
        target: String,
        from_start: bool,
        /// Start at this page (a printed page number, or "xii"); overrides the saved position.
        #[serde(default)]
        page: Option<String>,
    },
    /// Documents opened before, most recent first, with how far each was read.
    Recent,
    /// Forget documents in the recent list (and where they were read to): one, or all.
    ClearRecent {
        #[serde(default)]
        target: Option<String>,
    },
    /// Read a document or web page into an audio file instead of the speakers.
    Export {
        target: String,
        out: String,
        /// Speed; the current speed when omitted.
        #[serde(default)]
        rate: Option<f32>,
    },
    Pause,
    Resume,
    Toggle,
    Stop,
    Faster,
    Slower,
    SetRate { rate: f32 },
    /// Move by sentences (negative = back).
    Seek { sentences: i64 },
    /// Move by paragraphs (negative = back).
    SeekParagraph { paragraphs: i64 },
    /// Read from this sentence (an index from `Sentences`).
    SeekTo { sentence: usize },
    /// The sentences of what is being read, `from` (an index) on, for the reading view.
    Sentences { from: usize, count: usize },
    Status,
    Voices { lang: Option<String> },
    /// "on" | "off" | "toggle"
    LocalOnly { mode: String },
    /// Online voices only, no offline fallback: "on" | "off" | "toggle"
    OnlineOnly { mode: String },
    Reload,
    /// Current configuration as JSON.
    GetConfig,
    /// Deep-merge a JSON patch into the configuration, validate, save and apply.
    Configure { patch: serde_json::Value },
    Shutdown,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    pub message: String,
    #[serde(default)]
    pub data: serde_json::Value,
}

impl Response {
    pub fn ok(msg: impl Into<String>) -> Self {
        Self { ok: true, message: msg.into(), data: serde_json::Value::Null }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self { ok: false, message: msg.into(), data: serde_json::Value::Null }
    }
    pub fn with(mut self, data: serde_json::Value) -> Self {
        self.data = data;
        self
    }
}

pub fn socket_path() -> PathBuf {
    // Override for tests and multiple instances.
    if let Some(p) = std::env::var_os("SPEAK_ALL_SOCKET") {
        return PathBuf::from(p);
    }
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) => PathBuf::from(d).join("speak-all.sock"),
        None => std::env::temp_dir().join(format!("speak-all-{}.sock", whoami())),
    }
}

fn whoami() -> String {
    std::env::var("USER").unwrap_or_else(|_| "user".into())
}
