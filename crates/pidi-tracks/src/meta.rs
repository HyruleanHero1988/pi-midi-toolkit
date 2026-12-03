use std::path::{Path, PathBuf};

/// Display metadata for one audio file.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackMeta {
    pub path: PathBuf,
    /// Filename stem when tags are missing.
    pub fallback_title: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    /// Seconds; from container or estimated after decode.
    pub duration_secs: Option<f32>,
    pub bpm: Option<f32>,
}

impl TrackMeta {
    pub fn from_path(path: &Path) -> Self {
        let fallback = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_string();
        Self {
            path: path.to_path_buf(),
            fallback_title: fallback,
            title: None,
            artist: None,
            duration_secs: None,
            bpm: None,
        }
    }

    pub fn display_title(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.fallback_title)
    }

    pub fn display_artist(&self) -> &str {
        self.artist.as_deref().unwrap_or("—")
    }

    pub fn display_duration(&self) -> String {
        match self.duration_secs {
            Some(s) if s.is_finite() && s > 0.0 => format_duration(s),
            _ => "—".into(),
        }
    }

    pub fn display_bpm(&self) -> String {
        match self.bpm {
            Some(b) if b.is_finite() && b > 0.0 => format!("{b:.1}"),
            _ => "—".into(),
        }
    }

    /// One list row: title, artist, duration, BPM — fixed fields for UI layout.
    pub fn list_line(&self) -> String {
        format!(
            "{}  ·  {}  ·  {}  ·  {}",
            clip(self.display_title(), 22),
            clip(self.display_artist(), 14),
            self.display_duration(),
            self.display_bpm()
        )
    }
}

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn format_duration(secs: f32) -> String {
    let total = secs.round() as u32;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}