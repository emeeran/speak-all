//! Document loading (PRD §6.4, §6.5): TXT, Markdown, EPUB, MOBI/AZW3, PDF and web pages.
//! Headless extraction for the CLI and daemon; the reader window (TASKS M2) renders visually.

use crate::books;
use crate::ocr;
use crate::config::TextCfg;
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
    /// Page labels ("xi", "1", "2"…) by page index; the text marks where each page starts
    /// (`books::page_mark`). Empty when the document has no pages of its own.
    pub pages: Vec<String>,
    /// For a web page: the address it was finally served from, after redirects.
    pub final_url: Option<String>,
}

fn key_of(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(&bytes[..bytes.len().min(1 << 20)]);
    h.update(bytes.len().to_le_bytes());
    hex::encode(&h.finalize()[..16])
}

/// A book as read: the announcement ("Title. By Author.") and the text from where the story
/// starts, with page markers.
pub struct Book {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub text: String,
    pub pages: Vec<String>,
}

impl Book {
    fn into_doc(self, fallback_title: String, key: String) -> Doc {
        // Only a title the book itself gives is announced, never a file name.
        let own = self.title.filter(|t| !t.trim().is_empty());
        let announce = own.as_deref().map(|t| books::announcement(t, &self.authors)).unwrap_or_default();
        let title = own.unwrap_or(fallback_title);
        let text = format!("{announce}{}", self.text);
        Doc { title, text, profile: Profile::Document, key, final_url: None, pages: self.pages }
    }
}

/// Front matter is never more than this share of a book.
const FRONT_MATTER_MAX: f64 = 0.3;

pub async fn load(target: &str, opts: &TextCfg) -> Result<Doc> {
    if target.starts_with("http://") || target.starts_with("https://") {
        return load_url(target).await;
    }
    let path = Path::new(target);
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {target}"))?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("document").to_string();
    let key = key_of(&bytes);
    let skip = opts.skip_front_matter;
    let plain = |title: String, text: String, profile: Profile| Doc { title, text, profile, key: key.clone(), final_url: None, pages: Vec::new() };
    let doc = match ext.as_str() {
        "md" | "markdown" => plain(stem, markdown_to_text(&decode_text(&bytes), &opts.code_blocks), Profile::Plain),
        "epub" => epub_book(&bytes, &key, skip).await?.into_doc(stem, key.clone()),
        "mobi" | "azw" | "azw3" | "prc" => mobi_book(path, skip)?.into_doc(stem, key.clone()),
        "pdf" => pdf_book(path, &key, skip).await?.into_doc(stem, key.clone()),
        "docx" => plain(stem, docx_text(&bytes)?, Profile::Document),
        "odt" => plain(stem, odt_text(&bytes)?, Profile::Document),
        "html" | "htm" | "xhtml" => plain(stem, html_to_text(&decode_text(&bytes)), Profile::Plain),
        _ => plain(stem, decode_text(&bytes), Profile::Plain),
    };
    if !doc.text.chars().any(|c| c.is_alphanumeric()) {
        bail!("no readable text found in {target}{}", if crate::ocr::available() { "" } else { " (a scan? install tesseract-ocr to read scans: sudo apt install tesseract-ocr)" });
    }
    Ok(doc)
}

/// UTF-8 (with BOM), UTF-16 (with BOM), otherwise Latin-1 (PRD D-5).
pub fn decode_text(b: &[u8]) -> String {
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&b[3..]).into_owned();
    }
    if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        let le = b[0] == 0xFF;
        let units: Vec<u16> = b[2..].as_chunks::<2>().0.iter().map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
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

/// Elements whose whole content is not for reading. One pattern per element, so that
/// `<header>` is not mistaken for `<head>` and an element only ends at its own closing tag.
static UNREAD: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    ["script", "style", "head", "nav", "aside", "figure"].iter().map(|t| Regex::new(&format!(r"(?is)<{t}\b[^>]*>.*?</{t}\s*>")).unwrap()).collect()
});
/// A printed-page marker (`epub:type="pagebreak"`, `role="doc-pagebreak"`), self-closing or
/// with the page number inside. (Self-closing ones used to swallow the text up to the next
/// closing tag.)
static PAGEBREAK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<[^>]*\b(?:epub:type|role)="[^"]*pagebreak[^"]*"[^>]*?(?:/>|>(.*?)</[^>]+>)"#).unwrap()
});
static HIDDEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<[^>]*aria-hidden="true"[^>]*>.*?</[^>]+>"#).unwrap());
static ATTR_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\b(?:title|aria-label)="([^"]+)""#).unwrap());

/// Page markers in place of the printed-page elements; their labels are added to `labels`.
fn mark_pagebreaks(html: &str, labels: &mut Vec<String>) -> String {
    PAGEBREAK
        .replace_all(html, |c: &regex::Captures| {
            let tag = &c[0];
            let open = tag.split('>').next().unwrap_or(tag);
            let inner = c.get(1).map(|m| TAG.replace_all(m.as_str(), "").trim().to_string()).unwrap_or_default();
            let attr = ATTR_TITLE.captures(open).map(|a| a[1].to_string()).unwrap_or_default();
            let id = ATTR_ID.captures(open).map(|a| a[1].trim_start_matches(|c: char| !c.is_ascii_digit()).to_string()).unwrap_or_default();
            let raw = [attr, inner, id].into_iter().find(|s| !s.trim().is_empty()).unwrap_or_default();
            let label = raw.trim().trim_start_matches("Page").trim_start_matches("page").trim().to_string();
            if label.is_empty() {
                return " ".to_string();
            }
            labels.push(label);
            format!(" {} ", books::page_mark(labels.len() - 1))
        })
        .into_owned()
}
static BLOCK_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</(p|div|h[1-6]|li|tr|blockquote|section|article|dd|dt|pre)>|<br\s*/?>").unwrap());
static HEADING_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</h[1-6]>").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").unwrap());
static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);").unwrap());

pub fn html_to_text(html: &str) -> String {
    let mut s = std::borrow::Cow::Borrowed(html);
    for re in UNREAD.iter() {
        if let std::borrow::Cow::Owned(o) = re.replace_all(&s, "") {
            s = std::borrow::Cow::Owned(o);
        }
    }
    let s = PAGEBREAK.replace_all(&s, " ");
    let s = HIDDEN.replace_all(&s, "");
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
static DC_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<dc:title[^>]*>(.*?)</dc:title>").unwrap());
static DC_CREATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<dc:creator([^>]*)>(.*?)</dc:creator>").unwrap());
/// EPUB 3 role refinement: `<meta refines="#creator2" property="role">ill</meta>`.
static ROLE_META: LazyLock<Regex> = LazyLock::new(|| Regex::new(r##"(?s)<meta\b[^>]*refines="#([^"]+)"[^>]*property="role"[^>]*>(.*?)</meta>"##).unwrap());
static ATTR_ROLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\brole="([^"]+)""#).unwrap());
static ATTR_PROPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bproperties="([^"]+)""#).unwrap());
static ITEMREF_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<(?:\w+:)?itemref\b[^>]*>"#).unwrap());
static ATTR_IDREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bidref="([^"]+)""#).unwrap());
/// EPUB 2 guide entry for where the text starts.
static GUIDE_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<reference\b[^>]*\btype="(?:text|bodymatter|start)"[^>]*>"#).unwrap());
/// EPUB 3 landmark for where the text starts.
static LANDMARK_BODY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<a\b[^>]*epub:type="[^"]*bodymatter[^"]*"[^>]*>"#).unwrap());

/// Authors only: not editors, illustrators or translators.
fn epub_authors(opf: &str) -> Vec<String> {
    let roles: std::collections::HashMap<String, String> = ROLE_META.captures_iter(opf).map(|c| (c[1].to_string(), c[2].trim().to_lowercase())).collect();
    DC_CREATOR
        .captures_iter(opf)
        .filter(|c| {
            let attrs = &c[1];
            let role = ATTR_ROLE.captures(attrs).map(|r| r[1].to_lowercase()).or_else(|| ATTR_ID.captures(attrs).and_then(|i| roles.get(&i[1]).cloned()));
            role.is_none_or(|r| r == "aut")
        })
        .map(|c| html_to_text(&c[2]))
        .filter(|a| !a.trim().is_empty())
        .collect()
}

/// `href` relative to `dir` ("OEBPS/"), without its "#fragment", with "../" resolved.
fn resolve(dir: &str, href: &str) -> String {
    let mut parts: Vec<String> = dir.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect();
    let decoded = percent_decode(href.split('#').next().unwrap_or(href));
    for seg in decoded.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s.to_string()),
        }
    }
    parts.join("/")
}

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
pub async fn epub_book(bytes: &[u8], key: &str, skip_front_matter: bool) -> Result<Book> {
    let (title, mut book, images, language) = epub_parse(bytes)?;
    // Sections that are only pictures of pages (a scanned book): read the pictures.
    if !images.is_empty() && ocr::available() {
        let langs = ocr::languages(title.as_deref().unwrap_or(""), language.as_deref());
        let (slots, files): (Vec<usize>, Vec<(String, Vec<u8>)>) = images.into_iter().unzip();
        let texts = ocr::images(key, title.as_deref().unwrap_or("book"), files, &langs).await?;
        let mut by_section: std::collections::BTreeMap<usize, Vec<String>> = Default::default();
        for (slot, text) in slots.into_iter().zip(texts) {
            by_section.entry(slot).or_default().push(text);
        }
        book.sections = book.sections.into_iter().enumerate().map(|(i, mut s)| {
            if let Some(t) = by_section.remove(&i) {
                s.text = format!("{}\n\n{}", s.text, t.join("\n\n"));
            }
            s
        }).collect();
    }
    let start = if skip_front_matter { books::story_start(&book.sections, book.hint, FRONT_MATTER_MAX) } else { 0 };
    Ok(Book { title, authors: book.authors, text: books::join_from(&book.sections, start), pages: book.labels })
}

struct EpubParts {
    sections: Vec<books::Section>,
    hint: Option<usize>,
    authors: Vec<String>,
    labels: Vec<String>,
}

static IMG_SRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<(?:img\b[^>]*\bsrc|image\b[^>]*\bxlink:href)="([^"]+)""#).unwrap());
static DC_LANGUAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<dc:language[^>]*>(.*?)</dc:language>").unwrap());

/// Title, the book's parts, page images to recognise (section index, (name, bytes)) and its
/// declared language.
#[allow(clippy::type_complexity)]
fn epub_parse(bytes: &[u8]) -> Result<(Option<String>, EpubParts, Vec<(usize, (String, Vec<u8>))>, Option<String>)> {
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
    let authors = epub_authors(&opf);
    let mut manifest = std::collections::HashMap::new();
    let mut nav = None;
    for m in ITEM.find_iter(&opf) {
        let tag = m.as_str();
        if let (Some(id), Some(href)) = (ATTR_ID.captures(tag), ATTR_HREF.captures(tag)) {
            let path = resolve(&base, &href[1]);
            if ATTR_PROPS.captures(tag).is_some_and(|p| p[1].split_whitespace().any(|x| x == "nav")) {
                nav = Some(path.clone());
            }
            manifest.insert(id[1].to_string(), path);
        }
    }
    let language = DC_LANGUAGE.captures(&opf).map(|c| c[1].trim().to_string());
    let mut labels = Vec::new();
    let mut sections = Vec::new();
    let mut paths = Vec::new();
    let mut images = Vec::new();
    for tag in ITEMREF_TAG.find_iter(&opf).map(|m| m.as_str()) {
        let Some(path) = ATTR_IDREF.captures(tag).and_then(|r| manifest.get(&r[1]).cloned()) else { continue };
        if let Ok(html) = zip_read(&mut z, &path) {
            let text = html_to_text(&mark_pagebreaks(&html, &mut labels));
            // A page that is a picture with (almost) no text: a scanned page. Covers stay
            // out: they are only pictures of the title.
            if text.split_whitespace().count() < 20 && !path.to_lowercase().contains("cover") {
                let dir = path.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
                for src in IMG_SRC.captures_iter(&html) {
                    let file = resolve(&dir, &src[1]);
                    let mut data = Vec::new();
                    if let Ok(mut f) = z.by_name(&file) {
                        if f.read_to_end(&mut data).is_ok() && data.len() > 20_000 {
                            images.push((sections.len(), (file.clone(), data)));
                        }
                    }
                }
            }
            let aside = tag.contains(r#"linear="no""#);
            let name = format!("{path} {}", ATTR_IDREF.captures(tag).map(|r| r[1].to_string()).unwrap_or_default());
            sections.push(books::Section { name, text, aside });
            paths.push(path);
        }
    }
    // Where the book says its text starts: EPUB 3 landmarks, else the EPUB 2 guide.
    let landmark = nav
        .and_then(|n| {
            let doc = zip_read(&mut z, &n).ok()?;
            let dir = n.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
            LANDMARK_BODY.find(&doc).and_then(|a| ATTR_HREF.captures(a.as_str())).map(|h| resolve(&dir, &h[1]))
        })
        .or_else(|| GUIDE_TEXT.find(&opf).and_then(|r| ATTR_HREF.captures(r.as_str())).map(|h| resolve(&base, &h[1])));
    let hint = landmark.and_then(|l| paths.iter().position(|p| *p == l));
    Ok((title, EpubParts { sections, hint, authors, labels }, images, language))
}

static DOCX_PARA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</w:p>").unwrap());
static DOCX_BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<w:(br|cr)\b[^>]*/>").unwrap());
static DOCX_TAB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<w:tab\b[^>]*/>").unwrap());
/// Text that is not part of the reading flow: deleted (tracked) text and field codes.
static DOCX_HIDDEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<w:(delText|instrText)\b[^>]*>.*?</w:(delText|instrText)>").unwrap());

/// Word documents (.docx): the main story, one paragraph per `w:p`.
pub fn docx_text(bytes: &[u8]) -> Result<String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("not a Word document (.docx)")?;
    let xml = zip_read(&mut z, "word/document.xml").context("not a Word document (.docx)")?;
    let s = DOCX_HIDDEN.replace_all(&xml, "");
    let s = DOCX_PARA.replace_all(&s, "</p>");
    let s = DOCX_BREAK.replace_all(&s, "<br/>");
    let s = DOCX_TAB.replace_all(&s, " ");
    Ok(html_to_text(&s))
}

static ODT_PARA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</text:(p|h)>").unwrap());
static ODT_BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<text:line-break\b[^>]*/>").unwrap());
static ODT_SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<text:(tab|s)\b[^>]*/>").unwrap());
static ODT_BODY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<office:body\b.*</office:body>").unwrap());
/// Tracked deletions and comments are kept in the file but are not part of the text.
static ODT_HIDDEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<text:tracked-changes\b.*?</text:tracked-changes>|<office:annotation\b.*?</office:annotation>").unwrap());

/// OpenDocument text (.odt, LibreOffice Writer).
pub fn odt_text(bytes: &[u8]) -> Result<String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("not an OpenDocument text file (.odt)")?;
    let xml = zip_read(&mut z, "content.xml").context("not an OpenDocument text file (.odt)")?;
    let body = ODT_BODY.find(&xml).map(|m| m.as_str()).unwrap_or(&xml);
    let s = ODT_HIDDEN.replace_all(body, "");
    let s = ODT_PARA.replace_all(&s, "</p>");
    let s = ODT_BREAK.replace_all(&s, "<br/>");
    let s = ODT_SPACE.replace_all(&s, " ");
    Ok(html_to_text(&s))
}

static MOBI_GUIDE_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<reference\b[^>]*\btype="(?:text|start)"[^>]*\bfilepos=0*(\d+)"#).unwrap());
static MOBI_PAGEBREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<mbp:pagebreak\s*/?>").unwrap());

/// MOBI / AZW3 (DRM-free only, PRD D-3).
pub fn mobi_book(path: &Path, skip_front_matter: bool) -> Result<Book> {
    let m = mobi::Mobi::from_path(path).map_err(|e| anyhow::anyhow!("cannot parse MOBI: {e:?}"))?;
    let html = m.content_as_string_lossy();
    let text = html_to_text(&html);
    let printable = text.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).count();
    if text.len() > 200 && printable * 10 < text.chars().count() * 6 {
        bail!("This book is DRM-protected and can't be read.");
    }
    // Sections between page breaks; the guide gives the byte where the text starts.
    let text_at = MOBI_GUIDE_TEXT
        .captures(&html)
        .and_then(|c| c[1].parse::<usize>().ok())
        .filter(|&p| p < html.len() && html.is_char_boundary(p) && html[p..].starts_with('<'));
    let mut sections = Vec::new();
    let mut hint = None;
    let mut from = 0;
    let breaks = MOBI_PAGEBREAK.find_iter(&html).map(|b| (b.start(), b.end())).chain([(html.len(), html.len())]);
    for (a, b) in breaks {
        if text_at.is_some_and(|t| t >= from && t < a) {
            hint = Some(sections.len());
        }
        sections.push(books::Section { name: String::new(), text: html_to_text(&html[from..a]), aside: false });
        from = b;
    }
    let start = if skip_front_matter { books::story_start(&sections, hint, FRONT_MATTER_MAX) } else { 0 };
    let title = Some(m.title()).filter(|t| !t.trim().is_empty());
    let authors = m.author().map(|a| a.split(['&', ';']).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    Ok(Book { title, authors, text: books::join_from(&sections, start), pages: Vec::new() })
}

/// PDF via poppler's `pdftotext`, with repeated header/footer and page-number removal (PRD D-1).
/// Pages are the PDF's own. A long PDF with its title and author set is read as a book.
pub async fn pdf_book(path: &Path, key: &str, skip_front_matter: bool) -> Result<Book> {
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
    let (title, authors) = pdf_info(path).await;
    // Scanned pages, and pages whose fonts don't map to Unicode, are read with OCR.
    let mut raw: Vec<String> = paged.split('\u{c}').map(str::to_string).collect();
    if raw.last().is_some_and(|p| p.trim().is_empty()) {
        raw.pop();
    }
    let todo = ocr::pages_to_read(&raw);
    let paged = if todo.is_empty() {
        paged.into_owned()
    } else if !ocr::available() {
        tracing::warn!("{} pages need OCR, but tesseract is not installed (sudo apt install tesseract-ocr)", todo.len());
        paged.into_owned()
    } else {
        let sample: String = format!("{} {}", title.clone().unwrap_or_default(), todo.iter().take(5).map(|&i| raw[i].as_str()).collect::<String>());
        let langs = ocr::languages(&sample, None);
        let name = title.clone().unwrap_or_else(|| path.file_stem().and_then(|s| s.to_str()).unwrap_or("document").to_string());
        tracing::info!("OCR: {} of {} pages ({langs})", todo.len(), raw.len());
        for (i, text) in ocr::pdf_pages(path, key, &name, &todo, &langs).await? {
            raw[i] = text;
        }
        raw.join("\u{c}")
    };
    let pages = strip_headers_footers(&paged);
    let labels: Vec<String> = (1..=pages.len()).map(|n| n.to_string()).collect();
    let sections: Vec<books::Section> = pages
        .into_iter()
        .enumerate()
        .map(|(i, p)| books::Section { name: String::new(), text: format!("{} {p}", books::page_mark(i)), aside: false })
        .collect();
    let is_book = sections.len() >= 20 && title.is_some() && !authors.is_empty();
    let start = if skip_front_matter && is_book { books::story_start_by_heading(&sections, FRONT_MATTER_MAX) } else { 0 };
    // Pages are joined like lines: a sentence may run on to the next page.
    let moved: String = sections[..start].iter().flat_map(|s| s.text.chars().filter(|&c| books::is_mark(c))).collect();
    let body = sections[start..].iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n");
    let text = format!("{moved}{body}");
    Ok(if is_book { Book { title, authors, text, pages: labels } } else { Book { title: None, authors: Vec::new(), text, pages: labels } })
}

/// Title and authors from the PDF's document information, when set.
async fn pdf_info(path: &Path) -> (Option<String>, Vec<String>) {
    let Ok(out) = tokio::process::Command::new("pdfinfo").args(["-enc", "UTF-8"]).arg(path).output().await else {
        return (None, Vec::new());
    };
    let info = String::from_utf8_lossy(&out.stdout);
    let field = |name: &str| info.lines().find_map(|l| l.strip_prefix(name)).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    // Publishing tools fill these with junk: "Microsoft Word - draft.docx", "TPJ 2008.indd",
    // "untitled", and an account name ("EPP0010", "jsmith") for the author.
    let file_name = Regex::new(r"(?i)\.(docx?|indd|qxd|pdf|tex|dvi|ps|odt|rtf|pages)\b").unwrap();
    let title = field("Title:").filter(|t| !file_name.is_match(t) && !t.eq_ignore_ascii_case("untitled") && !t.starts_with("Microsoft"));
    let authors = field("Author:")
        .map(|a| a.split([';', '&']).map(|x| x.trim().to_string()).filter(|x| x.contains(' ') || x.contains(',')).filter(|x| !x.chars().any(|c| c.is_ascii_digit())).collect())
        .unwrap_or_default();
    (title, authors)
}

static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());

/// The pages of `pdftotext` output (split at form feeds), without running headers, footers
/// and page numbers. Blank pages are kept so page numbers stay right.
pub fn strip_headers_footers(paged: &str) -> Vec<String> {
    let mut pages: Vec<&str> = paged.split('\u{c}').collect();
    if pages.last().is_some_and(|p| p.trim().is_empty()) {
        pages.pop();
    }
    if pages.iter().filter(|p| !p.trim().is_empty()).count() < 3 {
        return pages.into_iter().map(str::to_string).collect();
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
    out
}

/// Web page by URL (PRD W-6): fetch without cookies, extract the article with Readability.
pub async fn load_url(url: &str) -> Result<Doc> {
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0")
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let resp = client.get(url).send().await?.error_for_status()?;
    let final_url = Some(resp.url().to_string());
    let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let bytes = resp.bytes().await?;
    let key = key_of(&bytes);
    if ctype.contains("pdf") || url.to_lowercase().ends_with(".pdf") {
        let tmp = std::env::temp_dir().join(format!("speak-all-{key}.pdf"));
        std::fs::write(&tmp, &bytes)?;
        let book = pdf_book(&tmp, &key, true).await;
        let _ = std::fs::remove_file(&tmp);
        let mut doc = book?.into_doc(url.to_string(), key);
        doc.final_url = final_url;
        return Ok(doc);
    }
    let html = decode_text(&bytes);
    let (title, text) = article(&html, Some(url)).map_err(|_| anyhow::anyhow!("could not find article text; this page may need JavaScript. Open it in your browser and use the extension"))?;
    Ok(Doc { title, text, profile: Profile::Plain, key, final_url, pages: Vec::new() })
}

/// A web page's article, as Readability finds it: (title, text). The text starts with the
/// title and leaves out menus, sidebars, share buttons, comments and footers.
pub fn article(html: &str, url: Option<&str>) -> Result<(String, String)> {
    let parsed = match dom_smoothie::Readability::new(html, url, None) {
        Ok(mut r) => r.parse(),
        // An address Readability does not accept only costs it the links' base.
        Err(_) => dom_smoothie::Readability::new(html, None, None).map_err(|e| anyhow::anyhow!("{e:?}"))?.parse(),
    };
    let article = parsed.map_err(|e| anyhow::anyhow!("no article found: {e:?}"))?;
    let body = html_to_text(&article.content);
    let body = if body.trim().is_empty() { article.text_content.to_string() } else { body };
    if body.split_whitespace().count() < 30 {
        bail!("no article found");
    }
    let title = heading_title(html, &article.title);
    let text = if title.is_empty() || starts_with_title(&body, &title) { body } else { format!("{title}\n\n{body}") };
    Ok((title, text))
}

static H1: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<h1\b[^>]*>(.*?)</h1>").unwrap());

/// The article's title as the page's own heading gives it. Readability keeps a short title's
/// site name ("Rivers of the North | Daily Planet"); the page's `<h1>` within that title is
/// the article's name alone. A page without a title is named by its first `<h1>`.
fn heading_title(html: &str, title: &str) -> String {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = norm(title);
    let lower = title.to_lowercase();
    let mut headings = H1.captures_iter(html).map(|c| norm(&html_to_text(&c[1]))).filter(|h| !h.is_empty());
    if title.is_empty() {
        // A page without a <title>: its first heading.
        return headings.next().unwrap_or_default();
    }
    headings.find(|h| h.split_whitespace().count() >= 2 && lower.contains(&h.to_lowercase())).unwrap_or(title)
}

/// Whether the text's first line already is the title (some pages keep their heading in the
/// article), compared without case or spacing.
fn starts_with_title(text: &str, title: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    norm(first) == norm(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r##"<html><head><title>Rivers of the North | Daily Planet News</title></head><body>
<header><nav><a href="/">Home</a> <a href="/world">World</a> <a href="/sport">Sport</a> <a href="/login">Sign in</a></nav></header>
<div class="breadcrumbs"><a href="/">Home</a> › <a href="/science">Science</a></div>
<main>
<h1>Rivers of the North</h1>
<div class="share"><a href="#">Share on Facebook</a> <a href="#">Share on X</a></div>
<article>
<p>The northern rivers carry meltwater from the mountains to the sea every spring, and the people who live along their banks have watched them change over many generations.</p>
<p>Scientists measuring the flow this year found that the floods arrived three weeks earlier than they did a century ago, which changes how farmers plan their planting.</p>
<p>Fishermen say the salmon now run at different times, and the villages downstream are building new walls to hold back the higher water that comes with the early thaw.</p>
</article>
<aside><h3>Most read</h3><ul><li><a href="/a">Ten cheap holidays</a></li><li><a href="/b">Celebrity weds</a></li></ul></aside>
</main>
<footer>© Daily Planet · Privacy · Cookies · Contact us</footer>
</body></html>"##;

    #[test]
    fn web_article_starts_at_its_title() {
        let (title, text) = article(PAGE, Some("https://example.org/rivers")).unwrap();
        assert_eq!(title, "Rivers of the North");
        assert!(text.starts_with("Rivers of the North\n\nThe northern rivers"), "{text}");
        for junk in ["Sign in", "Science", "Share on", "Most read", "Celebrity", "Cookies"] {
            assert!(!text.contains(junk), "{junk} should be left out: {text}");
        }
        // A heading already at the start of the article is not said twice.
        assert!(starts_with_title("  Rivers of  the north\nThe rivers…", "Rivers of the North"));
        assert!(!starts_with_title("The rivers…", "Rivers of the North"));
        // The site name goes only when the page's heading shows where the title ends.
        assert_eq!(heading_title("<h1>Rivers of the <em>North</em></h1>", "Rivers of the North - Planet"), "Rivers of the North");
        assert_eq!(heading_title("<h1>Menu</h1>", "Rivers of the North - Planet"), "Rivers of the North - Planet");
        assert_eq!(heading_title("<h1></h1><h1>Big News</h1>", ""), "Big News");
        // A bad address still gives the article; a page without one is an error.
        assert!(article(PAGE, Some("not a url")).is_ok());
        assert!(article("<html><body><nav>Home</nav></body></html>", None).is_err());
    }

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
    fn header_element_is_read_and_elements_end_at_their_own_tag() {
        let t = html_to_text("<body><header><h1>Chapter One</h1></header><p>First.</p><nav><a>Menu</a></nav><p>Second.</p><figure><img/></figure></body>");
        assert_eq!(t, "Chapter One.\n\nFirst.\n\nSecond.");
    }

    fn zip_of(name: &str, content: &str) -> Vec<u8> {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(content.as_bytes()).unwrap();
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn docx() {
        let xml = r#"<?xml version="1.0"?><w:document xmlns:w="x"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Report</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Tom &amp; </w:t></w:r><w:r><w:t>Ann</w:t><w:tab/><w:t>left.</w:t><w:br/><w:t>Next line.</w:t></w:r><w:r><w:delText>gone</w:delText></w:r></w:p></w:body></w:document>"#;
        assert_eq!(docx_text(&zip_of("word/document.xml", xml)).unwrap(), "Report\n\nTom & Ann left.\n\nNext line.");
        assert!(docx_text(b"not a zip").is_err());
    }

    #[test]
    fn odt() {
        let xml = r#"<office:document-content><office:automatic-styles><style:style style:name="P1"/></office:automatic-styles><office:body><office:text><text:tracked-changes><text:p>deleted</text:p></text:tracked-changes><text:h text:outline-level="1">Title</text:h><text:p>One<text:s/>two<text:line-break/>three.</text:p></office:text></office:body></office:document-content>"#;
        assert_eq!(odt_text(&zip_of("content.xml", xml)).unwrap(), "Title\n\nOne two\n\nthree.");
    }

    #[test]
    fn headers_footers() {
        let bodies = ["Alpha begins the story.", "Bravo continues it.", "Charlie text of page three.", "Delta adds detail.", "Echo concludes."];
        let page = |n: usize| format!("My Paper Title\n{}\nSomething unique {}.\n{n}\n", bodies[n - 1], "x".repeat(n));
        let doc: String = (1..=5).map(page).collect::<Vec<_>>().join("\u{c}");
        let out = strip_headers_footers(&doc).join("\n");
        assert!(!out.contains("My Paper Title"));
        assert!(out.contains("Charlie text of page three."));
        assert!(!out.lines().any(|l| l.trim() == "3"));
    }

    #[test]
    fn utf16() {
        assert_eq!(decode_text(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
    }
}

