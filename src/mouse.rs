//! Mouse button → Speak menu, through Input Remapper (GNOME can't bind mouse buttons).
//! `speak-all mouse-button detect` waits for a press to learn which button to use, then
//! writes an Input Remapper preset that turns it into the Speak menu shortcut and autoloads it.

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const EV_KEY: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const PRESET: &str = "speak-all";

/// Buttons that can be used (left and right never are).
pub const BUTTONS: &[(&str, u16)] = &[("middle", 0x112), ("side", 0x113), ("extra", 0x114), ("forward", 0x115), ("back", 0x116), ("task", 0x117)];

fn button_name(code: u16) -> String {
    BUTTONS.iter().find(|b| b.1 == code).map(|b| b.0.to_string()).unwrap_or_else(|| format!("button {code}"))
}

/// Event devices that have a left mouse button: (path, name).
fn mice() -> Vec<(PathBuf, String)> {
    let mut v = vec![];
    let Ok(rd) = std::fs::read_dir("/sys/class/input") else { return v };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if !n.starts_with("event") {
            continue;
        }
        let dev = e.path().join("device");
        let caps = std::fs::read_to_string(dev.join("capabilities/key")).unwrap_or_default();
        if has_bit(&caps, BTN_LEFT) {
            let name = std::fs::read_to_string(dev.join("name")).unwrap_or_default().trim().to_string();
            // Touchpads report BTN_LEFT too, but have no extra buttons worth mapping.
            if !name.to_lowercase().contains("touchpad") {
                v.push((PathBuf::from("/dev/input").join(&n), name));
            }
        }
    }
    v
}

/// Kernel capability bitmaps are hex words, most significant first.
fn has_bit(caps: &str, bit: u16) -> bool {
    let words: Vec<&str> = caps.split_whitespace().collect();
    let (wi, b) = ((bit / 64) as usize, bit % 64);
    let Some(w) = words.len().checked_sub(1 + wi).and_then(|i| words.get(i)) else { return false };
    u64::from_str_radix(w, 16).map(|x| x >> b & 1 == 1).unwrap_or(false)
}

/// Wait up to `secs` for a press of any mouse button other than left/right.
fn detect(secs: u64) -> anyhow::Result<(u16, String)> {
    let mice = mice();
    anyhow::ensure!(!mice.is_empty(), "no mouse found");
    let (tx, rx) = std::sync::mpsc::channel();
    let mut opened = 0;
    for (path, name) in mice {
        let Ok(mut f) = std::fs::File::open(&path) else { continue };
        opened += 1;
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut ev = [0u8; 24]; // struct input_event on 64-bit: timeval, type, code, value
            while f.read_exact(&mut ev).is_ok() {
                let ty = u16::from_ne_bytes([ev[16], ev[17]]);
                let code = u16::from_ne_bytes([ev[18], ev[19]]);
                let value = i32::from_ne_bytes([ev[20], ev[21], ev[22], ev[23]]);
                if ty == EV_KEY && value == 1 && code > BTN_LEFT + 1 && code < BTN_LEFT + 16 {
                    let _ = tx.send((code, name.clone()));
                    return;
                }
            }
        });
    }
    anyhow::ensure!(opened > 0, "can't read the mouse: add yourself to the \"input\" group (sudo usermod -aG input $USER), then log out and in");
    let deadline = Instant::now() + Duration::from_secs(secs);
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| anyhow::anyhow!("no extra mouse button pressed within {secs} s (left and right can't be used)"))
}

fn remapper_installed() -> bool {
    crate::engines::kokoro::which("input-remapper-control")
}

fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".config")).join("input-remapper-2")
}

/// Input Remapper groups sub-devices under one name: pick the group for this mouse.
fn group_for(device: &str) -> String {
    let out = Command::new("input-remapper-control").arg("--list-devices").output().ok();
    let groups: Vec<String> = out.map(|o| String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()).unwrap_or_default();
    groups
        .iter()
        .find(|g| g.as_str() == device)
        .or_else(|| groups.iter().filter(|g| device.starts_with(g.as_str())).max_by_key(|g| g.len()))
        .or_else(|| groups.iter().find(|g| g.starts_with(device)))
        .cloned()
        .unwrap_or_else(|| device.to_string())
}

/// The macro that presses the Speak menu shortcut (from the user's current binding).
fn shortcut_macro(cfg: &crate::config::Config) -> anyhow::Result<String> {
    let action = crate::hotkeys::action("menu").ok_or_else(|| anyhow::anyhow!("no menu action"))?;
    let keys = crate::hotkeys::current(cfg, action);
    anyhow::ensure!(!keys.is_empty(), "the Speak menu has no shortcut: set one on the Shortcuts page first");
    let (mods, key) = crate::hotkeys::parse(&keys).ok_or_else(|| anyhow::anyhow!("can't read the shortcut {keys}"))?;
    let mut m = format!("key({})", xkb_name(&key));
    for md in mods.iter().rev() {
        let sym = match *md {
            "Super" => "Super_L",
            "Control" => "Control_L",
            "Alt" => "Alt_L",
            "Shift" => "Shift_L",
            other => anyhow::bail!("unknown modifier {other}"),
        };
        m = format!("modify({sym}, {m})");
    }
    Ok(m)
}

fn xkb_name(key: &str) -> String {
    if key.len() == 1 { key.to_lowercase() } else { key.to_string() }
}

fn write_preset(group: &str, code: u16, symbol: &str) -> anyhow::Result<PathBuf> {
    let dir = config_dir().join("presets").join(group);
    std::fs::create_dir_all(&dir)?;
    let preset = serde_json::json!([{
        "input_combination": [{"type": EV_KEY, "code": code}],
        "target_uinput": "keyboard",
        "output_symbol": symbol,
        "mapping_type": "key_macro"
    }]);
    let f = dir.join(format!("{PRESET}.json"));
    std::fs::write(&f, serde_json::to_string_pretty(&preset)?)?;
    // Load it at login.
    let cf = config_dir().join("config.json");
    let mut c: serde_json::Value = std::fs::read_to_string(&cf).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| serde_json::json!({}));
    if !c.is_object() {
        c = serde_json::json!({});
    }
    if c.get("autoload").map(|a| !a.is_object()).unwrap_or(true) {
        c["autoload"] = serde_json::json!({});
    }
    if let Some(prev) = c["autoload"][group].as_str().filter(|p| *p != PRESET) {
        println!("Note: this replaces the preset \"{prev}\" that Input Remapper loaded for {group}.");
    }
    c["autoload"][group] = serde_json::json!(PRESET);
    std::fs::write(&cf, serde_json::to_string_pretty(&c)?)?;
    Ok(f)
}

fn remove_preset() -> anyhow::Result<Vec<String>> {
    let cf = config_dir().join("config.json");
    let mut c: serde_json::Value = std::fs::read_to_string(&cf).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut groups = vec![];
    if let Some(map) = c.get_mut("autoload").and_then(|a| a.as_object_mut()) {
        let ours: Vec<String> = map.iter().filter(|(_, v)| v.as_str() == Some(PRESET)).map(|(k, _)| k.clone()).collect();
        for g in ours {
            map.remove(&g);
            let _ = std::fs::remove_file(config_dir().join("presets").join(&g).join(format!("{PRESET}.json")));
            groups.push(g);
        }
        std::fs::write(&cf, serde_json::to_string_pretty(&c)?)?;
    }
    Ok(groups)
}

/// `speak-all mouse-button [detect|middle|side|extra|forward|back|off]`
pub fn command(cfg: &crate::config::Config, which: &str) -> anyhow::Result<i32> {
    if !remapper_installed() {
        println!("Mouse buttons need Input Remapper. Install it, then run this again:\n  sudo apt install input-remapper");
        return Ok(1);
    }
    if which == "off" {
        let groups = remove_preset()?;
        for g in &groups {
            let _ = Command::new("input-remapper-control").args(["--command", "stop", "--device", g]).status();
        }
        println!("{}", if groups.is_empty() { "No mouse button was set".to_string() } else { format!("Mouse button removed ({})", groups.join(", ")) });
        return Ok(0);
    }
    let (code, device) = if which == "detect" {
        println!("Press the mouse button to use for the Speak menu (10 s)…");
        detect(10)?
    } else {
        let code = BUTTONS.iter().find(|b| b.0 == which).map(|b| b.1).ok_or_else(|| {
            anyhow::anyhow!("unknown button \"{which}\": use detect, {} or off", BUTTONS.iter().map(|b| b.0).collect::<Vec<_>>().join(", "))
        })?;
        let device = mice().into_iter().map(|m| m.1).find(|n| !n.contains("Keyboard")).ok_or_else(|| anyhow::anyhow!("no mouse found"))?;
        (code, device)
    };
    let group = group_for(&device);
    let symbol = shortcut_macro(cfg)?;
    remove_preset()?;
    write_preset(&group, code, &symbol)?;
    let started = Command::new("input-remapper-control").args(["--command", "start", "--device", &group, "--preset", PRESET]).status().map(|s| s.success()).unwrap_or(false);
    println!(
        "The {} button of {group} now opens the Speak menu{}.",
        button_name(code),
        if started { "" } else { " (starts at next login; Input Remapper isn't running now)" }
    );
    if code != 0x112 {
        println!("Its usual action (such as Back in a browser) is replaced while the mapping is on. Undo with: speak-all mouse-button off");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_bits() {
        // "ff0000 0 0 0 0": buttons 0x110-0x117 (left … task).
        let caps = "ff0000 0 0 0 0";
        assert!(has_bit(caps, BTN_LEFT));
        assert!(has_bit(caps, 0x113));
        assert!(!has_bit(caps, 0x118));
        assert!(!has_bit("", BTN_LEFT));
    }

    #[test]
    fn names() {
        assert_eq!(button_name(0x113), "side");
        assert_eq!(xkb_name("A"), "a");
        assert_eq!(xkb_name("space"), "space");
    }
}
