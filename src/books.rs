//! Books: where the story starts (front matter skipped), and pages.
//!
//! Page starts travel through text cleaning as invisible marker characters from the
//! supplementary private-use plane (cleaning leaves them alone), and are taken out of the
//! text after it, so a page maps to an exact place in the text that is read.

use regex::Regex;
use std::sync::LazyLock;

const MARK_BASE: u32 = 0xF0000;
const MARK_LAST: u32 = 0xFFFFD;

/// Words to a page when a book has no page numbers of its own.
pub const WORDS_PER_PAGE: usize = 250;

/// The marker for the page with this index (an index into the document's page labels).
pub fn page_mark(i: usize) -> char {
    char::from_u32(MARK_BASE + (i as u32).min(MARK_LAST - MARK_BASE)).unwrap()
}

fn mark_index(c: char) -> Option<usize> {
    let u = c as u32;
    (MARK_BASE..=MARK_LAST).contains(&u).then(|| (u - MARK_BASE) as usize)
}

pub fn is_mark(c: char) -> bool {
    mark_index(c).is_some()
}

/// Spaces collapsed and trimmed, with each mark's offset moved to match.
fn tidy(para: &str, marks: &mut [(usize, usize)]) -> String {
    let mut out = String::with_capacity(para.len());
    let mut map = Vec::with_capacity(para.len() + 1);
    let mut prev_space = true;
    for (i, c) in para.char_indices() {
        while map.len() <= i {
            map.push(out.len());
        }
        let space = c == ' ' || c == '\t';
        if space && prev_space {
            continue;
        }
        prev_space = space;
        out.push(if space { ' ' } else { c });
    }
    while map.len() <= para.len() {
        map.push(out.len());
    }
    if out.ends_with(' ') {
        out.pop();
    }
    for m in marks.iter_mut() {
        m.1 = map[m.1].min(out.len());
    }
    out
}

/// The text without page markers, and for each marker (page index, byte offset in that
/// text). A page that begins where a paragraph ends begins at the next paragraph.
pub fn take_page_marks(text: &str) -> (String, Vec<(usize, usize)>) {
    if !text.chars().any(is_mark) {
        return (text.to_string(), Vec::new());
    }
    let mut out = String::with_capacity(text.len());
    let mut marks = Vec::new();
    let mut pending: Vec<usize> = Vec::new();
    for p in text.split("\n\n") {
        let mut para = String::with_capacity(p.len());
        let mut local = Vec::new();
        for c in p.chars() {
            match mark_index(c) {
                Some(i) => local.push((i, para.len())),
                None => para.push(c),
            }
        }
        let para = tidy(&para, &mut local);
        if para.is_empty() {
            pending.extend(local.into_iter().map(|(i, _)| i));
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        let base = out.len();
        marks.extend(pending.drain(..).map(|i| (i, base)));
        for (i, o) in local {
            if o >= para.len() { pending.push(i) } else { marks.push((i, base + o)) }
        }
        out.push_str(&para);
    }
    marks.extend(pending.into_iter().map(|i| (i, out.len())));
    (out, marks)
}

/// Pages of a text: (label, byte offset where the page starts), in reading order. With page
/// labels from the book (printed pages, PDF pages) the markers place them exactly; without,
/// pages of about `WORDS_PER_PAGE` words are numbered from 1.
pub fn paginate(text: &str, marks: &[(usize, usize)], labels: &[String]) -> (Vec<(String, usize)>, bool) {
    let exact: Vec<(String, usize)> = marks.iter().filter_map(|&(i, o)| labels.get(i).map(|l| (l.clone(), o))).collect();
    if !exact.is_empty() {
        let mut exact = exact;
        exact.sort_by_key(|p| p.1);
        return (exact, true);
    }
    let mut pages = vec![("1".to_string(), 0)];
    let mut words = 0;
    let mut in_word = false;
    for (i, c) in text.char_indices() {
        let w = !c.is_whitespace();
        if w && !in_word {
            if words > 0 && words % WORDS_PER_PAGE == 0 {
                pages.push(((pages.len() + 1).to_string(), i));
            }
            words += 1;
        }
        in_word = w;
    }
    (pages, false)
}

/// "1–415": the numbered pages (front matter often uses roman numerals, and books put some
/// of it at the end).
pub fn page_range(pages: &[(String, usize)]) -> Option<String> {
    let nums = pages.iter().filter_map(|p| p.0.parse::<u64>().ok());
    let (lo, hi) = nums.fold((u64::MAX, 0), |(a, b), n| (a.min(n), b.max(n)));
    (hi > 0).then(|| format!("{lo}–{hi}"))
}

/// Where page `want` starts. A number between two printed page numbers (a book that skips
/// some) starts at the page before it.
pub fn page_offset(pages: &[(String, usize)], want: &str) -> Result<usize, String> {
    if let Some(p) = pages.iter().find(|p| p.0.eq_ignore_ascii_case(want.trim())) {
        return Ok(p.1);
    }
    // "p. 12", "p12", "page 12"
    let w = want.trim();
    let w = w.strip_prefix("page").or_else(|| w.strip_prefix("Page")).unwrap_or(w);
    let w = w.trim().trim_start_matches(['p', 'P']).trim_start_matches('.').trim();
    if let Some(p) = pages.iter().find(|p| p.0.eq_ignore_ascii_case(w)) {
        return Ok(p.1);
    }
    let numbered: Vec<(u64, usize)> = pages.iter().filter_map(|p| p.0.parse::<u64>().ok().map(|n| (n, p.1))).collect();
    let range = page_range(pages).map(|r| format!("pages {r}")).unwrap_or_else(|| format!("{} pages", pages.len()));
    let Ok(n) = w.parse::<u64>() else {
        return Err(format!("no page '{want}' in this document ({range})"));
    };
    match numbered.iter().filter(|p| p.0 <= n).max_by_key(|p| p.0) {
        Some(p) if numbered.iter().any(|q| q.0 >= n) => Ok(p.1),
        _ => Err(format!("no page {n} in this document ({range})")),
    }
}

/// The label of the page this offset is on.
pub fn page_at(pages: &[(String, usize)], offset: usize) -> Option<&str> {
    pages.iter().rev().find(|p| p.1 <= offset).or(pages.first()).map(|p| p.0.as_str())
}

// ── Front matter ──────────────────────────────────────────────────────────────────

/// One part of a book in reading order: an EPUB spine file, a MOBI section, a PDF page.
pub struct Section {
    /// File name and id (EPUB), to recognise "cover.xhtml", "copyright", "toc".
    pub name: String,
    /// Plain text (page markers allowed).
    pub text: String,
    /// EPUB `linear="no"`: outside the reading order.
    pub aside: bool,
}

static FRONT_NAME: LazyLock<Regex> = LazyLock::new(|| {
    // "fm1", "bm01" (front and back matter), "back"/"blurb" (cover copy), and the usual names.
    Regex::new(r"(?i)cover|title|copyright|\btoc\b|_toc|toc[_.\-]|contents|dedicat|epigraph|acknowledg|praise|also-?by|front-?matter|colophon|imprint|about-?the-?(author|publisher|book)|foreword|preface|halftitle|frontispiece|series|blurb|(^|[\s/_.\-])(fm|bm)\d|(^|[\s/_.\-])back([\s_.\-]|$)").unwrap()
});
static FRONT_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(table of contents|contents|copyright|dedication|acknowledge?ments|also by|by the same author|(more )?praise for|about the (author|publisher)|foreword|preface|epigraph|title page|cover|list of (abbreviations|illustrations|figures|maps|tables)|abbreviations|(a )?note (from|to) the (publisher|reader)|publisher.?s note|other books by|books by)\b").unwrap()
});
/// Front matter in Indian languages: contents, preface, foreword, dedication, thanks,
/// publisher's note (Tamil, Hindi, Bengali, Telugu, Kannada, Malayalam).
static FRONT_TEXT_INDIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\W*(பொருளடக்கம்|உள்ளடக்கம்|முன்னுரை|அணிந்துரை|சமர்ப்பணம்|நன்றியுரை|நன்றி|பதிப்புரை|பதிப்பாளர் குறிப்பு|विषय सूची|अनुक्रम|प्रस्तावना|भूमिका|समर्पण|आभार|সূচিপত্র|ভূমিকা|উৎসর্গ|విషయ సూచిక|ముందుమాట|ಪರಿವಿಡಿ|ಮುನ್ನುಡಿ|ഉള്ളടക്കം|ആമുഖം)").unwrap()
});
/// "அத்தியாயம் 1", "முதல் அத்தியாயம்", "अध्याय 1", "পরিচ্ছেদ ১"…: anywhere in a short line
/// ("புது வெள்ளம் - அத்தியாயம் 1"). Digits in Latin or the script's own numerals.
static CHAPTER_ONE_INDIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(அத்தியாயம்|அதிகாரம்|पाठ|अध्याय|অধ্যায়|পরিচ্ছেদ|అధ్యాయం|ಅಧ್ಯಾಯ|അധ്യായം|ਅਧਿਆਇ|અધ્યાય)\s*[-–:.]?\s*(1|௧|१|১|౧|೧|൧|੧|૧|ஒன்று|एक)(\D|$)|(முதல்|पहला|প্রথম|మొదటి|ಮೊದಲ|ഒന്നാം)\s+(அத்தியாயம்|अध्याय|অধ্যায়|అధ్యాయం|ಅಧ್ಯಾಯ|അധ്യായം)").unwrap()
});
static RIGHTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)all rights reserved|\bisbn\b|first published|©|copyright \d{4}").unwrap());
static CHAPTER_ONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*((chapter|ch\.)\s+(1|one|i)\b|prologue\b|part\s+(1|one|i)\b|book\s+(1|one|i)\b|1\.?\s*$|i\.?\s*$|one\.?\s*$)").unwrap()
});

fn paragraphs(text: &str) -> Vec<&str> {
    text.split("\n\n").map(|p| p.trim_matches(|c: char| c.is_whitespace() || is_mark(c))).filter(|p| !p.is_empty()).collect()
}

fn words(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

/// The section starts the story: "Chapter 1", "Chapter One", "Prologue", "Part One", "1".
fn starts_story(s: &Section) -> bool {
    // Lines, not paragraphs: PDF pages have only line breaks.
    let lines = s.text.lines().map(|l| l.trim_matches(|c: char| c.is_whitespace() || is_mark(c))).filter(|l| !l.is_empty());
    lines.take(2).any(|l| (CHAPTER_ONE.is_match(l) || CHAPTER_ONE_INDIC.is_match(l)) && l.chars().count() < 80) && words(&s.text) >= 60 && !is_contents(s)
}

static ENDS_IN_PAGE_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(\s|\.)(\d{1,4}|[ivxlc]{1,7})\s*$").unwrap());

/// A table of contents: "Contents" at the top, or mostly lines ending in page numbers.
fn is_contents(s: &Section) -> bool {
    let lines: Vec<&str> = s.text.lines().map(|l| l.trim_matches(|c: char| c.is_whitespace() || is_mark(c))).filter(|l| !l.is_empty()).collect();
    let numbered = lines.iter().filter(|l| ENDS_IN_PAGE_NUMBER.is_match(l) && l.len() < 90).count();
    lines.first().is_some_and(|l| FRONT_TEXT.is_match(l) || FRONT_TEXT_INDIC.is_match(l)) || (lines.len() >= 5 && numbered * 2 >= lines.len())
}

/// The first page that opens a chapter one (PDF pages: a foreword runs over pages that each
/// look like ordinary text). 0 when there is none in the first `max_share` of the pages.
pub fn story_start_by_heading(pages: &[Section], max_share: f64) -> usize {
    let limit = (pages.len() as f64 * max_share) as usize;
    pages.iter().take(limit).position(starts_story).unwrap_or(0)
}

fn is_front(s: &Section) -> bool {
    let paras = paragraphs(&s.text);
    let w = words(&s.text);
    let short_lines = paras.iter().filter(|p| p.chars().count() < 70).count();
    s.aside
        || FRONT_NAME.is_match(&s.name)
        || paras.first().is_some_and(|p| FRONT_TEXT.is_match(p) || FRONT_TEXT_INDIC.is_match(p))
        || (w < 400 && RIGHTS.is_match(&s.text))
        // A table of contents: a list of short lines.
        || (paras.len() >= 5 && short_lines * 10 >= paras.len() * 8 && w < 1500)
        // Title page, dedication, epigraph, half title.
        || w < 60
}

/// The first section of the story. `hint` is where the book itself says the text starts
/// (EPUB landmarks or guide, MOBI guide). Nothing is skipped when that would drop more than
/// `max_share` of the text: the book is probably not shaped the way the rules expect.
pub fn story_start(sections: &[Section], hint: Option<usize>, max_share: f64) -> usize {
    let mut i = 0;
    while i < sections.len() && !starts_story(&sections[i]) && is_front(&sections[i]) {
        i += 1;
    }
    if i == sections.len() {
        i = 0;
    }
    let hinted = hint.filter(|&h| h < sections.len() && h * 2 <= sections.len()).unwrap_or(0);
    let start = i.max(hinted);
    let total: usize = sections.iter().map(|s| s.text.len()).sum();
    let skipped: usize = sections[..start].iter().map(|s| s.text.len()).sum();
    if total == 0 || skipped as f64 > total as f64 * max_share { 0 } else { start }
}

/// The book's text from `start` on, with the page markers of the skipped sections moved to
/// where it starts (so "page 3" of the front matter opens at chapter 1).
pub fn join_from(sections: &[Section], start: usize) -> String {
    let moved: String = sections[..start].iter().flat_map(|s| s.text.chars().filter(|&c| is_mark(c))).collect();
    let body: Vec<&str> = sections[start..].iter().map(|s| s.text.as_str()).filter(|t| t.chars().any(|c| !c.is_whitespace())).collect();
    let body = body.join("\n\n");
    if moved.is_empty() { body } else { format!("{moved} {body}") }
}

/// Authors as they are spoken: "Robbins, Harold" → "Harold Robbins"; "A; B" → two authors.
fn spoken_authors(authors: &[String]) -> Vec<String> {
    authors
        .iter()
        .flat_map(|a| a.split([';', '&']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect::<Vec<_>>())
        .map(|a| match a.split_once(',') {
            // "Last, First" (a sort name), not "Smith, Jr." or "Pinker, 1954-".
            Some((last, first)) if !first.contains(',') && first.trim().chars().next().is_some_and(char::is_alphabetic) && !["jr", "sr", "ii", "iii", "phd", "md"].contains(&first.trim().trim_end_matches('.').to_lowercase().as_str()) => {
                format!("{} {}", first.trim(), last.trim())
            }
            _ => a,
        })
        .collect()
}

/// What is read before the book: "Title. By Author."
pub fn announcement(title: &str, authors: &[String]) -> String {
    let authors = &spoken_authors(authors)[..];
    let title = title.trim().trim_end_matches('.');
    // "By" only before names in Latin script: "பொன்னியின் செல்வன். கல்கி." reads naturally,
    // an English word in the middle of Tamil does not.
    let latin = authors.iter().any(|a| a.chars().any(|c| c.is_ascii_alphabetic()));
    let names = match authors {
        [] => String::new(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{}{}{last}", rest.join(", "), if latin { " and " } else { ", " }),
    };
    let by = match (names.is_empty(), latin) {
        (true, _) => String::new(),
        (false, true) => format!("\n\nBy {names}."),
        (false, false) => format!("\n\n{names}."),
    };
    if title.is_empty() && by.is_empty() { String::new() } else { format!("{title}.{by}\n\n") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sec(name: &str, text: &str) -> Section {
        Section { name: name.into(), text: text.into(), aside: false }
    }

    fn body(n: usize) -> String {
        "The rain fell on the long road home and nobody spoke. ".repeat(n)
    }

    #[test]
    fn marks_survive_and_map_to_paragraph_starts() {
        let t = format!("One two.{}\n\n{} Three four {} five.\n\n{}\n\nSix.", page_mark(0), page_mark(1), page_mark(2), page_mark(3));
        let (clean, marks) = take_page_marks(&t);
        assert_eq!(clean, "One two.\n\nThree four five.\n\nSix.");
        let at = |i| marks.iter().find(|m| m.0 == i).unwrap().1;
        assert_eq!(&clean[at(0)..], "Three four five.\n\nSix.");
        assert_eq!(at(1), at(0));
        assert_eq!(&clean[at(2)..at(2) + 4], "five");
        assert_eq!(&clean[at(3)..], "Six.");
    }

    #[test]
    fn printed_pages_and_estimates() {
        let pages = vec![("xi".to_string(), 0), ("1".to_string(), 10), ("2".to_string(), 50), ("5".to_string(), 90)];
        assert_eq!(page_offset(&pages, "xi"), Ok(0));
        assert_eq!(page_offset(&pages, "2"), Ok(50));
        assert_eq!(page_offset(&pages, "p. 4"), Ok(50));
        assert!(page_offset(&pages, "9").unwrap_err().contains("pages 1–5"));
        assert_eq!(page_at(&pages, 60), Some("2"));
        let text = "word ".repeat(WORDS_PER_PAGE * 2 + 3);
        let (est, exact) = paginate(&text, &[], &[]);
        assert!(!exact);
        assert_eq!(est.len(), 3);
        assert_eq!(est[1].1, WORDS_PER_PAGE * 5);
    }

    #[test]
    fn front_matter_is_skipped_to_chapter_one() {
        let toc = "Contents\n\nChapter 1\n\nChapter 2\n\nChapter 3\n\nChapter 4\n\nChapter 5";
        let s = vec![
            sec("cover.xhtml", "The Long Road"),
            sec("p1.xhtml", &format!("{}Copyright © 2020 Jane Doe. All rights reserved. ISBN 978-0-00-000000-0.", page_mark(0))),
            sec("p2.xhtml", toc),
            sec("p3.xhtml", "For my mother."),
            sec("c1.xhtml", &format!("{}Chapter One\n\n{}", page_mark(1), body(20))),
            sec("c2.xhtml", &format!("Chapter Two\n\n{}", body(200))),
        ];
        assert_eq!(story_start(&s, None, 0.3), 4);
        let t = join_from(&s, 4);
        assert!(t.starts_with(&format!("{} {}Chapter One", page_mark(0), page_mark(1))));
        // The book's own landmark wins when it points further in (within the first half).
        let mut s = s;
        s.extend((3..9).map(|n| sec("c.xhtml", &format!("Chapter {n}\n\n{}", body(200)))));
        assert_eq!(story_start(&s, Some(5), 0.3), 5);
        assert_eq!(story_start(&s, Some(11), 0.3), 4);
    }

    #[test]
    fn pdf_pages_start_at_the_chapter_one_heading() {
        let mut pages: Vec<Section> = (0..20).map(|i| sec("", &format!("viii running header\n{}", body(30 + i)))).collect();
        pages[2] = sec("", "Contents\nForeword ix\nChapter 1 Why Bother? 1\nChapter 2 What It Is 9\nChapter 3 What It Isn't 17\nChapter 4 Attitude 25");
        pages[5] = sec("", &format!("CHAPTER 1\nMeditation: Why Bother?\n{}", body(30)));
        assert_eq!(story_start_by_heading(&pages, 0.3), 5);
    }

    #[test]
    fn tamil_books_start_at_the_first_chapter() {
        let tamil = "ஆதி அந்தமில்லாத கால வெள்ளத்தில் கற்பனை ஓடத்தில் ஏறி நம்முடன் சிறிது நேரம் பிரயாணம் செய்யுமாறு நேயர்களை அழைக்கிறோம். ".repeat(8);
        let mut pages: Vec<Section> = (0..30).map(|_| sec("", &format!("பொன்னியின் செல்வன்\n{tamil}"))).collect();
        pages[1] = sec("", "பொருளடக்கம்\n1. புது வெள்ளம் - அத்தியாயம் 1\n2. புது வெள்ளம் - அத்தியாயம் 2\n3. புது வெள்ளம் - அத்தியாயம் 3\n4. அத்தியாயம் 4\n5. அத்தியாயம் 5");
        pages[4] = sec("", &format!("புது வெள்ளம் - அத்தியாயம் 1\nஆடித்திருநாள்\n{tamil}"));
        assert_eq!(story_start_by_heading(&pages, 0.3), 4);
        let epub = vec![sec("a.xhtml", "முன்னுரை\n\nஇந்த நூல் எழுதப்பட்ட கதை."), sec("b.xhtml", &format!("முதல் அத்தியாயம்\n\n{tamil}"))];
        assert_eq!(story_start(&epub, None, 0.5), 1);
        assert_eq!(announcement("பொன்னியின் செல்வன்", &["கல்கி".into()]), "பொன்னியின் செல்வன்.\n\nகல்கி.\n\n");
    }

    #[test]
    fn ordinary_documents_are_left_alone() {
        let s = vec![sec("a", &body(40)), sec("b", &body(40))];
        assert_eq!(story_start(&s, None, 0.3), 0);
        assert_eq!(story_start_by_heading(&s, 0.3), 0);
        // Everything looks like front matter: probably not a book; skip nothing.
        let s = vec![sec("cover", "x"), sec("toc", "y")];
        assert_eq!(story_start(&s, None, 0.3), 0);
    }

    #[test]
    fn title_and_authors() {
        assert_eq!(announcement("Dune", &["Frank Herbert".into()]), "Dune.\n\nBy Frank Herbert.\n\n");
        assert_eq!(announcement("A.", &["X".into(), "Y".into(), "Z".into()]), "A.\n\nBy X, Y and Z.\n\n");
        assert_eq!(announcement("Notes", &[]), "Notes.\n\n");
        assert_eq!(announcement("Danny", &["Robbins, Harold".into()]), "Danny.\n\nBy Harold Robbins.\n\n");
        assert_eq!(announcement("G", &["Stephen Hawking; Leonard Mlodinow".into()]), "G.\n\nBy Stephen Hawking and Leonard Mlodinow.\n\n");
        assert_eq!(announcement("S", &["Wahba , Eslam".into()]), "S.\n\nBy Eslam Wahba.\n\n");
    }
}
