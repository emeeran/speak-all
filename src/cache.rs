//! Audio cache for remote voices (PRD §8.12): re-reads, seeks and resumes cost no network
//! requests and work offline. Stored as raw f32 + word timings; LRU by modification time.

use crate::config::cache_dir;
use crate::engines::{Speech, WordTiming};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub struct AudioCache {
    dir: PathBuf,
    max_bytes: u64,
}

impl AudioCache {
    pub fn new(max_mb: u64) -> Self {
        Self { dir: cache_dir().join("audio"), max_bytes: max_mb * 1024 * 1024 }
    }

    pub fn key(parts: &[&str]) -> String {
        let mut h = Sha256::new();
        for p in parts {
            h.update(p.as_bytes());
            h.update([0u8]);
        }
        hex::encode(h.finalize())
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(&key[..2]).join(key)
    }

    pub fn get(&self, key: &str) -> Option<Speech> {
        let p = self.path(key);
        let data = std::fs::read(&p).ok()?;
        let nl = data.iter().position(|b| *b == b'\n')?;
        let words: Vec<(f64, f64, usize, usize)> = serde_json::from_slice(&data[..nl]).ok()?;
        let samples = data[nl + 1..].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        // Touch for LRU.
        let _ = std::fs::File::options().append(true).open(&p).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        Some(Speech::Pcm {
            samples,
            words: words.into_iter().map(|(s, d, a, l)| WordTiming { start_ms: s, dur_ms: d, text_start: a, text_len: l }).collect(),
        })
    }

    pub fn put(&self, key: &str, speech: &Speech) {
        let Speech::Pcm { samples, words } = speech else { return };
        let p = self.path(key);
        if let Some(parent) = p.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return;
            }
        }
        let w: Vec<(f64, f64, usize, usize)> = words.iter().map(|w| (w.start_ms, w.dur_ms, w.text_start, w.text_len)).collect();
        let mut data = serde_json::to_vec(&w).unwrap_or_default();
        data.push(b'\n');
        data.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        if std::fs::write(&p, data).is_ok() {
            self.evict();
        }
    }

    fn evict(&self) {
        let mut files = Vec::new();
        let mut total = 0u64;
        let Ok(dirs) = std::fs::read_dir(&self.dir) else { return };
        for d in dirs.flatten() {
            if let Ok(entries) = std::fs::read_dir(d.path()) {
                for e in entries.flatten() {
                    if let Ok(m) = e.metadata() {
                        total += m.len();
                        files.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()));
                    }
                }
            }
        }
        if total <= self.max_bytes {
            return;
        }
        files.sort_by_key(|f| f.0);
        for (_, len, path) in files {
            if total <= self.max_bytes * 9 / 10 {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }

    pub fn clear(&self) -> std::io::Result<()> {
        if self.dir.exists() {
            std::fs::remove_dir_all(&self.dir)?;
        }
        Ok(())
    }
}
