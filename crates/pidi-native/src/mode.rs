//! Top-level kiosk modes. Native-only; no Python/Tk coupling.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiMode {
    Home,
    Synth,
    Fm,
    Br,
    /// Clipper engine host (ported engines + picker).
    Eng,
    Space,
    Drums,
    Seq,
    /// Backbone drum-grid editor — full page linked from SEQ (not an overlay).
    SeqGrid,
    Pads,
    Kaoss,
    Chords,
    Arp,
    Songs,
    Library,
    /// Two-deck DJ mixer (audio lives in jambox-engine).
    Dj,
    Presets,
    Fx,
    Effects,
    Mix,
    Env,
    Map,
    Ports,
    Log,
    Wave,
    Settings,
    /// Finger-drumming practice (click, call/response, timing score).
    Practice,
}

impl UiMode {
    pub const ALL: [UiMode; 27] = [
        UiMode::Home,
        UiMode::Synth,
        UiMode::Fm,
        UiMode::Br,
        UiMode::Eng,
        UiMode::Space,
        UiMode::Drums,
        UiMode::Seq,
        UiMode::SeqGrid,
        UiMode::Pads,
        UiMode::Kaoss,
        UiMode::Chords,
        UiMode::Arp,
        UiMode::Songs,
        UiMode::Library,
        UiMode::Dj,
        UiMode::Presets,
        UiMode::Fx,
        UiMode::Effects,
        UiMode::Mix,
        UiMode::Env,
        UiMode::Map,
        UiMode::Ports,
        UiMode::Log,
        UiMode::Wave,
        UiMode::Settings,
        UiMode::Practice,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Home => "HOME",
            Self::Synth => "SYN",
            Self::Fm => "FM",
            Self::Br => "BR",
            Self::Eng => "ENG",
            Self::Space => "3D",
            Self::Drums => "KIT",
            Self::Seq => "SEQ",
            Self::SeqGrid => "GRD",
            Self::Pads => "PAD",
            Self::Kaoss => "KAO",
            Self::Chords => "CHD",
            Self::Arp => "ARP",
            Self::Songs => "SNG",
            Self::Library => "LIB",
            Self::Dj => "DJ",
            Self::Presets => "PRE",
            Self::Fx => "FX",
            Self::Effects => "EFX",
            Self::Mix => "MIX",
            Self::Env => "ENV",
            Self::Map => "MAP",
            Self::Ports => "PORT",
            Self::Log => "LOG",
            Self::Wave => "WAV",
            Self::Settings => "SET",
            Self::Practice => "PRC",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Home => "HOME",
            Self::Synth => "SYNTH",
            Self::Fm => "FM",
            Self::Br => "BR",
            Self::Eng => "ENGINES",
            Self::Space => "3D SPACE",
            Self::Drums => "DRUMS",
            Self::Seq => "SEQ",
            Self::SeqGrid => "BACKBONE GRID",
            Self::Pads => "PADS",
            Self::Kaoss => "KAOSS",
            Self::Chords => "CHORDS",
            Self::Arp => "ARP",
            Self::Songs => "SONGS",
            Self::Library => "LIBRARY",
            Self::Dj => "DJ",
            Self::Presets => "PRESETS",
            Self::Fx => "FX",
            Self::Effects => "EFFECTS",
            Self::Mix => "MIX",
            Self::Env => "ENVELOPE",
            Self::Map => "MAP",
            Self::Ports => "PORTS",
            Self::Log => "LOG",
            Self::Wave => "WAVE",
            Self::Settings => "SETTINGS",
            Self::Practice => "PRACTICE",
        }
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_modes_round_trip() {
        assert_eq!(UiMode::ALL.len(), 27);
        for (i, mode) in UiMode::ALL.iter().enumerate() {
            assert_eq!(UiMode::from_index(i), Some(*mode));
            assert_eq!(mode.index(), i);
            assert!(!mode.label().is_empty());
        }
    }
}
