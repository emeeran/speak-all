//! Obsidian: its editor (CodeMirror) only exposes the lines it has rendered, so "read from
//! cursor" would stop a screen or two later. The note is a Markdown file in a vault on disk:
//! find it from the window title, line the captured text up with it, and read the file from
//! there to the end.

use std::path::{Path, PathBuf};

/// Window title "Note name - Vault name - Obsidian 1.15.1" → (note, vault).
fn parse_title(title: &str) -> Option<(String, String)> {
    let i = title.rfind(" - Obsidian")?;
    let rest = &title[..i];
    let j = rest.rfind(" - ")?;
    Some((rest[..j].to_string(), rest[j + 3..].to_string()))
}

fn vaults() -> Vec<(PathBuf, bool)> {
    let Some(cfg) = dirs::config_dir() else { return Vec::new() };
    let Ok(s) = std::fs::read_to_string(cfg.join("obsidian/obsidian.json")) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) else { return Vec::new() };
    v["vaults"]
        .as_object()
        .map(|m| m.values().filter_map(|x| Some((PathBuf::from(x["path"].as_str()?), x["open"].as_bool().unwrap_or(false)))).collect())
        .unwrap_or_default()
}

/// Files named `<note>.md` anywhere in the vault (skipping .obsidian, .trash, .git ...).
fn find_notes(root: &Path, file: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut seen = 0;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 50_000 {
                return found;
            }
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(p),
                Ok(_) if name == file => found.push(p),
                _ => {}
            }
        }
    }
    found
}

/// Words (runs of letters/digits) with their byte offsets.
fn words(s: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        if c.is_alphanumeric() {
            start.get_or_insert(i);
        } else if let Some(st) = start.take() {
            out.push((st, s[st..i].to_lowercase()));
        }
    }
    if let Some(st) = start {
        out.push((st, s[st..].to_lowercase()));
    }
    out
}

/// Byte offset in `md` where `captured` (the text from the cursor on) starts.
pub fn locate(md: &str, captured: &str) -> Option<usize> {
    let cw = words(captured);
    let mw = words(md);
    // The caret may sit inside the first word, so match from the second one. Obsidian also
    // shows text that isn't in the note body (inline title, embeds): slide forward past it.
    let first = usize::from(cw.len() > 5);
    let mut hit = None;
    for skip in first..cw.len().min(first + 60) {
        let n = (cw.len() - skip).min(8);
        if n < 4 {
            break;
        }
        let needle: Vec<&str> = cw[skip..skip + n].iter().map(|w| w.1.as_str()).collect();
        if let Some(i) = (0..mw.len().saturating_sub(n - 1)).find(|&i| mw[i..i + n].iter().map(|w| w.1.as_str()).eq(needle.iter().copied())) {
            hit = Some((i, skip));
            break;
        }
    }
    let (i, skip) = hit?;
    let mut start = mw[i].0;
    if skip == 1 && i > 0 && mw[i - 1].1.ends_with(&cw[0].1) {
        start = mw[i - 1].0;
    }
    // At the start of a line's content, keep its block syntax ("## ", "> ", "- ").
    let line_start = md[..start].rfind('\n').map(|p| p + 1).unwrap_or(0);
    if !md[line_start..start].chars().any(char::is_alphanumeric) {
        start = line_start;
    }
    Some(start)
}

/// Obsidian-flavoured Markdown → Markdown the reader understands.
fn simplify(md: &str) -> String {
    let callout = regex::Regex::new(r"(?m)^(\s*>+\s*)\[![\w-]+\][+-]?\s*").unwrap();
    let embed = regex::Regex::new(r"!\[\[[^\]]*\]\]").unwrap();
    let wikilink = regex::Regex::new(r"\[\[(?:[^\]|]*\|)?([^\]]*)\]\]").unwrap();
    let comment = regex::Regex::new(r"(?s)%%.*?%%").unwrap();
    let html = regex::Regex::new(r"(?s)<[a-zA-Z/!][^>]*>").unwrap();
    // YAML front matter is metadata, not part of the note's text.
    let md = match md.strip_prefix("---\n").and_then(|r| r.find("\n---").map(|e| (r, e))) {
        Some((r, e)) => r[e + 4..].trim_start_matches(['-', '\n']),
        None => md,
    };
    let s = comment.replace_all(md, "");
    let s = html.replace_all(&s, "");
    let s = callout.replace_all(&s, "$1");
    let s = embed.replace_all(&s, "");
    wikilink.replace_all(&s, "$1").into_owned()
}

/// The rest of the note from the cursor, as plain text, when the note file can be found.
pub fn extend(title: &str, captured: &str, code_blocks: &str) -> Option<String> {
    let (note, vault) = parse_title(title)?;
    let mut vs = vaults();
    vs.sort_by_key(|(_, open)| !open);
    let file = format!("{note}.md");
    for (root, _) in vs.iter().filter(|(p, _)| p.file_name().map(|n| n.to_string_lossy() == vault).unwrap_or(false)) {
        for path in find_notes(root, &file) {
            let Ok(md) = std::fs::read_to_string(&path) else { continue };
            let md = simplify(&md);
            if let Some(at) = locate(&md, captured) {
                let text = crate::docs::markdown_to_text(&md[at..], code_blocks);
                if text.trim().len() >= captured.trim().len() / 2 {
                    return Some(text);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title() {
        assert_eq!(parse_title("My note - obs-vault - Obsidian 1.15.1"), Some(("My note".into(), "obs-vault".into())));
        assert_eq!(parse_title("A - B - C - vault - Obsidian v1"), Some(("A - B - C".into(), "vault".into())));
        assert_eq!(parse_title("Firefox"), None);
    }

    #[test]
    fn locates_rendered_text_in_markdown() {
        let md = &simplify("---\ntitle: x\n---\n\n## Summary\n\n> [!abstract] Bottom Line\n> **When someone attempts** to publicly embarrass you, never defend yourself.\n\nNext para.");
        // Live preview hides the markup; the caret is inside "someone".
        let cap = "eone attempts to publicly embarrass you, never defend yourself.\n\nNext para.";
        let at = locate(md, cap).unwrap();
        assert!(md[at..].starts_with("someone attempts"), "{}", &md[at..]);
        let cap2 = "Summary\n\nBottom Line\nWhen someone attempts to publicly";
        let at2 = locate(md, cap2).unwrap();
        assert!(md[at2..].starts_with("## Summary"), "{}", &md[at2..]);
        assert!(!md.contains("title: x"));
        // Text shown by Obsidian but not in the body (inline title) is skipped.
        let cap3 = "y Note Title Here Again\n\nSummary\n\nBottom Line\nWhen someone attempts to publicly";
        assert!(md[locate(md, cap3).unwrap()..].starts_with("## Summary"));
        assert_eq!(simplify("> [!abstract] Bottom [[Page|Line]] ![[img.png]]"), "> Bottom Line ");
    }
}

