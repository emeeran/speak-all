//! Minimal streaming WAV writer (16-bit mono PCM) for `speak-all export`.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

pub struct Writer {
    out: BufWriter<File>,
    rate: u32,
    samples: u64,
}

impl Writer {
    pub fn create(path: &Path, rate: u32) -> std::io::Result<Self> {
        let mut out = BufWriter::new(File::create(path)?);
        out.write_all(&header(rate, 0))?;
        Ok(Self { out, rate, samples: 0 })
    }

    pub fn write(&mut self, samples: &[f32]) -> std::io::Result<()> {
        for s in samples {
            self.out.write_all(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
        }
        self.samples += samples.len() as u64;
        Ok(())
    }

    pub fn seconds(&self) -> f64 {
        self.samples as f64 / self.rate as f64
    }

    /// Fill in the sizes in the header now that the length is known.
    pub fn finish(mut self) -> std::io::Result<()> {
        let bytes = self.samples * 2;
        if bytes > u32::MAX as u64 - 44 {
            return Err(std::io::Error::other("audio is too long for a WAV file (over 4 GB); export to .mp3 or .opus instead"));
        }
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&header(self.rate, bytes as u32))?;
        self.out.flush()
    }
}

fn header(rate: u32, data_bytes: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data_bytes).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1u16.to_le_bytes()); // mono
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * 2).to_le_bytes()); // bytes per second
    h[32..34].copy_from_slice(&2u16.to_le_bytes()); // block align
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_valid_header() {
        let p = std::env::temp_dir().join(format!("speak-all-wav-test-{}.wav", std::process::id()));
        let mut w = Writer::create(&p, 24_000).unwrap();
        w.write(&[0.0, 1.0, -1.0, 2.0]).unwrap();
        assert!((w.seconds() - 4.0 / 24_000.0).abs() < 1e-9);
        w.finish().unwrap();
        let b = std::fs::read(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(b.len(), 44 + 8);
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), 36 + 8);
        assert_eq!(u32::from_le_bytes([b[40], b[41], b[42], b[43]]), 8);
        assert_eq!(i16::from_le_bytes([b[46], b[47]]), 32767);
        assert_eq!(i16::from_le_bytes([b[50], b[51]]), 32767); // clipped, not wrapped
    }
}
