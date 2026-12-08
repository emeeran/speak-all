//! Text pipeline: cleaning profiles, segmentation, normalization, secrets and language ID (PRD §6.6).

pub mod clean;
pub mod lang;
pub mod normalize;
pub mod secrets;
pub mod segment;

use serde::{Deserialize, Serialize};

/// Which cleaning profile to apply to captured text (PRD N-4..N-6, S-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    #[default]
    Plain,
    Terminal,
    Code,
    Document,
}

impl std::str::FromStr for Profile {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "plain" => Ok(Profile::Plain),
            "terminal" => Ok(Profile::Terminal),
            "code" => Ok(Profile::Code),
            "document" => Ok(Profile::Document),
            other => Err(format!("unknown profile: {other}")),
        }
    }
}

/// Guess a profile from the text itself when the source app is unknown.
pub fn guess_profile(text: &str) -> Profile {
    let ansi = text.contains('\u{1b}');
    let box_chars = text
        .chars()
        .filter(|c| ('\u{2500}'..='\u{259F}').contains(c) || ('\u{2800}'..='\u{28FF}').contains(c))
        .count();
    let prompt_lines = text
        .lines()
        .filter(|l| clean::is_prompt_line(l) || l.trim_start().starts_with("$ "))
        .count();
    if ansi || box_chars > 3 || prompt_lines > 0 {
        return Profile::Terminal;
    }
    let lines: Vec<&str> = text.lines().collect();
    let code_like = lines
        .iter()
        .filter(|l| {
            let t = l.trim_end();
            t.ends_with('{') || t.ends_with(';') || t.ends_with('}') || t.starts_with("    ")
        })
        .count();
    if lines.len() >= 3 && code_like * 2 >= lines.len() {
        return Profile::Code;
    }
    Profile::Plain
}
