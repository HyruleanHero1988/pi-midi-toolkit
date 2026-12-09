//! User presets (`user-presets/slot-N.json`) — synth/morph plus pad bank.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::phrases::PhraseFile;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetSnapshot {
    pub version: u32,
    pub name: String,
    pub morph: f32,
    pub tone: f32,
    pub level: f32,
    pub attack: f32,
    /// Global ADSR decay (0..1). Missing in older presets → moderate decay.
    #[serde(default = "default_env_decay")]
    pub env_decay: f32,
    /// Global ADSR sustain level (0..1). Missing → 1.0 (legacy AR hold).
    #[serde(default = "default_env_sustain")]
    pub env_sustain: f32,
    pub release: f32,
    #[serde(default)]
    pub morph_a: u16,
    #[serde(default = "default_morph_b")]
    pub morph_b: u16,
    /// Tempo the pad bank was saved at. Needed so second-based events stay in time.
    #[serde(default)]
    pub bpm: Option<f32>,
    /// 16 pad slots. `None` on the vec means an old synth-only preset (leave pads).
    /// `None` inside the vec is an empty pad.
    #[serde(default)]
    pub phrases: Option<Vec<Option<PhraseFile>>>,
    /// Per kit-voice note-repeat slots. `None` = older preset (leave repeats).
    #[serde(default)]
    pub drum_repeat: Option<Vec<u8>>,
    /// Note-repeat latch. `None` = older preset (leave it).
    #[serde(default)]
    pub drum_repeat_lock: Option<bool>,
}

fn default_morph_b() -> u16 {
    1
}

fn default_env_decay() -> f32 {
    0.35
}

fn default_env_sustain() -> f32 {
    1.0
}

impl Default for PresetSnapshot {
    fn default() -> Self {
        Self {
            version: 1,
            name: "INIT".into(),
            morph: 0.5,
            tone: 0.5,
            level: 0.8,
            attack: 0.05,
            env_decay: default_env_decay(),
            env_sustain: default_env_sustain(),
            release: 0.3,
            morph_a: 0,
            morph_b: 1,
            bpm: None,
            phrases: None,
            drum_repeat: None,
            drum_repeat_lock: None,
        }
    }
}

pub fn presets_dir_from_env() -> PathBuf {
    crate::paths::presets_dir()
}

pub fn slot_path(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!("slot-{}.json", slot + 1))
}

fn slot_path_padded(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!("slot-{:02}.json", slot + 1))
}

/// `Ok(None)` when no preset file exists; `Err` on unreadable or corrupt JSON.
pub fn load_slot(dir: &Path, slot: usize) -> Result<Option<PresetSnapshot>, String> {
    let mut read_err = None;
    for path in [slot_path(dir, slot), slot_path_padded(dir, slot)] {
        if !path.is_file() {
            continue;
        }
        let raw = match fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(e) => {
                read_err = Some(format!("read {}: {e}", path.display()));
                continue;
            }
        };
        return serde_json::from_str(&raw)
            .map(Some)
            .map_err(|e| format!("preset corrupt: {e}"));
    }
    if let Some(e) = read_err {
        return Err(e);
    }
    Ok(None)
}

pub fn save_slot(dir: &Path, slot: usize, preset: &PresetSnapshot) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let path = slot_path(dir, slot);
    let body =
        serde_json::to_string_pretty(preset).map_err(|e| format!("encode preset: {e}"))?;
    fs::write(&path, body).map_err(|e| format!("write {}: {e}", path.display()))
}

/// `Ok(true)` when a file was removed; `Ok(false)` when the slot was already empty.
pub fn delete_slot(dir: &Path, slot: usize) -> Result<bool, String> {
    let mut removed = false;
    let mut last_err = None;
    for path in [slot_path(dir, slot), slot_path_padded(dir, slot)] {
        if !path.is_file() {
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => removed = true,
            Err(e) => last_err = Some(format!("delete {}: {e}", path.display())),
        }
    }
    if let Some(e) = last_err {
        return Err(e);
    }
    Ok(removed)
}

pub fn list_occupied(dir: &Path) -> [bool; 8] {
    let mut out = [false; 8];
    for i in 0..8 {
        out[i] = slot_path(dir, i).is_file() || slot_path_padded(dir, i).is_file();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_slot() {
        let dir = std::env::temp_dir().join(format!("pidi-preset-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut p = PresetSnapshot::default();
        p.name = "TEST".into();
        p.morph = 0.25;
        assert!(save_slot(&dir, 0, &p).is_ok());
        let loaded = load_slot(&dir, 0).unwrap().unwrap();
        assert_eq!(loaded.name, "TEST");
        assert!((loaded.morph - 0.25).abs() < 1e-6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn slot_round_trips_full_adsr() {
        let dir = std::env::temp_dir().join(format!("pidi-preset-adsr-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut p = PresetSnapshot::default();
        p.attack = 0.11;
        p.env_decay = 0.22;
        p.env_sustain = 0.33;
        p.release = 0.44;
        assert!(save_slot(&dir, 2, &p).is_ok());
        let loaded = load_slot(&dir, 2).unwrap().unwrap();
        assert!((loaded.attack - 0.11).abs() < 1e-6);
        assert!((loaded.env_decay - 0.22).abs() < 1e-6);
        assert!((loaded.env_sustain - 0.33).abs() < 1e-6);
        assert!((loaded.release - 0.44).abs() < 1e-6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_slot_without_phrases_still_loads() {
        let dir = std::env::temp_dir().join(format!("pidi-preset-old-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            slot_path(&dir, 0),
            r#"{"version":1,"name":"OLD","morph":0.2,"tone":0.3,"level":0.8,"attack":0.1,"release":0.2}"#,
        )
        .unwrap();
        let loaded = load_slot(&dir, 0).unwrap().unwrap();
        assert_eq!(loaded.name, "OLD");
        assert!(loaded.phrases.is_none());
        assert!(loaded.bpm.is_none());
        assert!((loaded.env_decay - default_env_decay()).abs() < 1e-6);
        assert!((loaded.env_sustain - default_env_sustain()).abs() < 1e-6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn slot_round_trips_phrases() {
        use crate::phrases::{self, PhrasePad};
        use jambox_protocol::WireClipEvent;

        let dir = std::env::temp_dir().join(format!("pidi-preset-pads-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut pads = std::array::from_fn(|_| PhrasePad::default());
        pads[0] = PhrasePad {
            empty: false,
            loop_mode: true,
            length_ticks: 1920,
            length_secs: 1.0,
            events: vec![WireClipEvent::midi(0, true, 9, 36, 100)],
            ..PhrasePad::default()
        };
        let mut p = PresetSnapshot::default();
        p.version = 3;
        p.name = "KIT".into();
        p.bpm = Some(126.0);
        p.phrases = Some(phrases::snapshot_bank(&pads, 126.0));
        assert!(save_slot(&dir, 1, &p).is_ok());
        let loaded = load_slot(&dir, 1).unwrap().unwrap();
        assert_eq!(loaded.name, "KIT");
        assert!((loaded.bpm.unwrap() - 126.0).abs() < 1e-6);
        let bank = phrases::bank_from_snapshot(loaded.phrases.as_deref().unwrap(), 126.0);
        assert!(!bank[0].empty);
        assert!(bank[0].loop_mode);
        assert_eq!(bank[0].events[0].note, 36);
        assert!(bank[1].empty);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_slot_returns_err_not_empty() {
        let dir = std::env::temp_dir().join(format!("pidi-preset-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(slot_path(&dir, 0), "{not json").unwrap();
        assert!(load_slot(&dir, 0).unwrap_err().contains("corrupt"));
        let _ = fs::remove_dir_all(&dir);
    }
}
