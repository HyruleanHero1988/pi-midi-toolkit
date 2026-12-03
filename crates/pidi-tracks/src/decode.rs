use std::path::Path;

use symphonia::core::audio::AudioBufferRef;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::probe::Hint;
use symphonia::core::audio::SampleBuffer;

/// Jambox / PiDI engine rate — decode resamples to this when needed.
pub const ENGINE_SAMPLE_RATE: u32 = 48_000;

#[derive(Debug, Clone)]
pub struct DecodedTrack {
    /// Interleaved stereo float PCM at [`ENGINE_SAMPLE_RATE`].
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_secs: f32,
}

pub fn decode_to_pcm(path: &Path, target_rate: u32) -> Result<DecodedTrack, String> {
    decode_to_pcm_limited(path, target_rate, None)
}

/// Optional max seconds (for short previews).
pub fn decode_to_pcm_limited(
    path: &Path,
    target_rate: u32,
    max_secs: Option<f32>,
) -> Result<DecodedTrack, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "wav" {
        return decode_wav_file(path, target_rate, max_secs);
    }
    decode_with_symphonia(path, target_rate, max_secs)
}

fn decode_wav_file(
    path: &Path,
    target_rate: u32,
    max_secs: Option<f32>,
) -> Result<DecodedTrack, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let src_rate = spec.sample_rate;
    let channels = spec.channels.max(1);
    let max_samples = max_secs.map(|s| (s * src_rate as f32 * channels as f32) as u32);
    let mut flat: Vec<f32> = Vec::new();
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for s in reader.samples::<f32>().flatten() {
                flat.push(s);
                if max_samples.is_some_and(|m| flat.len() as u32 >= m) {
                    break;
                }
            }
        }
        hound::SampleFormat::Int => {
            let scale = 1.0 / i16::MAX as f32;
            for s in reader.samples::<i16>().flatten() {
                flat.push(s as f32 * scale);
                if max_samples.is_some_and(|m| flat.len() as u32 >= m) {
                    break;
                }
            }
        }
    }
    let mut out = Vec::new();
    interleave_and_resample(
        &flat,
        channels,
        src_rate,
        target_rate,
        &mut out,
        max_secs.map(|s| (s * target_rate as f32) as usize),
    );
    let duration_secs = out.len() as f32 / (2.0 * target_rate as f32);
    Ok(DecodedTrack {
        samples: out,
        sample_rate: target_rate,
        channels: 2,
        duration_secs,
    })
}

fn decode_with_symphonia(
    path: &Path,
    target_rate: u32,
    max_secs: Option<f32>,
) -> Result<DecodedTrack, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &Default::default())
        .map_err(|e| e.to_string())?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL)
        .ok_or_else(|| "no default audio track".to_string())?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| e.to_string())?;
    let channels = track.codec_params.channels.map(|c| c.count() as u16).unwrap_or(2);
    let src_rate = track.codec_params.sample_rate.unwrap_or(target_rate);

    let mut decoded_src: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::ResetRequired) => continue,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(_) => break,
        };
        if packet.track_id() != track_id as u32 {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                append_buffer(&buf, &mut decoded_src);
                if max_secs.is_some_and(|m| {
                    let frames = decoded_src.len() / channels.max(1) as usize;
                    frames as f32 / src_rate as f32 >= m
                }) {
                    break;
                }
            }
            Err(Error::IoError(_)) => break,
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        }
    }

    let mut out = Vec::new();
    interleave_and_resample(
        &decoded_src,
        channels.max(1),
        src_rate,
        target_rate,
        &mut out,
        max_secs.map(|s| (s * target_rate as f32) as usize),
    );
    let duration_secs = out.len() as f32 / (2.0 * target_rate as f32);
    Ok(DecodedTrack {
        samples: out,
        sample_rate: target_rate,
        channels: 2,
        duration_secs,
    })
}

fn append_buffer(buf: &AudioBufferRef<'_>, out: &mut Vec<f32>) {
    let spec = *buf.spec();
    let cap = buf.capacity() as u64;
    let mut sample_buf = SampleBuffer::<f32>::new(cap, spec);
    sample_buf.copy_interleaved_ref(buf.clone());
    out.extend_from_slice(sample_buf.samples());
}

fn interleave_and_resample(
    flat: &[f32],
    channels: u16,
    src_rate: u32,
    dst_rate: u32,
    out: &mut Vec<f32>,
    max_frames: Option<usize>,
) {
    let ch = channels.max(1) as usize;
    if flat.is_empty() {
        return;
    }
    let src_frames = flat.len() / ch;
    let ratio = dst_rate as f64 / src_rate.max(1) as f64;
    let mut dst_frames = ((src_frames as f64) * ratio).ceil() as usize;
    if let Some(m) = max_frames {
        dst_frames = dst_frames.min(m);
    }
    for i in 0..dst_frames {
        let src_pos = (i as f64 / ratio).min((src_frames.saturating_sub(1)) as f64);
        let i0 = src_pos.floor() as usize;
        let i1 = (i0 + 1).min(src_frames.saturating_sub(1));
        let frac = (src_pos - i0 as f64) as f32;
        let l0 = flat.get(i0 * ch).copied().unwrap_or(0.0);
        let l1 = flat.get(i1 * ch).copied().unwrap_or(0.0);
        let left = l0 + (l1 - l0) * frac;
        let right = if ch >= 2 {
            let r0 = flat.get(i0 * ch + 1).copied().unwrap_or(left);
            let r1 = flat.get(i1 * ch + 1).copied().unwrap_or(left);
            r0 + (r1 - r0) * frac
        } else {
            left
        };
        out.push(left);
        out.push(right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::is_audio_file;

    fn minimal_wav_bytes() -> Vec<u8> {
        let sample_rate: u32 = 8000;
        let num_samples: u32 = 800;
        let data_bytes = num_samples * 2;
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&sample_rate.to_le_bytes());
        w.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..num_samples {
            let v = ((i % 100) as i16).saturating_mul(100);
            w.extend_from_slice(&v.to_le_bytes());
        }
        w
    }

    #[test]
    fn decodes_wav_to_stereo_48k() {
        let dir = crate::test_util::test_temp_dir("decode-wav");
        let path = dir.join("tone.wav");
        std::fs::write(&path, minimal_wav_bytes()).unwrap();
        assert!(is_audio_file(&path));
        let decoded = decode_to_pcm(&path, ENGINE_SAMPLE_RATE).expect("decode");
        assert_eq!(decoded.sample_rate, ENGINE_SAMPLE_RATE);
        assert_eq!(decoded.channels, 2);
        assert!(decoded.samples.len() >= ENGINE_SAMPLE_RATE as usize / 5);
        assert!(decoded.duration_secs > 0.05);
    }

    #[test]
    fn preview_limit_shortens_output() {
        let dir = crate::test_util::test_temp_dir("decode-limit");
        let path = dir.join("tone.wav");
        std::fs::write(&path, minimal_wav_bytes()).unwrap();
        let full = decode_to_pcm(&path, ENGINE_SAMPLE_RATE).unwrap();
        let short = decode_to_pcm_limited(&path, ENGINE_SAMPLE_RATE, Some(0.05)).unwrap();
        assert!(short.samples.len() < full.samples.len());
    }
}