//! Audio: decoding, time-stretch, joins and playback (PRD §6.7).

pub mod decode;
pub mod player;
pub mod stretch;
pub mod wav;

use crate::engines::SAMPLE_RATE;

/// Append `next` to `out`, crossfading over `ms` milliseconds to avoid clicks (PRD A-4).
pub fn append_crossfade(out: &mut Vec<f32>, next: &[f32], ms: u32) {
    let n = ((SAMPLE_RATE * ms / 1000) as usize).min(out.len()).min(next.len());
    if n == 0 {
        out.extend_from_slice(next);
        return;
    }
    let base = out.len() - n;
    for i in 0..n {
        let t = i as f32 / n as f32;
        out[base + i] = out[base + i] * (1.0 - t) + next[i] * t;
    }
    out.extend_from_slice(&next[n..]);
}

/// Trim leading/trailing near-silence, keeping a small margin. In place: a piece of audio
/// is up to 20 MB, and a copy would have to exist beside it.
pub fn trim_silence(samples: &mut Vec<f32>, keep_ms: u32) {
    let keep = (SAMPLE_RATE * keep_ms / 1000) as usize;
    let first = samples.iter().position(|s| s.abs() > 0.004).unwrap_or(0).saturating_sub(keep);
    let last = samples.iter().rposition(|s| s.abs() > 0.004).map(|p| (p + keep).min(samples.len())).unwrap_or(samples.len());
    if first >= last {
        return;
    }
    samples.copy_within(first..last, 0);
    samples.truncate(last - first);
}

/// Silence of the given length.
pub fn silence(ms: u32) -> Vec<f32> {
    vec![0.0; (SAMPLE_RATE * ms / 1000) as usize]
}

/// Scale to a target RMS loudness so engines match when switching (PRD A-6, approximate −16 LUFS).
pub fn normalize_loudness(samples: &mut [f32], target_rms: f32) {
    let (mut voiced, mut energy) = (0usize, 0f32);
    for s in samples.iter() {
        if s.abs() > 0.01 {
            voiced += 1;
            energy += s * s;
        }
    }
    if voiced < 100 {
        return;
    }
    let rms = (energy / voiced as f32).sqrt();
    if rms <= 0.0 {
        return;
    }
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
    let gain = (target_rms / rms).min(if peak > 0.0 { 0.98 / peak } else { 1.0 }).clamp(0.25, 4.0);
    for s in samples.iter_mut() {
        *s *= gain;
    }
}
