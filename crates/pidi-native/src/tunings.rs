//! FM microtonal catalog: built-in Scala-style tunings + user `.scl` files.
//!
//! The Settings SCALE picker lists existing [`jambox_core::KAOSS_SCALES`] first,
//! then factory microtonal presets, then anything dropped into
//! [`crate::paths::tunings_dir`].

use std::path::{Path, PathBuf};

use jambox_core::{
    builtin_microtonal_tunings, load_tuning_file, twelve_tet_note_hz, ScaleTuning,
    DEFAULT_TONIC_HZ, DEFAULT_TONIC_MIDI, KAOSS_SCALES,
};

/// One row in the extended SCALE picker.
#[derive(Debug, Clone)]
pub enum ScaleCatalogEntry {
    /// Existing 12-TET scale-lock mode (`KAOSS_SCALES` index).
    Kaoss(usize),
    /// Factory microtonal (19-EDO, Just Major, …).
    Builtin { id: String, tuning: ScaleTuning },
    /// User file under `tunings/`.
    User { id: String, path: PathBuf, tuning: ScaleTuning },
}

impl ScaleCatalogEntry {
    pub fn label(&self) -> String {
        match self {
            Self::Kaoss(i) => KAOSS_SCALES[*i % KAOSS_SCALES.len()].label.to_string(),
            Self::Builtin { tuning, .. } => format!("FM {}", tuning.name),
            Self::User { tuning, .. } => format!("FM {}", tuning.name),
        }
    }

    pub fn id(&self) -> String {
        match self {
            Self::Kaoss(i) => format!("kaoss:{}", KAOSS_SCALES[*i % KAOSS_SCALES.len()].id),
            Self::Builtin { id, .. } | Self::User { id, .. } => id.clone(),
        }
    }
}

/// Full picker list (Kaoss scales + builtins + user files).
pub fn scale_catalog() -> Vec<ScaleCatalogEntry> {
    let mut out = Vec::with_capacity(KAOSS_SCALES.len() + 8);
    for i in 0..KAOSS_SCALES.len() {
        out.push(ScaleCatalogEntry::Kaoss(i));
    }
    for tuning in builtin_microtonal_tunings() {
        let id = format!("builtin:{}", slug(&tuning.name));
        out.push(ScaleCatalogEntry::Builtin { id, tuning });
    }
    let dir = crate::paths::tunings_dir();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| {
                        let e = e.to_ascii_lowercase();
                        e == "scl" || e == "txt" || e == "cents"
                    })
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        for path in files {
            match load_tuning_file(&path) {
                Ok(tuning) => {
                    let stem = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("user");
                    let id = format!("user:{}", slug(stem));
                    out.push(ScaleCatalogEntry::User { id, path, tuning });
                }
                Err(err) => {
                    tracing::warn!(path = %path.display(), %err, "skip bad tuning file");
                }
            }
        }
    }
    out
}

fn slug(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

/// Bake a MIDI→Hz table for an entry. Kaoss modes return stock 12-TET.
pub fn note_hz_for_entry(entry: &ScaleCatalogEntry) -> [f32; 128] {
    match entry {
        ScaleCatalogEntry::Kaoss(_) => twelve_tet_note_hz(),
        ScaleCatalogEntry::Builtin { tuning, .. } | ScaleCatalogEntry::User { tuning, .. } => {
            // Degree-per-key around middle C; A4 still lands near 440 in 12-TET
            // builtins that use equal temperament of N.
            tuning.bake_note_hz(DEFAULT_TONIC_MIDI, DEFAULT_TONIC_HZ)
        }
    }
}

/// Resolve a persisted tuning id against the current catalog.
pub fn find_entry_by_id(id: &str) -> Option<ScaleCatalogEntry> {
    if id.is_empty() || id == "kaoss:off" || id.starts_with("kaoss:") {
        return None;
    }
    scale_catalog().into_iter().find(|e| e.id() == id)
}

/// Ensure the tunings folder exists (and optionally seed a sample `.scl`).
pub fn ensure_tunings_dir() -> PathBuf {
    let dir = crate::paths::tunings_dir();
    let _ = std::fs::create_dir_all(&dir);
    seed_sample_scl(&dir);
    dir
}

fn seed_sample_scl(dir: &Path) {
    let path = dir.join("19edo.scl");
    if path.exists() {
        return;
    }
    let body = "\
! 19edo.scl
19-tone equal temperament
19
!
 63.15789
 126.31579
 189.47368
 252.63158
 315.78947
 378.94737
 442.10526
 505.26316
 568.42105
 631.57895
 694.73684
 757.89474
 821.05263
 884.21053
 947.36842
 1010.52632
 1073.68421
 1136.84211
 2/1
";
    let _ = std::fs::write(path, body);
}

#[cfg(test)]
mod tests {
    use super::ScaleCatalogEntry;
    use super::{note_hz_for_entry, scale_catalog};
    use jambox_core::twelve_tet_note_hz;

    #[test]
    fn catalog_starts_with_kaoss_off() {
        let cat = scale_catalog();
        assert!(matches!(cat[0], ScaleCatalogEntry::Kaoss(0)));
        assert!(cat.iter().any(|e| matches!(e, ScaleCatalogEntry::Builtin { .. })));
    }

    #[test]
    fn builtin_hz_differs_from_twelve_tet() {
        let cat = scale_catalog();
        let micro = cat
            .iter()
            .find(|e| matches!(e, ScaleCatalogEntry::Builtin { .. }))
            .unwrap();
        let a = note_hz_for_entry(micro);
        let b = twelve_tet_note_hz();
        // MIDI 61 is +1 degree: 19-EDO step ≠ 100 cents.
        assert!((a[61] - b[61]).abs() > 0.5);
    }
}
