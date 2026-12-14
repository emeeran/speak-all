//! gTTS adapter (PRD §8.4b): Google Translate voices through the endpoint used by the
//! open-source gTTS library (MIT), reimplemented in Rust. Unofficial; rate-limited (429).

use super::{estimate_word_timings, EngineError, Speech};
use crate::audio::decode::decode_mp3_pieces;
use crate::text::segment::split_long;
use regex::Regex;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

static AUDIO_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"jQ1olc","\[\\"(.*?)\\"\]"#).unwrap());

pub struct GttsEngine {
    client: reqwest::Client,
    last_request: Mutex<Option<Instant>>,
    tld: String,
    min_interval: Duration,
}

impl GttsEngine {
    pub fn new(tld: &str, min_interval_ms: u64) -> Self {
        Self {
            client: reqwest::Client::builder()
                .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
                .timeout(Duration::from_secs(10))
                .build()
                .expect("http client"),
            last_request: Mutex::new(None),
            tld: tld.to_string(),
            min_interval: Duration::from_millis(min_interval_ms),
        }
    }

    fn package(text: &str, lang: &str) -> String {
        let param = serde_json::to_string(&serde_json::json!([text, lang, null, "null"])).unwrap();
        let rpc = serde_json::to_string(&serde_json::json!([[["jQ1olc", param, null, "generic"]]])).unwrap();
        format!("f.req={}&", urlencode(&rpc))
    }

    async fn request(&self, text: &str, lang: &str) -> Result<Vec<u8>, EngineError> {
        // Pacing: one request in flight, minimum interval between requests (PRD §8.4b).
        let mut last = self.last_request.lock().await;
        if let Some(t) = *last {
            let since = t.elapsed();
            if since < self.min_interval {
                tokio::time::sleep(self.min_interval - since).await;
            }
        }
        let url = format!("https://translate.google.{}/_/TranslateWebserverUi/data/batchexecute", self.tld);
        let resp = self
            .client
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded;charset=utf-8")
            .body(Self::package(text, lang))
            .send()
            .await;
        *last = Some(Instant::now());
        let resp = resp.map_err(|e| EngineError::Transient(format!("gtts: {e}")))?;
        let status = resp.status().as_u16();
        if status == 429 || status == 403 {
            return Err(EngineError::Blocked(format!("gtts HTTP {status}")));
        }
        if status != 200 {
            return Err(EngineError::Transient(format!("gtts HTTP {status}")));
        }
        let body = resp.text().await.map_err(|e| EngineError::Transient(e.to_string()))?;
        parse_response(&body).ok_or_else(|| EngineError::Unavailable(format!("gtts: no audio for language '{lang}'")))
    }

    /// The speech, and the MP3 pieces it was decoded from (what the cache keeps: about a
    /// twentieth of the decoded size).
    pub async fn synthesize(&self, text: &str, lang: &str) -> Result<(Speech, Vec<Vec<u8>>), EngineError> {
        let lang = gtts_lang(lang);
        let mut pieces = Vec::new();
        for (a, b) in split_long(text, 100) {
            pieces.push(self.request(&text[a..b], lang).await?);
        }
        let samples = decode_mp3_pieces(pieces.iter().map(Vec::as_slice)).map_err(|e| EngineError::Transient(format!("gtts decode: {e}")))?;
        let words = estimate_word_timings(text, &samples);
        Ok((Speech::Pcm { samples, words }, pieces))
    }
}

fn gtts_lang(l: &str) -> &str {
    match l {
        "zh" => "zh-CN",
        "nb" => "no",
        other => other,
    }
}

fn parse_response(body: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    for line in body.lines() {
        if let Some(c) = AUDIO_RE.captures(line) {
            return base64::engine::general_purpose::STANDARD.decode(c[1].as_bytes()).ok();
        }
    }
    None
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_audio() {
        let body = ")]}'\n\n123\n[[\"wrb.fr\",\"jQ1olc\",\"[\\\"SUQz\\\"]\",null,null,null,\"generic\"]]";
        assert_eq!(parse_response(body), Some(b"ID3".to_vec()));
    }

    #[test]
    fn packages_request() {
        let p = GttsEngine::package("hi", "en");
        assert!(p.starts_with("f.req=%5B%5B%5B%22jQ1olc%22"));
    }
}
