//! Which keys-bus engine plays melody notes in clips / SEQ (not drums).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum MelodyEngine {
    #[default]
    Wavetable = 0,
    Fm = 1,
    Dx7 = 2,
    Love = 3,
}

impl MelodyEngine {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Fm,
            2 => Self::Dx7,
            3 => Self::Love,
            _ => Self::Wavetable,
        }
    }

    pub fn discriminant(self) -> u8 {
        match self {
            Self::Wavetable => 0,
            Self::Fm => 1,
            Self::Dx7 => 2,
            Self::Love => 3,
        }
    }
}