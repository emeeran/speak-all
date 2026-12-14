//! Audio cache for remote voices (PRD §8.12): re-reads, seeks and resumes cost no network
//! requests and work offline. LRU by modification time.
//!
//! Entry layout: one JSON header line, then the audio.
//!   {"codec":"mp3","words":[[start_ms,dur_ms,text_start,text_len],…]}  + the MP3 as received
//!   {"codec":"mp3","words":[…],"pieces":[len,…]}  + MP3 pieces back to back (gTTS), joined
//!                                                   with a crossfade when read
//!   {"codec":"f32","words":[…]}                   + raw little-endian f32 (before 0.4.7)
//! Entries written before 0.4 have a bare JSON array of words as the header and f32 audio.
//! MP3 entries are about twenty times smaller than the decoded audio.

use crate::audio::decode::{decode_mp3, decode_mp3_pieces};
use crate::config::cache_dir;
use crate::engines::{Speech, WordTiming};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

type Words = Vec<(f64, f64, usize, usize)>;

#[derive(Serialize, Deserialize)]
struct Header {
    codec: String,
    words: Words,
    /// Byte length of each MP3 piece, for an entry of several; empty for one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pieces: Vec<usize>,
}

pub struct AudioCache {
    dir: PathBuf,
    max_bytes: AtomicU64,
    /// Bytes on disk, counted once and then kept up to date, so a write does not have to
    /// walk the whole cache. `None` until the first write.
    total: Mutex<Option<u64>>,
}

fn pack(words: &[WordTiming]) -> Words {
    words.iter().map(|w| (w.start_ms, w.dur_ms, w.text_start, w.text_len)).collect()
}

fn unpack(words: Words) -> Vec<WordTiming> {
    words.into_iter().map(|(s, d, a, l)| WordTiming { start_ms: s, dur_ms: d, text_start: a, text_len: l }).collect()
}

fn f32s(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

impl AudioCache {
    pub fn new(max_mb: u64) -> Self {
        Self::at(cache_dir().join("audio"), max_mb * 1024 * 1024)
    }

    pub fn at(dir: PathBuf, max_bytes: u64) -> Self {
        Self { dir, max_bytes: AtomicU64::new(max_bytes), total: Mutex::new(None) }
    }

    pub fn set_max_mb(&self, max_mb: u64) {
        self.max_bytes.store(max_mb * 1024 * 1024, Ordering::Relaxed);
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
        let (head, body) = (&data[..nl], &data[nl + 1..]);
        let (samples, words) = match serde_json::from_slice::<Header>(head) {
            Ok(h) if h.codec == "mp3" && h.pieces.is_empty() => (decode_mp3(body).ok()?, h.words),
            Ok(h) if h.codec == "mp3" => {
                if h.pieces.iter().sum::<usize>() != body.len() {
                    return None;
                }
                let mut rest = body;
                let pieces = h.pieces.iter().map(|&n| {
                    let (piece, tail) = rest.split_at(n);
                    rest = tail;
                    piece
                });
                (decode_mp3_pieces(pieces).ok()?, h.words)
            }
            Ok(h) => (f32s(body), h.words),
            // Entry from before 0.4: bare word list, f32 audio.
            Err(_) => (f32s(body), serde_json::from_slice::<Words>(head).ok()?),
        };
        // Touch for LRU.
        let _ = std::fs::File::options().append(true).open(&p).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        Some(Speech::Pcm { samples, words: unpack(words) })
    }

    /// Store decoded audio. Only tests write these now; entries from before 0.4.7 still read.
    #[cfg(test)]
    fn put(&self, key: &str, speech: &Speech) {
        let Speech::Pcm { samples, words } = speech;
        let body: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.write(key, "f32", words, Vec::new(), &body);
    }

    /// Store the MP3 exactly as the engine sent it.
    pub fn put_mp3(&self, key: &str, mp3: &[u8], words: &[WordTiming]) {
        self.write(key, "mp3", words, Vec::new(), mp3);
    }

    /// Store MP3 pieces as the engine sent them; they are joined again when read.
    pub fn put_mp3_pieces(&self, key: &str, pieces: &[Vec<u8>], words: &[WordTiming]) {
        if let [one] = pieces {
            return self.put_mp3(key, one, words);
        }
        self.write(key, "mp3", words, pieces.iter().map(Vec::len).collect(), &pieces.concat());
    }

    fn write(&self, key: &str, codec: &str, words: &[WordTiming], pieces: Vec<usize>, body: &[u8]) {
        let p = self.path(key);
        let Some(parent) = p.parent() else { return };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let mut data = serde_json::to_vec(&Header { codec: codec.into(), words: pack(words), pieces }).unwrap_or_default();
        data.push(b'\n');
        data.extend_from_slice(body);
        // Write beside the entry and rename, so a reader never sees half an entry.
        let tmp = parent.join(format!(".{key}.{}.tmp", std::process::id()));
        if std::fs::write(&tmp, &data).is_err() || std::fs::rename(&tmp, &p).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        let mut total = self.total.lock().unwrap();
        // An overwritten entry is counted twice until the next scan: that only makes the
        // scan come a little early.
        let now = match *total {
            Some(t) => t + data.len() as u64,
            None => self.scan().1,
        };
        *total = Some(now);
        if now > self.max_bytes.load(Ordering::Relaxed) {
            *total = Some(self.evict());
        }
    }

    /// Every entry with its modification time and size, and the total size.
    fn scan(&self) -> (Vec<(std::time::SystemTime, u64, PathBuf)>, u64) {
        let mut files = Vec::new();
        let mut total = 0u64;
        let Ok(dirs) = std::fs::read_dir(&self.dir) else { return (files, 0) };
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
        (files, total)
    }

    /// Delete the least recently used entries until the cache is at 90% of its limit.
    /// Returns the size afterwards.
    fn evict(&self) -> u64 {
        let max = self.max_bytes.load(Ordering::Relaxed);
        let (mut files, mut total) = self.scan();
        if total <= max {
            return total;
        }
        files.sort_by_key(|f| f.0);
        for (_, len, path) in files {
            if total <= max / 10 * 9 {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
        total
    }

    pub fn clear(&self) -> std::io::Result<()> {
        *self.total.lock().unwrap() = None;
        if self.dir.exists() {
            std::fs::remove_dir_all(&self.dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::SAMPLE_RATE;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("speak-all-cache-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn speech(n: usize) -> Speech {
        Speech::Pcm { samples: (0..n).map(|i| i as f32 / n as f32).collect(), words: vec![WordTiming { start_ms: 1.0, dur_ms: 2.0, text_start: 3, text_len: 4 }] }
    }

    #[test]
    fn round_trip_and_legacy() {
        let dir = temp("rt");
        let c = AudioCache::at(dir.clone(), 1 << 20);
        let k = AudioCache::key(&["a", "b"]);
        c.put(&k, &speech(100));
        let Speech::Pcm { samples, words } = c.get(&k).unwrap();
        assert_eq!(samples.len(), 100);
        assert_eq!((words[0].text_start, words[0].text_len), (3, 4));

        // Entry written by an earlier version: bare word list as the header.
        let old = AudioCache::key(&["old"]);
        let p = c.path(&old);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut data = b"[[0.0,5.0,0,2]]\n".to_vec();
        data.extend(0.5f32.to_le_bytes());
        std::fs::write(&p, data).unwrap();
        let Speech::Pcm { samples, words } = c.get(&old).unwrap();
        assert_eq!(samples, vec![0.5]);
        assert_eq!(words[0].text_len, 2);

        // A damaged MP3 entry is a miss, not a panic.
        let bad = AudioCache::key(&["bad"]);
        c.put_mp3(&bad, b"not an mp3", &[]);
        assert!(c.get(&bad).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mp3_pieces_round_trip_joined() {
        let dir = temp("pieces");
        let c = AudioCache::at(dir.clone(), 1 << 20);
        let tone = include_bytes!("../tests/fixtures/tone.mp3").to_vec();
        let one = decode_mp3(&tone).unwrap();
        let words = [WordTiming { start_ms: 0.0, dur_ms: 5.0, text_start: 0, text_len: 2 }];
        let k = AudioCache::key(&["gtts", "pieces"]);
        c.put_mp3_pieces(&k, &[tone.clone(), tone.clone()], &words);
        // Kept as MP3: under an eighth of the size of the decoded pieces.
        assert!(std::fs::metadata(c.path(&k)).unwrap().len() < (2 * one.len() * 4 / 8) as u64);
        let Speech::Pcm { samples, words } = c.get(&k).unwrap();
        let crossfade = (SAMPLE_RATE * crate::audio::decode::PIECE_CROSSFADE_MS / 1000) as usize;
        assert_eq!(samples.len(), 2 * one.len() - crossfade);
        assert_eq!(words[0].text_len, 2);

        // A damaged length list is a miss.
        let p = c.path(&k);
        let data = std::fs::read(&p).unwrap();
        std::fs::write(&p, &data[..data.len() - 10]).unwrap();
        assert!(c.get(&k).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn evicts_oldest_over_limit() {
        let dir = temp("evict");
        // Each entry is a little over 4 kB; the limit holds two.
        let c = AudioCache::at(dir.clone(), 10_000);
        let keys: Vec<String> = (0..4).map(|i| AudioCache::key(&[&i.to_string()])).collect();
        for (i, k) in keys.iter().enumerate() {
            c.put(k, &speech(1000));
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000 + i as u64);
            if let Ok(f) = std::fs::File::options().append(true).open(c.path(k)) {
                let _ = f.set_modified(t);
            }
        }
        assert!(c.get(&keys[0]).is_none(), "oldest entry should be gone");
        assert!(c.get(&keys[3]).is_some(), "newest entry should remain");
        assert!(c.scan().1 <= 10_000);
        let _ = std::fs::remove_dir_all(dir);
    }
}
