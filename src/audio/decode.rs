//! MP3 decoding (Edge TTS, gTTS) to mono f32 at `SAMPLE_RATE`.

use crate::engines::SAMPLE_RATE;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub fn decode_mp3(bytes: &[u8]) -> anyhow::Result<Vec<f32>> {
    let cursor = std::io::Cursor::new(bytes.to_vec());
    let mss = MediaSourceStream::new(Box::new(cursor), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let probed = symphonia::default::get_probe().format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())?;
    let mut format = probed.format;
    let track = format.default_track().ok_or_else(|| anyhow::anyhow!("no audio track"))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let mut out = Vec::new();
    let mut rate = track.codec_params.sample_rate.unwrap_or(SAMPLE_RATE);
    let mut buf: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(_)) => break,
            Err(symphonia::core::errors::Error::ResetRequired) => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        let ch = spec.channels.count().max(1);
        // One buffer for the whole stream, made again only if a packet is larger.
        if buf.as_ref().is_none_or(|b: &SampleBuffer<f32>| b.capacity() < decoded.capacity() * ch) {
            buf = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        }
        let buf = buf.as_mut().unwrap();
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks(ch) {
            out.push(frame.iter().sum::<f32>() / ch as f32);
        }
    }
    Ok(if rate == SAMPLE_RATE { out } else { resample(&out, rate, SAMPLE_RATE) })
}

/// Crossfade between the MP3 pieces of one chunk (gTTS takes at most 100 characters a request).
pub const PIECE_CROSSFADE_MS: u32 = 120;

/// Decode MP3 pieces and join them into one stretch of audio.
pub fn decode_mp3_pieces<'a>(pieces: impl IntoIterator<Item = &'a [u8]>) -> anyhow::Result<Vec<f32>> {
    let mut out = Vec::new();
    for p in pieces {
        crate::audio::append_crossfade(&mut out, &decode_mp3(p)?, PIECE_CROSSFADE_MS);
    }
    Ok(out)
}

/// Linear resampling (adequate for speech).
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = (input.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * ratio;
            let k = pos as usize;
            let frac = (pos - k as f64) as f32;
            let a = input[k.min(input.len() - 1)];
            let b = input[(k + 1).min(input.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}
