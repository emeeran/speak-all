//! Sentence segmentation and chunking (PRD N-1, A-3).
//!
//! Offsets are byte offsets into the cleaned text, which is the text shown to the user
//! and used for highlighting and resume positions (PRD N-11).

#[derive(Debug, Clone, PartialEq)]
pub struct Sentence {
    pub start: usize,
    pub end: usize,
    /// A paragraph break follows this sentence.
    pub para_end: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub start: usize,
    pub end: usize,
    /// Index of the first sentence in this chunk.
    pub first_sentence: usize,
    pub sentence_count: usize,
}

const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "etc", "e.g", "i.e", "inc", "ltd", "co", "fig", "eq",
    "no", "vol", "approx", "dept", "est", "u.s", "u.k", "a.m", "p.m", "cf", "al",
];

fn is_abbreviation(text: &str, dot: usize) -> bool {
    let before = &text[..dot];
    let word: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || *c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let w = word.to_lowercase();
    if w.len() == 1 && w.chars().all(|c| c.is_alphabetic()) {
        return true; // initials: "J. Smith"
    }
    ABBREVIATIONS.contains(&w.as_str())
}

fn ends_with_etc(before: &str) -> bool {
    let b = before.as_bytes();
    b.len() >= 3 && b[b.len() - 3..].eq_ignore_ascii_case(b"etc") && (b.len() == 3 || !b[b.len() - 4].is_ascii_alphanumeric())
}

/// Split cleaned text into sentences. Line breaks are hard boundaries (cleaned text keeps
/// newlines only where they are meaningful: paragraphs, terminal lines, list items).
pub fn sentences(text: &str) -> Vec<Sentence> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0usize;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        let mut boundary_end = None;
        let mut para = false;
        if c == '\n' {
            boundary_end = Some(i);
            para = text[i..].starts_with("\n\n");
        } else if matches!(c, '.' | '!' | '?' | '…' | '。' | '！' | '？' | '।') {
            // Absorb trailing punctuation and closing quotes/brackets.
            let mut j = i + c.len_utf8();
            while let Some(&(k, n)) = iter.peek() {
                if matches!(n, '.' | '!' | '?' | '"' | '\'' | '”' | '’' | ')' | ']' | '»') {
                    j = k + n.len_utf8();
                    iter.next();
                } else {
                    break;
                }
            }
            let next = text[j..].chars().next();
            let cjk = matches!(c, '。' | '！' | '？' | '।');
            let at_end = next.is_none();
            let followed_by_space = next.map(|n| n.is_whitespace()).unwrap_or(false);
            if at_end || cjk || followed_by_space {
                // An abbreviation's dot is not a boundary, except "etc." before a capitalised
                // word, which nearly always ends the sentence ("…pens, etc. Then we left.").
                let abbrev = c == '.' && !at_end && is_abbreviation(text, i) && !(ends_with_etc(&text[..i]) && text[j..].trim_start().chars().next().is_some_and(|n| n.is_uppercase()));
                if !abbrev {
                    boundary_end = Some(j);
                }
            }
        }
        if let Some(end) = boundary_end {
            push(&mut out, text, start, end, para);
            start = end;
            // Skip whitespace.
            while start < bytes.len() && (bytes[start] as char).is_ascii_whitespace() {
                if text[start..].starts_with("\n\n") {
                    if let Some(last) = out.last_mut() {
                        last.para_end = true;
                    }
                }
                start += 1;
            }
            // Keep the char iterator in sync with `start`.
            while let Some(&(k, _)) = iter.peek() {
                if k < start {
                    iter.next();
                } else {
                    break;
                }
            }
        }
    }
    push(&mut out, text, start, text.len(), true);
    if let Some(last) = out.last_mut() {
        last.para_end = true;
    }
    out
}

fn push(out: &mut Vec<Sentence>, text: &str, start: usize, end: usize, para_end: bool) {
    if start >= end {
        return;
    }
    let s = &text[start..end];
    let lead = s.len() - s.trim_start().len();
    let trail = s.len() - s.trim_end().len();
    let (a, b) = (start + lead, end - trail);
    if a < b && text[a..b].chars().any(|c| c.is_alphanumeric()) {
        out.push(Sentence { start: a, end: b, para_end });
    } else if para_end {
        if let Some(last) = out.last_mut() {
            last.para_end = true;
        }
    }
}

/// Group sentences into synthesis chunks. The first chunk is kept short for a fast start
/// (PRD A-3); later chunks grow up to `max_chars`, never crossing more than one paragraph
/// boundary so engine switches can happen at paragraph edges.
pub fn chunks(text: &str, sents: &[Sentence], first_max: usize, max_chars: usize) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < sents.len() {
        let limit = if out.is_empty() { first_max } else { max_chars };
        let start = sents[i].start;
        let mut j = i;
        let mut end = sents[i].end;
        while j + 1 < sents.len() && sents[j + 1].end - start <= limit && !sents[j].para_end {
            j += 1;
            end = sents[j].end;
        }
        let _ = text;
        out.push(Chunk { start, end, first_sentence: i, sentence_count: j - i + 1 });
        i = j + 1;
    }
    out
}

/// Split an over-long piece of text at clause or word boundaries, each piece ≤ max bytes.
pub fn split_long(text: &str, max: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    while text.len() - start > max {
        let window_end = floor_char(text, start + max);
        let window = &text[start..window_end];
        let cut = window
            .rfind([',', ';', ':', '—', ')'])
            .filter(|&p| p > max / 3)
            .map(|p| p + 1)
            .or_else(|| window.rfind(' ').filter(|&p| p > 0))
            .unwrap_or(window.len());
        let cut = floor_char(text, start + cut);
        out.push((start, cut));
        start = cut;
        while start < text.len() && text.as_bytes()[start] == b' ' {
            start += 1;
        }
    }
    if start < text.len() {
        out.push((start, text.len()));
    }
    out
}

fn floor_char(s: &str, mut i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(t: &str) -> Vec<&str> {
        sentences(t).iter().map(|s| &t[s.start..s.end]).collect()
    }

    #[test]
    fn basic() {
        assert_eq!(texts("Hello there. How are you? Fine!"), vec!["Hello there.", "How are you?", "Fine!"]);
    }

    #[test]
    fn abbreviations_and_decimals() {
        assert_eq!(
            texts("Dr. Smith paid $3.50 for it, e.g. coffee. Then left."),
            vec!["Dr. Smith paid $3.50 for it, e.g. coffee.", "Then left."]
        );
    }

    #[test]
    fn etc_ends_a_sentence_before_a_capital() {
        assert_eq!(texts("Bring pens, paper, etc. Then we start. Fetch etc. and more."), vec!["Bring pens, paper, etc.", "Then we start.", "Fetch etc. and more."]);
    }

    #[test]
    fn quotes_and_paragraphs() {
        let t = "He said \"stop.\" She left.\n\nNew para";
        let s = sentences(t);
        assert_eq!(texts(t), vec!["He said \"stop.\"", "She left.", "New para"]);
        assert!(s[1].para_end);
    }

    #[test]
    fn lines_are_boundaries() {
        assert_eq!(texts("error: failed\nwarning: unused"), vec!["error: failed", "warning: unused"]);
    }

    #[test]
    fn chunking_first_small() {
        let t = "One two. Three four. Five six. Seven eight.";
        let s = sentences(t);
        let c = chunks(t, &s, 10, 100);
        assert_eq!(&t[c[0].start..c[0].end], "One two.");
        assert_eq!(&t[c[1].start..c[1].end], "Three four. Five six. Seven eight.");
    }

    #[test]
    fn split_long_text() {
        let t = "alpha beta, gamma delta epsilon zeta eta theta";
        for (a, b) in split_long(t, 20) {
            assert!(b - a <= 20);
        }
    }
}
