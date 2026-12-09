//! Finger-drumming practice UI state + session log (minutes / best scores).

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use jambox_core::{
    practice_preset, PracticeSubdivision, PRACTICE_DEFAULT_BPM, PRACTICE_DEFAULT_CLICK_VOLUME,
    PRACTICE_DEFAULT_COUNT_IN, PRACTICE_PRESET_COUNT, PRACTICE_PRESETS,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct PracticeUi {
    pub bpm: f32,
    pub subdivision: PracticeSubdivision,
    pub click_volume: f32,
    pub count_in_bars: u8,
    pub preset: u8,
    pub running: bool,
    /// Wall-clock start of the current running session (for minutes practiced).
    session_started: Option<Instant>,
    /// Accumulated practice seconds this process (flushed to log on stop).
    pub session_secs: f32,
    /// Last `loops_completed` seen from engine status (for score logging).
    pub last_loops_seen: u32,
    pub log: PracticeLog,
}

impl Default for PracticeUi {
    fn default() -> Self {
        Self::new()
    }
}

impl PracticeUi {
    pub fn new() -> Self {
        let mut ui = Self {
            bpm: PRACTICE_DEFAULT_BPM,
            subdivision: PracticeSubdivision::Quarter,
            click_volume: PRACTICE_DEFAULT_CLICK_VOLUME,
            count_in_bars: PRACTICE_DEFAULT_COUNT_IN,
            preset: 0,
            running: false,
            session_started: None,
            session_secs: 0.0,
            last_loops_seen: 0,
            log: PracticeLog::load(),
        };
        ui.sync_from_preset_defaults();
        ui
    }

    fn sync_from_preset_defaults(&mut self) {
        let _ = practice_preset(self.preset);
    }

    pub fn preset_name(&self) -> &'static str {
        PRACTICE_PRESETS[self.preset as usize % PRACTICE_PRESET_COUNT].name
    }

    pub fn phase_label(phase: u8) -> &'static str {
        match phase {
            1 => "COUNT-IN",
            2 => "CALL",
            3 => "YOUR TURN",
            _ => "READY",
        }
    }

    pub fn grade_color(grade: u8) -> u32 {
        match grade {
            1 => 0x689d6a, // green
            2 => 0xfabd2f, // yellow
            3 => 0xcc241d, // red
            _ => 0x504945,
        }
    }

    pub fn bump_bpm(&mut self, delta: f32) {
        self.bpm = (self.bpm + delta).clamp(40.0, 200.0);
    }

    pub fn bump_click_vol(&mut self, delta: f32) {
        self.click_volume = (self.click_volume + delta).clamp(0.0, 1.0);
    }

    pub fn cycle_subdiv(&mut self) {
        self.subdivision = self.subdivision.next();
    }

    pub fn cycle_count_in(&mut self) {
        self.count_in_bars = match self.count_in_bars {
            0 => 1,
            1 => 2,
            _ => 0,
        };
    }

    pub fn next_preset(&mut self) {
        self.preset = (self.preset + 1) % PRACTICE_PRESET_COUNT as u8;
    }

    pub fn prev_preset(&mut self) {
        self.preset = if self.preset == 0 {
            (PRACTICE_PRESET_COUNT - 1) as u8
        } else {
            self.preset - 1
        };
    }

    pub fn on_start(&mut self) {
        self.running = true;
        self.last_loops_seen = 0;
        self.session_started = Some(Instant::now());
    }

    pub fn on_stop(&mut self) {
        self.flush_session_time();
        self.running = false;
        self.log.save();
    }

    pub fn flush_session_time(&mut self) {
        if let Some(started) = self.session_started.take() {
            let secs = started.elapsed().as_secs_f32();
            self.session_secs += secs;
            let key = self.preset_name().to_string();
            let entry = self.log.presets.entry(key).or_default();
            entry.minutes += secs / 60.0;
            self.log.total_minutes += secs / 60.0;
        }
    }

    /// Update best scores from engine status after a completed loop.
    pub fn note_loop_result(&mut self, score: f32, bpm: f32) {
        let key = self.preset_name().to_string();
        let entry = self.log.presets.entry(key).or_default();
        if score > entry.best_accuracy {
            entry.best_accuracy = score;
        }
        if bpm > entry.best_bpm && score >= 80.0 {
            entry.best_bpm = bpm;
        }
    }

    pub fn tick_autosave(&mut self) {
        // Periodically persist while running so a crash still keeps minutes.
        if self.running && self.session_started.is_some() {
            // Soft flush every ~30s of wall time without stopping the session.
            if let Some(started) = self.session_started {
                if started.elapsed().as_secs() >= 30 {
                    self.flush_session_time();
                    self.session_started = Some(Instant::now());
                    self.log.save();
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PracticePresetStats {
    #[serde(default)]
    pub minutes: f32,
    #[serde(default)]
    pub best_accuracy: f32,
    #[serde(default)]
    pub best_bpm: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PracticeLog {
    #[serde(default)]
    pub total_minutes: f32,
    #[serde(default)]
    pub presets: HashMap<String, PracticePresetStats>,
}

impl PracticeLog {
    pub fn path() -> PathBuf {
        crate::paths::data_root().join("practice-log.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn preset_stats(&self, name: &str) -> PracticePresetStats {
        self.presets.get(name).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pidi-practice-log-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        std::env::set_var("PIDI_DATA_ROOT", &dir);
        let mut log = PracticeLog::default();
        log.total_minutes = 12.5;
        log.presets.insert(
            "Alt8".into(),
            PracticePresetStats {
                minutes: 5.0,
                best_accuracy: 92.0,
                best_bpm: 85.0,
            },
        );
        log.save();
        let back = PracticeLog::load();
        assert!((back.total_minutes - 12.5).abs() < 0.01);
        let s = back.preset_stats("Alt8");
        assert!((s.best_accuracy - 92.0).abs() < 0.01);
        assert!((s.best_bpm - 85.0).abs() < 0.01);
        let _ = fs::remove_dir_all(&dir);
        std::env::remove_var("PIDI_DATA_ROOT");
    }

    #[test]
    fn grade_colors_match_traffic_lights() {
        assert_eq!(PracticeUi::grade_color(1), 0x689d6a);
        assert_eq!(PracticeUi::grade_color(2), 0xfabd2f);
        assert_eq!(PracticeUi::grade_color(3), 0xcc241d);
    }

    #[test]
    fn defaults_match_engine_mvp() {
        let ui = PracticeUi::new();
        assert!((ui.bpm - 70.0).abs() < 0.01);
        assert_eq!(ui.subdivision, PracticeSubdivision::Quarter);
        assert_eq!(ui.count_in_bars, 1);
    }
}
