//! OCR for documents whose text can't be extracted: scanned PDFs, PDFs whose fonts map
//! glyphs to the wrong characters (common for Tamil and other Indian scripts: the vowel signs
//! come out before their consonants and conjuncts fall apart), and EPUBs made of page images.
//!
//! Pages are rendered with poppler's `pdftoppm` and read with Tesseract, in parallel, and
//! the text of every page is cached, so a book is recognised once. Language models missing
//! from the system are downloaded from Tesseract's own model repository on first use.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::process::Command;

/// Rendering resolution: 300 dpi reads Tamil vowel signs reliably; 200 dpi misreads some.
const DPI: &str = "300";
const MODEL_URL: &str = "https://github.com/tesseract-ocr/tessdata_best/raw/main";

/// A recognition in progress, for the status display.
#[derive(Clone, serde::Serialize)]
pub struct Progress {
    pub title: String,
    pub done: usize,
    pub total: usize,
}

pub static PROGRESS: Mutex<Option<Progress>> = Mutex::new(None);

pub fn progress() -> Option<Progress> {
    PROGRESS.lock().unwrap().clone()
}

pub fn available() -> bool {
    crate::engines::kokoro::which("tesseract") && crate::engines::kokoro::which("pdftoppm")
}

// ── Is the extracted text usable? ──────────────────────────────────────────────

/// Indic blocks (Devanagari … Sinhala): 0x0900–0x0DFF, one 128-code-point block per script.
fn indic_block(c: char) -> Option<u32> {
    let u = c as u32;
    (0x0900..=0x0DFF).contains(&u).then_some(u & !0x7F)
}

/// A dependent vowel sign, virama or other mark: never the first letter of a word.
fn is_indic_mark(c: char) -> bool {
    let Some(b) = indic_block(c) else { return false };
    let o = c as u32 - b;
    matches!(o, 0x00..=0x03 | 0x3A..=0x3C | 0x3E..=0x4F | 0x51..=0x57 | 0x62..=0x63)
}

/// Text from a PDF whose fonts don't map to Unicode properly: Indic words that start with a
/// vowel sign ("ெபா" for "பொ"), `(cid:12)` codes, or replacement characters.
pub fn looks_broken(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let indic: Vec<&&str> = words.iter().filter(|w| w.chars().any(|c| indic_block(c).is_some())).collect();
    if indic.len() >= 8 {
        let bad = indic.iter().filter(|w| w.chars().next().is_some_and(is_indic_mark)).count();
        if bad * 100 >= indic.len() * 6 {
            return true;
        }
    }
    let chars = text.chars().count().max(1);
    text.matches("(cid:").count() >= 3 || text.chars().filter(|&c| c == '\u{FFFD}').count() * 100 >= chars
}

fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

/// The pages (0-based) to recognise: pages with broken text, and pages with no text when
/// most pages have none (a scan). Empty when the text layer is fine.
pub fn pages_to_read(pages: &[String]) -> Vec<usize> {
    let empty: Vec<usize> = (0..pages.len()).filter(|&i| letters(&pages[i]) < 15).collect();
    let scanned = !pages.is_empty() && empty.len() * 2 > pages.len();
    let broken: Vec<usize> = (0..pages.len()).filter(|&i| looks_broken(&pages[i])).collect();
    // Broken text on many pages: the whole book uses those fonts; read every page with text.
    let mostly_broken = broken.len() * 5 > pages.len();
    (0..pages.len())
        .filter(|&i| broken.contains(&i) || (scanned && empty.contains(&i)) || (mostly_broken && letters(&pages[i]) >= 15))
        .collect()
}

// ── Language ───────────────────────────────────────────────────────────────────

/// Tesseract languages for the scripts in `sample` (a title, garbled text, an EPUB's
/// `dc:language`), always with English for the Latin text books mix in.
pub fn languages(sample: &str, declared: Option<&str>) -> String {
    let mut counts = std::collections::HashMap::<&str, usize>::new();
    for c in sample.chars() {
        let lang = match c as u32 {
            0x0900..=0x097F => "hin",
            0x0980..=0x09FF => "ben",
            0x0A00..=0x0A7F => "pan",
            0x0A80..=0x0AFF => "guj",
            0x0B00..=0x0B7F => "ori",
            0x0B80..=0x0BFF => "tam",
            0x0C00..=0x0C7F => "tel",
            0x0C80..=0x0CFF => "kan",
            0x0D00..=0x0D7F => "mal",
            0x0D80..=0x0DFF => "sin",
            0x0600..=0x06FF => "ara",
            0x0400..=0x04FF => "rus",
            0x0370..=0x03FF => "ell",
            0x0590..=0x05FF => "heb",
            0x0E00..=0x0E7F => "tha",
            0x3040..=0x30FF => "jpn",
            0xAC00..=0xD7AF => "kor",
            0x4E00..=0x9FFF => "chi_sim",
            _ => continue,
        };
        *counts.entry(lang).or_default() += 1;
    }
    let from_script = counts.into_iter().max_by_key(|e| e.1).map(|e| e.0.to_string());
    let from_tag = declared.and_then(|d| {
        let code = d.trim().to_lowercase();
        let code = code.split(['-', '_']).next().unwrap_or("");
        Some(
            match code {
                "ta" | "tam" => "tam",
                "hi" | "hin" => "hin",
                "bn" | "ben" => "ben",
                "te" | "tel" => "tel",
                "kn" | "kan" => "kan",
                "ml" | "mal" => "mal",
                "mr" | "mar" => "mar",
                "gu" | "guj" => "guj",
                "pa" | "pan" => "pan",
                "fr" | "fra" => "fra",
                "de" | "deu" => "deu",
                "es" | "spa" => "spa",
                "it" | "ita" => "ita",
                "pt" | "por" => "por",
                _ => return None,
            }
            .to_string(),
        )
    });
    match from_script.or(from_tag) {
        Some(l) if l != "eng" => format!("{l}+eng"),
        _ => "eng".to_string(),
    }
}

fn system_tessdata() -> Option<PathBuf> {
    ["/usr/share/tesseract-ocr/5/tessdata", "/usr/share/tesseract-ocr/4.00/tessdata", "/usr/share/tessdata"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.join("eng.traineddata").is_file())
}

fn own_tessdata() -> PathBuf {
    crate::config::data_dir().join("tessdata")
}

/// A Tesseract data folder with every model in `langs` ("tam+eng"): the system's when it has
/// them all, otherwise Speak All's own, with missing models downloaded.
pub async fn models(langs: &str) -> Result<PathBuf> {
    let system = system_tessdata();
    let wanted: Vec<&str> = langs.split('+').collect();
    if let Some(s) = &system {
        if wanted.iter().all(|l| s.join(format!("{l}.traineddata")).is_file()) {
            return Ok(s.clone());
        }
    }
    let own = own_tessdata();
    std::fs::create_dir_all(&own)?;
    for l in wanted {
        let file = own.join(format!("{l}.traineddata"));
        if file.is_file() {
            continue;
        }
        if let Some(s) = system.as_ref().map(|s| s.join(format!("{l}.traineddata"))).filter(|p| p.is_file()) {
            let _ = std::os::unix::fs::symlink(&s, &file);
            continue;
        }
        tracing::info!("downloading the OCR model for '{l}'");
        let bytes = reqwest::Client::new()
            .get(format!("{MODEL_URL}/{l}.traineddata"))
            .timeout(std::time::Duration::from_secs(120))
            .send()
            .await?
            .error_for_status()
            .with_context(|| format!("no OCR model for '{l}'"))?
            .bytes()
            .await?;
        let tmp = file.with_extension("part");
        std::fs::write(&tmp, &bytes)?;
        std::fs::rename(&tmp, &file)?;
    }
    Ok(own)
}

// ── Recognition ─────────────────────────────────────────────────────────────────

/// Tesseract's output as reading text: no zero-width joiners (it puts one after every Tamil
/// virama), no decoration asterisks.
fn tidy(text: &str) -> String {
    text.replace(['\u{200C}', '\u{200D}'], "")
        .lines()
        .map(|l| l.trim().trim_matches('*').trim())
        .collect::<Vec<_>>()
        .join("\n")
}

async fn tesseract(image: &Path, tessdata: &Path, langs: &str) -> Result<String> {
    let out = Command::new("tesseract")
        .arg(image)
        .arg("-")
        .arg("--tessdata-dir")
        .arg(tessdata)
        .args(["-l", langs])
        // One thread per page: pages run in parallel instead.
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .await
        .context("tesseract not found (sudo apt install tesseract-ocr)")?;
    if !out.status.success() {
        bail!("tesseract failed on {}", image.display());
    }
    Ok(tidy(&String::from_utf8_lossy(&out.stdout)))
}

/// Recognised text kept for re-reads; a scanned book is a few hundred kB of it.
const CACHE_MAX_BYTES: u64 = 64 << 20;

fn cache_dir(key: &str) -> PathBuf {
    crate::config::cache_dir().join("ocr").join(key)
}

/// Make the cache directory for `key`, mark it used, and delete the least recently used
/// documents' text while the OCR cache is over its limit.
fn open_cache(key: &str) -> Result<PathBuf> {
    let dir = cache_dir(key);
    std::fs::create_dir_all(&dir)?;
    let _ = std::fs::File::open(&dir).and_then(|f| f.set_modified(std::time::SystemTime::now()));
    prune(dir.parent().unwrap_or(&dir), &dir, CACHE_MAX_BYTES);
    Ok(dir)
}

fn prune(root: &Path, keep: &Path, max: u64) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let mut docs: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path() != keep)
        .map(|e| {
            let size = std::fs::read_dir(e.path()).map(|f| f.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0);
            let used = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            (used, size, e.path())
        })
        .collect();
    let mut total: u64 = docs.iter().map(|d| d.1).sum();
    docs.sort_by_key(|d| d.0);
    for (_, size, path) in docs {
        if total <= max {
            break;
        }
        if std::fs::remove_dir_all(&path).is_ok() {
            total -= size;
        }
    }
}

fn workers() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).saturating_sub(1).max(1)
}

struct Job;

impl Job {
    fn start(title: &str, total: usize) -> Self {
        *PROGRESS.lock().unwrap() = Some(Progress { title: title.to_string(), done: 0, total });
        Job
    }
    fn tick() {
        if let Some(p) = PROGRESS.lock().unwrap().as_mut() {
            p.done += 1;
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        *PROGRESS.lock().unwrap() = None;
    }
}

/// Recognise these PDF pages (0-based). Returns (page, text) for each page read.
pub async fn pdf_pages(pdf: &Path, key: &str, title: &str, pages: &[usize], langs: &str) -> Result<Vec<(usize, String)>> {
    let tessdata = models(langs).await?;
    let dir = open_cache(key)?;
    let tag = langs.replace('+', "_");
    let _job = Job::start(title, pages.len());
    let sem = Arc::new(tokio::sync::Semaphore::new(workers()));
    let mut tasks = tokio::task::JoinSet::new();
    for &p in pages {
        let cached = dir.join(format!("p{}.{tag}.txt", p + 1));
        if let Ok(t) = std::fs::read_to_string(&cached) {
            Job::tick();
            tasks.spawn(async move { Ok::<_, anyhow::Error>((p, t)) });
            continue;
        }
        let (sem, pdf, dir, tessdata, langs) = (sem.clone(), pdf.to_path_buf(), dir.clone(), tessdata.clone(), langs.to_string());
        tasks.spawn(async move {
            let _permit = sem.acquire_owned().await?;
            let n = (p + 1).to_string();
            let stem = dir.join(format!("render-{n}"));
            let ok = Command::new("pdftoppm")
                .args(["-r", DPI, "-gray", "-png", "-singlefile", "-f", &n, "-l", &n])
                .arg(&pdf)
                .arg(&stem)
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .await
                .map(|s| s.success())
                .unwrap_or(false);
            let image = stem.with_extension("png");
            let text = if ok { tesseract(&image, &tessdata, &langs).await } else { Err(anyhow::anyhow!("could not render page {n}")) };
            let _ = std::fs::remove_file(&image);
            let text = text?;
            let _ = std::fs::write(&cached, &text);
            Job::tick();
            Ok((p, text))
        });
    }
    let mut out = Vec::with_capacity(pages.len());
    while let Some(r) = tasks.join_next().await {
        match r? {
            Ok(v) => out.push(v),
            Err(e) => tracing::warn!("OCR: {e}"),
        }
    }
    Ok(out)
}

/// Recognise images (an EPUB's page images): (name, bytes) → text in the same order.
pub async fn images(key: &str, title: &str, images: Vec<(String, Vec<u8>)>, langs: &str) -> Result<Vec<String>> {
    let tessdata = models(langs).await?;
    let dir = open_cache(key)?;
    let tag = langs.replace('+', "_");
    let _job = Job::start(title, images.len());
    let sem = Arc::new(tokio::sync::Semaphore::new(workers()));
    let mut tasks = tokio::task::JoinSet::new();
    for (i, (name, bytes)) in images.into_iter().enumerate() {
        let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' }).collect();
        let cached = dir.join(format!("img{i}-{safe}.{tag}.txt"));
        let (sem, dir, tessdata, langs) = (sem.clone(), dir.clone(), tessdata.clone(), langs.to_string());
        tasks.spawn(async move {
            if let Ok(t) = std::fs::read_to_string(&cached) {
                Job::tick();
                return Ok::<_, anyhow::Error>((i, t));
            }
            let _permit = sem.acquire_owned().await?;
            let ext = Path::new(&name).extension().and_then(|e| e.to_str()).unwrap_or("png").to_string();
            let image = dir.join(format!("image-{i}.{ext}"));
            std::fs::write(&image, &bytes)?;
            let text = tesseract(&image, &tessdata, &langs).await;
            let _ = std::fs::remove_file(&image);
            let text = text?;
            let _ = std::fs::write(&cached, &text);
            Job::tick();
            Ok((i, text))
        });
    }
    let mut out = Vec::new();
    while let Some(r) = tasks.join_next().await {
        match r? {
            Ok(v) => out.push(v),
            Err(e) => tracing::warn!("OCR: {e}"),
        }
    }
    out.sort_by_key(|v| v.0);
    Ok(out.into_iter().map(|v| v.1).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_tamil_is_recognised() {
        // pdftotext output of a calibre PDF: vowel signs ahead of their consonants.
        let broken = "ெபா னிய ெச வ ேநர ெச மா றா த எளித கட ைமதானா எ ப நா கணவா";
        assert!(looks_broken(broken));
        let good = "ஆதி அந்தமில்லாத கால வெள்ளத்தில் கற்பனை ஓடத்தில் ஏறி நம்முடன் சிறிது நேரம் பிரயாணம் செய்யுமாறு நேயர்களை அழைக்கிறோம்";
        assert!(!looks_broken(good));
        assert!(!looks_broken("Plain English text with nothing wrong in it at all, really."));
        assert!(looks_broken("(cid:12)(cid:13) (cid:14)(cid:40) (cid:41)"));
    }

    #[test]
    fn pages_to_read_picks_broken_and_scanned_pages() {
        let good = "A perfectly ordinary page of English text that reads well.".to_string();
        let bad = "ெபா னிய ெச வ ேநர ெச மா றா த எளித கட ைமதானா".to_string();
        assert!(pages_to_read(&[good.clone(), good.clone(), good.clone()]).is_empty());
        assert_eq!(pages_to_read(&[good.clone(), bad.clone(), good.clone(), good.clone(), good.clone(), good.clone()]), vec![1]);
        // Mostly broken: every page with text is read again.
        assert_eq!(pages_to_read(&[bad.clone(), bad.clone(), good.clone(), String::new()]), vec![0, 1, 2]);
        // A scan: the empty pages.
        assert_eq!(pages_to_read(&[String::new(), String::new(), "x".into()]), vec![0, 1, 2]);
    }

    #[test]
    fn languages_from_script_or_tag() {
        assert_eq!(languages("பொன்னியின் செல்வன் ெபா", None), "tam+eng");
        assert_eq!(languages("Hello", Some("ta-IN")), "tam+eng");
        assert_eq!(languages("Hello", None), "eng");
        assert_eq!(languages("नमस्ते", Some("en")), "hin+eng");
    }

    #[test]
    fn prune_drops_least_recently_used_documents() {
        let root = std::env::temp_dir().join(format!("speak-all-ocr-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (i, name) in ["old", "mid", "new"].iter().enumerate() {
            let d = root.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("p1.eng.txt"), vec![b'x'; 1000]).unwrap();
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000 + i as u64);
            std::fs::File::open(&d).unwrap().set_modified(t).unwrap();
        }
        // The document being read is kept even though it is the oldest.
        prune(&root, &root.join("old"), 1500);
        assert!(root.join("old").exists() && !root.join("mid").exists() && root.join("new").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tesseract_output_is_tidied() {
        assert_eq!(tidy("** ஆடித்திருநாள்\u{200C}**\nவெள்ளம்\u{200C} - அத்தியாயம்\u{200C} 1"), "ஆடித்திருநாள்\nவெள்ளம் - அத்தியாயம் 1");
    }
}
