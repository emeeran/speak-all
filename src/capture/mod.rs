//! Text capture chain (PRD §7): AT-SPI, terminal integrations, Wayland/X11 PRIMARY selection.
//! Strategies are read-only and never touch the user's CLIPBOARD (PRD S-2).

use crate::config::Config;
use crate::text::Profile;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

mod obsidian;

#[derive(Debug, Clone, Serialize)]
pub struct Captured {
    pub text: String,
    /// Strategy that produced the text (provenance, PRD §7.1).
    pub strategy: String,
    pub app: String,
    pub role: String,
    /// Title of the window the text came from (private-window detection); may be empty.
    pub title: String,
}

impl Captured {
    pub fn profile(&self) -> Profile {
        let app = self.app.to_lowercase();
        if self.role == "terminal" || TERMINALS.iter().any(|t| app.contains(t)) || self.strategy.starts_with("kitty") || self.strategy.starts_with("tmux") || self.strategy.starts_with("wezterm") {
            Profile::Terminal
        } else if CODE_EDITORS.iter().any(|t| app.contains(t)) {
            crate::text::guess_profile(&self.text)
        } else if BROWSERS.iter().any(|t| app.contains(t)) || ["document", "paragraph"].iter().any(|r| self.role.contains(r)) {
            Profile::Plain
        } else {
            crate::text::guess_profile(&self.text)
        }
    }
}

const TERMINALS: &[&str] = &["terminal", "ptyxis", "konsole", "kitty", "alacritty", "foot", "wezterm", "tilix", "ghostty", "xterm", "terminator", "guake", "kgx", "blackbox"];
const BROWSERS: &[&str] = &["firefox", "chromium", "chrome", "brave", "epiphany", "web", "vivaldi", "edge", "librewolf", "zen"];
const CODE_EDITORS: &[&str] = &["code", "codium", "zed", "gedit", "text editor", "kate", "sublime", "jetbrains", "idea", "builder"];

#[derive(Debug, Deserialize, Default)]
struct HelperOut {
    ok: bool,
    #[serde(default)]
    app: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    error: String,
    /// Title of the active window.
    #[serde(default)]
    title: String,
}

pub fn atspi_helper() -> PathBuf {
    crate::config::resource_path("helpers/atspi_helper.py")
}

async fn run(cmd: &str, args: &[&str], timeout: Duration) -> Option<String> {
    let child = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).output();
    match tokio::time::timeout(timeout, child).await {
        Ok(Ok(o)) if o.status.success() => Some(String::from_utf8_lossy(&o.stdout).into_owned()),
        _ => None,
    }
}

async fn atspi(cmd: &str, timeout: Duration) -> HelperOut {
    let script = atspi_helper();
    let Some(s) = run("python3", &[script.to_str().unwrap_or_default(), cmd], timeout).await else {
        return HelperOut::default();
    };
    serde_json::from_str(s.trim()).unwrap_or_default()
}

async fn wayland_primary(timeout: Duration) -> Option<String> {
    std::env::var_os("WAYLAND_DISPLAY")?;
    if let Some(t) = run("wl-paste", &["--primary", "--no-newline", "--type", "text"], timeout).await {
        return Some(t);
    }
    // Some apps offer only e.g. "UTF8_STRING" or "text/plain;charset=utf-8" variants.
    let types = run("wl-paste", &["--primary", "--list-types"], timeout).await?;
    let ty = types.lines().map(str::trim).find(|t| t.starts_with("text/plain") || *t == "UTF8_STRING" || *t == "STRING" || *t == "TEXT")?.to_string();
    run("wl-paste", &["--primary", "--no-newline", "--type", &ty], timeout).await
}

async fn x11_primary(timeout: Duration) -> Option<String> {
    std::env::var_os("DISPLAY")?;
    run("xclip", &["-o", "-selection", "primary"], timeout).await
}

fn kitty_target(cfg: &Config) -> Option<String> {
    cfg.terminal.kitty_socket.clone().or_else(|| std::env::var("KITTY_LISTEN_ON").ok())
}

async fn kitty(cfg: &Config, extent: &str, timeout: Duration) -> Option<String> {
    let to = kitty_target(cfg)?;
    for bin in ["kitten", "kitty"] {
        let args = ["@", "--to", to.as_str(), "get-text", "--extent", extent];
        if let Some(s) = run(bin, &args, timeout).await {
            return Some(s);
        }
    }
    None
}

/// tmux: from the copy-mode cursor (or the pane cursor) to the end of the pane (PRD §7.4).
async fn tmux_from_cursor(timeout: Duration) -> Option<String> {
    let info = run("tmux", &["display-message", "-p", "#{pane_in_mode} #{copy_cursor_y} #{scroll_position} #{cursor_y}"], timeout).await?;
    let v: Vec<i64> = info.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let start = match v.as_slice() {
        [1, cy, sp, _] => cy - sp,
        [0, _, _, y] | [0, _, y] | [0, y] => *y,
        _ => return None,
    };
    let s = start.to_string();
    run("tmux", &["capture-pane", "-p", "-J", "-S", &s, "-E", "-"], timeout).await
}

/// WezTerm: from the active pane's cursor row to the end of the screen.
async fn wezterm_from_cursor(timeout: Duration) -> Option<String> {
    let list = run("wezterm", &["cli", "list", "--format", "json"], timeout).await?;
    let panes: Vec<serde_json::Value> = serde_json::from_str(&list).ok()?;
    let pane = panes.iter().find(|p| p["is_active"] == true)?;
    let id = pane["pane_id"].as_i64()?.to_string();
    let y = pane["cursor_y"].as_i64().unwrap_or(0).to_string();
    run("wezterm", &["cli", "get-text", "--pane-id", &id, "--start-line", &y], timeout).await
}

fn usable(s: &Option<String>) -> bool {
    s.as_ref().map(|t| t.chars().any(|c| c.is_alphanumeric())).unwrap_or(false)
}

/// Capture the current selection (PRD S-1). AT-SPI runs concurrently with the PRIMARY
/// selection: AT-SPI supplies the app/role (privacy and profile), PRIMARY is fast and universal.
pub async fn selection(cfg: &Config) -> Option<Captured> {
    let t = Duration::from_millis(cfg.capture.timeout_ms);
    let want = |s: &str| cfg.capture.order.iter().any(|o| o == s);
    let atspi_fut = async { if want("atspi") { atspi("selection", t).await } else { HelperOut::default() } };
    let wl_fut = async { if want("wayland-primary") { wayland_primary(t).await } else { None } };
    let (a, wl) = tokio::join!(atspi_fut, wl_fut);
    for strategy in &cfg.capture.order {
        match strategy.as_str() {
            "atspi" if a.ok && !a.text.trim().is_empty() => {
                return Some(Captured { text: a.text.clone(), strategy: "atspi".into(), app: a.app.clone(), role: a.role.clone(), title: a.title.clone() });
            }
            "kitty" => {
                let k = kitty(cfg, "selection", t).await;
                if usable(&k) {
                    return Some(Captured { text: k.unwrap(), strategy: "kitty".into(), app: "kitty".into(), role: "terminal".into(), title: String::new() });
                }
            }
            "wayland-primary" if usable(&wl) => {
                return Some(Captured { text: wl.clone().unwrap(), strategy: "wayland-primary".into(), app: a.app.clone(), role: a.role.clone(), title: a.title.clone() });
            }
            "x11-primary" => {
                let x = x11_primary(t).await;
                if usable(&x) {
                    return Some(Captured { text: x.unwrap(), strategy: "x11-primary".into(), app: a.app.clone(), role: a.role.clone(), title: a.title.clone() });
                }
            }
            _ => {}
        }
    }
    None
}

/// The selection the user has right now, for the smart Read action. When AT-SPI can see the
/// app and finds nothing selected, that's definite: a leftover PRIMARY selection is ignored.
pub async fn current_selection(cfg: &Config) -> Option<Captured> {
    let t = Duration::from_millis(cfg.capture.timeout_ms);
    let a = atspi("selection", t).await;
    if a.ok && !a.text.trim().is_empty() {
        return Some(Captured { text: a.text, strategy: "atspi".into(), app: a.app, role: a.role, title: a.title });
    }
    if a.error == "no selection" {
        return None;
    }
    selection(cfg).await
}

/// Capture from the cursor to the end (PRD C-1, C-2). On failure, returns a short
/// explanation the user can act on.
pub async fn from_cursor(cfg: &Config) -> Result<Captured, String> {
    let t = Duration::from_millis(cfg.capture.timeout_ms.max(3000));
    let a = atspi("cursor", t).await;
    if a.ok && a.app.eq_ignore_ascii_case("obsidian") {
        let (title, captured, code) = (a.title.clone(), a.text.clone(), cfg.text.code_blocks.clone());
        let full = tokio::task::spawn_blocking(move || obsidian::extend(&title, &captured, &code)).await.ok().flatten();
        if let Some(text) = full {
            return Ok(Captured { text, strategy: "obsidian-note".into(), app: a.app, role: a.role, title: a.title });
        }
    }
    if a.ok && a.text.trim().len() > 20 {
        return Ok(Captured { text: a.text, strategy: "atspi-cursor".into(), app: a.app, role: a.role, title: a.title });
    }
    let app = a.app.to_lowercase();
    if cfg.terminal.use_tmux && kitty_target(cfg).is_none() {
        if let Some(s) = tmux_from_cursor(t).await.filter(|s| !s.trim().is_empty()) {
            return Ok(Captured { text: s, strategy: "tmux-cursor".into(), app: a.app.clone(), role: "terminal".into(), title: a.title.clone() });
        }
    }
    if cfg.terminal.use_wezterm && (app.contains("wezterm") || app.is_empty()) {
        if let Some(s) = wezterm_from_cursor(t).await.filter(|s| !s.trim().is_empty()) {
            return Ok(Captured { text: s, strategy: "wezterm-cursor".into(), app: "wezterm".into(), role: "terminal".into(), title: String::new() });
        }
    }
    Err(cursor_hint(cfg, &a))
}

fn cursor_hint(cfg: &Config, a: &HelperOut) -> String {
    let key = |id: &str| {
        let k = crate::hotkeys::action(id).map(|a| crate::hotkeys::pretty(&crate::hotkeys::current(cfg, a))).unwrap_or_default();
        if k.is_empty() { String::new() } else { format!(" ({k})") }
    };
    match a.error.as_str() {
        "terminal-needs-selection" => {
            format!("A terminal's cursor is always at the prompt. Select (double-click) the word to start from, then use Read From Cursor{} again.", key("read-cursor"))
        }
        "a11y-disabled" => format!(
            "{} isn't sharing its text because desktop accessibility is off. Run `speak-all setup-accessibility`, then restart the app.",
            if a.app.is_empty() { "This app".to_string() } else { a.app.clone() }
        ),
        "page-hidden" => format!(
            "{} doesn't share its page text with the desktop, so reading from the cursor can't work there. Select the text and use Read{} instead.",
            if a.app.is_empty() { "This app".to_string() } else { a.app.clone() },
            key("read")
        ),
        e if e.starts_with("atspi unavailable") => "AT-SPI isn't available. Install python3-gi and gir1.2-atspi-2.0.".into(),
        _ if a.ok => "There is too little text after the cursor. Click where reading should start.".into(),
        _ => format!("This app doesn't expose its text. Select the text and use Read Selection{} instead.", key("read-selection")),
    }
}

/// Name of the focused application (for privacy deny-lists), best effort.
#[allow(dead_code)] // used by the reader/extension host (TASKS M2/M3)
pub async fn focused_app(cfg: &Config) -> String {
    atspi("focus", Duration::from_millis(cfg.capture.timeout_ms)).await.app
}
