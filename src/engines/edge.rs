//! Edge TTS adapter (PRD §8.4a): Microsoft Edge "Read Aloud" online voices over the
//! unofficial WebSocket protocol, as used by open-source clients (edge-tts, msedge-tts).
//! Unofficial and proprietary: the router always keeps a local fallback.

use super::{align_words, EngineError, Speech, WordTiming};
use crate::audio::decode::decode_mp3;
use crate::config::EdgeCfg;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue, Message};

const BASE: &str = "speech.platform.bing.com/consumer/speech/synthesize/readaloud";
pub const DEFAULT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
pub const DEFAULT_CHROMIUM: &str = "143.0.3650.75";

/// Protocol constants; can be overridden by config or the signed constants file (PRD §8.4a).
#[derive(Debug, Clone)]
pub struct Constants {
    pub token: String,
    pub chromium: String,
}

pub struct EdgeEngine {
    consts: Mutex<Constants>,
    /// Clock skew learned from server `Date` headers after a 403 (seconds).
    skew: Mutex<f64>,
    format: Mutex<String>,
}

#[derive(Debug, Deserialize)]
struct Metadata {
    #[serde(rename = "Metadata")]
    metadata: Vec<MetaItem>,
}

#[derive(Debug, Deserialize)]
struct MetaItem {
    #[serde(rename = "Type")]
    kind: String,
    #[serde(rename = "Data")]
    data: MetaData,
}

#[derive(Debug, Deserialize)]
struct MetaData {
    #[serde(rename = "Offset", default)]
    offset: f64,
    #[serde(rename = "Duration", default)]
    duration: f64,
    text: Option<MetaText>,
}

#[derive(Debug, Deserialize)]
struct MetaText {
    #[serde(rename = "Text", default)]
    text: String,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct VoiceInfo {
    #[serde(rename = "ShortName")]
    pub short_name: String,
    #[serde(rename = "Gender", default)]
    pub gender: String,
    #[serde(rename = "Locale", default)]
    pub locale: String,
}

impl EdgeEngine {
    pub fn new(cfg: &EdgeCfg) -> Self {
        let consts = Constants {
            token: cfg.trusted_client_token.clone().unwrap_or_else(|| DEFAULT_TOKEN.into()),
            chromium: cfg.chromium_version.clone().unwrap_or_else(|| DEFAULT_CHROMIUM.into()),
        };
        Self { consts: Mutex::new(consts), skew: Mutex::new(0.0), format: Mutex::new(cfg.output_format.clone()) }
    }

    /// Apply changed settings (token, browser version, audio format) without a restart.
    pub fn apply(&self, cfg: &EdgeCfg) {
        self.set_constants(Constants {
            token: cfg.trusted_client_token.clone().unwrap_or_else(|| DEFAULT_TOKEN.into()),
            chromium: cfg.chromium_version.clone().unwrap_or_else(|| DEFAULT_CHROMIUM.into()),
        });
        *self.format.lock().unwrap() = cfg.output_format.clone();
    }

    pub fn set_constants(&self, c: Constants) {
        *self.consts.lock().unwrap() = c;
    }

    fn sec_ms_gec(&self, token: &str) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() + *self.skew.lock().unwrap();
        super::edge_gec::token_v2(super::edge_gec::ticks_for(now), token)
    }

    fn user_agent(chromium: &str) -> String {
        let major = chromium.split('.').next().unwrap_or("143");
        format!(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0"
        )
    }

    fn timestamp() -> String {
        chrono::Utc::now().format("%a %b %d %Y %H:%M:%S GMT+0000 (Coordinated Universal Time)").to_string()
    }

    fn learn_skew(&self, date: Option<&HeaderValue>) {
        if let Some(d) = date.and_then(|d| d.to_str().ok()) {
            if let Ok(server) = chrono::DateTime::parse_from_rfc2822(d) {
                let local = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
                *self.skew.lock().unwrap() = server.timestamp() as f64 - local;
            }
        }
    }

    /// Synthesize one chunk. `rate_pct` is the native rate change (e.g. +25).
    #[allow(dead_code)] // the router uses `synthesize_mp3` so it can cache the compact MP3
    pub async fn synthesize(&self, text: &str, voice: &str, rate_pct: i32, timeout: Duration) -> Result<Speech, EngineError> {
        let (mp3, words) = self.synthesize_mp3(text, voice, rate_pct, timeout).await?;
        let samples = decode_mp3(&mp3).map_err(|e| EngineError::Transient(format!("edge decode: {e}")))?;
        Ok(Speech::Pcm { samples, words })
    }

    /// Synthesize one chunk and return the MP3 as received, with word timings.
    pub async fn synthesize_mp3(&self, text: &str, voice: &str, rate_pct: i32, timeout: Duration) -> Result<(Vec<u8>, Vec<WordTiming>), EngineError> {
        match tokio::time::timeout(timeout, self.synthesize_inner(text, voice, rate_pct, true)).await {
            Ok(r) => r,
            Err(_) => Err(EngineError::Transient("edge: timed out".into())),
        }
    }

    async fn synthesize_inner(&self, text: &str, voice: &str, rate_pct: i32, retry: bool) -> Result<(Vec<u8>, Vec<WordTiming>), EngineError> {
        let c = self.consts.lock().unwrap().clone();
        let url = format!(
            "wss://{BASE}/edge/v1?TrustedClientToken={}&ConnectionId={}&Sec-MS-GEC={}&Sec-MS-GEC-Version=2-{}",
            c.token,
            uuid::Uuid::new_v4().simple(),
            self.sec_ms_gec(&c.token),
            c.chromium
        );
        let mut req = url.into_client_request().map_err(|e| EngineError::Transient(e.to_string()))?;
        let h = req.headers_mut();
        let muid: [u8; 16] = rand::random();
        for (k, v) in [
            ("Pragma", "no-cache".to_string()),
            ("Cache-Control", "no-cache".to_string()),
            ("Origin", "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold".to_string()),
            ("User-Agent", Self::user_agent(&c.chromium)),
            ("Accept-Language", "en-US,en;q=0.9".to_string()),
            ("Cookie", format!("muid={};", hex::encode_upper(muid))),
        ] {
            h.insert(k, HeaderValue::from_str(&v).unwrap());
        }

        let (mut ws, _) = match tokio_tungstenite::connect_async(req).await {
            Ok(x) => x,
            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
                let status = resp.status().as_u16();
                if status == 403 && retry {
                    // Probably clock skew in Sec-MS-GEC: learn it from the server and retry once.
                    self.learn_skew(resp.headers().get("date"));
                    return Box::pin(self.synthesize_inner(text, voice, rate_pct, false)).await;
                }
                return Err(EngineError::Blocked(format!("edge handshake HTTP {status}")));
            }
            Err(e) => return Err(EngineError::Transient(format!("edge connect: {e}"))),
        };

        let ts = Self::timestamp();
        let config = format!(
            "X-Timestamp:{ts}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n\
             {{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"true\"}},\"outputFormat\":\"{}\"}}}}}}}}",
            self.format.lock().unwrap()
        );
        let ssml = format!(
            "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><voice name='{}'><prosody pitch='+0Hz' rate='{:+}%' volume='+0%'>{}</prosody></voice></speak>",
            long_voice_name(voice),
            rate_pct,
            xml_escape(text)
        );
        let req_id = uuid::Uuid::new_v4().simple().to_string();
        let ssml_msg = format!("X-RequestId:{req_id}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{ts}Z\r\nPath:ssml\r\n\r\n{ssml}");
        let send = async {
            ws.send(Message::Text(config)).await?;
            ws.send(Message::Text(ssml_msg)).await
        };
        send.await.map_err(|e| EngineError::Transient(format!("edge send: {e}")))?;

        let mut mp3 = Vec::new();
        let mut words: Vec<(f64, f64, String)> = Vec::new();
        while let Some(msg) = ws.next().await {
            match msg.map_err(|e| EngineError::Transient(format!("edge recv: {e}")))? {
                Message::Text(t) => {
                    let (headers, body) = t.split_once("\r\n\r\n").unwrap_or((&t, ""));
                    if headers.contains("Path:turn.end") {
                        break;
                    }
                    if headers.contains("Path:audio.metadata") {
                        if let Ok(m) = serde_json::from_str::<Metadata>(body) {
                            for it in m.metadata.into_iter().filter(|i| i.kind == "WordBoundary") {
                                let w = it.data.text.map(|t| t.text).unwrap_or_default();
                                // Offsets are in 100-ns ticks.
                                words.push((it.data.offset / 10_000.0, it.data.duration / 10_000.0, w));
                            }
                        }
                    }
                }
                Message::Binary(b) => {
                    if b.len() < 2 {
                        continue;
                    }
                    let hl = u16::from_be_bytes([b[0], b[1]]) as usize;
                    if b.len() < 2 + hl {
                        continue;
                    }
                    let headers = String::from_utf8_lossy(&b[2..2 + hl]);
                    if headers.contains("Path:audio") {
                        mp3.extend_from_slice(&b[2 + hl..]);
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _ = ws.close(None).await;
        if mp3.is_empty() {
            // Usually about the text or the voice (a voice that cannot speak this script, say),
            // so one of these does not open the circuit breaker; the router opens it when
            // several different texts in a row get no audio (a quiet block or a bad format).
            return Err(EngineError::Rejected("edge returned no audio for this text".into()));
        }
        Ok((mp3, align_words(text, &words)))
    }

    pub async fn list_voices(&self) -> anyhow::Result<Vec<VoiceInfo>> {
        let c = self.consts.lock().unwrap().clone();
        let url = format!(
            "https://{BASE}/voices/list?trustedclienttoken={}&Sec-MS-GEC={}&Sec-MS-GEC-Version=2-{}",
            c.token,
            self.sec_ms_gec(&c.token),
            c.chromium
        );
        let r = reqwest::Client::new()
            .get(url)
            .header("User-Agent", Self::user_agent(&c.chromium))
            .header("Authority", "speech.platform.bing.com")
            .timeout(Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?;
        Ok(serde_json::from_slice(&r.bytes().await?)?)
    }
}

/// "en-US-AvaMultilingualNeural" -> "Microsoft Server Speech Text to Speech Voice (en-US, AvaMultilingualNeural)"
pub fn long_voice_name(short: &str) -> String {
    let parts: Vec<&str> = short.splitn(3, '-').collect();
    if parts.len() == 3 {
        format!("Microsoft Server Speech Text to Speech Voice ({}-{}, {})", parts[0], parts[1], parts[2])
    } else {
        short.to_string()
    }
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_names() {
        assert_eq!(
            long_voice_name("en-US-AvaMultilingualNeural"),
            "Microsoft Server Speech Text to Speech Voice (en-US, AvaMultilingualNeural)"
        );
    }

    #[test]
    fn gec_format() {
        let e = EdgeEngine::new(&EdgeCfg::default());
        let g = e.sec_ms_gec(DEFAULT_TOKEN);
        let (cs, sha) = g.split_once('-').unwrap();
        assert_eq!((cs.len(), sha.len()), (16, 64));
        assert!(g.chars().all(|c| c == '-' || (c.is_ascii_hexdigit() && !c.is_ascii_lowercase())));
    }

    #[tokio::test]
    #[ignore = "network"]
    async fn live_latency() {
        let e = EdgeEngine::new(&EdgeCfg::default());
        for t in ["Hello.", "This is a test.", "Hello.", "The quick brown fox jumps over the lazy dog."] {
            let st = std::time::Instant::now();
            let r = e.synthesize(t, "en-US-AvaMultilingualNeural", 0, Duration::from_secs(15)).await;
            println!("{t:?}: {} ms ok={}", st.elapsed().as_millis(), r.is_ok());
        }
    }
}
