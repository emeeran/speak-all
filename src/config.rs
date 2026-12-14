//! Configuration (`~/.config/speak-all/config.toml`, PRD V-4 and §17-B).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Config {
    pub voice: VoiceCfg,
    pub routing: RoutingCfg,
    pub edge: EdgeCfg,
    pub gtts: GttsCfg,
    pub local: LocalCfg,
    pub privacy: PrivacyCfg,
    pub text: TextCfg,
    pub terminal: TerminalCfg,
    pub capture: CaptureCfg,
    pub cache: CacheCfg,
    pub hotkeys: HotkeysCfg,
    pub ui: UiCfg,
}

/// Desktop integration served by the daemon.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiCfg {
    /// Top-bar icon (needs the AppIndicator extension on GNOME). Applies on daemon restart.
    pub tray: bool,
}

impl Default for UiCfg {
    fn default() -> Self {
        Self { tray: true }
    }
}

/// Global shortcuts (see `hotkeys.rs`). Actions not listed use their default.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeysCfg {
    /// action → GNOME accelerator, e.g. `read-cursor = "<Super><Alt>r"`; "" = no shortcut.
    pub keys: BTreeMap<String, String>,
    /// action → the shortcut it had before the last change (shown in the app, for undo).
    pub previous: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceCfg {
    /// Playback speed, 0.5–3.0.
    pub rate: f32,
    pub volume: f32,
    pub auto_language: bool,
    /// Language assumed when detection is uncertain.
    pub default_language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutingCfg {
    /// Ordered tiers: "edge", "gtts", "local" (and later "personal").
    pub chain: Vec<String>,
    /// "best-quality" | "private" | "local-only"
    pub profile: String,
    pub first_audio_timeout_ms: u64,
    pub chunk_timeout_ms: u64,
    pub first_chunk_chars: usize,
    pub chunk_chars: usize,
    /// Synthesized chunks kept ready ahead of playback.
    pub lookahead_chunks: usize,
    /// Online voices only: never fall back to an offline voice (except for text the privacy
    /// rules keep on this computer, such as detected secrets).
    pub online_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EdgeCfg {
    pub enabled: bool,
    pub voice: String,
    pub per_language: BTreeMap<String, String>,
    pub output_format: String,
    /// Maximum native rate change in percent; faster speeds use local time-stretch.
    pub max_native_rate_pct: i32,
    /// Overrides for protocol constants (normally kept in the constants file).
    pub chromium_version: Option<String>,
    pub trusted_client_token: Option<String>,
    pub breaker_minutes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GttsCfg {
    pub enabled: bool,
    /// "uncovered-languages" | "always-second"
    pub use_for: String,
    pub tld: String,
    pub min_interval_ms: u64,
    pub breaker_minutes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalCfg {
    /// Preferred offline provider: "kokoro" or "piper".
    /// The others are used as fallbacks when installed.
    pub engine: String,
    pub voice: String,
    pub per_language: BTreeMap<String, String>,
    /// Remote voice -> local voice pairing (PRD §8.7 voice continuity).
    pub paired_voice: BTreeMap<String, String>,
    pub idle_unload_minutes: u64,
    pub python: Option<String>,
    pub model_dir: Option<String>,
    /// Piper voices directory (default: data dir/piper).
    pub piper_dir: Option<String>,
    /// Piper voice per language, e.g. en = "en_US-ljspeech-medium".
    pub piper_voices: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyCfg {
    /// "local" | "redact" | "off"
    pub detect_secrets: String,
    pub terminal_to_third_party: bool,
    /// Lowercase substrings of application names that are always read locally.
    pub deny_apps: Vec<String>,
    pub deny_domains: Vec<String>,
    pub local_only: bool,
    /// The user accepted sending text to Microsoft/Google (first-run consent).
    pub consent_third_party: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TextCfg {
    pub urls: String,
    pub code_blocks: String,
    pub skip_citations: bool,
    /// Books start at chapter 1 (after the title and author), skipping the cover, copyright,
    /// contents, dedication, foreword and the like.
    pub skip_front_matter: bool,
    /// Pronunciation fixes: word or phrase -> replacement (PRD N-8).
    pub lexicon: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalCfg {
    pub strip_prompts: bool,
    pub shorten_paths: bool,
    pub abbreviate_hashes: bool,
    /// kitty remote-control socket, e.g. "unix:/tmp/kitty".
    pub kitty_socket: Option<String>,
    pub use_tmux: bool,
    pub use_wezterm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureCfg {
    pub order: Vec<String>,
    pub timeout_ms: u64,
    /// Seconds after which an unchanged selection counts as stale (PRD S-4).
    pub stale_after_secs: u64,
    /// Turn on desktop accessibility and the Electron accessibility flag when the
    /// daemon starts, so Read From Cursor works in browsers and Electron apps.
    pub accessibility: bool,
}

/// Audio cache limit. MP3 entries average about 90 kB, so 256 MB is about twelve hours of
/// speech: plenty for re-reads and resumes.
pub const DEFAULT_CACHE_MB: u64 = 256;
/// The default before 0.4.7, when gTTS audio was cached uncompressed. A config that still
/// has it was written with the defaults, not chosen, so it moves to the new default.
const OLD_DEFAULT_CACHE_MB: u64 = 2048;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheCfg {
    pub enabled: bool,
    pub max_mb: u64,
    pub cache_hotkey_reads: bool,
}


impl Default for VoiceCfg {
    fn default() -> Self {
        Self { rate: 1.0, volume: 1.0, auto_language: true, default_language: "en".into() }
    }
}

impl Default for RoutingCfg {
    fn default() -> Self {
        Self {
            chain: vec!["edge".into(), "gtts".into(), "local".into()],
            profile: "best-quality".into(),
            first_audio_timeout_ms: 4000,
            chunk_timeout_ms: 15000,
            first_chunk_chars: 160,
            chunk_chars: 1200,
            lookahead_chunks: 2,
            online_only: false,
        }
    }
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

impl Default for EdgeCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            voice: "en-US-AvaMultilingualNeural".into(),
            per_language: map(&[
                ("ar", "ar-SA-ZariyahNeural"),
                ("bn", "bn-IN-TanishaaNeural"),
                ("de", "de-DE-SeraphinaMultilingualNeural"),
                ("es", "es-ES-ElviraNeural"),
                ("fr", "fr-FR-VivienneMultilingualNeural"),
                ("hi", "hi-IN-SwaraNeural"),
                ("it", "it-IT-ElsaNeural"),
                ("ja", "ja-JP-NanamiNeural"),
                ("ko", "ko-KR-SunHiNeural"),
                ("ml", "ml-IN-SobhanaNeural"),
                ("nl", "nl-NL-ColetteNeural"),
                ("pt", "pt-BR-FranciscaNeural"),
                ("ru", "ru-RU-SvetlanaNeural"),
                ("ta", "ta-IN-PallaviNeural"),
                ("te", "te-IN-ShrutiNeural"),
                ("tr", "tr-TR-EmelNeural"),
                ("zh", "zh-CN-XiaoxiaoNeural"),
            ]),
            output_format: "audio-24khz-48kbitrate-mono-mp3".into(),
            max_native_rate_pct: 50,
            chromium_version: None,
            trusted_client_token: None,
            breaker_minutes: 30,
        }
    }
}

impl Default for GttsCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            use_for: "uncovered-languages".into(),
            tld: "com".into(),
            min_interval_ms: 300,
            breaker_minutes: 15,
        }
    }
}

impl Default for LocalCfg {
    fn default() -> Self {
        Self {
            engine: "kokoro".into(),
            voice: "af_heart".into(),
            per_language: map(&[
                ("es", "ef_dora"),
                ("fr", "ff_siwis"),
                ("hi", "hf_alpha"),
                ("it", "if_sara"),
                ("ja", "jf_alpha"),
                ("pt", "pf_dora"),
                ("zh", "zf_xiaobei"),
            ]),
            paired_voice: map(&[
                ("en-US-AvaMultilingualNeural", "af_heart"),
                ("en-US-AndrewMultilingualNeural", "am_michael"),
                ("en-US-EmmaMultilingualNeural", "af_bella"),
                ("en-US-BrianMultilingualNeural", "am_adam"),
                ("en-GB-SoniaNeural", "bf_emma"),
                ("en-GB-RyanNeural", "bm_george"),
            ]),
            idle_unload_minutes: 10,
            python: None,
            model_dir: None,
            piper_dir: None,
            piper_voices: map(&[("en", "en_US-ljspeech-medium")]),
        }
    }
}

impl Default for PrivacyCfg {
    fn default() -> Self {
        Self {
            detect_secrets: "local".into(),
            terminal_to_third_party: true,
            deny_apps: vec!["keepassxc".into(), "1password".into(), "bitwarden".into(), "seahorse".into()],
            deny_domains: vec![],
            local_only: false,
            consent_third_party: false,
        }
    }
}

impl Default for TextCfg {
    fn default() -> Self {
        Self {
            urls: "domain-only".into(),
            code_blocks: "announce".into(),
            skip_citations: true,
            skip_front_matter: true,
            lexicon: BTreeMap::new(),
        }
    }
}

impl Default for TerminalCfg {
    fn default() -> Self {
        Self { strip_prompts: true, shorten_paths: true, abbreviate_hashes: true, kitty_socket: None, use_tmux: true, use_wezterm: true }
    }
}

impl Default for CaptureCfg {
    fn default() -> Self {
        Self {
            order: vec!["atspi".into(), "kitty".into(), "wayland-primary".into(), "x11-primary".into()],
            timeout_ms: 1500,
            stale_after_secs: 60,
            accessibility: true,
        }
    }
}

impl Default for CacheCfg {
    fn default() -> Self {
        Self { enabled: true, max_mb: DEFAULT_CACHE_MB, cache_hotkey_reads: false }
    }
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("speak-all")
}

pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("speak-all")
}

pub fn cache_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("speak-all")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

impl Config {
    pub fn load() -> anyhow::Result<Config> {
        let p = config_path();
        if !p.exists() {
            return Ok(Config::default());
        }
        let s = std::fs::read_to_string(&p)?;
        let mut c: Config = toml::from_str(&s).map_err(|e| anyhow::anyhow!("invalid config {}: {e}", p.display()))?;
        if c.cache.max_mb == OLD_DEFAULT_CACHE_MB {
            c.cache.max_mb = DEFAULT_CACHE_MB;
        }
        Ok(c)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        std::fs::create_dir_all(config_dir())?;
        std::fs::write(config_path(), toml::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn clean_options(&self) -> crate::text::clean::CleanOptions {
        crate::text::clean::CleanOptions {
            urls: self.text.urls.clone(),
            skip_citations: self.text.skip_citations,
            strip_prompts: self.terminal.strip_prompts,
            shorten_paths: self.terminal.shorten_paths,
            abbreviate_hashes: self.terminal.abbreviate_hashes,
            code_blocks: self.text.code_blocks.clone(),
        }
    }

    /// Third-party engines (Edge, gTTS) are allowed at all.
    pub fn third_party_allowed(&self) -> bool {
        !self.privacy.local_only && self.routing.profile != "private" && self.routing.profile != "local-only"
    }
}

/// Locate a bundled resource (helper script etc.): the user's data dir first (installed by
/// scripts), then system package locations, then the source tree (development).
pub fn resource_path(rel: &str) -> PathBuf {
    let candidates = [
        data_dir().join(rel),
        PathBuf::from("/usr/share/speak-all").join(rel),
        PathBuf::from("/usr/local/share/speak-all").join(rel),
    ];
    for c in &candidates {
        if c.exists() {
            return c.clone();
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

/// JSON Merge Patch (RFC 7396): objects merge recursively, `null` removes a key, anything
/// else replaces.
pub fn merge_json(base: &mut serde_json::Value, patch: &serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                if v.is_null() {
                    b.remove(k);
                } else {
                    merge_json(b.entry(k.clone()).or_insert(serde_json::Value::Null), v);
                }
            }
        }
        (b, p) => *b = p.clone(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn merge_patch() {
        let mut a = serde_json::json!({"x": {"y": 1, "z": 2}, "w": 3});
        super::merge_json(&mut a, &serde_json::json!({"x": {"y": 5, "z": null}, "n": [1]}));
        assert_eq!(a, serde_json::json!({"x": {"y": 5}, "w": 3, "n": [1]}));
    }
}
