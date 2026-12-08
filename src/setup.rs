//! First-run setup (PRD §11.1), shortcut registration (PRD F-2) and `doctor`.

use crate::config::Config;
use crate::engines::kokoro::{which, KokoroEngine};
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
    let installed = crate::config::data_dir().join("scripts/install-local-voice.sh");
    if installed.exists() {
        return installed;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/install-local-voice.sh")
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
            eprintln!("Offline voice installation failed; Speak All will use speech-dispatcher as a last resort.");
        }
    }
    println!();
    if ask("Register keyboard shortcuts (Super+Alt+S read selection, Super+Alt+R read from cursor, ...)?", true) {
        hotkeys(true)?;
    }
    println!("\nTry it: select some text anywhere and press Super+Alt+S, or run: speak-all say \"Hello there\"");
    let _ = tokio::net::UnixStream::connect(crate::ipc::socket_path()).await.map(|_| ());
    Ok(0)
}

/// (name, command args, GNOME binding, generic key description)
fn bindings() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    vec![
        ("Speak All: read selection / pause", "read-selection", "<Super><Alt>s", "S"),
        ("Speak All: read from cursor", "read-cursor", "<Super><Alt>r", "R"),
        ("Speak All: stop", "stop", "<Super><Alt>x", "X"),
        ("Speak All: faster", "faster", "<Super><Alt>equal", "equal"),
        ("Speak All: slower", "slower", "<Super><Alt>minus", "minus"),
        ("Speak All: next sentence", "next", "<Super><Alt>Right", "Right"),
        ("Speak All: previous sentence", "prev", "<Super><Alt>Left", "Left"),
        ("Speak All: local-only toggle", "local-only toggle", "<Super><Alt>p", "P"),
    ]
}

fn gsettings(args: &[&str]) -> anyhow::Result<String> {
    let o = Command::new("gsettings").args(args).output()?;
    if !o.status.success() {
        anyhow::bail!("gsettings {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

pub fn hotkeys(apply: bool) -> anyhow::Result<i32> {
    let exe = std::env::current_exe()?.to_string_lossy().into_owned();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    if desktop.contains("gnome") && which("gsettings") {
        if !apply {
            println!("GNOME detected. Run `speak-all setup-hotkeys --apply` to add these custom shortcuts:");
            for (name, cmd, key, _) in bindings() {
                println!("  {key:<22} {name}  ({exe} {cmd})");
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
        for (i, (name, cmd, key, _)) in bindings().into_iter().enumerate() {
            let path = format!("{BASE}/speak-all-{i}/");
            let schema = format!("{SCHEMA}.custom-keybinding:{path}");
            gsettings(&["set", &schema, "name", name])?;
            gsettings(&["set", &schema, "command", &format!("{exe} {cmd}")])?;
            gsettings(&["set", &schema, "binding", key])?;
            paths.push(path);
            println!("  {key:<22} {name}");
        }
        let list = format!("[{}]", paths.iter().map(|p| format!("'{p}'")).collect::<Vec<_>>().join(", "));
        gsettings(&["set", SCHEMA, "custom-keybindings", &list])?;
        println!("GNOME shortcuts registered. Change them in Settings → Keyboard → Custom Shortcuts.");
        return Ok(0);
    }
    println!("Add these to your compositor configuration:\n");
    println!("# Hyprland (~/.config/hypr/hyprland.conf)");
    for (_, cmd, _, k) in bindings() {
        println!("bind = SUPER ALT, {k}, exec, {exe} {cmd}");
    }
    println!("\n# Sway (~/.config/sway/config)");
    for (_, cmd, _, k) in bindings() {
        println!("bindsym Mod4+Mod1+{} exec {exe} {cmd}", k.to_lowercase());
    }
    println!("\n# niri (~/.config/niri/config.kdl, inside binds {{ }})");
    for (_, cmd, _, k) in bindings() {
        let args: Vec<String> = cmd.split(' ').map(|a| format!("\"{a}\"")).collect();
        println!("Mod+Alt+{k} {{ spawn \"{exe}\" {}; }}", args.join(" "));
    }
    println!("\n# KDE Plasma: System Settings → Keyboard → Shortcuts → Add New → Command, using the commands above.");
    Ok(0)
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
    check("kitty remote control", which("kitten") || which("kitty"), "optional");
    check("tmux", which("tmux"), "optional");
    check("wezterm", which("wezterm"), "optional");
    println!("Documents");
    check("pdftotext (PDF)", which("pdftotext"), "install poppler-utils");
    println!("Voices");
    check("online voices enabled (consent)", cfg.privacy.consent_third_party, "run `speak-all setup`");
    let k = KokoroEngine::new(&cfg.local);
    check("offline voice: Kokoro-82M", k.installed(), "run scripts/install-local-voice.sh");
    check("last resort: speech-dispatcher (spd-say)", which("spd-say"), "install speech-dispatcher");
    check("notifications (notify-send)", which("notify-send"), "install libnotify-bin");
    if online {
        println!("Online test (sends the word 'test')");
        let e = crate::engines::edge::EdgeEngine::new(&cfg.edge);
        let t = Instant::now();
        match e.synthesize("This is a test.", &cfg.edge.voice, 0, Duration::from_secs(10)).await {
            Ok(crate::engines::Speech::Pcm { samples, words }) => {
                println!("✔ Edge TTS: {:.1}s audio, {} word timings, {} ms", samples.len() as f32 / 24000.0, words.len(), t.elapsed().as_millis())
            }
            Ok(_) => println!("✔ Edge TTS"),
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
