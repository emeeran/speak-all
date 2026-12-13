//! Chrome native messaging host (PRD W-4): Chrome starts `speak-all chrome-extension://ID/`
//! for each message from the Speak All extension. A message is a 32-bit native-endian length
//! followed by that many bytes of JSON; the answer uses the same framing.

use crate::ipc::{Request, Response};
use serde::Deserialize;
use std::io::{Read, Write};

pub const HOST_NAME: &str = "com.speakall.host";
/// The extension's ID, fixed by the "key" in extensions/chrome/manifest.json.
pub const EXTENSION_ID: &str = "nijhhbeppbnhjciaiaanjhmnhapkmgba";
const MAX_MESSAGE: usize = 8 << 20;

#[derive(Deserialize)]
struct Msg {
    action: String,
    #[serde(default)]
    text: String,
    /// From a private (incognito) window: read with the offline voice (PRD §8.8).
    #[serde(default)]
    incognito: bool,
    /// Address of the page, checked against `privacy.deny_domains`.
    #[serde(default)]
    url: String,
}

pub fn is_invocation(arg: &str) -> bool {
    arg.starts_with("chrome-extension://")
}

fn read_message(r: &mut impl Read) -> anyhow::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let n = u32::from_ne_bytes(len) as usize;
    anyhow::ensure!(n <= MAX_MESSAGE, "message too large ({n} bytes)");
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    Ok(Some(buf))
}

fn write_message(w: &mut impl Write, v: &serde_json::Value) -> anyhow::Result<()> {
    let body = serde_json::to_vec(v)?;
    w.write_all(&(body.len() as u32).to_ne_bytes())?;
    w.write_all(&body)?;
    w.flush()?;
    Ok(())
}

fn request_for(m: Msg) -> Result<Request, String> {
    Ok(match m.action.as_str() {
        "say" => {
            if m.text.trim().is_empty() {
                return Err("No text to read".into());
            }
            Request::Say { text: m.text, profile: None, lang: None, local: m.incognito, url: Some(m.url).filter(|u| !u.is_empty()) }
        }
        "toggle" => Request::Toggle,
        "stop" => Request::Stop,
        "menu" => return Err("menu".into()),
        other => return Err(format!("Unknown action: {other}")),
    })
}

/// Serve the messages on stdin, then exit (Chrome starts a new host per message).
pub async fn run(origin: &str) -> i32 {
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    if origin.trim_end_matches('/') != format!("chrome-extension://{EXTENSION_ID}") {
        let _ = write_message(&mut stdout, &serde_json::json!({"ok": false, "message": "This extension is not allowed to use Speak All"}));
        return 1;
    }
    loop {
        let raw = match read_message(&mut stdin) {
            Ok(Some(b)) => b,
            Ok(None) => return 0,
            Err(e) => {
                let _ = write_message(&mut stdout, &serde_json::json!({"ok": false, "message": e.to_string()}));
                return 1;
            }
        };
        let resp = match serde_json::from_slice::<Msg>(&raw).map_err(|e| e.to_string()).and_then(request_for) {
            Err(e) if e == "menu" => match crate::open_menu() {
                Ok(_) => Response::ok("Menu opened"),
                Err(e) => Response::err(e.to_string()),
            },
            Err(e) => Response::err(e),
            Ok(req) => crate::send(&req).await.unwrap_or_else(|e| Response::err(e.to_string())),
        };
        let _ = write_message(&mut stdout, &serde_json::json!({"ok": resp.ok, "message": resp.message}));
    }
}

/// Host manifest for Chrome-family browsers.
pub fn manifest(exe: &str) -> serde_json::Value {
    serde_json::json!({
        "name": HOST_NAME,
        "description": "Speak All: read web text aloud",
        "path": exe,
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION_ID}/")]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_round_trip() {
        let mut buf = Vec::new();
        write_message(&mut buf, &serde_json::json!({"action": "stop"})).unwrap();
        let got = read_message(&mut buf.as_slice()).unwrap().unwrap();
        let m: Msg = serde_json::from_slice(&got).unwrap();
        assert_eq!(m.action, "stop");
        assert!(read_message(&mut &[][..]).unwrap().is_none());
    }

    #[test]
    fn requests() {
        let m = |a: &str, t: &str, i: bool| Msg { action: a.into(), text: t.into(), incognito: i, url: "https://example.org/a".into() };
        assert!(matches!(request_for(m("say", "Hello", true)), Ok(Request::Say { local: true, url: Some(_), .. })));
        assert!(request_for(m("say", "  ", false)).is_err());
        assert!(matches!(request_for(m("stop", "", false)), Ok(Request::Stop)));
        assert!(request_for(m("rm -rf", "", false)).is_err());
    }
}
