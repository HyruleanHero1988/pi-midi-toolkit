//! Load microtonal `.scl` scales for First Love from user data.

use std::fs;
use std::path::{Path, PathBuf};

use jambox_core::{parse_love_scl_file, LoveTuning};

use crate::paths::love_tuning_dir;

#[derive(Debug, Clone)]
pub struct LoveSclEntry {
    pub name: String,
    pub path: PathBuf,
}

pub fn list_love_scl_files() -> Vec<LoveSclEntry> {
    let dir = love_tuning_dir();
    let mut out = Vec::new();
    let Ok(read) = fs::read_dir(&dir) else {
        return out;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("scl") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("scale")
            .to_string();
        out.push(LoveSclEntry { name, path });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn load_love_scl(path: &Path) -> Option<LoveTuning> {
    let body = fs::read_to_string(path).ok()?;
    let cents = parse_love_scl_file(&body)?;
    let scl = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    Some(LoveTuning { scl, cents })
}

/// 12-TET reset (clears loaded scale).
pub fn equal_temperament() -> LoveTuning {
    LoveTuning::default()
}