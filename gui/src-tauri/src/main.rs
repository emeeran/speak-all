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

// ── Chrome right-click menu and mouse button ─────────────────────────────────────

const EXTENSION_ID: &str = "nijhhbeppbnhjciaiaanjhmnhapkmgba";

fn extension_folder() -> Option<PathBuf> {
    [PathBuf::from("/usr/share/speak-all/chrome-extension"), PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../extensions/chrome")]
        .into_iter()
        .find(|p| p.join("manifest.json").exists())
}

/// Chrome-family browsers (by profile folder) and whether the Speak All extension is added.
#[tauri::command]
fn chrome_status() -> Value {
    let cfg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
    let mut browsers = vec![];
    for (name, dir) in [("Chrome", "google-chrome"), ("Chromium", "chromium"), ("Brave", "BraveSoftware/Brave-Browser"), ("Edge", "microsoft-edge"), ("Vivaldi", "vivaldi")] {
        let root = cfg.join(dir);
        if !root.is_dir() {
            continue;
        }
        // Profiles: Default, Profile 1, … each with (Secure) Preferences listing its extensions.
        let installed = std::fs::read_dir(&root).into_iter().flatten().flatten().any(|p| {
            ["Secure Preferences", "Preferences"].iter().any(|f| std::fs::read_to_string(p.path().join(f)).map(|s| s.contains(EXTENSION_ID)).unwrap_or(false))
        });
        browsers.push(json!({"name": name, "installed": installed}));
    }
    json!({"folder": extension_folder().map(|p| p.to_string_lossy().into_owned()), "browsers": browsers})
}

/// Open the extensions page in Chrome and the extension's folder, for "Load unpacked".
#[tauri::command]
fn chrome_setup() -> Result<String, String> {
    let folder = extension_folder().ok_or("the Chrome extension isn't installed with this copy of Speak All")?;
    let browser = ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "brave-browser", "microsoft-edge"]
        .into_iter()
        .find(|b| std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d.join(b).is_file())).unwrap_or(false))
        .ok_or("no Chrome-family browser found")?;
    std::process::Command::new(browser).arg("chrome://extensions/").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn().map_err(|e| e.to_string())?;
    std::process::Command::new("xdg-open").arg(&folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn().map_err(|e| e.to_string())?;
    Ok(folder.to_string_lossy().into_owned())
}

/// `speak-all mouse-button BUTTON` (detect waits up to 10 s for a press).
#[tauri::command]
async fn mouse_button(button: String) -> Result<String, String> {
    if !matches!(button.as_str(), "detect" | "middle" | "side" | "extra" | "forward" | "back" | "off") {
        return Err(format!("unknown button {button}"));
    }
    run(tokio::process::Command::new(cli_binary()).args(["mouse-button", &button])).await.map(|s| s.trim().to_string())
}

/// The Speak menu at the mouse pointer (GNOME Shell extension): status | enable | disable.
#[tauri::command]
async fn pointer_menu(action: String) -> Result<Value, String> {
    if !matches!(action.as_str(), "status" | "enable" | "disable") {
        return Err(format!("unknown action {action}"));
    }
    let out = run(tokio::process::Command::new(cli_binary()).args(["pointer-menu", &action, "--json"])).await?;
    serde_json::from_str(out.trim()).map_err(|e| e.to_string())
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
// ── Start at login (XDG autostart) ──────────────────────────────────────────────

fn autostart_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("autostart/speak-all-gui.desktop")
}

/// {enabled, minimized}: whether Speak All starts at login, and hidden in the top bar.
#[tauri::command]
fn autostart_get() -> Value {
    match std::fs::read_to_string(autostart_file()) {
        Ok(s) => {
            let enabled = !s.lines().any(|l| l.trim() == "Hidden=true" || l.trim() == "X-GNOME-Autostart-enabled=false");
            json!({"enabled": enabled, "minimized": s.contains("--minimized")})
        }
        Err(_) => json!({"enabled": false, "minimized": false}),
    }
}

#[tauri::command]
fn autostart_set(enabled: bool, minimized: bool) -> Result<Value, String> {
    let f = autostart_file();
    if !enabled {
        if f.exists() {
            std::fs::remove_file(&f).map_err(|e| e.to_string())?;
        }
        return Ok(autostart_get());
    }
    std::fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
    let exec = if minimized { "speak-all-gui --minimized" } else { "speak-all-gui" };
    let body = format!(
        "[Desktop Entry]\nType=Application\nName=Speak All\nComment=Read any text on your desktop aloud\nExec={exec}\nIcon=speak-all-gui\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-GNOME-Autostart-Delay=3\n"
    );
    std::fs::write(&f, body).map_err(|e| e.to_string())?;
    Ok(autostart_get())
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn open_menu_window(app: &tauri::App) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, "menu", WebviewUrl::App("menu.html".into()))
        .title("Speak All")
        .inner_size(240.0, 118.0)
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
        "show" => show_main(app),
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
    // Started at login with "Start minimized": only the top-bar icon, no window.
    let minimized = args.iter().any(|a| a == "--minimized");
    let mut builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    if !menu_mode {
        // A second launch (app grid, "Open with") shows the running window instead.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            show_main(app);
            if let Some(arg) = argv.iter().skip(1).find(|a| !a.starts_with('-')).cloned() {
                let target = std::fs::canonicalize(arg.strip_prefix("file://").unwrap_or(&arg))
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or(arg);
                tauri::async_runtime::spawn(async move {
                    let _ = daemon(serde_json::json!({"cmd": "open", "target": target, "from_start": false})).await;
                });
            }
        }));
    }
    builder
        .setup(move |app| {
            if menu_mode {
                open_menu_window(app)?;
                return Ok(());
            }
            let tray = build_tray(app);
            if let Err(e) = &tray {
                eprintln!("speak-all-gui: no tray icon: {e}");
            }
            let main_cfg = app.config().app.windows.iter().find(|w| w.label == "main").cloned().ok_or("no main window in tauri.conf.json")?;
            // Hidden needs the tray icon to bring it back; without one, start minimized instead.
            let hide = minimized && tray.is_ok() && initial.is_none();
            let w = WebviewWindowBuilder::from_config(app.handle(), &main_cfg)?.visible(!hide).build()?;
            if minimized && !hide && initial.is_none() {
                let _ = w.minimize();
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
        // The window's close button hides it to the top-bar icon; Quit is in the icon's menu.
        // Without a tray icon there'd be no way back, so it closes as usual.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" && window.app_handle().tray_by_id("speak-all").is_some() {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![daemon, doctor, setup_hotkeys, install_offline_voice, hotkeys_list, hotkey_set, hotkey_undo, hotkey_reset, setup_accessibility, menu_action, autostart_get, autostart_set, chrome_status, chrome_setup, mouse_button, pointer_menu])
        .run(tauri::generate_context!())
        .expect("error while running Speak All");
}
