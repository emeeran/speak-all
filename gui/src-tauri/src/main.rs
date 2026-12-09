//! Speak All desktop window (Tauri v2). A thin controller for the `speak-all` daemon: it
//! talks the same JSON-lines protocol over the Unix socket as the CLI and hotkeys, so the
//! window, shortcuts and terminal commands all drive one reading session.

use serde_json::{json, Value};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("SPEAK_ALL_SOCKET") {
        return PathBuf::from(p);
    }
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) => PathBuf::from(d).join("speak-all.sock"),
        None => std::env::temp_dir().join(format!("speak-all-{}.sock", std::env::var("USER").unwrap_or_else(|_| "user".into()))),
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache")).join("speak-all")
}

fn data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("speak-all")
}

/// The `speak-all` CLI/daemon binary: next to this executable (deb: /usr/bin, dev: target/*),
/// otherwise from PATH.
fn cli_binary() -> PathBuf {
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
        let c = dir.join("speak-all");
        if c.is_file() {
            return c;
        }
    }
    PathBuf::from("speak-all")
}

fn resource(rel: &str) -> Option<PathBuf> {
    [
        data_dir().join(rel),
        PathBuf::from("/usr/share/speak-all").join(rel),
        PathBuf::from("/usr/local/share/speak-all").join(rel),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel),
    ]
    .into_iter()
    .find(|p| p.exists())
}

fn start_daemon() -> Result<(), String> {
    // Installed: let the systemd user service own the daemon, so the two never compete.
    if cli_binary() == PathBuf::from("/usr/bin/speak-all")
        && std::process::Command::new("systemctl")
            .args(["--user", "start", "speak-all.service"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    {
        return Ok(());
    }
    let _ = std::fs::create_dir_all(cache_dir());
    let log = std::fs::OpenOptions::new().create(true).append(true).open(cache_dir().join("daemon.log"));
    let (out, err) = match log {
        Ok(f) => match f.try_clone() {
            Ok(f2) => (Stdio::from(f), Stdio::from(f2)),
            Err(_) => (Stdio::null(), Stdio::null()),
        },
        Err(_) => (Stdio::null(), Stdio::null()),
    };
    std::process::Command::new(cli_binary())
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        // Own process group: closing the window (or Ctrl-C in a terminal) does not stop reading.
        .process_group(0)
        .spawn()
        // Reap the daemon when it exits so it doesn't linger as a zombie process.
        .map(|mut child| {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        })
        .map_err(|e| format!("could not start the Speak All daemon ({}): {e}", cli_binary().display()))
}

async fn connect() -> Result<UnixStream, String> {
    if let Ok(s) = UnixStream::connect(socket_path()).await {
        return Ok(s);
    }
    start_daemon()?;
    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(60)).await;
        if let Ok(s) = UnixStream::connect(socket_path()).await {
            return Ok(s);
        }
    }
    Err("the Speak All daemon did not start (see ~/.cache/speak-all/daemon.log)".into())
}

/// Send one request (e.g. `{"cmd":"status"}`) and return the daemon's `{ok, message, data}`.
#[tauri::command]
async fn daemon(request: Value) -> Result<Value, String> {
    let stream = connect().await?;
    let (r, mut w) = stream.into_split();
    let mut line = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    line.push(b'\n');
    w.write_all(&line).await.map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(r).lines();
    // Opening a large document or fetching a URL can take a while.
    let resp = tokio::time::timeout(Duration::from_secs(90), lines.next_line())
        .await
        .map_err(|_| "the daemon did not answer in time".to_string())?
        .map_err(|e| e.to_string())?
        .ok_or("the daemon closed the connection")?;
    serde_json::from_str(&resp).map_err(|e| e.to_string())
}

async fn run(cmd: &mut tokio::process::Command) -> Result<String, String> {
    let out = cmd.stdin(Stdio::null()).output().await.map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().filter(|l| !l.contains('#') && !l.trim().is_empty()).collect();
        Err(format!("{text}{}", tail[tail.len().saturating_sub(8)..].join("\n")))
    }
}

/// Dependency check (`speak-all doctor`).
#[tauri::command]
async fn doctor() -> Result<String, String> {
    run(tokio::process::Command::new(cli_binary()).arg("doctor")).await
}

/// Register desktop keyboard shortcuts (GNOME) or return snippets for other desktops.
#[tauri::command]
async fn setup_hotkeys(apply: bool) -> Result<String, String> {
    let mut c = tokio::process::Command::new(cli_binary());
    c.arg("setup-hotkeys");
    if apply {
        c.arg("--apply");
    }
    run(&mut c).await
}

fn valid_action(a: &str) -> Result<(), String> {
    if !a.is_empty() && a.len() < 40 && a.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
        Ok(())
    } else {
        Err("invalid action".into())
    }
}

async fn hotkeys_cli(args: &[&str]) -> Result<Value, String> {
    let mut c = tokio::process::Command::new(cli_binary());
    c.arg("hotkeys").arg("--json").args(args);
    let out = run(&mut c).await?;
    serde_json::from_str(out.trim()).map_err(|e| e.to_string())
}

/// Turn on desktop accessibility and the Electron launcher flag (`speak-all setup-accessibility`).
#[tauri::command]
async fn setup_accessibility() -> Result<String, String> {
    run(tokio::process::Command::new(cli_binary()).arg("setup-accessibility")).await.map(|s| s.trim().replace('\n', " "))
}

/// Every global shortcut with its default, previous binding and conflicts.
#[tauri::command]
async fn hotkeys_list() -> Result<Value, String> {
    hotkeys_cli(&[]).await
}

/// Assign a shortcut ("" removes it), then re-register with the desktop.
#[tauri::command]
async fn hotkey_set(action: String, keys: String) -> Result<Value, String> {
    valid_action(&action)?;
    let keys = if keys.trim().is_empty() { "none".to_string() } else { keys };
    hotkeys_cli(&["set", &action, &keys]).await
}

/// Restore an action's previous shortcut.
#[tauri::command]
async fn hotkey_undo(action: String) -> Result<Value, String> {
    valid_action(&action)?;
    hotkeys_cli(&["undo", &action]).await
}

/// Restore the default shortcut of one action, or of all when `action` is None.
#[tauri::command]
async fn hotkey_reset(action: Option<String>) -> Result<Value, String> {
    match action {
        Some(a) => {
            valid_action(&a)?;
            hotkeys_cli(&["reset", &a]).await
        }
        None => hotkeys_cli(&["reset"]).await,
    }
}

/// Download and install an offline voice provider: "kokoro" (~120 MB) or "piper" + voice.
#[tauri::command]
async fn install_offline_voice(provider: Option<String>, voice: Option<String>) -> Result<String, String> {
    let provider = provider.unwrap_or_else(|| "kokoro".into());
    if !matches!(provider.as_str(), "kokoro" | "piper") {
        return Err(format!("unknown offline provider {provider}"));
    }
    if let Some(v) = &voice {
        if v.is_empty() || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err("invalid voice name".into());
        }
    }
    let script = resource("scripts/install-local-voice.sh").ok_or("installer script not found")?;
    let mut cmd = tokio::process::Command::new("bash");
    cmd.arg(script).arg(&provider);
    if let Some(v) = &voice {
        cmd.arg(v);
    }
    let out = run(&mut cmd).await?;
    Ok(out.lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"))
}

/// Daemon request for a menu choice (pop-up menu and tray).
fn request_for(action: &str) -> Result<Value, String> {
    Ok(match action {
        "selection" => json!({"cmd": "read_selection"}),
        "cursor" => json!({"cmd": "read_cursor"}),
        "read" => json!({"cmd": "read"}),
        "toggle" => json!({"cmd": "toggle"}),
        "stop" => json!({"cmd": "stop"}),
        _ => return Err(format!("unknown action {action}")),
    })
}

/// Pop-up menu choice: get out of the way first, so the window the user was reading is
/// active again (capture reads the active window), then act and quit.
#[tauri::command]
async fn menu_action(window: tauri::WebviewWindow, action: String) -> Result<(), String> {
    let app = window.app_handle().clone();
    let _ = window.hide();
    if action == "open" {
        let _ = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?).process_group(0).spawn();
        app.exit(0);
        return Ok(());
    }
    let req = request_for(&action);
    tokio::time::sleep(Duration::from_millis(350)).await;
    let r = match req {
        Ok(req) => daemon(req).await.map(|_| ()),
        Err(e) => Err(e),
    };
    app.exit(0);
    r
}

/// The small "Speak…" menu opened by `speak-all menu` (a global shortcut).
fn open_menu_window(app: &tauri::App) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, "menu", WebviewUrl::App("menu.html".into()))
        .title("Speak All")
        .inner_size(290.0, 268.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .center()
        .focused(true)
        .build()?;
    Ok(())
}

/// Top-bar (AppIndicator) icon with the same choices, while the window is open.
fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    let h = app.handle();
    let menu = Menu::new(h)?;
    for (id, label) in [("selection", "Speak selection"), ("cursor", "Speak from cursor"), ("toggle", "Pause / resume"), ("stop", "Stop")] {
        menu.append(&MenuItem::with_id(h, id, label, true, None::<&str>)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(h)?)?;
    menu.append(&MenuItem::with_id(h, "show", "Open Speak All", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(h, "quit", "Quit", true, None::<&str>)?)?;
    let mut tray = tauri::tray::TrayIconBuilder::with_id("speak-all").tooltip("Speak All").menu(&menu);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, ev| match ev.id().as_ref() {
        "show" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }
        "quit" => app.exit(0),
        other => {
            if let Ok(req) = request_for(other) {
                tauri::async_runtime::spawn(async move {
                    // Let the top-bar menu close so the reading window is active again.
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    let _ = daemon(req).await;
                });
            }
        }
    })
    .build(app)?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let menu_mode = args.iter().any(|a| a == "--menu");
    // "Open with Speak All" / `speak-all-gui FILE|URL`: start reading it once the window is up.
    let initial = args.iter().find(|a| !a.starts_with('-')).cloned();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            if menu_mode {
                open_menu_window(app)?;
                return Ok(());
            }
            let main_cfg = app.config().app.windows.iter().find(|w| w.label == "main").cloned().ok_or("no main window in tauri.conf.json")?;
            WebviewWindowBuilder::from_config(app.handle(), &main_cfg)?.build()?;
            if let Err(e) = build_tray(app) {
                eprintln!("speak-all-gui: no tray icon: {e}");
            }
            if let Some(arg) = initial.clone() {
                let target = if arg.contains("://") && !arg.starts_with("file://") {
                    arg
                } else {
                    let path = arg.strip_prefix("file://").unwrap_or(&arg).to_string();
                    std::fs::canonicalize(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or(path)
                };
                tauri::async_runtime::spawn(async move {
                    let _ = daemon(serde_json::json!({"cmd": "open", "target": target, "from_start": false})).await;
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![daemon, doctor, setup_hotkeys, install_offline_voice, hotkeys_list, hotkey_set, hotkey_undo, hotkey_reset, setup_accessibility, menu_action])
        .run(tauri::generate_context!())
        .expect("error while running Speak All");
}
