//! Speak All: read any text on your desktop aloud (see PRD.md).

mod audio;
mod books;
mod cache;
mod capture;
mod config;
mod daemon;
mod docs;
mod engines;
mod hotkeys;
mod ipc;
mod mouse;
mod native_host;
mod ocr;
mod pointer_menu;
mod setup;
mod text;
mod tray;

use clap::{Parser, Subcommand};
use ipc::{socket_path, Request, Response};
use std::io::Read;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Parser)]
#[command(name = "speak-all", version, about = "Read any text on your desktop aloud in a natural voice")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the background daemon (started automatically by other commands)
    Daemon,
    /// Speak text given as arguments, or from stdin with "-"
    Say {
        text: Vec<String>,
        /// plain | terminal | code | document
        #[arg(long)]
        profile: Option<String>,
        /// Language to speak in, e.g. "en", "fr", "ta" (detected when omitted)
        #[arg(long)]
        lang: Option<String>,
    },
    /// Read the selected text in the focused window (press again to pause/resume)
    ReadSelection,
    /// Read from the text cursor to the end
    ReadCursor,
    /// Read the selected text, or from the cursor when nothing is selected (press again to pause/resume)
    Read,
    /// Pop up the Speak menu: at the mouse pointer when the GNOME Shell extension is on,
    /// otherwise Speak All's pop-up window
    Menu,
    /// The Speak menu at the mouse pointer (a GNOME Shell extension): status | enable | disable
    PointerMenu {
        #[arg(default_value = "status")]
        action: String,
        #[arg(long)]
        json: bool,
    },
    /// Open and read a file (pdf, epub, mobi, azw3, docx, odt, md, txt, html) or a web page URL
    Open {
        target: String,
        /// Ignore the saved position and start from the beginning
        #[arg(long)]
        from_start: bool,
        /// Start at this page: the book's printed page number (or "xii"), the PDF page, or
        /// for books without page numbers an estimated page of about 250 words
        #[arg(long)]
        page: Option<String>,
    },
    /// List documents opened before, with how far each was read
    Recent {
        /// Print as JSON (for the app)
        #[arg(long)]
        json: bool,
        /// Empty the list (forgets where each document was read to)
        #[arg(long)]
        clear: bool,
    },
    /// Read a file or web page into an audio file (.wav; .mp3/.ogg/.opus/.m4a/.flac with ffmpeg)
    Export {
        /// File or web page URL to read
        target: String,
        /// Audio file to write
        out: String,
        /// Speed (0.5–3.0); the current speed when omitted
        #[arg(long)]
        rate: Option<f32>,
        /// Replace the output file if it exists
        #[arg(long)]
        force: bool,
    },
    Pause,
    Resume,
    /// Pause or resume
    Toggle,
    Stop,
    Faster,
    Slower,
    /// Set playback speed (0.5–3.0)
    Rate { rate: f32 },
    /// Skip forward N sentences (default 1)
    Next {
        #[arg(default_value_t = 1)]
        n: i64,
        /// Skip by paragraphs instead of sentences
        #[arg(short, long)]
        paragraph: bool,
    },
    /// Go back N sentences (default 1)
    Prev {
        #[arg(default_value_t = 1)]
        n: i64,
        #[arg(short, long)]
        paragraph: bool,
    },
    /// Show what is being read
    Status {
        #[arg(long)]
        json: bool,
    },
    /// List Microsoft Edge online voices
    Voices {
        /// Filter by locale prefix, e.g. "en" or "ta-IN"
        lang: Option<String>,
    },
    /// Keep all text on this computer (no online voices): on | off | toggle
    LocalOnly {
        #[arg(default_value = "toggle")]
        mode: String,
    },
    /// Use online voices only, never the offline voice: on | off | toggle
    OnlineOnly {
        #[arg(default_value = "toggle")]
        mode: String,
    },
    /// Reload the configuration file
    Reload,
    /// Stop the daemon
    Shutdown,
    /// First-run setup: online-voice consent, local voice, shortcuts
    Setup,
    /// Register global keyboard shortcuts (GNOME) or print snippets for other desktops
    /// List, change or reset global shortcuts
    Hotkeys {
        #[command(subcommand)]
        action: Option<HotkeysCmd>,
        /// Print as JSON (for the app)
        #[arg(long)]
        json: bool,
    },
    /// Turn on desktop accessibility so read-cursor works in browsers and Electron apps
    SetupAccessibility,
    /// Open the Speak menu with a mouse button (via Input Remapper): detect | middle | side | extra | forward | back | off
    MouseButton {
        #[arg(default_value = "detect")]
        button: String,
    },
    SetupHotkeys {
        #[arg(long)]
        apply: bool,
    },
    /// Check dependencies and engines
    Doctor {
        /// Also test the online voices (sends a short test sentence)
        #[arg(long)]
        online: bool,
    },
    /// Debug: show what the capture chain sees right now
    CaptureProbe {
        #[arg(long)]
        cursor: bool,
    },
    /// Print the effective configuration (TOML)
    Config,
    /// Delete cached audio of online voices
    ClearCache,
}

async fn send(req: &Request) -> anyhow::Result<Response> {
    let path = socket_path();
    let stream = match tokio::net::UnixStream::connect(&path).await {
        Ok(s) => s,
        Err(_) => {
            start_daemon()?;
            let mut last = None;
            let mut stream = None;
            for _ in 0..50 {
                tokio::time::sleep(Duration::from_millis(60)).await;
                match tokio::net::UnixStream::connect(&path).await {
                    Ok(s) => {
                        stream = Some(s);
                        break;
                    }
                    Err(e) => last = Some(e),
                }
            }
            stream.ok_or_else(|| anyhow::anyhow!("could not start the daemon: {last:?}"))?
        }
    };
    let (r, mut w) = stream.into_split();
    let mut line = serde_json::to_vec(req)?;
    line.push(b'\n');
    w.write_all(&line).await?;
    let mut lines = BufReader::new(r).lines();
    let resp = lines.next_line().await?.ok_or_else(|| anyhow::anyhow!("daemon closed the connection"))?;
    Ok(serde_json::from_str(&resp)?)
}

/// A web address as given; a file as its full path (the daemon has its own working directory).
fn absolute_target(target: String) -> anyhow::Result<String> {
    if target.contains("://") {
        return Ok(target);
    }
    Ok(std::fs::canonicalize(&target).map_err(|e| anyhow::anyhow!("{target}: {e}"))?.to_string_lossy().into_owned())
}

fn start_daemon() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    // Installed: let the systemd user service own the daemon, so the two never compete.
    if exe == std::path::Path::new("/usr/bin/speak-all")
        && std::process::Command::new("systemctl")
            .args(["--user", "start", "speak-all.service"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    {
        return Ok(());
    }
    let log = config::cache_dir().join("daemon.log");
    std::fs::create_dir_all(config::cache_dir())?;
    let logf = std::fs::OpenOptions::new().create(true).append(true).open(&log)?;
    std::process::Command::new(exe)
        .arg("daemon")
        .stdin(std::process::Stdio::null())
        .stdout(logf.try_clone()?)
        .stderr(logf)
        .spawn()?;
    Ok(())
}

fn print(resp: &Response) -> i32 {
    if resp.ok {
        println!("{}", resp.message);
        0
    } else {
        eprintln!("{}", resp.message);
        1
    }
}

fn print_status(resp: &Response) {
    let d = &resp.data;
    let state = d["state"].as_str().unwrap_or("idle");
    let info = &d["info"];
    if state == "idle" {
        println!("Idle · speed {:.2}× · {}", info["rate"].as_f64().unwrap_or(1.0), path_label(info));
        return;
    }
    let engine = d["engine"].as_str().unwrap_or("-");
    let icon = if matches!(engine, "edge" | "gtts") { "☁" } else { "⌂" };
    println!("{} {} · {}% · {} {} ({}) · speed {:.2}×", if state == "paused" { "⏸" } else { "▶" }, d["title"].as_str().unwrap_or(""), d["percent"], icon, engine, d["voice"].as_str().unwrap_or(""), info["rate"].as_f64().unwrap_or(1.0));
    println!("  sentence {}/{}: {}", d["sentence_index"].as_u64().unwrap_or(0) + 1, d["sentence_count"], d["sentence"].as_str().unwrap_or(""));
    if let Some(r) = d["offline_reason"].as_str() {
        println!("  offline voice: {r}");
    }
    if let Some(e) = d["error"].as_str() {
        println!("  error: {e}");
    }
}

fn path_label(info: &serde_json::Value) -> String {
    if info["local_only"] == true || info["profile"] == "private" || info["profile"] == "local-only" {
        "⌂ local only".into()
    } else if info["consent_third_party"] != true {
        "⌂ local (online voices not enabled: run `speak-all setup`)".into()
    } else if info["online_only"] == true {
        "☁ online voices only (no offline fallback)".into()
    } else {
        "☁ online voices (Edge) with ⌂ local fallback".into()
    }
}

/// glibc settings for a program that stays resident. With the defaults, glibc raises its
/// "use a private mapping" threshold once a large buffer is freed, so the audio buffers of a
/// reading session (up to 20 MB each) then come from the heap and stay there: the daemon
/// kept 43 MB after reading a book, against 13 MB with the threshold fixed.
fn tune_allocator() {
    extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
    }
    // glibc's parameter numbers (malloc/malloc.h).
    const M_ARENA_MAX: i32 = -8;
    const M_MMAP_THRESHOLD: i32 = -3;
    // SAFETY: glibc's documented allocator tuning; it only changes how this process's heap
    // grows and shrinks.
    unsafe {
        mallopt(M_ARENA_MAX, 2);
        mallopt(M_MMAP_THRESHOLD, 128 * 1024);
    }
}

// Two workers are plenty for one reading session plus socket requests; the default (one per
// CPU core) only adds threads and per-thread allocator arenas. Heavy work (OCR, decoding)
// runs in subprocesses or the blocking pool, which this doesn't limit.
#[tokio::main(worker_threads = 2)]
async fn main() {
    tune_allocator();
    // Chrome starts the native messaging host as `speak-all chrome-extension://ID/`.
    if let Some(origin) = std::env::args().nth(1).filter(|a| native_host::is_invocation(a)) {
        std::process::exit(native_host::run(&origin).await);
    }
    let cli = Cli::parse();
    if matches!(cli.cmd, Cmd::Daemon) {
        tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    }
    let code = match run(cli).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e:#}");
            1
        }
    };
    std::process::exit(code);
}

async fn run(cli: Cli) -> anyhow::Result<i32> {
    let req = match cli.cmd {
        Cmd::Daemon => {
            daemon::run().await?;
            return Ok(0);
        }
        Cmd::Setup => return setup::interactive().await,
        Cmd::SetupAccessibility => return setup::accessibility(),
        Cmd::MouseButton { button } => return mouse::command(&config::Config::load()?, &button),
        Cmd::Hotkeys { action, json } => return hotkeys_cmd(action, json),
        Cmd::Menu => return open_menu(),
        Cmd::PointerMenu { action, json } => return pointer_menu::command(&action, json),
        Cmd::SetupHotkeys { apply } => return setup::hotkeys(apply),
        Cmd::Doctor { online } => return setup::doctor(online).await,
        Cmd::ClearCache => {
            let c = config::Config::load()?;
            cache::AudioCache::new(c.cache.max_mb).clear()?;
            println!("Audio cache cleared");
            return Ok(0);
        }
        Cmd::Config => {
            print!("{}", toml::to_string_pretty(&config::Config::load()?)?);
            return Ok(0);
        }
        Cmd::CaptureProbe { cursor } => {
            let cfg = config::Config::load()?;
            let c = if cursor { capture::from_cursor(&cfg).await } else { capture::selection(&cfg).await.ok_or_else(|| "nothing captured".to_string()) };
            match c {
                Ok(c) => {
                    let profile = c.profile();
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({"capture": c, "profile": profile, "cleaned": text::clean::clean(&c.text, profile, &cfg.clean_options())}))?);
                    return Ok(0);
                }
                Err(why) => {
                    eprintln!("{why}");
                    return Ok(1);
                }
            }
        }
        Cmd::Say { text, profile, lang } => {
            let mut t = text.join(" ");
            if t == "-" || t.is_empty() {
                t.clear();
                std::io::stdin().read_to_string(&mut t)?;
            }
            let profile = match profile {
                Some(p) => Some(p.parse::<text::Profile>().map_err(anyhow::Error::msg)?),
                None => None,
            };
            Request::Say { text: t, profile, lang, local: false, url: None }
        }
        Cmd::ReadSelection => Request::ReadSelection,
        Cmd::ReadCursor => Request::ReadCursor,
        Cmd::Read => Request::Read,
        Cmd::Open { target, from_start, page } => Request::Open { target: absolute_target(target)?, from_start, page },
        Cmd::Recent { clear: true, .. } => Request::ClearRecent { target: None },
        Cmd::Recent { json, clear: false } => {
            let r = send(&Request::Recent).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&r.data)?);
                return Ok(0);
            }
            let rows = r.data.as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                println!("No documents opened yet. Open one with: speak-all open <file or URL>");
            }
            for d in rows {
                println!("{:>3}%  {}\n      {}", d["percent"].as_f64().unwrap_or(0.0), d["title"].as_str().unwrap_or(""), d["target"].as_str().unwrap_or(""));
            }
            return Ok(0);
        }
        Cmd::Export { target, out, rate, force } => {
            // The daemon writes the file, so give it a full path.
            let out = std::path::absolute(&out)?;
            if out.exists() && !force {
                anyhow::bail!("{} already exists (use --force to replace it)", out.display());
            }
            eprintln!("Reading into {} … (this takes a while for long documents)", out.display());
            Request::Export { target: absolute_target(target)?, out: out.to_string_lossy().into_owned(), rate }
        }
        Cmd::Pause => Request::Pause,
        Cmd::Resume => Request::Resume,
        Cmd::Toggle => Request::Toggle,
        Cmd::Stop => Request::Stop,
        Cmd::Faster => Request::Faster,
        Cmd::Slower => Request::Slower,
        Cmd::Rate { rate } => Request::SetRate { rate },
        Cmd::Next { n, paragraph } => if paragraph { Request::SeekParagraph { paragraphs: n } } else { Request::Seek { sentences: n } },
        Cmd::Prev { n, paragraph } => if paragraph { Request::SeekParagraph { paragraphs: -n } } else { Request::Seek { sentences: -n } },
        Cmd::Status { json } => {
            let r = send(&Request::Status).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&r.data)?);
            } else {
                print_status(&r);
            }
            return Ok(0);
        }
        Cmd::Voices { lang } => {
            let r = send(&Request::Voices { lang }).await?;
            if let Some(v) = r.data.as_array() {
                for x in v {
                    println!("{:<45} {:<8} {}", x["ShortName"].as_str().unwrap_or(""), x["Gender"].as_str().unwrap_or(""), x["Locale"].as_str().unwrap_or(""));
                }
            }
            return Ok(print(&r));
        }
        Cmd::LocalOnly { mode } => Request::LocalOnly { mode },
        Cmd::OnlineOnly { mode } => Request::OnlineOnly { mode },
        Cmd::Reload => Request::Reload,
        Cmd::Shutdown => {
            if tokio::net::UnixStream::connect(socket_path()).await.is_err() {
                println!("Daemon not running");
                return Ok(0);
            }
            Request::Shutdown
        }
    };
    let r = send(&req).await?;
    Ok(print(&r))
}

#[derive(clap::Subcommand, Debug)]
enum HotkeysCmd {
    /// Assign a shortcut, e.g. `speak-all hotkeys set read-cursor Super+Alt+R` ("none" removes it)
    Set { action: String, keys: String },
    /// Go back to the default shortcut (all actions when none is given)
    Reset { action: Option<String> },
    /// Go back to the shortcut an action had before its last change
    Undo { action: String },
}

fn hotkeys_cmd(action: Option<HotkeysCmd>, json: bool) -> anyhow::Result<i32> {
    let mut cfg = config::Config::load()?;
    let changed = match action {
        None => false,
        Some(HotkeysCmd::Set { action, keys }) => {
            hotkeys::set(&mut cfg, &action, &keys)?;
            true
        }
        Some(HotkeysCmd::Undo { action }) => {
            let prev = cfg.hotkeys.previous.get(&action).cloned().ok_or_else(|| anyhow::anyhow!("{action} has no previous shortcut"))?;
            hotkeys::set(&mut cfg, &action, &prev)?;
            true
        }
        Some(HotkeysCmd::Reset { action }) => {
            let ids: Vec<&str> = match &action {
                Some(a) => vec![hotkeys::action(a).ok_or_else(|| anyhow::anyhow!("unknown action {a:?}"))?.id],
                None => hotkeys::ACTIONS.iter().map(|a| a.id).collect(),
            };
            for id in ids {
                hotkeys::set(&mut cfg, id, hotkeys::action(id).unwrap().default)?;
            }
            true
        }
    };
    if changed {
        cfg.save()?;
        // Re-register so the desktop uses the new keys right away (GNOME).
        if hotkeys::is_gnome() {
            let out = std::process::Command::new(std::env::current_exe()?).args(["setup-hotkeys", "--apply"]).output()?;
            if !out.status.success() {
                anyhow::bail!("saved, but registering with GNOME failed: {}", String::from_utf8_lossy(&out.stderr));
            }
        }
    }
    let list = hotkeys::list(&cfg);
    if json {
        println!("{}", serde_json::to_string(&list)?);
    } else {
        for a in list["actions"].as_array().into_iter().flatten() {
            let keys = a["pretty"].as_str().filter(|s| !s.is_empty()).unwrap_or("(none)");
            let mut line = format!("{:<16} {:<20} {}", a["id"].as_str().unwrap_or(""), keys, a["label"].as_str().unwrap_or(""));
            if let Some(p) = a["previous_pretty"].as_str().filter(|s| !s.is_empty()) {
                line.push_str(&format!("  (was {p})"));
            }
            for c in a["conflicts"].as_array().into_iter().flatten() {
                line.push_str(&format!("  ⚠ also {}", c.as_str().unwrap_or("")));
            }
            println!("{line}");
        }
    }
    Ok(0)
}

/// Start the desktop app in pop-up menu mode, detached (a global shortcut runs this).
fn open_menu() -> anyhow::Result<i32> {
    use std::os::unix::process::CommandExt;
    if pointer_menu::show() {
        return Ok(0);
    }
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("speak-all-gui"))).filter(|p| p.is_file());
    let gui = beside.unwrap_or_else(|| "speak-all-gui".into());
    std::process::Command::new(&gui)
        .arg("--menu")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| anyhow::anyhow!("can't start {} (is the Speak All desktop app installed?): {e}", gui.display()))?;
    Ok(0)
}
