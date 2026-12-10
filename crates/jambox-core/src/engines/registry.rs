//! Runtime selection among keys backends without `dyn` on the audio path.

use super::clipper::{ClipperEngineId, ClipperSynth};

/// Which keys synthesizer receives live MIDI notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysBackend {
    Wavetable,
    Fm,
    Br,
    Space,
    Clipper,
    Love,
}

impl KeysBackend {
    pub const COUNT: usize = 6;

    pub fn from_discriminant(v: u8) -> Self {
        match v {
            1 => Self::Fm,
            2 => Self::Br,
            3 => Self::Space,
            4 => Self::Clipper,
            5 => Self::Love,
            _ => Self::Wavetable,
        }
    }

    pub fn discriminant(self) -> u8 {
        match self {
            Self::Wavetable => 0,
            Self::Fm => 1,
            Self::Br => 2,
            Self::Space => 3,
            Self::Clipper => 4,
            Self::Love => 5,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Wavetable => "SYNTH",
            Self::Fm => "FM",
            Self::Br => "BR",
            Self::Space => "3D",
            Self::Clipper => "CLIP",
            Self::Love => "LOVE",
        }
    }
}

/// Bookkeeping for engine switches (UI + protocol). Does not own DSP state.
#[derive(Debug, Clone)]
pub struct KeysEngineRegistry {
    pub active: KeysBackend,
    pub clipper_engine: ClipperEngineId,
    /// Block counter for a short crossfade when changing Clipper engines.
    fade_blocks_remaining: u8,
}

impl Default for KeysEngineRegistry {
    fn default() -> Self {
        Self {
            active: KeysBackend::Wavetable,
            clipper_engine: ClipperEngineId::Lofi,
            fade_blocks_remaining: 0,
        }
    }
}

impl KeysEngineRegistry {
    pub fn set_backend(&mut self, backend: KeysBackend) {
        if self.active != backend {
            self.fade_blocks_remaining = 2;
        }
        self.active = backend;
    }

    pub fn set_clipper_engine(&mut self, id: ClipperEngineId, clipper: &mut ClipperSynth) {
        if self.clipper_engine != id {
            clipper.prepare_switch(id);
            self.fade_blocks_remaining = 2;
        }
        self.clipper_engine = id;
    }

    pub fn begin_block(&mut self) -> f32 {
        if self.fade_blocks_remaining > 0 {
            self.fade_blocks_remaining -= 1;
        }
        match self.fade_blocks_remaining {
            0 => 1.0,
            1 => 0.5,
            _ => 0.0,
        }
    }

    pub fn clipper_engine(&self) -> ClipperEngineId {
        self.clipper_engine
    }
}