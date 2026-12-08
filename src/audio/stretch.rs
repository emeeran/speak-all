//! Pitch-preserving time-stretch (WSOLA) for speeds beyond an engine's native range (PRD A-2).

/// Stretch `input` so it plays `factor` times faster (factor 2.0 → half the duration).
pub fn time_stretch(input: &[f32], sample_rate: u32, factor: f32) -> Vec<f32> {
    if (factor - 1.0).abs() < 0.02 || input.len() < 4096 {
        return input.to_vec();
    }
    let sr = sample_rate as f32;
    let n = (sr * 0.030) as usize; // 30 ms frames
    let hop_out = n / 2;
    let hop_in = hop_out as f32 * factor;
    let tol = (sr * 0.010) as usize; // ±10 ms search
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos()).collect();

    let out_len = (input.len() as f32 / factor) as usize + n;
    let mut out = vec![0f32; out_len + n];
    let mut norm = vec![0f32; out_len + n];

    let mut prev_start: usize = 0;
    let mut in_pos: f32 = 0.0;
    let mut out_pos: usize = 0;
    let mut first = true;
    while (in_pos as usize) + n + tol < input.len() && out_pos + n < out.len() {
        let nominal = in_pos as usize;
        let start = if first {
            first = false;
            nominal
        } else {
            // Natural continuation of the previous frame.
            let cont = prev_start + hop_out;
            let lo = nominal.saturating_sub(tol);
            let hi = (nominal + tol).min(input.len() - n);
            let mut best = nominal.min(hi);
            let mut best_score = f32::MIN;
            let mut cand = lo;
            while cand <= hi {
                let mut score = 0f32;
                let mut k = 0;
                while k < hop_out {
                    if cont + k < input.len() {
                        score += input[cand + k] * input[cont + k];
                    }
                    k += 4; // subsample for speed
                }
                if score > best_score {
                    best_score = score;
                    best = cand;
                }
                cand += 2;
            }
            best
        };
        for i in 0..n {
            out[out_pos + i] += input[start + i] * window[i];
            norm[out_pos + i] += window[i];
        }
        prev_start = start;
        out_pos += hop_out;
        in_pos += hop_in;
    }
    let end = (out_pos + hop_out).min(out.len());
    out.truncate(end);
    for (o, w) in out.iter_mut().zip(norm.iter()) {
        if *w > 1e-3 {
            *o /= w;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_duration() {
        let sr = 24000;
        let input: Vec<f32> = (0..sr * 2).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let out = time_stretch(&input, sr as u32, 2.0);
        let ratio = out.len() as f32 / input.len() as f32;
        assert!((ratio - 0.5).abs() < 0.05, "ratio {ratio}");
        assert!(out.iter().all(|s| s.abs() <= 1.0));
    }
}
