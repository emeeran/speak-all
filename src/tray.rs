//! Top-bar (StatusNotifierItem / AppIndicator) icon, served by the daemon itself so the
//! desktop window only has to run while it is open. The icon costs a D-Bus connection,
//! not a web engine: a few MB instead of the hundreds a hidden webview keeps.

use crate::daemon::Daemon;
use crate::ipc::Request;
use ksni::menu::{MenuItem, StandardItem};
use ksni::TrayMethods;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The icon is registered with the desktop's icon host right now.
pub static SHOWN: AtomicBool = AtomicBool::new(false);

struct SpeakTray {
    daemon: Arc<Daemon>,
    rt: tokio::runtime::Handle,
}

impl SpeakTray {
    fn send(&self, req: Request, delay_ms: u64) {
        let d = self.daemon.clone();
        self.rt.spawn(async move {
            // Let the top-bar menu close so the window being read is active again.
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            let _ = d.handle(req).await;
        });
    }
}

fn item(label: &str, act: fn(&mut SpeakTray)) -> MenuItem<SpeakTray> {
    StandardItem { label: label.into(), activate: Box::new(act), ..Default::default() }.into()
}

/// The 64×64 app icon as ARGB32, for desktops that don't find "speak-all-gui" in the theme.
fn pixmap() -> Vec<ksni::Icon> {
    let decoder = png::Decoder::new(std::io::Cursor::new(&include_bytes!("../gui/dist/icon.png")[..]));
    let Ok(mut reader) = decoder.read_info() else { return vec![] };
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let Ok(info) = reader.next_frame(&mut buf) else { return vec![] };
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return vec![];
    }
    let mut data = buf[..info.buffer_size()].to_vec();
    for px in data.chunks_exact_mut(4) {
        px.rotate_right(1); // RGBA → ARGB
    }
    vec![ksni::Icon { width: info.width as i32, height: info.height as i32, data }]
}

impl ksni::Tray for SpeakTray {
    fn id(&self) -> String {
        "speak-all".into()
    }
    fn title(&self) -> String {
        "Speak All".into()
    }
    fn icon_name(&self) -> String {
        "speak-all-gui".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        pixmap()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "Speak All".into(), ..Default::default() }
    }
    fn watcher_online(&self) {
        SHOWN.store(true, Ordering::SeqCst);
    }
    /// No icon host (yet): keep serving, the icon shows when one appears.
    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        SHOWN.store(false, Ordering::SeqCst);
        true
    }
    /// Left click (where the desktop sends it): open the window.
    fn activate(&mut self, _x: i32, _y: i32) {
        open_window();
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            item("Speak selection", |t| t.send(Request::ReadSelection, 200)),
            item("Speak from cursor", |t| t.send(Request::ReadCursor, 200)),
            item("Pause / resume", |t| t.send(Request::Toggle, 0)),
            item("Stop", |t| t.send(Request::Stop, 0)),
            MenuItem::Separator,
            item("Open Speak All", |_| open_window()),
            item("Quit", |t| t.send(Request::Shutdown, 0)),
        ]
    }
}

/// Start the desktop window (it is a separate process that exits when closed).
pub fn open_window() {
    use std::os::unix::process::CommandExt;
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("speak-all-gui"))).filter(|p| p.is_file());
    let gui = beside.unwrap_or_else(|| "speak-all-gui".into());
    // Under systemd the daemon's cgroup has a memory cap and is killed on restart: start the
    // window in its own scope so neither applies to it.
    let mut cmd = if std::env::var_os("INVOCATION_ID").is_some() && which("systemd-run") {
        let mut c = std::process::Command::new("systemd-run");
        c.args(["--user", "--scope", "--quiet", "--collect", "--"]).arg(&gui);
        c
    } else {
        std::process::Command::new(&gui)
    };
    match cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()
    {
        Ok(mut child) => {
            // Reap it when the window closes, so no zombie is left behind.
            std::thread::spawn(move || child.wait());
        }
        Err(e) => tracing::warn!("can't start {}: {e}", gui.display()),
    }
}

fn which(prog: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(prog).is_file()))
}

/// Show the icon. Keeps serving if the desktop's icon host appears later (GNOME's
/// AppIndicator extension loading after the daemon, say).
pub async fn spawn(daemon: Arc<Daemon>) {
    let tray = SpeakTray { daemon, rt: tokio::runtime::Handle::current() };
    // Registered unless the service reports the host offline (it does so during spawn).
    SHOWN.store(true, Ordering::SeqCst);
    match tray.assume_sni_available(true).spawn().await {
        Ok(handle) => std::mem::forget(handle),
        Err(e) => {
            SHOWN.store(false, Ordering::SeqCst);
            tracing::warn!("no top-bar icon: {e}");
        }
    }
}
