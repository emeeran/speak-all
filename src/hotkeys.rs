//! User-assignable global shortcuts (PRD F-1, F-2): defaults, parsing, conflict detection
//! against the desktop's own shortcuts, and the previous binding of each action.

use crate::config::Config;
use serde_json::{json, Value};
use std::process::Command;

pub struct Action {
    pub id: &'static str,
    pub label: &'static str,
    /// `speak-all` arguments the shortcut runs.
    pub cmd: &'static str,
    /// GNOME accelerator. Chosen not to collide with GNOME's built-in shortcuts
    /// (Super+Alt+S is the screen reader, Super+Alt+=/− the magnifier, Super+Alt+←/→ workspaces).
    pub default: &'static str,
}

pub const ACTIONS: &[Action] = &[
    Action { id: "read", label: "Read (selection, or from the cursor)", cmd: "read", default: "<Super><Alt>a" },
    Action { id: "menu", label: "Speak menu (pop-up)", cmd: "menu", default: "<Super><Alt>space" },
    Action { id: "read-selection", label: "Read selection only", cmd: "read-selection", default: "" },
    Action { id: "read-cursor", label: "Read from cursor", cmd: "read-cursor", default: "<Super><Alt>r" },
    Action { id: "stop", label: "Stop", cmd: "stop", default: "<Super><Alt>x" },
    Action { id: "faster", label: "Faster", cmd: "faster", default: "<Super><Alt>bracketright" },
    Action { id: "slower", label: "Slower", cmd: "slower", default: "<Super><Alt>bracketleft" },
    Action { id: "next", label: "Next sentence", cmd: "next", default: "<Super><Alt>period" },
    Action { id: "prev", label: "Previous sentence", cmd: "prev", default: "<Super><Alt>comma" },
    Action { id: "local-only", label: "Local only on/off", cmd: "local-only toggle", default: "<Super><Alt>p" },
];

pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// The accelerator an action is bound to now ("" = no shortcut).
pub fn current(cfg: &Config, a: &Action) -> String {
    cfg.hotkeys.keys.get(a.id).cloned().unwrap_or_else(|| a.default.to_string())
}

/// Canonical modifiers, in display order.
const MODS: &[(&str, &[&str])] = &[
    ("Super", &["super", "mod4", "meta", "win", "logo"]),
    ("Control", &["control", "ctrl", "primary"]),
    ("Alt", &["alt", "mod1"]),
    ("Shift", &["shift"]),
];

/// Key names people type, mapped to X keysym names.
const KEY_ALIASES: &[(&str, &str)] = &[
    ("=", "equal"), ("-", "minus"), ("+", "plus"), ("[", "bracketleft"), ("]", "bracketright"),
    (".", "period"), (",", "comma"), (";", "semicolon"), ("'", "apostrophe"), ("/", "slash"),
    ("\\", "backslash"), ("`", "grave"), ("space", "space"), ("esc", "Escape"), ("escape", "Escape"),
    ("enter", "Return"), ("return", "Return"), ("tab", "Tab"), ("left", "Left"), ("right", "Right"),
    ("up", "Up"), ("down", "Down"), ("arrowleft", "Left"), ("arrowright", "Right"), ("arrowup", "Up"),
    ("arrowdown", "Down"), ("home", "Home"), ("end", "End"), ("pageup", "Page_Up"), ("pagedown", "Page_Down"),
    ("insert", "Insert"), ("delete", "Delete"), ("backspace", "BackSpace"), ("pause", "Pause"),
];

/// Parse "<Super><Alt>r", "Super+Alt+R" or "super+alt+]" into canonical modifiers and keysym.
pub fn parse(s: &str) -> Option<(Vec<&'static str>, String)> {
    let s = s.trim();
    let mut tokens: Vec<String> = Vec::new();
    if s.starts_with('<') {
        let mut rest = s;
        while let Some(r) = rest.strip_prefix('<') {
            let end = r.find('>')?;
            tokens.push(r[..end].to_string());
            rest = &r[end + 1..];
        }
        tokens.push(rest.to_string());
    } else if let Some(head) = s.strip_suffix("++") {
        tokens = head.split('+').map(str::to_string).collect();
        tokens.push("+".into());
    } else {
        tokens = s.split('+').map(|t| t.trim().to_string()).collect();
    }
    let key = tokens.pop()?;
    let mut mods = Vec::new();
    for t in &tokens {
        let t = t.to_lowercase();
        let (canon, _) = MODS.iter().find(|(_, names)| names.contains(&t.as_str()))?;
        if !mods.contains(canon) {
            mods.push(*canon);
        }
    }
    mods.sort_by_key(|m| MODS.iter().position(|(c, _)| c == m));
    let lower = key.to_lowercase();
    let key = if let Some((_, k)) = KEY_ALIASES.iter().find(|(a, _)| *a == lower) {
        k.to_string()
    } else if key.chars().count() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric()) {
        lower
    } else if lower.len() >= 2 && lower.starts_with('f') && lower[1..].parse::<u8>().map(|n| (1..=24).contains(&n)).unwrap_or(false) {
        lower.to_uppercase()
    } else if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        key
    } else {
        return None;
    };
    Some((mods, key))
}

pub fn to_gnome(mods: &[&str], key: &str) -> String {
    format!("{}{key}", mods.iter().map(|m| format!("<{m}>")).collect::<String>())
}

/// Canonical form for comparing accelerators ("" when unparsable).
pub fn normalize(s: &str) -> String {
    parse(s).map(|(m, k)| to_gnome(&m, &k.to_lowercase())).unwrap_or_default()
}

/// "Super+Alt+R" for display.
pub fn pretty(s: &str) -> String {
    let Some((mods, key)) = parse(s) else { return String::new() };
    let key = match key.as_str() {
        "equal" => "=".into(), "minus" => "−".into(), "plus" => "+".into(), "bracketleft" => "[".into(),
        "bracketright" => "]".into(), "period" => ".".into(), "comma" => ",".into(), "semicolon" => ";".into(),
        "apostrophe" => "'".into(), "slash" => "/".into(), "backslash" => "\\".into(), "grave" => "`".into(),
        "Left" => "←".into(), "Right" => "→".into(), "Up" => "↑".into(), "Down" => "↓".into(),
        "space" => "Space".into(), "Page_Up" => "Page Up".into(), "Page_Down" => "Page Down".into(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k => k.to_string(),
    };
    let mut parts: Vec<String> = mods.iter().map(|m| if *m == "Control" { "Ctrl".to_string() } else { m.to_string() }).collect();
    parts.push(key);
    parts.join("+")
}

/// Desktop shortcuts (GNOME) that already use `accel`, other than Speak All's own.
pub fn desktop_conflicts(accel: &str) -> Vec<String> {
    let want = normalize(accel);
    if want.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for schema in [
        "org.gnome.settings-daemon.plugins.media-keys",
        "org.gnome.desktop.wm.keybindings",
        "org.gnome.shell.keybindings",
        "org.gnome.mutter.keybindings",
        "org.gnome.mutter.wayland.keybindings",
    ] {
        let Ok(o) = Command::new("gsettings").args(["list-recursively", schema]).output() else { return found };
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let mut it = line.splitn(3, ' ');
            let (Some(_), Some(key), Some(val)) = (it.next(), it.next(), it.next()) else { continue };
            if key == "custom-keybindings" {
                continue;
            }
            if accels_in(val).iter().any(|a| normalize(a) == want) {
                let mut name = key.replace('-', " ").replace("screenreader", "screen reader");
                name[..1].make_ascii_uppercase();
                found.push(format!("GNOME: {name}"));
            }
        }
    }
    // Other people's custom shortcuts.
    let schema = "org.gnome.settings-daemon.plugins.media-keys";
    if let Ok(o) = Command::new("gsettings").args(["get", schema, "custom-keybindings"]).output() {
        for path in accels_in(&String::from_utf8_lossy(&o.stdout)) {
            if path.contains("speak-all-") {
                continue;
            }
            let rel = format!("{schema}.custom-keybinding:{path}");
            let get = |k: &str| {
                Command::new("gsettings").args(["get", &rel, k]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_matches('\'').to_string()).unwrap_or_default()
            };
            if normalize(&get("binding")) == want {
                found.push(format!("custom shortcut: {}", get("name")));
            }
        }
    }
    found
}

/// The quoted strings in a GVariant string array such as `['<Super>a', '<Alt>b']`.
fn accels_in(v: &str) -> Vec<String> {
    v.split('\'').skip(1).step_by(2).map(str::to_string).collect()
}

/// Every action with its current, default and previous shortcut and any conflicts.
pub fn list(cfg: &Config) -> Value {
    let gnome = is_gnome();
    let rows: Vec<Value> = ACTIONS
        .iter()
        .map(|a| {
            let cur = current(cfg, a);
            let mut conflicts = if gnome { desktop_conflicts(&cur) } else { Vec::new() };
            for other in ACTIONS.iter().filter(|o| o.id != a.id) {
                if !cur.is_empty() && normalize(&current(cfg, other)) == normalize(&cur) {
                    conflicts.push(format!("Speak All: {}", other.label));
                }
            }
            let prev = cfg.hotkeys.previous.get(a.id).cloned().unwrap_or_default();
            json!({
                "id": a.id, "label": a.label, "command": a.cmd,
                "keys": cur, "pretty": pretty(&cur),
                "default": a.default, "default_pretty": pretty(a.default),
                "previous": prev, "previous_pretty": pretty(&prev),
                "conflicts": conflicts,
            })
        })
        .collect();
    json!({ "desktop": if gnome { "gnome" } else { "other" }, "actions": rows })
}

pub fn is_gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase().contains("gnome") && crate::engines::kokoro::which("gsettings")
}

/// Assign `keys` ("" removes the shortcut) to an action, remembering the old binding.
/// Returns the canonical accelerator.
pub fn set(cfg: &mut Config, id: &str, keys: &str) -> anyhow::Result<String> {
    let a = action(id).ok_or_else(|| anyhow::anyhow!("unknown action {id:?}; one of: {}", ACTIONS.iter().map(|a| a.id).collect::<Vec<_>>().join(", ")))?;
    let new = if keys.trim().is_empty() || keys.trim() == "none" {
        String::new()
    } else {
        let (mods, key) = parse(keys).ok_or_else(|| anyhow::anyhow!("can't understand the shortcut {keys:?} (try e.g. Super+Alt+R)"))?;
        if mods.is_empty() && !key.starts_with('F') {
            anyhow::bail!("a shortcut needs at least one modifier (Super, Ctrl, Alt or Shift)");
        }
        to_gnome(&mods, &key)
    };
    let old = current(cfg, a);
    if normalize(&old) != normalize(&new) {
        cfg.hotkeys.previous.insert(a.id.to_string(), old);
    }
    if normalize(&new) == normalize(a.default) {
        cfg.hotkeys.keys.remove(a.id);
    } else {
        cfg.hotkeys.keys.insert(a.id.to_string(), new.clone());
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_spellings() {
        assert_eq!(normalize("Super+Alt+R"), "<Super><Alt>r");
        assert_eq!(normalize("<Super><Alt>r"), normalize("<Alt><Super>R"));
        assert_eq!(normalize("ctrl+shift+]"), "<Control><Shift>bracketright");
        assert_eq!(normalize("Super+Alt++"), "<Super><Alt>plus");
        assert_eq!(normalize("<Primary><Alt>Left"), "<Control><Alt>left");
        assert_eq!(normalize("<Alt><Super>s"), "<Super><Alt>s");
        assert_eq!(pretty("<Super><Alt>bracketright"), "Super+Alt+]");
        assert_eq!(normalize("Hyper+x"), "");
        assert_eq!(normalize("Super+Alt+"), "");
    }

    #[test]
    fn set_remembers_previous_and_default_clears() {
        let mut cfg = Config::default();
        set(&mut cfg, "read-cursor", "Ctrl+Alt+R").unwrap();
        assert_eq!(cfg.hotkeys.keys["read-cursor"], "<Control><Alt>r");
        assert_eq!(cfg.hotkeys.previous["read-cursor"], "<Super><Alt>r");
        set(&mut cfg, "read-cursor", "Super+Alt+R").unwrap();
        assert!(!cfg.hotkeys.keys.contains_key("read-cursor"));
        assert_eq!(cfg.hotkeys.previous["read-cursor"], "<Control><Alt>r");
        assert!(set(&mut cfg, "read-cursor", "r").is_err());
        assert!(set(&mut cfg, "nope", "Super+r").is_err());
    }
}
