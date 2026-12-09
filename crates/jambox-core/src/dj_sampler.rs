//! Eight-slot one-shot / gate / loop sampler for DJ mode (MPK Bank B).
//!
//! PCM arrives as `Arc<Vec<f32>>` (interleaved stereo) from a loader thread.
//! The audio thread only swaps pointers and mixes; frees happen off-callback.

use std::sync::Arc;

use crate::dj::Smoothed;

/// Pads on Bank B: one sample each.
pub const DJ_SAMPLER_SLOTS: usize = 8;
/// Longest clip a slot will hold (~1.5 MB stereo f32 at 48 kHz).
pub const DJ_SAMPLE_MAX_SECS: f32 = 8.0;
/// Default mixer level (0..1, squared taper like MASTER).
pub const DJ_DEFAULT_SAMPLER: f32 = 0.8;
const FADE_SEC: f32 = 0.003;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DjSampleMode {
    #[default]
    OneShot,
    Gate,
    Loop,
}

impl DjSampleMode {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "oneshot" | "one_shot" | "one-shot" => Some(Self::OneShot),
            "gate" => Some(Self::Gate),
            "loop" => Some(Self::Loop),
            _ => None,
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            Self::OneShot => "oneshot",
            Self::Gate => "gate",
            Self::Loop => "loop",
        }
    }
}

/// MPK Bank B factory notes with the same row-swap as Bank A: top row
/// (pads 13–16) = notes 48–51 → slots 0–3, bottom row (pads 9–12) = notes
/// 44–47 → slots 4–7. Screen cells 0–7 mirror that order.
pub fn dj_sample_slot_for_note(note: u8) -> Option<usize> {
    match note {
        48..=51 => Some((note - 48) as usize),
        44..=47 => Some(4 + (note - 44) as usize),
        _ => None,
    }
}

/// Slot index from a profile's phrase map (cells 8–15 = Bank B). Works for
/// MPK row-swap and SMK sequential 44–51 alike.
pub fn dj_sample_slot_for_phrase_note(phrase_notes: &[u8], note: u8) -> Option<usize> {
    if phrase_notes.len() < 16 {
        return dj_sample_slot_for_note(note);
    }
    phrase_notes[8..16]
        .iter()
        .position(|&n| n == note)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DjSampleSlotStatus {
    pub loaded: bool,
    pub playing: bool,
    pub mode: DjSampleMode,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DjSamplerStatus {
    pub level: f32,
    pub slots: [DjSampleSlotStatus; DJ_SAMPLER_SLOTS],
}

#[derive(Debug, Clone)]
struct DjSampleSlot {
    pcm: Option<Arc<Vec<f32>>>,
    mode: DjSampleMode,
    playing: bool,
    held: bool,
    /// Interleaved sample index (pairs of L/R).
    pos: usize,
    env: f32,
}

impl Default for DjSampleSlot {
    fn default() -> Self {
        Self {
            pcm: None,
            mode: DjSampleMode::OneShot,
            playing: false,
            held: false,
            pos: 0,
            env: 0.0,
        }
    }
}

impl DjSampleSlot {
    fn clear_play(&mut self) {
        self.playing = false;
        self.held = false;
        self.pos = 0;
        self.env = 0.0;
    }
}

/// Shared Bank B sampler mixed over the DJ decks.
#[derive(Debug, Clone)]
pub struct DjSampler {
    slots: [DjSampleSlot; DJ_SAMPLER_SLOTS],
    level: Smoothed,
    status: DjSamplerStatus,
}

impl DjSampler {
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| DjSampleSlot::default()),
            level: Smoothed::new(DJ_DEFAULT_SAMPLER),
            status: DjSamplerStatus {
                level: DJ_DEFAULT_SAMPLER,
                ..DjSamplerStatus::default()
            },
        }
    }

    pub fn status(&self) -> DjSamplerStatus {
        self.status
    }

    pub fn is_idle(&self) -> bool {
        self.slots.iter().all(|s| !s.playing && s.env <= 0.0)
    }

    /// Swap PCM for a slot. Returns the previous buffer so the host can free
    /// it off the audio thread. `None` ejects.
    pub fn set_pcm(&mut self, slot: usize, pcm: Option<Arc<Vec<f32>>>) -> Option<Arc<Vec<f32>>> {
        let slot = &mut self.slots[slot.min(DJ_SAMPLER_SLOTS - 1)];
        slot.clear_play();
        let old = slot.pcm.take();
        if let Some(pcm) = pcm {
            if pcm.len() >= 2 {
                slot.pcm = Some(pcm);
            }
        }
        old
    }

    pub fn set_mode(&mut self, slot: usize, mode: DjSampleMode) {
        let slot = &mut self.slots[slot.min(DJ_SAMPLER_SLOTS - 1)];
        slot.mode = mode;
        if mode != DjSampleMode::Gate {
            slot.held = false;
        }
    }

    pub fn set_level(&mut self, value: f32) {
        self.level.target = value.clamp(0.0, 1.0);
    }

    pub fn trigger(&mut self, slot: usize, down: bool) {
        let slot = &mut self.slots[slot.min(DJ_SAMPLER_SLOTS - 1)];
        if slot.pcm.is_none() {
            return;
        }
        match slot.mode {
            DjSampleMode::OneShot => {
                if down {
                    slot.pos = 0;
                    slot.playing = true;
                    slot.held = false;
                    // Retrigger keeps a short fade-in from wherever env is.
                }
            }
            DjSampleMode::Gate => {
                if down {
                    slot.pos = 0;
                    slot.playing = true;
                    slot.held = true;
                } else {
                    slot.held = false;
                    slot.playing = false;
                }
            }
            DjSampleMode::Loop => {
                if down {
                    if slot.playing {
                        slot.playing = false;
                        slot.held = false;
                    } else {
                        slot.pos = 0;
                        slot.playing = true;
                        slot.held = true;
                    }
                }
            }
        }
    }

    /// Mix into stereo buses (additive). `master_g` is the DJ master gain so
    /// the sampler rides the same master fader as the decks.
    pub fn mix(
        &mut self,
        out_l: &mut [f32],
        out_r: &mut [f32],
        param_a: f32,
        sr: f32,
        master_g: f32,
    ) {
        let n = out_l.len().min(out_r.len());
        let env_step = 1.0 / (FADE_SEC * sr).max(1.0);
        let mut level = self.level;
        if self.is_idle() {
            level.snap();
        }

        for i in 0..n {
            let lvl = level.step(param_a);
            let g = lvl * lvl / (DJ_DEFAULT_SAMPLER * DJ_DEFAULT_SAMPLER) * master_g;
            let mut l_acc = 0.0f32;
            let mut r_acc = 0.0f32;
            for slot in &mut self.slots {
                let Some(pcm) = slot.pcm.as_ref() else {
                    slot.env = 0.0;
                    continue;
                };
                let frames = pcm.len() / 2;
                if frames == 0 {
                    continue;
                }
                let want = slot.playing;
                if slot.env < 1.0 && want {
                    slot.env = (slot.env + env_step).min(1.0);
                } else if slot.env > 0.0 && !want {
                    slot.env = (slot.env - env_step).max(0.0);
                }
                if slot.env <= 0.0 && !want {
                    continue;
                }
                if slot.pos >= frames {
                    match slot.mode {
                        DjSampleMode::Loop if slot.playing => slot.pos = 0,
                        DjSampleMode::Gate if slot.held => slot.pos = 0,
                        _ => {
                            slot.playing = false;
                            slot.pos = 0;
                            continue;
                        }
                    }
                }
                if slot.pos >= frames {
                    continue;
                }
                let k = slot.pos * 2;
                let sample_l = pcm[k];
                let sample_r = pcm.get(k + 1).copied().unwrap_or(sample_l);
                let eg = slot.env;
                l_acc += sample_l * eg;
                r_acc += sample_r * eg;
                if slot.pos < frames {
                    slot.pos += 1;
                }
            }
            out_l[i] += l_acc * g;
            out_r[i] += r_acc * g;
        }
        self.level = level;
        self.publish_status();
    }

    fn publish_status(&mut self) {
        let mut status = DjSamplerStatus {
            level: self.level.target,
            ..DjSamplerStatus::default()
        };
        for (i, slot) in self.slots.iter().enumerate() {
            status.slots[i] = DjSampleSlotStatus {
                loaded: slot.pcm.is_some(),
                playing: slot.playing || slot.env > 0.05,
                mode: slot.mode,
            };
        }
        self.status = status;
    }
}

impl Default for DjSampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize) -> Arc<Vec<f32>> {
        let mut pcm = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = if i < frames / 2 { 0.5 } else { 0.25 };
            pcm.push(v);
            pcm.push(v);
        }
        Arc::new(pcm)
    }

    #[test]
    fn bank_b_notes_row_swap_like_bank_a() {
        assert_eq!(dj_sample_slot_for_note(48), Some(0));
        assert_eq!(dj_sample_slot_for_note(51), Some(3));
        assert_eq!(dj_sample_slot_for_note(44), Some(4));
        assert_eq!(dj_sample_slot_for_note(47), Some(7));
        assert_eq!(dj_sample_slot_for_note(36), None);
        assert_eq!(dj_sample_slot_for_note(43), None);
    }

    #[test]
    fn phrase_map_covers_smk_sequential_bank_b() {
        let notes: Vec<u8> = (36u8..52).collect();
        assert_eq!(dj_sample_slot_for_phrase_note(&notes, 44), Some(0));
        assert_eq!(dj_sample_slot_for_phrase_note(&notes, 51), Some(7));
    }

    #[test]
    fn oneshot_plays_once_and_empty_is_silent() {
        let mut s = DjSampler::new();
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        s.trigger(0, true);
        s.mix(&mut l, &mut r, 1.0, 48_000.0, 1.0);
        assert!(l.iter().all(|x| *x == 0.0));

        s.set_pcm(0, Some(tone(32)));
        s.trigger(0, true);
        s.mix(&mut l, &mut r, 1.0, 48_000.0, 1.0);
        assert!(l.iter().any(|x| *x > 0.01));
        // Finish the clip.
        for _ in 0..8 {
            s.mix(&mut l, &mut r, 1.0, 48_000.0, 1.0);
        }
        assert!(!s.status().slots[0].playing);
    }

    #[test]
    fn gate_stops_on_release() {
        let mut s = DjSampler::new();
        s.set_pcm(1, Some(tone(10_000)));
        s.set_mode(1, DjSampleMode::Gate);
        s.trigger(1, true);
        let mut l = [0.0f32; 128];
        let mut r = [0.0f32; 128];
        s.mix(&mut l, &mut r, 1.0, 48_000.0, 1.0);
        assert!(s.status().slots[1].playing);
        s.trigger(1, false);
        for _ in 0..8 {
            s.mix(&mut l, &mut r, 1.0, 48_000.0, 1.0);
        }
        assert!(!s.status().slots[1].playing);
    }

    #[test]
    fn loop_toggles_and_wraps() {
        let mut s = DjSampler::new();
        s.set_pcm(2, Some(tone(16)));
        s.set_mode(2, DjSampleMode::Loop);
        s.trigger(2, true);
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        s.mix(&mut l, &mut r, 1.0, 48_000.0, 1.0);
        assert!(s.status().slots[2].playing);
        // Past one loop length, still playing.
        s.mix(&mut l, &mut r, 1.0, 48_000.0, 1.0);
        assert!(s.status().slots[2].playing);
        s.trigger(2, true);
        for _ in 0..8 {
            s.mix(&mut l, &mut r, 1.0, 48_000.0, 1.0);
        }
        assert!(!s.status().slots[2].playing);
    }

    #[test]
    fn pointer_swap_returns_old_buffer() {
        let mut s = DjSampler::new();
        let a = tone(8);
        let b = tone(8);
        assert!(s.set_pcm(0, Some(Arc::clone(&a))).is_none());
        let old = s.set_pcm(0, Some(Arc::clone(&b))).unwrap();
        assert!(Arc::ptr_eq(&old, &a));
        let cleared = s.set_pcm(0, None).unwrap();
        assert!(Arc::ptr_eq(&cleared, &b));
    }
}
