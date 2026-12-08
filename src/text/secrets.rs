//! Secret detection for privacy routing (PRD §8.8): text containing secrets never goes to
//! third-party services (Edge TTS, gTTS). It is read locally, optionally with secrets redacted.

use regex::Regex;
use std::sync::LazyLock;

static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"AKIA[0-9A-Z]{16}",                                         // AWS access key
        r"\bgh[pousr]_[A-Za-z0-9]{30,}",                             // GitHub tokens
        r"\bgithub_pat_[A-Za-z0-9_]{40,}",                           // GitHub fine-grained
        r"\bxox[abprs]-[A-Za-z0-9-]{10,}",                           // Slack
        r"\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}",                   // OpenAI / Anthropic style
        r"\bAIza[0-9A-Za-z_-]{35}",                                  // Google API key
        r"\bglpat-[A-Za-z0-9_-]{20,}",                               // GitLab
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----",                       // private keys
        r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}", // JWT
        r"(?i)\b(?:api[_-]?key|secret|token|passw(?:or)?d|pwd|auth)\b\s*[:=]\s*['\x22]?[^\s'\x22]{6,}",
        r"(?i)\b(?:postgres|mysql|mongodb(?:\+srv)?|redis|amqp)://[^\s:]+:[^\s@]+@",   // URLs with credentials
    ]
    .iter()
    .map(|p| Regex::new(p).unwrap())
    .collect()
});

static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9+/_=-]{32,}").unwrap());

fn entropy(s: &str) -> f64 {
    let mut counts = [0usize; 256];
    for b in s.bytes() {
        counts[b as usize] += 1;
    }
    let n = s.len() as f64;
    counts.iter().filter(|&&c| c > 0).map(|&c| {
        let p = c as f64 / n;
        -p * p.log2()
    }).sum()
}

fn high_entropy_tokens(text: &str) -> Vec<(usize, usize)> {
    TOKEN
        .find_iter(text)
        .filter(|m| {
            let s = m.as_str();
            let classes = [s.chars().any(|c| c.is_ascii_lowercase()), s.chars().any(|c| c.is_ascii_uppercase()), s.chars().any(|c| c.is_ascii_digit())]
                .iter()
                .filter(|b| **b)
                .count();
            classes >= 3 && entropy(s) > 4.2
        })
        .map(|m| (m.start(), m.end()))
        .collect()
}

pub fn contains_secret(text: &str) -> bool {
    PATTERNS.iter().any(|r| r.is_match(text)) || !high_entropy_tokens(text).is_empty()
}

/// Replace secrets with the word "secret".
pub fn redact(text: &str) -> String {
    let mut t = text.to_string();
    for r in PATTERNS.iter() {
        t = r.replace_all(&t, "secret").into_owned();
    }
    let spans = high_entropy_tokens(&t);
    for (a, b) in spans.into_iter().rev() {
        t.replace_range(a..b, "secret");
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects() {
        for s in [
            "export GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "key AKIAABCDEFGHIJKLMNOP",
            "password: hunter2hunter2",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "postgres://user:pa55word@db:5432/x",
            "token Zk3jQ9xL2mN8pR4tV7wY1aB5cD6eF0gH",
        ] {
            assert!(contains_secret(s), "missed: {s}");
        }
    }

    #[test]
    fn ignores_normal_text() {
        for s in [
            "The quick brown fox jumps over the lazy dog.",
            "error[E0382]: borrow of moved value",
            "commit 3fa9c1e8b2d4",
            "Please enter your password below.",
        ] {
            assert!(!contains_secret(s), "false positive: {s}");
        }
    }

    #[test]
    fn redacts() {
        assert_eq!(redact("my key AKIAABCDEFGHIJKLMNOP ok"), "my key secret ok");
    }
}
