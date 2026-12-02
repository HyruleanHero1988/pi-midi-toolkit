use std::path::Path;

use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{StandardTagKey, Value};
use symphonia::core::probe::Hint;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TagInfo {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration_secs: Option<f32>,
    pub bpm: Option<f32>,
}

/// Read container tags without full decode.
pub fn read_tags(path: &Path) -> Result<TagInfo, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "wav" {
        return read_wav_tags(path);
    }
    read_symphonia_tags(path)
}

fn read_wav_tags(path: &Path) -> Result<TagInfo, String> {
    let reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let frames = reader.len();
    let rate = spec.sample_rate.max(1);
    let mut info = TagInfo {
        duration_secs: Some(frames as f32 / rate as f32),
        ..Default::default()
    };
    if let Some(title) = path.file_stem().and_then(|s| s.to_str()) {
        info.title = Some(title.to_string());
    }
    Ok(info)
}

fn read_symphonia_tags(path: &Path) -> Result<TagInfo, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &Default::default())
        .map_err(|e| e.to_string())?;
    let mut info = TagInfo::default();
    let mut format = probed.format;
    if let Some(track) = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL)
    {
        if let (Some(frames), Some(rate)) = (track.codec_params.n_frames, track.codec_params.sample_rate) {
            if rate > 0 && frames > 0 {
                info.duration_secs = Some(frames as f32 / rate as f32);
            }
        }
    }
    if let Some(meta) = format.metadata().current() {
        for tag in meta.tags() {
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) => {
                    info.title = string_value(&tag.value);
                }
                Some(StandardTagKey::Artist) | Some(StandardTagKey::AlbumArtist) => {
                    if info.artist.is_none() {
                        info.artist = string_value(&tag.value);
                    }
                }
                Some(StandardTagKey::Bpm) => {
                    info.bpm = float_value(&tag.value);
                }
                _ => {}
            }
        }
    }
    if info.title.is_none() {
        info.title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());
    }
    Ok(info)
}

fn string_value(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Value::SignedInt(i) => Some(i.to_string()),
        Value::UnsignedInt(u) => Some(u.to_string()),
        Value::Float(f) => Some(format!("{f}")),
        Value::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

fn float_value(v: &Value) -> Option<f32> {
    match v {
        Value::Float(f) => Some(*f as f32),
        Value::String(s) => s.trim().parse().ok(),
        Value::SignedInt(i) => Some(*i as f32),
        Value::UnsignedInt(u) => Some(*u as f32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_minimal_wav(path: &std::path::Path) {
        let sample_rate: u32 = 8000;
        let num_samples: u32 = 2000;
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
        w.extend(std::iter::repeat(0u8).take(data_bytes as usize));
        std::fs::write(path, w).unwrap();
    }

    #[test]
    fn tag_fallback_duration_from_wav_header() {
        let dir = crate::test_util::test_temp_dir("tags-wav");
        let path = dir.join("demo.wav");
        write_minimal_wav(&path);
        let tags = read_tags(&path).expect("tags");
        assert!(tags.duration_secs.unwrap() > 0.2);
        assert_eq!(tags.title.as_deref(), Some("demo"));
    }
}