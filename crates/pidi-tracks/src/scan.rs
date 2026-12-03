use std::fs;
use std::path::{Path, PathBuf};

use crate::meta::TrackMeta;
use crate::tags::read_tags;

const AUDIO_EXT: &[&str] = &["wav", "flac", "mp3"];

/// One row in a browsable directory listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseKind {
    Parent,
    Directory,
    Track,
}

#[derive(Debug, Clone)]
pub struct BrowseEntry {
    pub kind: BrowseKind,
    pub path: PathBuf,
    pub name: String,
    pub meta: Option<TrackMeta>,
}

pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXT.iter().any(|x| e.eq_ignore_ascii_case(x)))
        .unwrap_or(false)
}

/// Flat list of audio files in one directory (non-recursive).
pub fn list_audio_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_audio_file(p))
        .collect();
    out.sort_by_key(|p| {
        p.file_name()
            .map(|n| n.to_ascii_lowercase())
            .unwrap_or_default()
    });
    out
}

/// Directory browser entries: `..`, subfolders, then audio files with tags.
pub fn scan_directory(dir: &Path, include_parent: bool) -> Vec<BrowseEntry> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            dirs.push(p);
        } else if is_audio_file(&p) {
            files.push(p);
        }
    }
    dirs.sort_by_key(|p| p.file_name().unwrap_or_default().to_ascii_lowercase());
    files.sort_by_key(|p| p.file_name().unwrap_or_default().to_ascii_lowercase());

    let mut out = Vec::new();
    if include_parent {
        if let Some(parent) = dir.parent() {
            out.push(BrowseEntry {
                kind: BrowseKind::Parent,
                path: parent.to_path_buf(),
                name: "..".into(),
                meta: None,
            });
        }
    }
    for p in dirs {
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_string();
        out.push(BrowseEntry {
            kind: BrowseKind::Directory,
            path: p,
            name,
            meta: None,
        });
    }
    for p in files {
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_string();
        let mut meta = TrackMeta::from_path(&p);
        if let Ok(tags) = read_tags(&p) {
            meta.title = tags.title.or_else(|| Some(meta.fallback_title.clone()));
            meta.artist = tags.artist;
            meta.duration_secs = tags.duration_secs;
            meta.bpm = tags.bpm;
        }
        out.push(BrowseEntry {
            kind: BrowseKind::Track,
            path: p,
            name,
            meta: Some(meta),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn lists_and_sorts_audio_extensions() {
        let dir = crate::test_util::test_temp_dir("scan-ext");
        fs::write(dir.join("b.mp3"), b"id3").unwrap();
        fs::write(dir.join("a.WAV"), b"RIFF").unwrap();
        fs::write(dir.join("note.txt"), b"x").unwrap();
        let names: Vec<_> = list_audio_files(&dir)
            .iter()
            .filter_map(|p| p.file_name()?.to_str().map(String::from))
            .collect();
        assert_eq!(names, vec!["a.WAV", "b.mp3"]);
    }

    #[test]
    fn scan_puts_parent_dirs_then_files() {
        let root = crate::test_util::test_temp_dir("scan-dir");
        let sub = root.join("sets");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("t1.flac"), b"fLaC").unwrap();
        let kid = sub.join("deep");
        fs::create_dir(&kid).unwrap();
        let entries = scan_directory(&sub, true);
        assert!(entries.first().map(|e| e.kind == BrowseKind::Parent).unwrap_or(false));
        assert!(entries.iter().any(|e| e.kind == BrowseKind::Directory && e.name == "deep"));
        assert!(entries.iter().any(|e| e.kind == BrowseKind::Track));
    }
}