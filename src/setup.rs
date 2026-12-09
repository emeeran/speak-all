//! First-run setup (PRD §11.1), shortcut registration (PRD F-2) and `doctor`.

use crate::config::Config;
use crate::engines::kokoro::{which, KokoroEngine, PiperEngine};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const CONSENT: &str = "\
Online voices
-------------
Speak All's best free voices are Microsoft Edge's online neural voices (Edge TTS).
Google Translate voices (gTTS) cover languages that have no offline voice.

  • Text you listen to is sent to Microsoft (and to Google for those languages).
  • These are unofficial services: they may change or stop working at any time.
    Speak All then switches to its offline voice automatically.
  • Secrets (passwords, tokens, keys), private browser windows and password managers
    are ALWAYS read with the offline voice.

Private mode keeps everything on this computer (offline voice only).";

fn ask(q: &str, default_yes: bool) -> bool {
    print!("{q} [{}] ", if default_yes { "Y/n" } else { "y/N" });
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    if std::io::stdin().lock().read_line(&mut s).is_err() {
        return default_yes;
    }
    match s.trim().to_lowercase().as_str() {
        "" => default_yes,
        a => a.starts_with('y'),
    }
}

fn install_script() -> PathBuf {
    crate::config::resource_path("scripts/install-local-voice.sh")
}

pub async fn interactive() -> anyhow::Result<i32> {
    let mut cfg = Config::load()?;
    println!("Speak All setup\n");
    println!("{CONSENT}\n");
    let online = ask("Use online voices (recommended)? Answer 'n' for Private mode.", true);
    cfg.privacy.consent_third_party = online;
    cfg.routing.profile = if online { "best-quality".into() } else { "private".into() };
    cfg.save()?;
    println!("Saved: {}\n", if online { "online voices with offline fallback" } else { "private mode (offline voice only)" });

    let k = KokoroEngine::new(&cfg.local);
    if k.installed() {
        println!("Offline voice (Kokoro) is installed.");
    } else if ask("Install the offline voice now (Kokoro-82M, ~120 MB download)?", true) {
        let status = Command::new("bash").arg(install_script()).status()?;
        if !status.success() {
            eprintln!("Offline voice installation failed; without it, Speak All can't speak when online voices are unavailable.");
        }
    }
    println!();
    if ask("Register keyboard shortcuts (Super+Alt+A read selection, Super+Alt+R read from cursor, ...)?", true) {
        hotkeys(true)?;
    }
    if !app_accessibility_enabled() && ask("Turn on desktop accessibility so Read From Cursor works in browsers, VS Code and other Chromium/Electron apps?", true) {
        accessibility()?;
    }
    println!("\nTry it: select some text anywhere and press Super+Alt+A, or run: speak-all say \"Hello there\"");
    let _ = tokio::net::UnixStream::connect(crate::ipc::socket_path()).await.map(|_| ());
    Ok(0)
}

/// (name, command args, GNOME accelerator) of every action that has a shortcut.
fn bindings(cfg: &Config) -> Vec<(String, &'static str, String)> {
    crate::hotkeys::ACTIONS
        .iter()
        .map(|a| (format!("Speak All: {}", a.label.to_lowercase()), a.cmd, crate::hotkeys::current(cfg, a)))
        .filter(|(_, _, k)| !k.is_empty())
        .collect()
}

fn gsettings(args: &[&str]) -> anyhow::Result<String> {
    let o = Command::new("gsettings").args(args).output()?;
    if !o.status.success() {
        anyhow::bail!("gsettings {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

pub fn hotkeys(apply: bool) -> anyhow::Result<i32> {
    let cfg = Config::load()?;
    let exe = std::env::current_exe()?.to_string_lossy().into_owned();
    let pretty = crate::hotkeys::pretty;
    if crate::hotkeys::is_gnome() {
        if !apply {
            println!("GNOME detected. Run `speak-all setup-hotkeys --apply` to add these custom shortcuts:");
            for (name, cmd, key) in bindings(&cfg) {
                println!("  {:<22} {name}  ({exe} {cmd})", pretty(&key));
            }
            return Ok(0);
        }
        const SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
        const BASE: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings";
        let current = gsettings(&["get", SCHEMA, "custom-keybindings"])?;
        let mut paths: Vec<String> = current
            .trim_start_matches("@as")
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .split(',')
            .map(|s| s.trim().trim_matches('\'').to_string())
            .filter(|s| !s.is_empty() && !s.contains("speak-all-"))
            .collect();
        for (i, (name, cmd, key)) in bindings(&cfg).into_iter().enumerate() {
            let path = format!("{BASE}/speak-all-{i}/");
            let schema = format!("{SCHEMA}.custom-keybinding:{path}");
            gsettings(&["set", &schema, "name", &name])?;
            gsettings(&["set", &schema, "command", &format!("{exe} {cmd}")])?;
            gsettings(&["set", &schema, "binding", &key])?;
            paths.push(path);
            let clash = crate::hotkeys::desktop_conflicts(&key);
            let warn = if clash.is_empty() { String::new() } else { format!("  ⚠ also used by {} (that one wins)", clash.join(", ")) };
            println!("  {:<22} {name}{warn}", pretty(&key));
        }
        let list = format!("[{}]", paths.iter().map(|p| format!("'{p}'")).collect::<Vec<_>>().join(", "));
        gsettings(&["set", SCHEMA, "custom-keybindings", &list])?;
        println!("GNOME shortcuts registered. Change them on the Shortcuts page in Speak All, or with `speak-all hotkeys set`.");
        return Ok(0);
    }
    let parsed: Vec<(Vec<&str>, String, &str)> =
        bindings(&cfg).into_iter().filter_map(|(_, cmd, k)| crate::hotkeys::parse(&k).map(|(m, key)| (m, key, cmd))).collect();
    let join = |mods: &[&str], map: &dyn Fn(&str) -> &'static str, sep: &str| mods.iter().map(|m| map(m)).collect::<Vec<_>>().join(sep);
    println!("Add these to your compositor configuration:\n");
    println!("# Hyprland (~/.config/hypr/hyprland.conf)");
    for (m, k, cmd) in &parsed {
        let mods = join(m, &|m| match m { "Super" => "SUPER", "Alt" => "ALT", "Control" => "CTRL", _ => "SHIFT" }, " ");
        println!("bind = {mods}, {k}, exec, {exe} {cmd}");
    }
    println!("\n# Sway (~/.config/sway/config)");
    for (m, k, cmd) in &parsed {
        let mods = join(m, &|m| match m { "Super" => "Mod4", "Alt" => "Mod1", "Control" => "Ctrl", _ => "Shift" }, "+");
        println!("bindsym {mods}+{k} exec {exe} {cmd}");
    }
    println!("\n# niri (~/.config/niri/config.kdl, inside binds {{ }})");
    for (m, k, cmd) in &parsed {
        let mods = join(m, &|m| match m { "Super" => "Mod", "Alt" => "Alt", "Control" => "Ctrl", _ => "Shift" }, "+");
        let args: Vec<String> = cmd.split(' ').map(|a| format!("\"{a}\"")).collect();
        println!("{mods}+{k} {{ spawn \"{exe}\" {}; }}", args.join(" "));
    }
    println!("\n# KDE Plasma: System Settings → Keyboard → Shortcuts → Add New → Command, using the commands above.");
    Ok(0)
}

/// `org.a11y.Status.IsEnabled`: Chromium, Electron and Firefox only build their AT-SPI tree
/// (which Read From Cursor needs) when it is on.
pub fn app_accessibility_enabled() -> bool {
    Command::new("busctl")
        .args(["--user", "get-property", "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status", "IsEnabled"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "b true")
        .unwrap_or(false)
}

/// Turn desktop accessibility on (persistently and for the running session) and add the
/// Electron flag to launchers, without printing. Returns the Electron apps covered.
pub fn ensure_accessibility() -> Vec<String> {
    if which("gsettings") {
        let _ = gsettings(&["set", "org.gnome.desktop.interface", "toolkit-accessibility", "true"]);
    }
    let _ = Command::new("busctl")
        .args(["--user", "set-property", "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status", "IsEnabled", "b", "true"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    electron_flag()
}

const NAUTILUS_SCRIPT: &str = "Read aloud with Speak All";

/// Files (Nautilus) right-click: the packaged nautilus-python extension gives a top-level
/// item when python3-nautilus is installed; otherwise add a Nautilus script
/// (Right-click → Scripts → Read aloud with Speak All). Returns which one is active.
pub fn ensure_files_menu() -> Option<&'static str> {
    let extension = std::path::Path::new("/usr/share/nautilus-python/extensions/speak_all.py").exists()
        && ["/usr/lib/x86_64-linux-gnu/nautilus/extensions-4/libnautilus-python.so", "/usr/lib/nautilus/extensions-4/libnautilus-python.so"]
            .iter()
            .any(|p| std::path::Path::new(p).exists());
    let script = dirs::data_dir()?.join("nautilus/scripts").join(NAUTILUS_SCRIPT);
    if extension {
        let _ = std::fs::remove_file(&script); // avoid two identical items
        return Some("extension");
    }
    if !which("nautilus") {
        return None;
    }
    let body = "#!/bin/sh\n# Speak All: read the selected document aloud (Files → Right-click → Scripts).\n\
                for f in \"$@\"; do exec speak-all open \"$(realpath -- \"$f\")\"; done\n";
    if std::fs::read_to_string(&script).ok().as_deref() != Some(body) {
        std::fs::create_dir_all(script.parent()?).ok()?;
        std::fs::write(&script, body).ok()?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).ok()?;
    }
    Some("script")
}

/// Chrome right-click menu: register the native messaging host with every Chrome-family
/// browser that has a profile folder, so the Speak All extension can reach the daemon.
/// Returns the browsers registered.
pub fn ensure_browser_host() -> Vec<&'static str> {
    let Some(cfg) = dirs::config_dir() else { return vec![] };
    let Ok(exe) = std::env::current_exe() else { return vec![] };
    let body = serde_json::to_string_pretty(&crate::native_host::manifest(&exe.to_string_lossy())).unwrap_or_default();
    let browsers = [
        ("Chrome", "google-chrome"),
        ("Chrome Beta", "google-chrome-beta"),
        ("Chromium", "chromium"),
        ("Brave", "BraveSoftware/Brave-Browser"),
        ("Edge", "microsoft-edge"),
        ("Vivaldi", "vivaldi"),
    ];
    let mut done = vec![];
    for (name, dir) in browsers {
        let root = cfg.join(dir);
        if !root.is_dir() {
            continue;
        }
        let f = root.join("NativeMessagingHosts").join(format!("{}.json", crate::native_host::HOST_NAME));
        if std::fs::read_to_string(&f).ok().as_deref() != Some(body.as_str()) {
            if std::fs::create_dir_all(f.parent().unwrap()).is_err() || std::fs::write(&f, &body).is_err() {
                continue;
            }
        }
        done.push(name);
    }
    done
}

/// Turn desktop accessibility on: persistently (GNOME setting) and for the running session.
pub fn accessibility() -> anyhow::Result<i32> {
    let electron = ensure_accessibility();
    if app_accessibility_enabled() {
        println!("Desktop accessibility is on.");
        if !electron.is_empty() {
            println!("Electron apps now start with --force-renderer-accessibility: {}", electron.join(", "));
        }
        println!("Restart browsers and these apps so they share their text.");
        Ok(0)
    } else {
        eprintln!("Couldn't turn on desktop accessibility (is at-spi2-core running?).");
        Ok(1)
    }
}

const ELECTRON_FLAG: &str = "--force-renderer-accessibility";

/// Is this installed program an Electron app? (Electron ships its app in resources/app[.asar].)
fn is_electron(exe: &str) -> bool {
    let path = PathBuf::from(exe);
    let path = if path.is_absolute() { path } else { match which_path(exe) { Some(p) => p, None => return false } };
    let has_app = |dir: &std::path::Path| dir.join("resources/app.asar").exists() || dir.join("resources/app").is_dir();
    if let Some(name) = path.strip_prefix("/snap/bin").ok().and_then(|n| n.to_str()) {
        // Snap: look inside the snap for the Electron layout.
        let root = PathBuf::from("/snap").join(name.split('.').next().unwrap_or(name)).join("current");
        let mut stack = vec![(root, 0)];
        while let Some((d, depth)) = stack.pop() {
            if has_app(&d) {
                return true;
            }
            if depth < 4 {
                if let Ok(rd) = std::fs::read_dir(&d) {
                    stack.extend(rd.flatten().filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false)).map(|e| (e.path(), depth + 1)));
                }
            }
        }
        return false;
    }
    std::fs::canonicalize(&path).ok().and_then(|p| p.parent().map(has_app)).unwrap_or(false)
}

fn which_path(cmd: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(cmd)).find(|p| p.is_file()))
}

/// The program token of an Exec line (skipping `env` and VAR=value), and its index.
fn exec_program(tokens: &[&str]) -> Option<usize> {
    tokens.iter().position(|t| *t != "env" && !t.contains('=') && !t.starts_with('-'))
}

/// Electron apps ignore the desktop accessibility switch on Linux and need
/// --force-renderer-accessibility. Add it to their launchers (a per-user copy in
/// ~/.local/share/applications). Returns the apps changed or already set.
pub fn electron_flag() -> Vec<String> {
    let Some(data) = dirs::data_dir() else { return Vec::new() };
    let user_dir = data.join("applications");
    let mut dirs_: Vec<PathBuf> = vec![user_dir.clone(), "/usr/share/applications".into(), "/usr/local/share/applications".into(), "/var/lib/snapd/desktop/applications".into()];
    dirs_.extend(std::env::var("XDG_DATA_DIRS").unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("applications")));
    let mut done: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs_ {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            if !file.ends_with(".desktop") || !seen.insert(file.clone()) {
                continue; // the first directory (the user's) wins, as for the desktop
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            let Some(exec) = text.lines().find_map(|l| l.strip_prefix("Exec=")) else { continue };
            let tokens: Vec<&str> = exec.split_whitespace().collect();
            let Some(pi) = exec_program(&tokens) else { continue };
            if tokens[pi] == "flatpak" || !is_electron(tokens[pi]) {
                continue;
            }
            let name = text.lines().find_map(|l| l.strip_prefix("Name=")).unwrap_or(&file).to_string();
            if exec.contains(ELECTRON_FLAG) {
                done.push(name);
                continue;
            }
            let patched: Vec<String> = text
                .lines()
                .map(|l| match l.strip_prefix("Exec=") {
                    Some(x) if !x.contains(ELECTRON_FLAG) => {
                        let mut t: Vec<&str> = x.split_whitespace().collect();
                        if let Some(i) = exec_program(&t) {
                            t.insert(i + 1, ELECTRON_FLAG);
                        }
                        format!("Exec={}", t.join(" "))
                    }
                    _ => l.to_string(),
                })
                .collect();
            let _ = std::fs::create_dir_all(&user_dir);
            if std::fs::write(user_dir.join(&file), patched.join("\n") + "\n").is_ok() {
                done.push(name);
            }
        }
    }
    let _ = Command::new("update-desktop-database").arg(&user_dir).status();
    done
}

pub async fn doctor(online: bool) -> anyhow::Result<i32> {
    let cfg = Config::load()?;
    let check = |label: &str, ok: bool, hint: &str| {
        println!("{} {label}{}", if ok { "✔" } else { "✘" }, if ok || hint.is_empty() { String::new() } else { format!("  — {hint}") });
    };
    println!("Audio");
    check("pw-cat (PipeWire playback)", which("pw-cat"), "install pipewire-bin, or aplay/ffplay as fallback");
    println!("Capture");
    check("wl-paste (Wayland PRIMARY selection)", which("wl-paste"), "install wl-clipboard");
    check("xclip (X11 PRIMARY selection)", which("xclip"), "install xclip (X11 sessions)");
    let atspi = Command::new("python3").args(["-c", "import gi; gi.require_version('Atspi','2.0'); from gi.repository import Atspi"]).status().map(|s| s.success()).unwrap_or(false);
    check("AT-SPI via python3-gi (read from cursor, app detection)", atspi, "install python3-gi gir1.2-atspi-2.0");
    check(
        "desktop accessibility on (read from cursor in browsers, Electron apps)",
        app_accessibility_enabled(),
        "run `speak-all setup-accessibility`, then restart those apps",
    );
    check("kitty remote control", which("kitten") || which("kitty"), "optional");
    check("tmux", which("tmux"), "optional");
    check("wezterm", which("wezterm"), "optional");
    println!("Documents");
    check("pdftotext (PDF)", which("pdftotext"), "install poppler-utils");
    println!("Voices");
    check("online voices enabled (consent)", cfg.privacy.consent_third_party, "run `speak-all setup`");
    let k = KokoroEngine::new(&cfg.local);
    check("offline voice: Kokoro-82M", k.installed(), "run scripts/install-local-voice.sh kokoro");
    let p = PiperEngine::new(&cfg.local);
    let pv = p.voices();
    check(&format!("offline voice: Piper{}", if pv.is_empty() { String::new() } else { format!(" ({})", pv.join(", ")) }), !pv.is_empty(), "optional: scripts/install-local-voice.sh piper");
    println!("  preferred offline provider: {}", cfg.local.engine);
    check("notifications (notify-send)", which("notify-send"), "install libnotify-bin");
    if online {
        println!("Online test (sends the word 'test')");
        let e = crate::engines::edge::EdgeEngine::new(&cfg.edge);
        let t = Instant::now();
        match e.synthesize("This is a test.", &cfg.edge.voice, 0, Duration::from_secs(10)).await {
            Ok(crate::engines::Speech::Pcm { samples, words }) => {
                println!("✔ Edge TTS: {:.1}s audio, {} word timings, {} ms", samples.len() as f32 / 24000.0, words.len(), t.elapsed().as_millis())
            }
            Err(err) => println!("✘ Edge TTS: {err}"),
        }
        let g = crate::engines::gtts::GttsEngine::new(&cfg.gtts.tld, 0);
        let t = Instant::now();
        match g.synthesize("This is a test.", "en").await {
            Ok(_) => println!("✔ gTTS: {} ms", t.elapsed().as_millis()),
            Err(err) => println!("✘ gTTS: {err}"),
        }
    }
    Ok(0)
}

