//! Cleaning profiles (PRD N-3..N-6, §17-C).

use super::Profile;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone)]
pub struct CleanOptions {
    /// "read" | "domain-only" | "skip"
    pub urls: String,
    pub skip_citations: bool,
    pub strip_prompts: bool,
    pub shorten_paths: bool,
    pub abbreviate_hashes: bool,
    /// "read" | "announce" | "skip" (used by the Markdown reader)
    #[allow(dead_code)] // applied by the Markdown loader
    pub code_blocks: String,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self {
            urls: "domain-only".into(),
            skip_citations: true,
            strip_prompts: true,
            shorten_paths: true,
            abbreviate_hashes: true,
            code_blocks: "announce".into(),
        }
    }
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}

re!(ANSI_CSI, r"\x1b\[[0-?]*[ -/]*[@-~]");
re!(ANSI_OSC, r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)");
re!(ANSI_OTHER, r"\x1b[@-Z\\-_]");
re!(URL, r"\bhttps?://([^/\s:]+)(?::\d+)?[^\s)\]>]*");
re!(PROGRESS_PCT, r"(\d{1,3}(?:\.\d+)?)\s?%");
re!(PATH_LINE_COL, r"(?:[\w.@+~-]*/)+([\w.@+-]+\.\w+):(\d+)(?::\d+)?");
re!(PATH, r"(?:~|\.{1,2})?(?:/[\w.@+-]+){2,}/?");
re!(HEX_HASH, r"\b[0-9a-f]{12,64}\b");
re!(SPACES, r"[ \t]{2,}");
re!(HYPHEN_BREAK, r"(\p{L})-\n(\p{Ll})");
re!(SOFT_NEWLINE, r"([^\n])\n([^\n])");
re!(CITE_NUM, r"\s?\[\d+(?:\s*[,\u{2013}-]\s*\d+)*\]");
re!(CITE_AUTHOR, r"\s?\((?:[A-Z][\p{L}'-]+(?: et al\.)?(?:,? (?:and|&) [A-Z][\p{L}'-]+)?,? \d{4}[a-z]?(?:;\s*)?)+\)");
re!(CAMEL, r"([a-z0-9])([A-Z])");
re!(PROMPT_ONLY, r"^\s*(?:\S+@\S+|[\w.-]+)?[^\n]{0,80}?[$#%❯➜›>]\s*$");
re!(PROMPT_PREFIX, r"^\s*(?:\(\S+\)\s*)?(?:[\w.-]+@[\w.-]+[: ]\S*\s*)?[$#%❯➜›]\s+");
re!(USER_AT_HOST, r"^\s*[╭┌]?[─\s]*[\w.-]+@[\w.-]+\b");

/// Strip ANSI CSI/OSC escape sequences and other C0 control characters (except \n, \t).
pub fn strip_ansi(s: &str) -> String {
    let s = ANSI_OSC.replace_all(s, "");
    let s = ANSI_CSI.replace_all(&s, "");
    let s = ANSI_OTHER.replace_all(&s, "");
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

fn is_decoration(c: char) -> bool {
    ('\u{2500}'..='\u{257F}').contains(&c) // box drawing
        || ('\u{2580}'..='\u{259F}').contains(&c) // block elements
        || ('\u{2800}'..='\u{28FF}').contains(&c) // braille (spinners)
        || ('\u{E000}'..='\u{F8FF}').contains(&c) // private use (powerline / nerd fonts)
        || ('\u{25A0}'..='\u{25FF}').contains(&c) // geometric shapes
}

/// Collapse runs of 4+ identical punctuation characters ("=====", "-----") into a pause.
fn collapse_repeats(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut j = i;
        while j < chars.len() && chars[j] == c {
            j += 1;
        }
        if j - i >= 4 && !c.is_alphanumeric() && !c.is_whitespace() {
            out.push_str(". ");
        } else {
            out.extend(&chars[i..j]);
        }
        i = j;
    }
    out
}

/// A line that is only a shell prompt (nothing typed after it).
pub fn is_prompt_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t.len() > 120 || PROGRESS_PCT.is_match(t) {
        return false;
    }
    if USER_AT_HOST.is_match(t) && (t.contains('~') || t.contains('/') || t.contains('$') || t.contains('‹')) {
        return true;
    }
    PROMPT_ONLY.is_match(t) && t.split_whitespace().count() <= 6 && !t.ends_with('.')
}

fn urls(s: &str, mode: &str) -> String {
    URL.replace_all(s, |c: &regex::Captures| match mode {
        "skip" => String::new(),
        "read" => c[0].to_string(),
        _ => format!("link to {}", c[1].trim_start_matches("www.")),
    })
    .into_owned()
}

fn terminal_line(line: &str, o: &CleanOptions) -> Option<String> {
    let mut l = line.to_string();
    if o.strip_prompts {
        if is_prompt_line(&l) {
            return None;
        }
        l = PROMPT_PREFIX.replace(&l, "").into_owned();
    }
    // Progress bars: keep only the percentage.
    let deco = l.chars().filter(|c| is_decoration(*c) || *c == '#' || *c == '=').count();
    if deco >= 8 {
        if let Some(c) = PROGRESS_PCT.captures(&l) {
            return Some(format!("{} percent", &c[1]));
        }
    }
    l = l.chars().map(|c| if is_decoration(c) { ' ' } else { c }).collect();
    if o.shorten_paths {
        l = PATH_LINE_COL
            .replace_all(&l, |c: &regex::Captures| format!("in {}, line {}", &c[1], &c[2]))
            .into_owned();
        l = l.replace("--> in ", "in ");
        l = PATH
            .replace_all(&l, |c: &regex::Captures| {
                let p = c[0].trim_end_matches('/');
                let last = p.rsplit('/').next().unwrap_or(p);
                last.to_string()
            })
            .into_owned();
    }
    if o.abbreviate_hashes {
        l = HEX_HASH
            .replace_all(&l, |c: &regex::Captures| {
                let h = &c[0];
                if h.chars().any(|x| x.is_ascii_digit()) && h.chars().any(|x| x.is_ascii_alphabetic()) {
                    h[..4].chars().map(|x| x.to_string()).collect::<Vec<_>>().join(" ")
                } else {
                    h.to_string()
                }
            })
            .into_owned();
    }
    l = collapse_repeats(&l);
    l = l.replace("...", " ").replace('`', "");
    let l = SPACES.replace_all(l.trim(), " ").into_owned();
    if l.chars().any(|c| c.is_alphanumeric()) {
        Some(l)
    } else {
        None
    }
}

fn split_identifiers(s: &str) -> String {
    let s = CAMEL.replace_all(s, "$1 $2");
    s.replace('_', " ")
}

/// Apply a cleaning profile. Paragraphs are separated by "\n\n" in the output.
pub fn clean(text: &str, profile: Profile, o: &CleanOptions) -> String {
    let text = strip_ansi(&text.replace("\r\n", "\n").replace('\r', "\n"));
    let out = match profile {
        Profile::Terminal => text
            .lines()
            .filter_map(|l| terminal_line(l, o))
            .collect::<Vec<_>>()
            .join("\n"),
        Profile::Code => text
            .lines()
            .map(|l| split_identifiers(l.trim()))
            .filter(|l| l.chars().any(|c| c.is_alphanumeric()))
            .collect::<Vec<_>>()
            .join("\n"),
        Profile::Document | Profile::Plain => {
            let mut t = HYPHEN_BREAK.replace_all(&text, "$1$2").into_owned();
            if profile == Profile::Document || looks_hard_wrapped(&t) {
                // Join soft line breaks inside paragraphs.
                t = SOFT_NEWLINE.replace_all(&t, "$1 $2").into_owned();
                t = SOFT_NEWLINE.replace_all(&t, "$1 $2").into_owned();
            }
            if o.skip_citations && profile == Profile::Document {
                t = CITE_NUM.replace_all(&t, "").into_owned();
                t = CITE_AUTHOR.replace_all(&t, "").into_owned();
            }
            t.chars().map(|c| if is_decoration(c) { ' ' } else { c }).collect()
        }
    };
    let out = urls(&out, &o.urls);
    // Normalize whitespace while keeping paragraph breaks.
    let mut paras = Vec::new();
    for p in out.split("\n\n") {
        let p = SPACES.replace_all(p.trim(), " ");
        if !p.is_empty() {
            paras.push(p.into_owned());
        }
    }
    paras.join("\n\n")
}

/// Plain text that was hard-wrapped (most lines end mid-sentence near the same width).
fn looks_hard_wrapped(t: &str) -> bool {
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() < 4 {
        return false;
    }
    let mid = lines
        .iter()
        .filter(|l| {
            let e = l.trim_end();
            e.len() > 50 && !e.ends_with(['.', '!', '?', ':', ';'])
        })
        .count();
    mid * 2 >= lines.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(s: &str) -> String {
        clean(s, Profile::Terminal, &CleanOptions::default())
    }

    #[test]
    fn strips_prompt_line() {
        assert_eq!(term("╭─ em@box ~/code/speak-all ‹main●›"), "");
    }

    #[test]
    fn rust_error_location() {
        assert_eq!(term("  --> src/audio/pipeline.rs:142:17"), "in pipeline.rs, line 142");
    }

    #[test]
    fn progress_bar() {
        assert_eq!(term("██████████░░░░ 72%"), "72 percent");
    }

    #[test]
    fn hashes() {
        assert_eq!(term("commit 3fa9c1e8b2d4a7"), "commit 3 f a 9");
    }

    #[test]
    fn ansi_removed() {
        assert_eq!(term("\x1b[31merror\x1b[0m: boom"), "error: boom");
    }

    #[test]
    fn command_after_prompt_kept() {
        assert_eq!(term("$ cargo build"), "cargo build");
    }

    #[test]
    fn citations_and_hyphens() {
        let o = CleanOptions::default();
        let s = clean("Speech synthe-\nsis is hard [12] (Smith et al., 2020).", Profile::Document, &o);
        assert_eq!(s, "Speech synthesis is hard.");
    }

    #[test]
    fn urls_domain_only() {
        let s = clean("see https://www.github.com/foo/bar now", Profile::Plain, &CleanOptions::default());
        assert_eq!(s, "see link to github.com now");
    }

    #[test]
    fn code_identifiers() {
        let s = clean("let userId = get_user_id();", Profile::Code, &CleanOptions::default());
        assert_eq!(s, "let user Id = get user id();");
    }
}
