//! Document loading (PRD §6.4, §6.5): TXT, Markdown, EPUB, MOBI/AZW3, PDF and web pages.
//! Headless extraction for the CLI and daemon; the reader window (TASKS M2) renders visually.

use crate::text::Profile;
use anyhow::{bail, Context, Result};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

pub struct Doc {
    pub title: String,
    pub text: String,
    pub profile: Profile,
    /// Content hash used for resume positions (PRD D-8).
    pub key: String,
}

fn key_of(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(&bytes[..bytes.len().min(1 << 20)]);
    h.update(bytes.len().to_le_bytes());
    hex::encode(&h.finalize()[..16])
}

pub async fn load(target: &str, code_blocks: &str) -> Result<Doc> {
    if target.starts_with("http://") || target.starts_with("https://") {
        return load_url(target).await;
    }
    let path = Path::new(target);
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {target}"))?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("document").to_string();
    let key = key_of(&bytes);
    let (title, text, profile) = match ext.as_str() {
        "md" | "markdown" => (stem, markdown_to_text(&decode_text(&bytes), code_blocks), Profile::Plain),
        "epub" => {
            let (t, body) = epub_text(&bytes)?;
            (t.unwrap_or(stem), body, Profile::Document)
        }
        "mobi" | "azw" | "azw3" | "prc" => {
            let (t, body) = mobi_text(path)?;
            (if t.is_empty() { stem } else { t }, body, Profile::Document)
        }
        "pdf" => (stem, pdf_text(path).await?, Profile::Document),
        "html" | "htm" | "xhtml" => (stem, html_to_text(&decode_text(&bytes)), Profile::Plain),
        _ => (stem, decode_text(&bytes), Profile::Plain),
    };
    if !text.chars().any(|c| c.is_alphanumeric()) {
        bail!("no readable text found in {target} (scanned PDF? OCR is not implemented yet)");
    }
    Ok(Doc { title, text, profile, key })
}

/// UTF-8 (with BOM), UTF-16 (with BOM), otherwise Latin-1 (PRD D-5).
pub fn decode_text(b: &[u8]) -> String {
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&b[3..]).into_owned();
    }
    if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        let le = b[0] == 0xFF;
        let units: Vec<u16> = b[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// Markdown → speakable text: headings and list items become their own lines, code blocks
/// are announced/skipped/read per config (PRD D-4).
pub fn markdown_to_text(md: &str, code_blocks: &str) -> String {
    use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
    let mut out = String::new();
    let mut in_code = false;
    let mut code = String::new();
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    for ev in Parser::new_ext(md, opts) {
        match ev {
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code = true;
                code.clear();
                let _ = matches!(kind, CodeBlockKind::Fenced(_));
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code = false;
                let lines = code.lines().count();
                match code_blocks {
                    "skip" => {}
                    "read" => {
                        out.push_str(&code);
                        out.push_str("\n\n");
                    }
                    _ => out.push_str(&format!("Code block, {lines} line{}.\n\n", if lines == 1 { "" } else { "s" })),
                }
            }
            Event::Text(t) | Event::Code(t) => {
                if in_code {
                    code.push_str(&t);
                } else {
                    out.push_str(&t);
                }
            }
            Event::SoftBreak => out.push(' '),
            Event::HardBreak => out.push('\n'),
            Event::End(TagEnd::Heading(_)) => out.push_str(".\n\n"),
            Event::End(TagEnd::Paragraph) | Event::End(TagEnd::BlockQuote(_)) | Event::End(TagEnd::Table) => out.push_str("\n\n"),
            Event::End(TagEnd::Item) | Event::End(TagEnd::TableRow) | Event::End(TagEnd::TableHead) => out.push('\n'),
            Event::End(TagEnd::TableCell) => out.push_str(", "),
            _ => {}
        }
    }
    out.replace(".\n\n.", ".").trim().to_string()
}

static SCRIPT_STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<(script|style|head|nav|aside|figure)[^>]*>.*?</(script|style|head|nav|aside|figure)>").unwrap());
static PAGEBREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<[^>]*epub:type="pagebreak"[^>]*>.*?</[^>]+>|<[^>]*aria-hidden="true"[^>]*>.*?</[^>]+>"#).unwrap());
static BLOCK_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</(p|div|h[1-6]|li|tr|blockquote|section|article|dd|dt|pre)>|<br\s*/?>").unwrap());
static HEADING_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</h[1-6]>").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").unwrap());
static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);").unwrap());

pub fn html_to_text(html: &str) -> String {
    let s = SCRIPT_STYLE.replace_all(html, "");
    let s = PAGEBREAK.replace_all(&s, "");
    let s = HEADING_END.replace_all(&s, ".\n\n");
    let s = BLOCK_END.replace_all(&s, "\n\n");
    let s = TAG.replace_all(&s, "");
    let s = ENTITY.replace_all(&s, |c: &regex::Captures| {
        let e = &c[1];
        if let Some(h) = e.strip_prefix("#x") {
            u32::from_str_radix(h, 16).ok().and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default()
        } else if let Some(d) = e.strip_prefix('#') {
            d.parse().ok().and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default()
        } else {
            match e {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" => "'",
                "nbsp" => " ",
                "mdash" => "—",
                "ndash" => "–",
                "hellip" => "…",
                "rsquo" => "’",
                "lsquo" => "‘",
                "rdquo" => "”",
                "ldquo" => "“",
                _ => " ",
            }
            .to_string()
        }
    });
    // Collapse whitespace inside paragraphs.
    s.split("\n\n")
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty() && p != ".")
        .collect::<Vec<_>>()
        .join("\n\n")
}

static ROOTFILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"full-path="([^"]+)""#).unwrap());
static ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<(?:\w+:)?item\b[^>]*>"#).unwrap());
static ATTR_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bid="([^"]+)""#).unwrap());
static ATTR_HREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bhref="([^"]+)""#).unwrap());
static ITEMREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<(?:\w+:)?itemref\b[^>]*\bidref="([^"]+)""#).unwrap());
static DC_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<dc:title[^>]*>(.*?)</dc:title>").unwrap());

fn zip_read(z: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Result<String> {
    let mut f = z.by_name(name).with_context(|| format!("missing {name} in EPUB"))?;
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(s)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// EPUB 2/3 in spine order (PRD D-2). DRM-protected books are detected and refused.
pub fn epub_text(bytes: &[u8]) -> Result<(Option<String>, String)> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    if z.by_name("META-INF/encryption.xml").is_ok() {
        let enc = zip_read(&mut z, "META-INF/encryption.xml").unwrap_or_default();
        if !enc.contains("http://www.idpf.org/2008/embedding") || enc.matches("EncryptedData").count() > 5 {
            bail!("This book is DRM-protected and can't be read.");
        }
    }
    let container = zip_read(&mut z, "META-INF/container.xml")?;
    let opf_path = ROOTFILE.captures(&container).map(|c| c[1].to_string()).context("no rootfile in EPUB")?;
    let opf = zip_read(&mut z, &opf_path)?;
    let base = opf_path.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
    let title = DC_TITLE.captures(&opf).map(|c| html_to_text(&c[1]));
    let mut manifest = std::collections::HashMap::new();
    for m in ITEM.find_iter(&opf) {
        let tag = m.as_str();
        if let (Some(id), Some(href)) = (ATTR_ID.captures(tag), ATTR_HREF.captures(tag)) {
            manifest.insert(id[1].to_string(), href[1].to_string());
        }
    }
    let mut out = Vec::new();
    for r in ITEMREF.captures_iter(&opf) {
        if let Some(href) = manifest.get(&r[1]) {
            let name = format!("{base}{}", percent_decode(href.split('#').next().unwrap_or(href)));
            if let Ok(html) = zip_read(&mut z, &name) {
                let t = html_to_text(&html);
                if !t.trim().is_empty() {
                    out.push(t);
                }
            }
        }
    }
    Ok((title, out.join("\n\n")))
}

/// MOBI / AZW3 (DRM-free only, PRD D-3).
pub fn mobi_text(path: &Path) -> Result<(String, String)> {
    let m = mobi::Mobi::from_path(path).map_err(|e| anyhow::anyhow!("cannot parse MOBI: {e:?}"))?;
    let html = m.content_as_string_lossy();
    let text = html_to_text(&html);
    let printable = text.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).count();
    if text.len() > 200 && printable * 10 < text.chars().count() * 6 {
        bail!("This book is DRM-protected and can't be read.");
    }
    Ok((m.title(), text))
}

/// PDF via poppler's `pdftotext`, with repeated header/footer and page-number removal (PRD D-1).
pub async fn pdf_text(path: &Path) -> Result<String> {
    let out = tokio::process::Command::new("pdftotext")
        .args(["-enc", "UTF-8"])
        .arg(path)
        .arg("-")
        .output()
        .await
        .context("pdftotext not found (install poppler-utils)")?;
    if !out.status.success() {
        bail!("pdftotext failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    let paged = String::from_utf8_lossy(&out.stdout);
    Ok(strip_headers_footers(&paged).unwrap_or_else(|| paged.replace('\u{c}', "\n")))
}

static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());

pub fn strip_headers_footers(paged: &str) -> Option<String> {
    let pages: Vec<&str> = paged.split('\u{c}').filter(|p| !p.trim().is_empty()).collect();
    if pages.len() < 3 {
        return None;
    }
    let edge_lines = |p: &str| -> Vec<String> {
        let lines: Vec<&str> = p.lines().filter(|l| !l.trim().is_empty()).collect();
        let mut v: Vec<String> = lines.iter().take(2).chain(lines.iter().rev().take(2)).map(|l| DIGITS.replace_all(l.trim(), "#").into_owned()).collect();
        v.dedup();
        v
    };
    let mut counts = std::collections::HashMap::new();
    for p in &pages {
        for l in edge_lines(p) {
            *counts.entry(l).or_insert(0usize) += 1;
        }
    }
    let threshold = (pages.len() * 3 / 10).max(2);
    let repeated: std::collections::HashSet<String> = counts.into_iter().filter(|(_, c)| *c >= threshold).map(|(l, _)| l).collect();
    let mut out = Vec::new();
    for p in pages {
        let lines: Vec<&str> = p.lines().collect();
        let kept: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|l| {
                let t = l.trim();
                let norm = DIGITS.replace_all(t, "#");
                !(repeated.contains(norm.as_ref()) || (t.len() <= 6 && t.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || "ivxlcIVXLC-–".contains(c)) && !t.is_empty()))
            })
            .collect();
        out.push(kept.join("\n"));
    }
    Some(out.join("\n"))
}

/// Web page by URL (PRD W-6): fetch without cookies, extract the article with Readability.
pub async fn load_url(url: &str) -> Result<Doc> {
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0")
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let resp = client.get(url).send().await?.error_for_status()?;
    let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let bytes = resp.bytes().await?;
    let key = key_of(&bytes);
    if ctype.contains("pdf") || url.to_lowercase().ends_with(".pdf") {
        let tmp = std::env::temp_dir().join(format!("speak-all-{key}.pdf"));
        std::fs::write(&tmp, &bytes)?;
        let text = pdf_text(&tmp).await;
        let _ = std::fs::remove_file(&tmp);
        return Ok(Doc { title: url.to_string(), text: text?, profile: Profile::Document, key });
    }
    let html = decode_text(&bytes);
    let mut r = dom_smoothie::Readability::new(html.as_str(), Some(url), None).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let article = r.parse().map_err(|_| anyhow::anyhow!("could not find article text; this page may need JavaScript. Open it in your browser and use the extension"))?;
    let text = html_to_text(&article.content);
    let text = if text.trim().is_empty() { article.text_content.to_string() } else { text };
    if text.split_whitespace().count() < 30 {
        bail!("could not find article text; this page may need JavaScript. Open it in your browser and use the extension");
    }
    Ok(Doc { title: article.title, text, profile: Profile::Plain, key })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown() {
        let t = markdown_to_text("# Title\n\nSome *text* here.\n\n```rust\nfn x() {}\nfn y() {}\n```\n\n- one\n- two\n", "announce");
        assert_eq!(t, "Title.\n\nSome text here.\n\nCode block, 2 lines.\n\none\ntwo");
    }

    #[test]
    fn html() {
        let t = html_to_text("<html><head><title>x</title></head><body><h1>Hi</h1><p>A &amp; B<br>C</p><script>x()</script></body></html>");
        assert_eq!(t, "Hi.\n\nA & B\n\nC");
    }

    #[test]
    fn headers_footers() {
        let bodies = ["Alpha begins the story.", "Bravo continues it.", "Charlie text of page three.", "Delta adds detail.", "Echo concludes."];
        let page = |n: usize| format!("My Paper Title\n{}\nSomething unique {}.\n{n}\n", bodies[n - 1], "x".repeat(n));
        let doc: String = (1..=5).map(page).collect::<Vec<_>>().join("\u{c}");
        let out = strip_headers_footers(&doc).unwrap();
        assert!(!out.contains("My Paper Title"));
        assert!(out.contains("Charlie text of page three."));
        assert!(!out.lines().any(|l| l.trim() == "3"));
    }

    #[test]
    fn utf16() {
        assert_eq!(decode_text(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
    }
}
