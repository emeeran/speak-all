//! The Speak menu at the mouse pointer: a small GNOME Shell extension (Wayland lets only the
//! shell place a menu at the pointer). `speak-all menu` asks it over D-Bus to show the menu
//! and falls back to the app's pop-up window when it isn't running.

use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const UUID: &str = "speak-all@speakall";
const BUS_NAME: &str = "org.speakall.Menu";
const METADATA: &str = include_str!("../packaging/gnome-shell/speak-all@speakall/metadata.json");
const EXTENSION: &str = include_str!("../packaging/gnome-shell/speak-all@speakall/extension.js");

fn user_dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    data.join("gnome-shell/extensions").join(UUID)
}

fn system_dir() -> PathBuf {
    PathBuf::from("/usr/share/gnome-shell/extensions").join(UUID)
}

fn quiet(cmd: &mut Command) -> Option<String> {
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Ask the running extension to show the menu. False when it isn't running.
pub fn show() -> bool {
    quiet(Command::new("gdbus").args(["call", "--session", "--timeout", "1", "--dest", BUS_NAME, "--object-path", "/org/speakall/Menu", "--method", "org.speakall.Menu.Show"])).is_some()
}

fn running() -> bool {
    quiet(Command::new("gdbus").args(["call", "--session", "--timeout", "1", "--dest", "org.freedesktop.DBus", "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.NameHasOwner", BUS_NAME]))
        .is_some_and(|o| o.contains("true"))
}

fn enabled_list() -> Vec<String> {
    let raw = quiet(Command::new("gsettings").args(["get", "org.gnome.shell", "enabled-extensions"])).unwrap_or_default();
    raw.split('\'').skip(1).step_by(2).map(str::to_string).collect()
}

fn set_enabled_list(list: &[String]) -> bool {
    let v = format!("[{}]", list.iter().map(|u| format!("'{u}'")).collect::<Vec<_>>().join(", "));
    quiet(Command::new("gsettings").args(["set", "org.gnome.shell", "enabled-extensions", &v])).is_some()
}

fn is_gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase().contains("gnome")
}

pub fn status() -> serde_json::Value {
    let installed = user_dir().join("extension.js").is_file() || system_dir().join("extension.js").is_file();
    let enabled = enabled_list().iter().any(|u| u == UUID);
    let active = running();
    serde_json::json!({
        "supported": is_gnome(),
        "installed": installed,
        "enabled": enabled,
        "active": active,
        // GNOME on Wayland loads new extensions only at the next log-in.
        "needs_relogin": installed && enabled && !active,
    })
}

fn install() -> anyhow::Result<()> {
    let dir = user_dir();
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("metadata.json"), METADATA)?;
    std::fs::write(dir.join("extension.js"), EXTENSION)?;
    Ok(())
}

pub fn command(action: &str, json: bool) -> anyhow::Result<i32> {
    match action {
        "status" => {}
        "enable" => {
            if !is_gnome() {
                anyhow::bail!("the menu at the pointer needs GNOME; the Speak menu shortcut opens Speak All's own pop-up instead");
            }
            // A copy of our own, so an upgrade of the app also upgrades the menu.
            install()?;
            let via_tool = quiet(Command::new("gnome-extensions").args(["enable", UUID])).is_some();
            if !via_tool {
                let mut list = enabled_list();
                if !list.iter().any(|u| u == UUID) {
                    list.push(UUID.to_string());
                    if !set_enabled_list(&list) {
                        anyhow::bail!("could not enable the GNOME Shell extension {UUID}");
                    }
                }
            }
        }
        "disable" => {
            let _ = quiet(Command::new("gnome-extensions").args(["disable", UUID]));
            let list: Vec<String> = enabled_list().into_iter().filter(|u| u != UUID).collect();
            set_enabled_list(&list);
        }
        other => anyhow::bail!("unknown action '{other}' (status | enable | disable)"),
    }
    let s = status();
    if json {
        println!("{s}");
    } else if s["active"] == true {
        println!("Menu at the pointer: on. The Speak menu shortcut and mouse button open it where the mouse is.");
    } else if s["needs_relogin"] == true {
        println!("Menu at the pointer: installed. Log out and back in to start it (GNOME loads new extensions at log-in).");
    } else if s["enabled"] == true {
        println!("Menu at the pointer: enabled, not running.");
    } else {
        println!("Menu at the pointer: off. Turn it on with: speak-all pointer-menu enable");
    }
    Ok(0)
}
