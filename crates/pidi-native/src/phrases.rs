//! Phrase pad files (`pad-01.json` … `pad-16.json`) — same on-disk shape as the old kiosk.

use std::fs;
use std::path::{Path, PathBuf};

use jambox_protocol::WireClipEvent;
use serde::{Deserialize, Serialize};

/// Ticks per quarter note — must match `jambox_core::PPQ`.
pub const PPQ: u32 = 960;
pub const PHRASE_GAIN_STEP: f32 = 0.1;

#[derive(Debug, Clone)]
pub struct PhrasePad {
    pub empty: bool,
    pub loop_mode: bool,
    pub length_ticks: u32,
    pub length_secs: f64,
    pub events: Vec<WireClipEvent>,
    pub gain: f32,
    pub voice_locked: bool,
    /// Melody notes use the FM engine when true (captured at write / voice lock).
    pub fm: bool,
    pub dx7: bool,
    pub love: bool,
    /// Optional user label; empty falls back to the slot id (A1…B8).
    pub name: String,
    pub morph_a: u16,
    pub morph_b: u16,
    pub morph: f32,
    pub out_channel: i8, // -1 = as recorded
    pub local_synth: bool,
    /// Brightness captured when the take was written. Live tone does not follow.
    pub tone: f32,
    pub fx_drive: f32,
    pub fx_delay_mix: f32,
    pub fx_reverb_mix: f32,
    pub fx_flanger_mix: f32,
    pub fx_chorus_mix: f32,
    pub fx_phaser_mix: f32,
    /// DRIFT slider captured with the take. `None` follows the live slider.
    pub release_drift: Option<f32>,
}

impl Default for PhrasePad {
    fn default() -> Self {
        Self {
            empty: true,
            loop_mode: false,
            length_ticks: 0,
            length_secs: 0.0,
            events: Vec::new(),
            gain: 1.0,
            voice_locked: false,
            fm: false,
            dx7: false,
            love: false,
            name: String::new(),
            morph_a: 0,
            morph_b: 1,
            morph: 0.5,
            out_channel: -1,
            local_synth: true,
            tone: 1.0,
            fx_drive: 0.0,
            fx_delay_mix: 0.0,
            fx_reverb_mix: 0.0,
            fx_flanger_mix: 0.0,
            fx_chorus_mix: 0.0,
            fx_phaser_mix: 0.0,
            release_drift: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhraseFile {
    #[serde(default = "version_default")]
    version: u32,
    #[serde(default)]
    length: f64,
    #[serde(default)]
    trigger_mode: String,
    #[serde(default)]
    voice_mode: String,
    /// Melody engine for this take. Absent in older pads → wavetable.
    #[serde(default)]
    fm: bool,
    #[serde(default)]
    dx7: bool,
    #[serde(default)]
    love: bool,
    /// User-chosen pad label. Absent/empty → slot id only.
    #[serde(default)]
    name: String,
    #[serde(default)]
    morph_a: String,
    #[serde(default)]
    morph_b: String,
    #[serde(default)]
    morph: f32,
    #[serde(default = "out_channel_default")]
    out_channel: i8,
    #[serde(default = "true_default")]
    local_synth: bool,
    #[serde(default = "gain_default")]
    gain: f32,
    #[serde(default = "tone_default")]
    tone: f32,
    #[serde(default)]
    fx_drive: f32,
    #[serde(default)]
    fx_delay_mix: f32,
    #[serde(default)]
    fx_reverb_mix: f32,
    #[serde(default)]
    fx_flanger_mix: f32,
    #[serde(default)]
    fx_chorus_mix: f32,
    #[serde(default)]
    fx_phaser_mix: f32,
    /// DRIFT slider captured with the take. Absent follows the live slider.
    #[serde(default)]
    release_drift: Option<f32>,
    #[serde(default)]
    events: Vec<FileEvent>,
}

fn version_default() -> u32 {
    6
}
fn out_channel_default() -> i8 {
    -1
}
fn true_default() -> bool {
    true
}
fn gain_default() -> f32 {
    1.0
}
fn tone_default() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEvent {
    t: f64,
    on: bool,
    channel: u8,
    note: u8,
    #[serde(default)]
    velocity: u8,
}

pub fn phrases_dir_from_env() -> PathBuf {
    crate::paths::phrases_dir()
}

pub fn pad_path(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!("pad-{:02}.json", index + 1))
}

pub fn load_bank(dir: &Path, bpm: f32) -> [PhrasePad; 16] {
    let mut out = std::array::from_fn(|_| PhrasePad::default());
    for i in 0..16 {
        out[i] = load_pad(&pad_path(dir, i), bpm).unwrap_or_default();
    }
    out
}

pub fn load_pad(path: &Path, bpm: f32) -> Option<PhrasePad> {
    let raw = fs::read_to_string(path).ok()?;
    let file: PhraseFile = serde_json::from_str(&raw).ok()?;
    Some(pad_from_file(&file, bpm))
}

pub fn pad_from_file(file: &PhraseFile, bpm: f32) -> PhrasePad {
    let bpm = bpm.max(1.0);
    let gain = file.gain.clamp(0.1, 2.0);
    let mut events: Vec<WireClipEvent> = file
        .events
        .iter()
        .map(|e| {
            WireClipEvent::midi(
                seconds_to_ticks(e.t, bpm),
                e.on,
                e.channel & 0x0f,
                e.note & 0x7f,
                e.velocity.min(127),
            )
        })
        .collect();
    events.sort_by_key(|e| e.tick);
    let length_secs = if file.length > 0.0 {
        file.length
    } else {
        file.events.iter().map(|e| e.t).fold(0.0_f64, f64::max) + 0.05
    };
    let length_ticks = seconds_to_ticks(length_secs, bpm);
    let empty = events.is_empty() || length_ticks == 0;
    PhrasePad {
        empty,
        loop_mode: file.trigger_mode.eq_ignore_ascii_case("loop"),
        length_ticks,
        length_secs,
        events,
        gain,
        voice_locked: file.voice_mode.eq_ignore_ascii_case("locked"),
        fm: file.fm,
        dx7: file.dx7,
        love: file.love,
        name: clean_pad_name(&file.name),
        morph_a: file.morph_a.parse().unwrap_or(0),
        morph_b: file.morph_b.parse().unwrap_or(1),
        morph: file.morph.clamp(0.0, 1.0),
        out_channel: file.out_channel.clamp(-1, 15),
        local_synth: file.local_synth,
        tone: file.tone.clamp(0.0, 1.0),
        fx_drive: file.fx_drive.clamp(0.0, 1.0),
        fx_delay_mix: file.fx_delay_mix.clamp(0.0, 1.0),
        fx_reverb_mix: file.fx_reverb_mix.clamp(0.0, 1.0),
        fx_flanger_mix: file.fx_flanger_mix.clamp(0.0, 1.0),
        fx_chorus_mix: file.fx_chorus_mix.clamp(0.0, 1.0),
        fx_phaser_mix: file.fx_phaser_mix.clamp(0.0, 1.0),
        release_drift: file.release_drift.map(|v| v.clamp(0.0, 1.0)),
    }
}

pub fn file_from_pad(pad: &PhrasePad, bpm: f32) -> PhraseFile {
    let bpm = bpm.max(1.0);
    // Velocities stay as recorded; MIX / V± send `clip_gain` instead of rewriting MIDI.
    let events: Vec<FileEvent> = pad
        .events
        .iter()
        .map(|e| FileEvent {
            t: ticks_to_seconds(e.tick, bpm),
            on: e.on,
            channel: e.channel,
            note: e.note,
            velocity: e.velocity,
        })
        .collect();
    PhraseFile {
        version: 6,
        length: if pad.length_secs > 0.0 {
            pad.length_secs
        } else {
            ticks_to_seconds(pad.length_ticks, bpm)
        },
        trigger_mode: if pad.loop_mode {
            "loop".into()
        } else {
            "oneshot".into()
        },
        voice_mode: if pad.voice_locked {
            "locked".into()
        } else {
            "follow".into()
        },
        fm: pad.fm,
        dx7: pad.dx7,
        love: pad.love,
        name: clean_pad_name(&pad.name),
        morph_a: pad.morph_a.to_string(),
        morph_b: pad.morph_b.to_string(),
        morph: pad.morph,
        out_channel: pad.out_channel,
        local_synth: pad.local_synth,
        gain: pad.gain.clamp(0.1, 2.0),
        tone: pad.tone.clamp(0.0, 1.0),
        fx_drive: pad.fx_drive.clamp(0.0, 1.0),
        fx_delay_mix: pad.fx_delay_mix.clamp(0.0, 1.0),
        fx_reverb_mix: pad.fx_reverb_mix.clamp(0.0, 1.0),
        fx_flanger_mix: pad.fx_flanger_mix.clamp(0.0, 1.0),
        fx_chorus_mix: pad.fx_chorus_mix.clamp(0.0, 1.0),
        fx_phaser_mix: pad.fx_phaser_mix.clamp(0.0, 1.0),
        release_drift: pad.release_drift.map(|v| v.clamp(0.0, 1.0)),
        events,
    }
}

/// Occupied pads as `Some`, empty slots as `None`. Always 16 entries.
pub fn snapshot_bank(pads: &[PhrasePad; 16], bpm: f32) -> Vec<Option<PhraseFile>> {
    pads.iter()
        .map(|pad| {
            if pad.empty {
                None
            } else {
                Some(file_from_pad(pad, bpm))
            }
        })
        .collect()
}

pub fn bank_from_snapshot(files: &[Option<PhraseFile>], bpm: f32) -> [PhrasePad; 16] {
    let mut out = std::array::from_fn(|_| PhrasePad::default());
    for (i, slot) in files.iter().take(16).enumerate() {
        if let Some(file) = slot {
            out[i] = pad_from_file(file, bpm);
        }
    }
    out
}

pub fn persist_bank(dir: &Path, pads: &[PhrasePad; 16], bpm: f32) -> bool {
    let mut ok = true;
    for i in 0..16 {
        if pads[i].empty {
            ok &= delete_pad(dir, i);
        } else {
            ok &= save_pad(dir, i, &pads[i], bpm);
        }
    }
    ok
}

pub fn save_pad(dir: &Path, index: usize, pad: &PhrasePad, bpm: f32) -> bool {
    if let Err(err) = fs::create_dir_all(dir) {
        tracing::warn!(%err, "phrases: mkdir failed");
        return false;
    }
    let file = file_from_pad(pad, bpm);
    let path = pad_path(dir, index);
    match serde_json::to_string_pretty(&file) {
        Ok(body) => fs::write(path, body + "\n").is_ok(),
        Err(_) => false,
    }
}

pub fn delete_pad(dir: &Path, index: usize) -> bool {
    let path = pad_path(dir, index);
    if path.is_file() {
        fs::remove_file(path).is_ok()
    } else {
        true
    }
}

/// Build a pad from wire clip events (SEQ → PAD, live record).
pub fn from_wire(
    events: Vec<WireClipEvent>,
    length_ticks: u32,
    bpm: f32,
    loop_mode: bool,
) -> PhrasePad {
    let bpm = bpm.max(1.0);
    let length_ticks = length_ticks.max(1);
    let mut events = events;
    events.sort_by_key(|e| e.tick);
    let empty = events.is_empty();
    PhrasePad {
        empty,
        loop_mode,
        length_ticks,
        length_secs: ticks_to_seconds(length_ticks, bpm),
        events,
        ..PhrasePad::default()
    }
}

pub fn seconds_to_ticks(seconds: f64, bpm: f32) -> u32 {
    let beats = seconds.max(0.0) * (f64::from(bpm) / 60.0);
    (beats * f64::from(PPQ)).round().clamp(0.0, u32::MAX as f64) as u32
}

pub fn ticks_to_seconds(ticks: u32, bpm: f32) -> f64 {
    let beats = f64::from(ticks) / f64::from(PPQ);
    beats * (60.0 / f64::from(bpm.max(1.0)))
}

pub fn scale_velocity(vel: u8, gain: f32) -> u8 {
    if vel == 0 {
        return 0;
    }
    ((f32::from(vel) * gain.clamp(0.1, 2.0)).round() as u32).clamp(1, 127) as u8
}

pub fn pad_label(cell: usize) -> String {
    let c = cell.min(15);
    let bank = if c < 8 { 'A' } else { 'B' };
    format!("{}{}", bank, (c % 8) + 1)
}

/// Sanitize a user pad name. Empty is allowed (slot id is shown instead).
pub fn clean_pad_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        let c = ch.to_ascii_uppercase();
        if c.is_ascii_alphanumeric() || c == ' ' || c == '-' {
            if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
                continue;
            }
            out.push(c);
            if out.len() >= 12 {
                break;
            }
        }
    }
    out.trim().to_string()
}

/// Slot id, or `A1 NAME` when the pad has a user label.
pub fn pad_title(cell: usize, pad: &PhrasePad) -> String {
    let slot = pad_label(cell);
    if pad.name.is_empty() {
        slot
    } else {
        format!("{slot} {}", pad.name)
    }
}

/// Factory MPK pad notes start at 36.
pub const PHRASE_PAD_BASE: u8 = 36;

/// Screen 4×4 order (top→bottom): A1–A4, A5–A8, B1–B4, B5–B8.
/// Pad labels stay on these cells; A6/B6 swap only the drum *noise*
/// via [`jambox_core::drum_model_for_note`] (notes 37↔45).
pub const PHRASE_GRID_CELLS: [usize; 16] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
];

/// Phrase cell 0..15 → factory MPK note (row-swapped to match the screen).
pub fn mpk_note_for_phrase_cell(cell: usize) -> u8 {
    midi_core::mpk_note_for_phrase_cell(cell)
}

/// Phrase cell 0..15 for the live controller (MPK row-swap, SMK 4×4, …).
pub fn note_for_phrase_cell(profile: &midi_core::ControllerProfile, cell: usize) -> u8 {
    profile.note_for_phrase_cell(cell)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn seconds_to_ticks_at_120_bpm() {
        assert_eq!(seconds_to_ticks(0.5, 120.0), 960);
    }

    #[test]
    fn mpk_note_row_swap_matches_tk() {
        assert_eq!(mpk_note_for_phrase_cell(0), 40);
        assert_eq!(mpk_note_for_phrase_cell(4), 36);
        assert_eq!(pad_label(0), "A1");
    }

    #[test]
    fn loads_pad_json() {
        let dir = std::env::temp_dir().join(format!("pidi-phrase-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pad-01.json");
        let mut f = fs::File::create(&path).unwrap();
        write!(
            f,
            r#"{{"version":4,"length":1.0,"trigger_mode":"loop","events":[
              {{"t":0.0,"on":true,"channel":9,"note":36,"velocity":100}},
              {{"t":0.25,"on":false,"channel":9,"note":36,"velocity":0}}
            ]}}"#
        )
        .unwrap();
        let pad = load_pad(&path, 120.0).unwrap();
        assert!(!pad.empty);
        assert!(pad.loop_mode);
        assert_eq!(pad.events.len(), 2);
        assert_eq!(pad.events[0].note, 36);
        assert_eq!(pad.length_ticks, 1920);
        assert!(save_pad(&dir, 0, &pad, 120.0));
        let round = load_pad(&path, 120.0).unwrap();
        assert_eq!(round.events.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pad_gain_is_metadata_not_velocity() {
        let dir = std::env::temp_dir().join(format!("pidi-phrase-gain-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut pad = PhrasePad {
            empty: false,
            length_ticks: 1920,
            length_secs: 1.0,
            events: vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 100,
                ..Default::default()
            }],
            gain: 2.0,
            ..PhrasePad::default()
        };
        pad.empty = false;
        assert!(save_pad(&dir, 0, &pad, 120.0));
        let loaded = load_pad(&pad_path(&dir, 0), 120.0).unwrap();
        assert!((loaded.gain - 2.0).abs() < 1e-6);
        assert_eq!(loaded.events[0].velocity, 100);
        assert_eq!(scale_velocity(64, 2.0), 127);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_wire_round_trips_length() {
        let pad = from_wire(
            vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
                ..Default::default()
            }],
            1920,
            120.0,
            true,
        );
        assert!((pad.length_secs - 1.0).abs() < 0.001);
        assert!(pad.loop_mode);
    }

    #[test]
    fn pad_tone_round_trips() {
        let dir = std::env::temp_dir().join(format!("pidi-phrase-tone-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut pad = from_wire(
            vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 36,
                velocity: 100,
                ..Default::default()
            }],
            1920,
            120.0,
            true,
        );
        pad.tone = 0.25;
        assert!(save_pad(&dir, 0, &pad, 120.0));
        let loaded = load_pad(&pad_path(&dir, 0), 120.0).unwrap();
        assert!((loaded.tone - 0.25).abs() < 1e-6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pad_voice_fx_round_trips() {
        let dir = std::env::temp_dir().join(format!("pidi-phrase-fx-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut pad = from_wire(
            vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 36,
                velocity: 100,
                ..Default::default()
            }],
            1920,
            120.0,
            true,
        );
        pad.voice_locked = true;
        pad.morph_a = 2;
        pad.morph_b = 3;
        pad.morph = 0.4;
        pad.fx_drive = 0.1;
        pad.fx_delay_mix = 0.5;
        pad.fx_reverb_mix = 0.3;
        pad.fx_flanger_mix = 0.2;
        assert!(save_pad(&dir, 0, &pad, 120.0));
        let loaded = load_pad(&pad_path(&dir, 0), 120.0).unwrap();
        assert!(loaded.voice_locked);
        assert_eq!(loaded.morph_a, 2);
        assert!((loaded.fx_delay_mix - 0.5).abs() < 1e-6);
        assert!((loaded.fx_flanger_mix - 0.2).abs() < 1e-6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pad_fm_and_name_round_trips_and_old_files_default() {
        let dir = std::env::temp_dir().join(format!("pidi-phrase-fm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut pad = from_wire(
            vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 36,
                velocity: 100,
                ..Default::default()
            }],
            1920,
            120.0,
            true,
        );
        pad.fm = true;
        pad.name = "BASS FM".into();
        assert!(save_pad(&dir, 0, &pad, 120.0));
        let loaded = load_pad(&pad_path(&dir, 0), 120.0).unwrap();
        assert!(loaded.fm);
        assert_eq!(loaded.name, "BASS FM");
        assert_eq!(pad_title(0, &loaded), "A1 BASS FM");
        let old: PhraseFile = serde_json::from_str(
            r#"{"version":4,"length":1.0,"events":[{"t":0.0,"on":true,"channel":0,"note":60,"velocity":100}]}"#,
        )
        .unwrap();
        let legacy = pad_from_file(&old, 120.0);
        assert!(!legacy.fm);
        assert!(legacy.name.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pad_drift_round_trips_and_old_files_follow_live() {
        let dir = std::env::temp_dir().join(format!("pidi-phrase-drift-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut pad = from_wire(
            vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 100,
                ..Default::default()
            }],
            1920,
            120.0,
            true,
        );
        assert!(pad.release_drift.is_none());
        pad.release_drift = Some(0.8);
        assert!(save_pad(&dir, 0, &pad, 120.0));
        let loaded = load_pad(&pad_path(&dir, 0), 120.0).unwrap();
        assert!((loaded.release_drift.unwrap() - 0.8).abs() < 1e-6);
        let old: PhraseFile = serde_json::from_str(
            r#"{"version":4,"length":1.0,"events":[{"t":0.0,"on":true,"channel":0,"note":60,"velocity":100}]}"#,
        )
        .unwrap();
        assert!(pad_from_file(&old, 120.0).release_drift.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_bank_keeps_empty_slots() {
        let mut pads = std::array::from_fn(|_| PhrasePad::default());
        pads[2] = from_wire(
            vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 90,
                ..Default::default()
            }],
            1920,
            120.0,
            true,
        );
        let snap = snapshot_bank(&pads, 120.0);
        assert_eq!(snap.len(), 16);
        assert!(snap[0].is_none());
        assert!(snap[2].is_some());
        let restored = bank_from_snapshot(&snap, 120.0);
        assert!(restored[0].empty);
        assert!(!restored[2].empty);
        assert_eq!(restored[2].events[0].note, 60);
    }

    #[test]
    fn persist_bank_deletes_pads_missing_from_the_snapshot() {
        let dir = std::env::temp_dir().join(format!("pidi-preset-wipe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let leftover = from_wire(
            vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 64,
                velocity: 80,
                ..Default::default()
            }],
            1920,
            120.0,
            false,
        );
        assert!(save_pad(&dir, 4, &leftover, 120.0));
        assert!(pad_path(&dir, 4).is_file());

        let mut pads = std::array::from_fn(|_| PhrasePad::default());
        pads[0] = from_wire(
            vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
                ..Default::default()
            }],
            1920,
            120.0,
            true,
        );
        let snap = snapshot_bank(&pads, 120.0);
        assert!(snap[4].is_none());
        let restored = bank_from_snapshot(&snap, 120.0);
        assert!(restored[4].empty);
        assert!(persist_bank(&dir, &restored, 120.0));
        assert!(
            !pad_path(&dir, 4).is_file(),
            "unpopulated preset slots must wipe live pads"
        );
        assert!(pad_path(&dir, 0).is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
