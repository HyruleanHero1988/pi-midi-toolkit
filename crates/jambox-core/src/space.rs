//! 3D SPACE: headphone spatializer for the keys bus.
//!
//! Structural binaural model (no measured HRTF tables), built so every cue is
//! strong, continuous, and cheap on a Pi:
//!
//! - **Azimuth**: Woodworth ITD (up to ~0.66 ms) on cubic-interpolated delay
//!   lines, equal-power ILD, and a Brown–Duda style head-shadow shelf per ear
//!   that darkens the far ear as the source moves to the side.
//! - **Front / back**: a high-shelf dip that grows as the source goes behind.
//! - **Elevation**: two pinna-style notches that sweep ~5.6 → 10.5 kHz (and
//!   ×1.5) as the source rises, plus a brightness tilt (brighter above, darker
//!   below). Lateral cues shrink toward the zenith.
//! - **Distance**: soft-clamped inverse-distance gain with a floor, distance
//!   dependent air absorption, and a room reverb whose share grows with
//!   distance. Optional Doppler from the propagation delay.
//!
//! Direction is smoothed as a 3D vector (so crossing ±180° or the front never
//! swings the long way round), every derived per-sample value is linearly
//! ramped across a 16-sample control block, and nothing switches abruptly.

#![forbid(unsafe_code)]

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, SQRT_2, TAU};

/// On-screen rows; hardware knobs K1–K8 follow the same order.
pub const SPACE_SLIDER_COUNT: usize = 8;
pub const SPACE_SLIDER_LABELS: [&str; SPACE_SLIDER_COUNT] = [
    "AZIM", "ELEV", "DIST", "RANGE", "ROOM", "SPREAD", "DOPPLER", "LEVEL",
];

/// Slider rows 0..6 are packed `space_param` indices; row 7 is the keys LEVEL.
pub const SPACE_UI_AZIM: usize = 0;
pub const SPACE_UI_ELEV: usize = 1;
pub const SPACE_UI_DIST: usize = 2;
pub const SPACE_UI_RANGE: usize = 3;
pub const SPACE_UI_ROOM: usize = 4;
pub const SPACE_UI_SPREAD: usize = 5;
pub const SPACE_UI_DOPPLER: usize = 6;
/// Not a spatial param: the kiosk drives the shared synth `level` from this row.
pub const SPACE_UI_LEVEL: usize = 7;
/// Number of params carried by `SynthParam::SpaceParam`.
pub const SPACE_PARAM_COUNT: usize = 7;

/// Radius (0..1 of the pad circle) of the drawn head. Touches inside it are the
/// nearest distance; the rim is the RANGE distance.
pub const SPACE_PAD_HEAD_RADIUS: f32 = 0.16;

const SPEED_OF_SOUND: f32 = 343.0;
const HEAD_RADIUS_M: f32 = 0.0875;
/// Woodworth ITD at 90°: (a / c)(π/2 + 1) ≈ 0.656 ms.
pub const SPACE_ITD_MAX_S: f32 = HEAD_RADIUS_M / SPEED_OF_SOUND * (FRAC_PI_2 + 1.0);

/// Near-field clamp: the closest the source gets, and the knee of the soft clamp.
const D_NEAR_M: f32 = 0.5;
/// Distance at which the direct path is 0 dB.
const D_REF_M: f32 = 1.0;
/// Direct-path gain floor (soft), about −30 dB.
const GAIN_FLOOR: f32 = 0.03;
const RANGE_MIN_M: f32 = 2.5;
const RANGE_MAX_M: f32 = 40.0;
/// Air absorption: one-pole cutoff = AIR_FC_1M · (1 m / d)^AIR_EXP.
const AIR_FC_1M: f32 = 16_000.0;
const AIR_EXP: f32 = 0.7;
const AIR_FC_MIN: f32 = 1_200.0;
/// Reverb send reaches its maximum at this distance.
const WET_FULL_M: f32 = 12.0;
const ROOM_RT60_MIN_S: f32 = 0.3;
const ROOM_RT60_MAX_S: f32 = 3.0;
/// ROOM below this fades the reverb out entirely (open air).
const ROOM_OPEN_AIR: f32 = 0.1;
const ROOM_WET: f32 = 0.55;

/// Broadband ILD depth for the equal-power pan (1 = hard pan at ±90°).
const PAN_DEPTH: f32 = 0.75;
/// Head shadow above ~1.2 kHz: near-ear lift and far-ear cut at ±90°.
const NEAR_HF_DB: f32 = 3.0;
const FAR_HF_DB: f32 = 20.0;
/// Brown–Duda shelf pole: 2c / a (rad/s).
const SHADOW_BETA: f32 = 2.0 * SPEED_OF_SOUND / HEAD_RADIUS_M;

const SHELF_HZ: f32 = 2_800.0;
const REAR_DB: f32 = -7.0;
const UP_DB: f32 = 6.0;
const DOWN_DB: f32 = 9.0;
const NOTCH_LO_HZ: f32 = 5_600.0;
const NOTCH_HI_HZ: f32 = 10_500.0;
const NOTCH_EL_LO: f32 = -45.0;
const NOTCH_EL_HI: f32 = 60.0;
const NOTCH_DEPTH_DB: f32 = -22.0;
const NOTCH_ZENITH_DB: f32 = -6.0;

const SPREAD_MAX_DEG: f32 = 58.0;
/// Fraction of room energy that follows the same ITD/ILD path as the dry source.
const WET_DIRECT: f32 = 0.78;
/// Leftover FDN stereo that stays diffuse (very end of the tail).
const WET_AMBIENT: f32 = 0.22;
/// Doppler delay slew limit (samples per sample): ±25% pitch at most.
const DOPPLER_MAX_RATE: f32 = 0.25;

const CTRL: usize = 16;
const TAU_DIR_S: f32 = 0.035;
const TAU_DIST_S: f32 = 0.06;
const TAU_SLOW_S: f32 = 0.08;
const TAU_DOPPLER_S: f32 = 0.1;
const FADE_S: f32 = 0.02;
/// Interpolated reads need one newer sample, so every delay sits ≥ 1 sample back.
const DELAY_BASE: f32 = 1.0;

/// Kiosk-facing state, all 0..1 like the slider rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceParams {
    /// 0..1 → −180°..+180°. 0.5 = front, 0.75 = right (+90°), 0.25 = left.
    pub azim: f32,
    /// 0..1 → −90°..+90°. 0.5 = ear level.
    pub elev: f32,
    /// 0..1 → near clamp (0.5 m) .. RANGE, log spaced.
    pub dist: f32,
    /// 0..1 → far edge 2.5 m .. 40 m.
    pub range: f32,
    /// 0 = open air (no reverb) .. 1 = hall (RT60 3 s).
    pub room: f32,
    /// 0 = point source .. 1 = 90° wide.
    pub spread: f32,
    /// 0 = off .. 1 = physical propagation delay.
    pub doppler: f32,
}

impl Default for SpaceParams {
    fn default() -> Self {
        Self {
            azim: 0.5,
            elev: 0.5,
            dist: 0.23,
            range: 0.5,
            room: 0.35,
            spread: 0.0,
            doppler: 0.0,
        }
    }
}

impl SpaceParams {
    pub fn get(&self, index: usize) -> f32 {
        match index {
            SPACE_UI_AZIM => self.azim,
            SPACE_UI_ELEV => self.elev,
            SPACE_UI_DIST => self.dist,
            SPACE_UI_RANGE => self.range,
            SPACE_UI_ROOM => self.room,
            SPACE_UI_SPREAD => self.spread,
            SPACE_UI_DOPPLER => self.doppler,
            _ => 0.0,
        }
    }

    /// Unknown indices are ignored.
    pub fn set(&mut self, index: usize, unit: f32) {
        let unit = if unit.is_finite() {
            unit.clamp(0.0, 1.0)
        } else {
            return;
        };
        match index {
            SPACE_UI_AZIM => self.azim = unit,
            SPACE_UI_ELEV => self.elev = unit,
            SPACE_UI_DIST => self.dist = unit,
            SPACE_UI_RANGE => self.range = unit,
            SPACE_UI_ROOM => self.room = unit,
            SPACE_UI_SPREAD => self.spread = unit,
            SPACE_UI_DOPPLER => self.doppler = unit,
            _ => {}
        }
    }

    /// Degrees, + = right of the nose.
    pub fn azimuth_deg(&self) -> f32 {
        (self.azim.clamp(0.0, 1.0) - 0.5) * 360.0
    }

    /// Degrees, + = above ear level.
    pub fn elevation_deg(&self) -> f32 {
        (self.elev.clamp(0.0, 1.0) - 0.5) * 180.0
    }

    pub fn range_m(&self) -> f32 {
        RANGE_MIN_M * (RANGE_MAX_M / RANGE_MIN_M).powf(self.range.clamp(0.0, 1.0))
    }

    pub fn distance_m(&self) -> f32 {
        distance_m(self.dist, self.range_m())
    }

    pub fn rt60_s(&self) -> f32 {
        rt60_s(self.room)
    }

    /// Full angular width of the source in degrees.
    pub fn width_deg(&self) -> f32 {
        2.0 * SPREAD_MAX_DEG * self.spread.clamp(0.0, 1.0)
    }

    /// Short readout for a slider row (5×7 font safe: ASCII, no degree sign).
    pub fn value_text(&self, index: usize) -> String {
        match index {
            SPACE_UI_AZIM => {
                let d = self.azimuth_deg();
                if d.abs() < 2.5 {
                    "FRONT".into()
                } else if d.abs() > 177.5 {
                    "BACK".into()
                } else if d > 0.0 {
                    format!("R {:.0}", d)
                } else {
                    format!("L {:.0}", -d)
                }
            }
            SPACE_UI_ELEV => {
                let e = self.elevation_deg();
                if e.abs() < 2.5 {
                    "EAR LEVEL".into()
                } else if e > 0.0 {
                    format!("UP {:.0}", e)
                } else {
                    format!("DOWN {:.0}", -e)
                }
            }
            SPACE_UI_DIST => meters_text(self.distance_m()),
            SPACE_UI_RANGE => format!("EDGE {}", meters_text(self.range_m())),
            SPACE_UI_ROOM => {
                if self.room < 0.005 {
                    "OPEN AIR".into()
                } else {
                    format!("{:.1} s", self.rt60_s())
                }
            }
            SPACE_UI_SPREAD => {
                if self.spread < 0.01 {
                    "POINT".into()
                } else {
                    format!("{:.0} WIDE", self.width_deg())
                }
            }
            SPACE_UI_DOPPLER => {
                if self.doppler < 0.005 {
                    "OFF".into()
                } else {
                    format!("{:.0}%", self.doppler * 100.0)
                }
            }
            _ => String::new(),
        }
    }
}

fn meters_text(m: f32) -> String {
    if m < 9.95 {
        format!("{:.1} m", m)
    } else {
        format!("{:.0} m", m)
    }
}

fn distance_m(dist_unit: f32, range_m: f32) -> f32 {
    let far = range_m.max(D_NEAR_M);
    D_NEAR_M * (far / D_NEAR_M).powf(dist_unit.clamp(0.0, 1.0))
}

fn rt60_s(room: f32) -> f32 {
    ROOM_RT60_MIN_S * (ROOM_RT60_MAX_S / ROOM_RT60_MIN_S).powf(room.clamp(0.0, 1.0))
}

/// Direct-path gain: inverse distance, soft near-field clamp, soft floor.
/// 0 dB at 1 m, about +4 dB at the 0.5 m clamp, never below about −30 dB.
pub fn space_distance_gain(d_m: f32) -> f32 {
    let d = d_m.max(0.0);
    let norm = (D_REF_M * D_REF_M + D_NEAR_M * D_NEAR_M).sqrt();
    let inv = norm / (d * d + D_NEAR_M * D_NEAR_M).sqrt();
    (inv * inv + GAIN_FLOOR * GAIN_FLOOR).sqrt()
}

/// Air-absorption one-pole cutoff for a distance.
pub fn space_air_cutoff_hz(d_m: f32, sample_rate: f32) -> f32 {
    let top = 0.42 * sample_rate;
    (AIR_FC_1M * (1.0 / d_m.max(0.05)).powf(AIR_EXP)).clamp(AIR_FC_MIN, top)
}

/// 0 near → 1 at `WET_FULL_M`: how much of the source feeds the room.
fn wet_share(d_m: f32) -> f32 {
    let t = (d_m.max(D_NEAR_M) / D_NEAR_M).ln() / (WET_FULL_M / D_NEAR_M).ln();
    0.2 + 0.8 * t.clamp(0.0, 1.0)
}

/// Woodworth ITD in seconds for a lateral component `p = sin(lateral angle)`.
/// Positive = source to the right (left ear hears it later).
pub fn space_itd_s(lateral: f32) -> f32 {
    let p = lateral.clamp(-1.0, 1.0);
    HEAD_RADIUS_M / SPEED_OF_SOUND * (p.asin() + p)
}

/// Pad touch → (azimuth unit, distance unit). `x`, `y` are relative to the pad
/// circle (+x right, +y front, 1 = rim). Azimuth is `None` at the exact center
/// so a finger resting there keeps the last direction.
pub fn space_pad_to_polar(x: f32, y: f32) -> (Option<f32>, f32) {
    let r = x.hypot(y);
    let dist = ((r - SPACE_PAD_HEAD_RADIUS) / (1.0 - SPACE_PAD_HEAD_RADIUS)).clamp(0.0, 1.0);
    let azim = if r < 0.03 {
        None
    } else {
        Some((x.atan2(y) / TAU + 0.5).clamp(0.0, 1.0))
    };
    (azim, dist)
}

/// Inverse of [`space_pad_to_polar`] for drawing the source dot.
pub fn space_polar_to_pad(azim: f32, dist: f32) -> (f32, f32) {
    let r = SPACE_PAD_HEAD_RADIUS + (1.0 - SPACE_PAD_HEAD_RADIUS) * dist.clamp(0.0, 1.0);
    let az = (azim.clamp(0.0, 1.0) - 0.5) * TAU;
    (r * az.sin(), r * az.cos())
}

/// Packs a SPACE param for `SynthParam::SpaceParam`: index in the integer part,
/// the 0..1 unit ×0.01 in the fraction.
pub fn pack_space_param(index: usize, unit: f32) -> f32 {
    index as f32 + unit.clamp(0.0, 1.0) * 0.01
}

pub fn unpack_space_param(packed: f32) -> (usize, f32) {
    let packed = packed.max(0.0);
    let index = packed.floor() as usize;
    let unit = ((packed - index as f32) / 0.01).clamp(0.0, 1.0);
    (index, unit)
}

fn direction(az_deg: f32, el_deg: f32) -> [f32; 3] {
    let (sa, ca) = az_deg.to_radians().sin_cos();
    let (se, ce) = el_deg.to_radians().sin_cos();
    [ce * sa, ce * ca, se]
}

#[inline]
fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

fn db_to_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

/// Power-of-two ring with cubic (Catmull-Rom) fractional reads.
struct FracDelay {
    buf: Vec<f32>,
    mask: usize,
    head: usize,
}

impl FracDelay {
    fn new(max_delay: f32) -> Self {
        let len = ((max_delay.max(1.0) as usize) + 8).next_power_of_two();
        Self {
            buf: vec![0.0; len],
            mask: len - 1,
            head: 0,
        }
    }

    fn max_delay(&self) -> f32 {
        (self.buf.len() - 4) as f32
    }

    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|s| *s = 0.0);
    }

    #[inline]
    fn push(&mut self, x: f32) {
        self.head = (self.head + 1) & self.mask;
        self.buf[self.head] = x;
    }

    /// Sample from `delay` samples ago (`delay >= 1`).
    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let d = delay.clamp(DELAY_BASE, self.max_delay());
        let di = d as usize;
        let t = d - di as f32;
        let i0 = self.head.wrapping_sub(di) & self.mask;
        let newer = self.buf[(i0 + 1) & self.mask];
        let x0 = self.buf[i0];
        let x1 = self.buf[i0.wrapping_sub(1) & self.mask];
        let x2 = self.buf[i0.wrapping_sub(2) & self.mask];
        let c1 = 0.5 * (x1 - newer);
        let c2 = newer - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - newer) + 1.5 * (x0 - x1);
        ((c3 * t + c2) * t + c1) * t + x0
    }
}

/// Topology-preserving state-variable filter (Simper). Coefficients may move
/// every control block without zipper.
#[derive(Clone, Copy)]
struct Svf {
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    m0: f32,
    m1: f32,
    m2: f32,
}

impl Svf {
    fn new() -> Self {
        Self {
            ic1: 0.0,
            ic2: 0.0,
            a1: 1.0,
            a2: 0.0,
            a3: 0.0,
            m0: 1.0,
            m1: 0.0,
            m2: 0.0,
        }
    }

    fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    fn set_core(&mut self, g: f32, k: f32) {
        self.a1 = 1.0 / (1.0 + g * (g + k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    fn set_bell(&mut self, hz: f32, q: f32, db: f32, sr: f32) {
        let a = 10.0f32.powf(db / 40.0);
        let g = (PI * hz.min(0.45 * sr) / sr).tan();
        let k = 1.0 / (q * a);
        self.set_core(g, k);
        self.m0 = 1.0;
        self.m1 = k * (a * a - 1.0);
        self.m2 = 0.0;
    }

    fn set_high_shelf(&mut self, hz: f32, q: f32, db: f32, sr: f32) {
        let a = 10.0f32.powf(db / 40.0);
        let g = (PI * hz.min(0.45 * sr) / sr).tan() * a.sqrt();
        let k = 1.0 / q;
        self.set_core(g, k);
        self.m0 = a * a;
        self.m1 = k * (1.0 - a) * a;
        self.m2 = 1.0 - a * a;
    }

    #[inline]
    fn process(&mut self, v0: f32) -> f32 {
        let v3 = v0 - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        self.m0 * v0 + self.m1 * v1 + self.m2 * v2
    }

    fn flush(&mut self) {
        self.ic1 = flush(self.ic1);
        self.ic2 = flush(self.ic2);
    }
}

/// First-order head-shadow shelf, H(s) = (αs + β) / (s + β): DC gain 1,
/// HF gain α. The pole is fixed, so α can move every sample.
#[derive(Clone, Copy)]
struct ShadowShelf {
    x1: f32,
    y1: f32,
}

#[derive(Clone, Copy)]
struct ShadowCoefs {
    lp: f32,
    hp: f32,
    a1: f32,
}

impl ShadowCoefs {
    fn new(sr: f32) -> Self {
        let k = 2.0 * sr;
        let den = k + SHADOW_BETA;
        Self {
            lp: SHADOW_BETA / den,
            hp: k / den,
            a1: (SHADOW_BETA - k) / den,
        }
    }
}

impl ShadowShelf {
    fn new() -> Self {
        Self { x1: 0.0, y1: 0.0 }
    }

    #[inline]
    fn process(&mut self, x: f32, alpha: f32, c: &ShadowCoefs) -> f32 {
        let y = c.lp * (x + self.x1) + alpha * c.hp * (x - self.x1) - c.a1 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Schroeder allpass on an integer delay.
struct Allpass {
    buf: Vec<f32>,
    pos: usize,
    g: f32,
}

impl Allpass {
    fn new(len: usize, g: f32) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            pos: 0,
            g,
        }
    }

    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|s| *s = 0.0);
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let d = self.buf[self.pos];
        let v = x + self.g * d;
        self.buf[self.pos] = flush(v);
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        d - self.g * v
    }
}

const FDN_LINES_48K: [usize; 4] = [1427, 1777, 2137, 2593];
const FDN_DIFFUSERS_48K: [usize; 2] = [142, 379];
const FDN_PREDELAY_S: f32 = 0.012;

/// Small 4-line feedback delay network room (Hadamard mix, damped loops).
struct Room {
    pre: Vec<f32>,
    pre_pos: usize,
    diff: [Allpass; 2],
    lines: [Vec<f32>; 4],
    pos: [usize; 4],
    damp: [f32; 4],
    fb: [f32; 4],
    damp_a: f32,
    in_gain: f32,
    sr: f32,
}

impl Room {
    fn new(sr: f32) -> Self {
        let scale = sr / 48_000.0;
        let len = |n: usize| ((n as f32 * scale).round() as usize).max(8);
        Self {
            pre: vec![0.0; ((FDN_PREDELAY_S * sr) as usize).max(1)],
            pre_pos: 0,
            diff: [
                Allpass::new(len(FDN_DIFFUSERS_48K[0]), 0.62),
                Allpass::new(len(FDN_DIFFUSERS_48K[1]), 0.62),
            ],
            lines: std::array::from_fn(|i| vec![0.0; len(FDN_LINES_48K[i])]),
            pos: [0; 4],
            damp: [0.0; 4],
            fb: [0.0; 4],
            damp_a: 0.0,
            in_gain: 0.0,
            sr,
        }
    }

    fn clear(&mut self) {
        self.pre.iter_mut().for_each(|s| *s = 0.0);
        for d in &mut self.diff {
            d.clear();
        }
        for line in &mut self.lines {
            line.iter_mut().for_each(|s| *s = 0.0);
        }
        self.damp = [0.0; 4];
    }

    fn set_room(&mut self, room: f32) {
        let rt60 = rt60_s(room);
        let mut g_mean = 0.0;
        for (i, line) in self.lines.iter().enumerate() {
            let g = 10.0f32.powf(-3.0 * line.len() as f32 / (self.sr * rt60));
            self.fb[i] = g;
            g_mean += 0.25 * g;
        }
        // Bigger rooms ring longer and a little louder, not 10 dB louder.
        self.in_gain = (1.0 - g_mean * g_mean).max(0.0).powf(0.35);
        let fc = 7_000.0 * 0.5f32.powf(room.clamp(0.0, 1.0));
        self.damp_a = (-TAU * fc / self.sr).exp();
        for z in &mut self.damp {
            *z = flush(*z);
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> (f32, f32) {
        let pre_out = self.pre[self.pre_pos];
        self.pre[self.pre_pos] = x;
        self.pre_pos += 1;
        if self.pre_pos == self.pre.len() {
            self.pre_pos = 0;
        }
        let diffused = self.diff[0].process(pre_out);
        let v = self.diff[1].process(diffused) * self.in_gain;
        let o: [f32; 4] = std::array::from_fn(|i| self.lines[i][self.pos[i]]);
        let mut s = [0.0f32; 4];
        for i in 0..4 {
            self.damp[i] = o[i] + self.damp_a * (self.damp[i] - o[i]);
            s[i] = self.damp[i] * self.fb[i];
        }
        let h = [
            0.5 * (s[0] + s[1] + s[2] + s[3]),
            0.5 * (s[0] - s[1] + s[2] - s[3]),
            0.5 * (s[0] + s[1] - s[2] - s[3]),
            0.5 * (s[0] - s[1] - s[2] + s[3]),
        ];
        let sign = [1.0, -1.0, 1.0, -1.0];
        for i in 0..4 {
            self.lines[i][self.pos[i]] = flush(h[i] + sign[i] * v);
            self.pos[i] += 1;
            if self.pos[i] == self.lines[i].len() {
                self.pos[i] = 0;
            }
        }
        (0.5 * (o[0] + o[2]), 0.5 * (o[1] + o[3]))
    }
}

/// Sub-sources: 0 = the point source, 1 / 2 = decorrelated copies at −/+ the
/// SPREAD angle. At SPREAD 0 only the point source carries signal.
const SUBS: usize = 3;
/// Decorrelator allpass lengths at 48 kHz, one chain per side sub-source.
const DECORR_48K: [[f32; 3]; 2] = [[89.0, 151.0, 233.0], [113.0, 167.0, 241.0]];
const DECORR_G: f32 = 0.6;

// Per-sample ramped values (index into `Ramp`): six per sub-source, then globals.
const R_PER_SUB: usize = 6;
const R_GL: usize = 0;
const R_GR: usize = 1;
const R_DL: usize = 2;
const R_DR: usize = 3;
const R_AL: usize = 4;
const R_AR: usize = 5;
const R_DIRECT: usize = SUBS * R_PER_SUB;
const R_SEND: usize = R_DIRECT + 1;
const R_AIR: usize = R_DIRECT + 2;
const R_DOPPLER: usize = R_DIRECT + 3;
const R_CENTER: usize = R_DIRECT + 4;
const R_SIDE: usize = R_DIRECT + 5;
const R_WET: usize = R_DIRECT + 6;
const RAMP_N: usize = R_DIRECT + 7;

#[inline]
const fn ri(sub: usize, k: usize) -> usize {
    sub * R_PER_SUB + k
}

#[derive(Clone, Copy)]
struct Ramp {
    cur: [f32; RAMP_N],
    step: [f32; RAMP_N],
}

impl Ramp {
    fn retarget(&mut self, target: &[f32; RAMP_N]) {
        let inv = 1.0 / CTRL as f32;
        for i in 0..RAMP_N {
            self.step[i] = (target[i] - self.cur[i]) * inv;
        }
    }

    fn snap(&mut self, target: &[f32; RAMP_N]) {
        self.cur = *target;
        self.step = [0.0; RAMP_N];
    }

    #[inline]
    fn advance(&mut self) {
        for i in 0..RAMP_N {
            self.cur[i] += self.step[i];
        }
    }
}

/// Runs on the keys bus after the wavetable voices; replaces their panning
/// with one spatialized source.
pub struct SpaceSpatializer {
    sr: f32,
    enabled: bool,
    /// 0 = dry bus, 1 = fully spatialized. Ramps on enable / disable.
    mix: f32,
    params: SpaceParams,
    fresh: bool,

    dir: [f32; 3],
    log_dist: f32,
    room: f32,
    spread: f32,
    doppler: f32,
    doppler_delay: f32,
    k_dir: f32,
    k_dist: f32,
    k_slow: f32,
    k_doppler: f32,

    ramp: Ramp,
    ctrl_left: usize,

    doppler_line: FracDelay,
    air_z: f32,
    shelf: Svf,
    notch: [Svf; 2],
    decorr: [[Allpass; 3]; 2],
    itd: [FracDelay; SUBS],
    shadow: [[ShadowShelf; 2]; SUBS],
    shadow_coefs: ShadowCoefs,
    room_fx: Room,
}

impl SpaceSpatializer {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let k = |tau: f32| 1.0 - (-(CTRL as f32) / (tau * sr)).exp();
        let scale = sr / 48_000.0;
        let chain =
            |lens: [f32; 3]| lens.map(|n| Allpass::new((n * scale).round() as usize, DECORR_G));
        let max_doppler = (RANGE_MAX_M - D_NEAR_M) / SPEED_OF_SOUND * sr;
        let max_itd = SPACE_ITD_MAX_S * sr + DELAY_BASE + 2.0;
        let mut s = Self {
            sr,
            enabled: false,
            mix: 0.0,
            params: SpaceParams::default(),
            fresh: true,
            dir: [0.0, 1.0, 0.0],
            log_dist: D_REF_M.ln(),
            room: 0.0,
            spread: 0.0,
            doppler: 0.0,
            doppler_delay: 0.0,
            k_dir: k(TAU_DIR_S),
            k_dist: k(TAU_DIST_S),
            k_slow: k(TAU_SLOW_S),
            k_doppler: k(TAU_DOPPLER_S),
            ramp: Ramp {
                cur: [0.0; RAMP_N],
                step: [0.0; RAMP_N],
            },
            ctrl_left: 0,
            doppler_line: FracDelay::new(max_doppler + DELAY_BASE + 2.0),
            air_z: 0.0,
            shelf: Svf::new(),
            notch: [Svf::new(), Svf::new()],
            decorr: [chain(DECORR_48K[0]), chain(DECORR_48K[1])],
            itd: std::array::from_fn(|_| FracDelay::new(max_itd)),
            shadow: [[ShadowShelf::new(); 2]; SUBS],
            shadow_coefs: ShadowCoefs::new(sr),
            room_fx: Room::new(sr),
        };
        s.snap_to_params();
        s
    }

    pub fn set_enabled(&mut self, on: bool) {
        if on && !self.enabled && self.mix <= 0.0 {
            self.fresh = true;
        }
        self.enabled = on;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// True while enabled or still fading out.
    pub fn active(&self) -> bool {
        self.enabled || self.mix > 0.0
    }

    pub fn params(&self) -> SpaceParams {
        self.params
    }

    pub fn set_params(&mut self, params: SpaceParams) {
        self.params = params;
    }

    pub fn set_param(&mut self, index: usize, unit: f32) {
        self.params.set(index, unit);
    }

    fn target_dir(&self) -> [f32; 3] {
        direction(self.params.azimuth_deg(), self.params.elevation_deg())
    }

    fn snap_to_params(&mut self) {
        self.dir = self.target_dir();
        self.log_dist = self.params.distance_m().ln();
        self.room = self.params.room;
        self.spread = self.params.spread;
        self.doppler = self.params.doppler;
        self.doppler_delay = self.doppler_target();
        let target = self.control_targets();
        self.ramp.snap(&target);
    }

    fn reset_state(&mut self) {
        self.doppler_line.clear();
        self.air_z = 0.0;
        self.shelf.reset();
        for n in &mut self.notch {
            n.reset();
        }
        for ap in self.decorr.iter_mut().flatten() {
            ap.clear();
        }
        for line in &mut self.itd {
            line.clear();
        }
        self.shadow = [[ShadowShelf::new(); 2]; SUBS];
        self.room_fx.clear();
        self.ctrl_left = 0;
    }

    fn doppler_target(&self) -> f32 {
        let d = self.log_dist.exp();
        self.doppler * (d - D_NEAR_M).max(0.0) / SPEED_OF_SOUND * self.sr
    }

    fn smooth(&mut self) {
        let t = self.target_dir();
        for i in 0..3 {
            self.dir[i] += (t[i] - self.dir[i]) * self.k_dir;
        }
        let ld = self.params.distance_m().ln();
        self.log_dist += (ld - self.log_dist) * self.k_dist;
        self.room += (self.params.room - self.room) * self.k_slow;
        self.spread += (self.params.spread - self.spread) * self.k_slow;
        self.doppler += (self.params.doppler - self.doppler) * self.k_slow;
        let want = self.doppler_target();
        let max_step = DOPPLER_MAX_RATE * CTRL as f32;
        let step = ((want - self.doppler_delay) * self.k_doppler).clamp(-max_step, max_step);
        self.doppler_delay =
            (self.doppler_delay + step).clamp(0.0, self.doppler_line.max_delay() - 4.0);
    }

    /// Recomputes filters and returns the per-sample targets for the next block.
    fn control_targets(&mut self) -> [f32; RAMP_N] {
        let sr = self.sr;
        let mut t = [0.0f32; RAMP_N];
        let [dx, dy, dz] = self.dir;

        let w = (self.spread * SPREAD_MAX_DEG).to_radians();
        let (sw, cw) = w.sin_cos();
        for (sub, side) in [(0usize, 0.0f32), (1, -1.0), (2, 1.0)] {
            // Lateral component after turning about the vertical axis
            // (+ turns the source to the right).
            let x = if side == 0.0 {
                dx
            } else {
                dx * cw + side * dy * sw
            };
            let p = x.clamp(-1.0, 1.0);
            let itd = space_itd_s(p) * sr;
            t[ri(sub, R_DL)] = DELAY_BASE + itd.max(0.0);
            t[ri(sub, R_DR)] = DELAY_BASE + (-itd).max(0.0);
            let phi = FRAC_PI_4 * (1.0 + PAN_DEPTH * p);
            t[ri(sub, R_GL)] = SQRT_2 * phi.cos();
            t[ri(sub, R_GR)] = SQRT_2 * phi.sin();
            let shadow_db = |c: f32| {
                if c >= 0.0 {
                    NEAR_HF_DB * c
                } else {
                    FAR_HF_DB * c
                }
            };
            t[ri(sub, R_AL)] = db_to_gain(shadow_db(-p));
            t[ri(sub, R_AR)] = db_to_gain(shadow_db(p));
        }

        let z = dz.clamp(-1.0, 1.0);
        let el = z.asin().to_degrees();
        let tilt = if z >= 0.0 { UP_DB * z } else { DOWN_DB * z };
        let rear = REAR_DB * (-dy).max(0.0);
        self.shelf.set_high_shelf(SHELF_HZ, 0.7, tilt + rear, sr);
        let nt = ((el - NOTCH_EL_LO) / (NOTCH_EL_HI - NOTCH_EL_LO)).clamp(0.0, 1.0);
        let f1 = NOTCH_LO_HZ * (NOTCH_HI_HZ / NOTCH_LO_HZ).powf(nt);
        let up = (el / 90.0).clamp(0.0, 1.0).powf(1.5);
        let depth = NOTCH_DEPTH_DB + (NOTCH_ZENITH_DB - NOTCH_DEPTH_DB) * up;
        self.notch[0].set_bell(f1, 2.2, depth, sr);
        self.notch[1].set_bell((1.5 * f1).min(0.42 * sr), 3.0, 0.5 * depth, sr);

        let d = self.log_dist.exp();
        // Energy split: point source c², each decorrelated side s² / 2.
        let (s, c) = (self.spread * FRAC_PI_4).sin_cos();
        t[R_CENTER] = c;
        t[R_SIDE] = s * std::f32::consts::FRAC_1_SQRT_2;
        // Split the upward lift into half treble boost, half overall cut so a
        // source overhead is brighter without getting hotter.
        t[R_DIRECT] = space_distance_gain(d) * db_to_gain(-0.5 * tilt.max(0.0));
        let fc = space_air_cutoff_hz(d, sr);
        t[R_AIR] = (-TAU * fc / sr).exp();
        let open = (self.room / ROOM_OPEN_AIR).clamp(0.0, 1.0);
        t[R_SEND] = wet_share(d);
        t[R_WET] = ROOM_WET * open;
        self.room_fx.set_room(self.room);
        t[R_DOPPLER] = DELAY_BASE + self.doppler_delay;

        self.air_z = flush(self.air_z);
        self.shelf.flush();
        for n in &mut self.notch {
            n.flush();
        }
        for ear in self.shadow.iter_mut().flatten() {
            ear.x1 = flush(ear.x1);
            ear.y1 = flush(ear.y1);
        }
        t
    }

    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.enabled && self.mix <= 0.0 {
            return;
        }
        if self.fresh {
            self.fresh = false;
            self.reset_state();
            self.snap_to_params();
        }
        let fade = 1.0 / (FADE_S * self.sr);
        let n = left.len().min(right.len());
        for i in 0..n {
            if self.ctrl_left == 0 {
                self.smooth();
                let target = self.control_targets();
                self.ramp.retarget(&target);
                self.ctrl_left = CTRL;
            }
            self.ctrl_left -= 1;
            self.ramp.advance();
            let r = &self.ramp.cur;

            let dry_l = left[i];
            let dry_r = right[i];
            self.doppler_line.push(0.5 * (dry_l + dry_r));
            let src = self.doppler_line.read(r[R_DOPPLER]);

            let (wet_l, wet_r) = self.room_fx.process(src * r[R_SEND]);
            let wet_mono = 0.5 * (wet_l + wet_r);
            let wet_scale = r[R_WET];
            let wet_side = 0.5 * (wet_l - wet_r);

            self.air_z = src + r[R_AIR] * (self.air_z - src);
            let air = self.shelf.process(self.air_z);
            let mut y = self.notch[0].process(air);
            y = self.notch[1].process(y);
            y *= r[R_DIRECT];

            let mut dec = [y; 2];
            for (chain, d) in self.decorr.iter_mut().zip(dec.iter_mut()) {
                for ap in chain.iter_mut() {
                    *d = ap.process(*d);
                }
                // Drop the chain's direct (−g³) term so the copy is uncorrelated
                // with the point source at lag 0 and the image stays centered.
                *d += DECORR_G * DECORR_G * DECORR_G * y;
            }
            let sub_in = [r[R_CENTER] * y, r[R_SIDE] * dec[0], r[R_SIDE] * dec[1]];
            let mut out_l = 0.0;
            let mut out_r = 0.0;
            for sub in 0..SUBS {
                self.itd[sub].push(sub_in[sub]);
                let el = self.itd[sub].read(r[ri(sub, R_DL)]);
                let er = self.itd[sub].read(r[ri(sub, R_DR)]);
                let el = self.shadow[sub][0].process(el, r[ri(sub, R_AL)], &self.shadow_coefs);
                let er = self.shadow[sub][1].process(er, r[ri(sub, R_AR)], &self.shadow_coefs);
                out_l += r[ri(sub, R_GL)] * el;
                out_r += r[ri(sub, R_GR)] * er;
            }
            let gl = r[ri(0, R_GL)];
            let gr = r[ri(0, R_GR)];
            out_l += wet_scale * (gl * wet_mono * WET_DIRECT + wet_side * WET_AMBIENT);
            out_r += wet_scale * (gr * wet_mono * WET_DIRECT - wet_side * WET_AMBIENT);

            if self.enabled {
                self.mix = (self.mix + fade).min(1.0);
            } else {
                self.mix = (self.mix - fade).max(0.0);
            }
            left[i] = dry_l + self.mix * (out_l - dry_l);
            right[i] = dry_r + self.mix * (out_r - dry_r);
        }
        if !self.enabled && self.mix <= 0.0 {
            self.fresh = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    /// Past the 20 ms enable crossfade: the output is fully spatialized.
    const SETTLE: usize = 2_048;

    fn azim_unit(deg: f32) -> f32 {
        deg / 360.0 + 0.5
    }

    fn elev_unit(deg: f32) -> f32 {
        deg / 180.0 + 0.5
    }

    fn dry(params: SpaceParams) -> SpaceParams {
        SpaceParams {
            room: 0.0,
            ..params
        }
    }

    fn noise(n: usize) -> Vec<f32> {
        let mut s = 0x1234_5678u32;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32) * 2.0 - 1.0
            })
            .collect()
    }

    fn sine(n: usize, hz: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * hz * i as f32 / SR).sin())
            .collect()
    }

    fn impulse(n: usize, at: usize) -> Vec<f32> {
        let mut x = vec![0.0; n];
        x[at] = 1.0;
        x
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn db(x: f32) -> f32 {
        20.0 * x.max(1e-12).log10()
    }

    fn render(params: SpaceParams, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut s = SpaceSpatializer::new(SR);
        s.set_params(params);
        s.set_enabled(true);
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        for (cl, cr) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            s.process_stereo(cl, cr);
        }
        (l, r)
    }

    /// Renders with `step(block_index, &mut spatializer)` called before each 64-sample block.
    fn render_moving(
        params: SpaceParams,
        input: &[f32],
        mut step: impl FnMut(usize, &mut SpaceSpatializer),
    ) -> (Vec<f32>, Vec<f32>) {
        let mut s = SpaceSpatializer::new(SR);
        s.set_params(params);
        s.set_enabled(true);
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        for (b, (cl, cr)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
            step(b, &mut s);
            s.process_stereo(cl, cr);
        }
        (l, r)
    }

    fn max_step(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    /// Magnitude of the DFT of `h` at `hz`.
    fn mag_at(h: &[f32], hz: f32) -> f32 {
        let w = TAU * hz / SR;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (n, &v) in h.iter().enumerate() {
            let (s, c) = ((w * n as f32) as f64).sin_cos();
            re += v as f64 * c;
            im -= v as f64 * s;
        }
        (re * re + im * im).sqrt() as f32
    }

    fn band_energy(h: &[f32], lo: f32, hi: f32) -> f32 {
        let mut e = 0.0;
        let mut f = lo;
        while f <= hi {
            e += mag_at(h, f).powi(2);
            f += 100.0;
        }
        e
    }

    /// Left-ear impulse response of the direct path.
    fn ir_left(params: SpaceParams) -> Vec<f32> {
        let (l, _) = render(dry(params), &impulse(SETTLE + 2_048, SETTLE));
        l[SETTLE..].to_vec()
    }

    fn onset(x: &[f32]) -> usize {
        let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        x.iter().position(|v| v.abs() > 1e-3 * peak).unwrap()
    }

    /// Lag (samples) at which `l[n] ≈ r[n − lag]`: + means the left ear is late.
    fn xcorr_lag(l: &[f32], r: &[f32], max_lag: i32) -> i32 {
        let mut best = (0, f32::MIN);
        for lag in -max_lag..=max_lag {
            let mut acc = 0.0;
            for n in max_lag as usize..l.len() - max_lag as usize {
                acc += l[n] * r[(n as i32 - lag) as usize];
            }
            if acc > best.1 {
                best = (lag, acc);
            }
        }
        best.0
    }

    #[test]
    fn source_on_the_right_is_louder_and_earlier_on_the_right() {
        let x = noise(SR as usize);
        for (deg, louder_right) in [(90.0, true), (-90.0, false), (30.0, true), (-30.0, false)] {
            let p = dry(SpaceParams {
                azim: azim_unit(deg),
                ..Default::default()
            });
            let (l, r) = render(p, &x);
            let (l, r) = (&l[SETTLE..], &r[SETTLE..]);
            let ild = db(rms(r)) - db(rms(l));
            let lag = xcorr_lag(l, r, 60);
            if louder_right {
                assert!(ild > 6.0, "{deg}°: right should be louder, ILD {ild:.1} dB");
                assert!(lag > 0, "{deg}°: right should lead, lag {lag}");
            } else {
                assert!(ild < -6.0, "{deg}°: left should be louder, ILD {ild:.1} dB");
                assert!(lag < 0, "{deg}°: left should lead, lag {lag}");
            }
        }
        let p = dry(SpaceParams {
            azim: azim_unit(90.0),
            ..Default::default()
        });
        let (l, r) = render(p, &x);
        let ild = db(rms(&r[SETTLE..])) - db(rms(&l[SETTLE..]));
        assert!(
            ild > 18.0,
            "a source at the right ear needs a big broadband ILD, got {ild:.1} dB"
        );
    }

    #[test]
    fn itd_follows_woodworth_and_stays_in_range() {
        let max_ms = space_itd_s(1.0) * 1e3;
        assert!((0.62..=0.70).contains(&max_ms), "max ITD {max_ms:.3} ms");
        assert_eq!(space_itd_s(0.0), 0.0);
        assert!((space_itd_s(-1.0) + space_itd_s(1.0)).abs() < 1e-9);
        let mut last = space_itd_s(-1.0);
        for i in -99..=100 {
            let itd = space_itd_s(i as f32 / 100.0);
            assert!(itd > last, "ITD must rise with the lateral angle");
            last = itd;
        }

        // Measured through the whole chain: the onset gap between the ears.
        for (deg, want_ms) in [
            (90.0f32, max_ms),
            (30.0, space_itd_s(0.5) * 1e3),
            (-90.0, -max_ms),
        ] {
            let p = dry(SpaceParams {
                azim: azim_unit(deg),
                ..Default::default()
            });
            let (l, r) = render(p, &impulse(SETTLE + 1_024, SETTLE));
            let gap = onset(&l[SETTLE..]) as f32 - onset(&r[SETTLE..]) as f32;
            let gap_ms = gap / SR * 1e3;
            assert!(
                (gap_ms - want_ms).abs() < 0.05,
                "{deg}°: ear onset gap {gap_ms:.3} ms, want {want_ms:.3} ms"
            );
        }
        for deg in [0.0f32, 180.0] {
            let p = dry(SpaceParams {
                azim: azim_unit(deg),
                ..Default::default()
            });
            let (l, r) = render(p, &impulse(SETTLE + 1_024, SETTLE));
            assert_eq!(
                onset(&l[SETTLE..]),
                onset(&r[SETTLE..]),
                "{deg}°: no ITD on the median plane"
            );
        }
    }

    #[test]
    fn left_and_right_are_mirror_images() {
        let x = noise(12_000);
        for deg in [20.0f32, 75.0, 140.0] {
            let p = |d: f32| {
                dry(SpaceParams {
                    azim: azim_unit(d),
                    elev: elev_unit(15.0),
                    ..Default::default()
                })
            };
            let (l1, r1) = render(p(deg), &x);
            let (l2, r2) = render(p(-deg), &x);
            let err = l1
                .iter()
                .zip(&r2)
                .chain(r1.iter().zip(&l2))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(err < 1e-4, "±{deg}° should mirror exactly, err {err}");
        }
    }

    #[test]
    fn distance_is_monotonic_and_continuous() {
        // Packing round-trips every value, including both sides of 0.5.
        for index in 0..SPACE_PARAM_COUNT {
            for unit in [0.0f32, 0.3, 0.49, 0.5, 0.51, 0.7, 1.0] {
                let (i, u) = unpack_space_param(pack_space_param(index, unit));
                assert_eq!(i, index);
                assert!(
                    (u - unit).abs() < 1e-3,
                    "index {index}: {unit} came back as {u}"
                );
            }
        }

        let x = noise(SETTLE + 8_192);
        let level = |dist: f32| {
            let (l, r) = render(
                dry(SpaceParams {
                    dist,
                    ..Default::default()
                }),
                &x,
            );
            db(rms(&l[SETTLE..]).hypot(rms(&r[SETTLE..])))
        };
        let mut prev = level(0.0);
        for i in 1..=50 {
            let dist = i as f32 / 50.0;
            let now = level(dist);
            assert!(
                now < prev,
                "louder further away at {dist}: {now:.2} vs {prev:.2} dB"
            );
            assert!(
                prev - now < 1.6,
                "level jump at {dist}: {:.2} dB",
                prev - now
            );
            prev = now;
        }
        let span = level(0.0) - level(1.0);
        assert!(span > 20.0, "near → far should span > 20 dB, got {span:.1}");
        let mid = [level(0.49), level(0.5), level(0.51)];
        assert!(
            mid[0] > mid[1] && mid[1] > mid[2] && mid[0] - mid[2] < 1.0,
            "{mid:?}"
        );

        let mut last = f32::MAX;
        for i in 0..=100 {
            let g = space_distance_gain(i as f32 * 0.4);
            assert!(g < last && g >= GAIN_FLOOR);
            last = g;
        }
        let nearest = SpaceParams {
            dist: 0.0,
            ..Default::default()
        }
        .distance_m();
        assert_eq!(nearest, D_NEAR_M);
        let near_db = db(space_distance_gain(nearest));
        assert!(
            (3.0..5.0).contains(&near_db),
            "near-field clamp at {near_db:.1} dB"
        );
        assert!(
            space_distance_gain(0.0) < 2.5,
            "even 0 m stays finite and clamped"
        );
    }

    #[test]
    fn far_sources_are_darker_and_wetter() {
        let x = noise(SETTLE + 24_000);
        let mut last_bright = f32::MAX;
        let mut last_dr = f32::MAX;
        for dist in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let p = SpaceParams {
                dist,
                room: 0.5,
                ..Default::default()
            };
            let (dl, _) = render(dry(p), &x);
            let (wl, _) = render(p, &x);
            let direct = &dl[SETTLE..];
            let diff: Vec<f32> = direct.windows(2).map(|w| w[1] - w[0]).collect();
            let bright = rms(&diff) / rms(direct);
            assert!(
                bright < last_bright,
                "air absorption: dist {dist} not darker"
            );
            last_bright = bright;

            let reverb: Vec<f32> = wl[SETTLE..]
                .iter()
                .zip(direct)
                .map(|(w, d)| w - d)
                .collect();
            let dr = db(rms(direct)) - db(rms(&reverb));
            assert!(
                dr < last_dr,
                "dist {dist}: direct/reverb {dr:.1} dB did not fall"
            );
            last_dr = dr;
        }
        assert!(
            last_dr < -6.0,
            "far end should be mostly room, D/R {last_dr:.1} dB"
        );
        let p = SpaceParams {
            dist: 0.0,
            room: 0.5,
            ..Default::default()
        };
        let (dl, _) = render(dry(p), &x);
        let (wl, _) = render(p, &x);
        let reverb: Vec<f32> = wl[SETTLE..]
            .iter()
            .zip(&dl[SETTLE..])
            .map(|(w, d)| w - d)
            .collect();
        let near_dr = db(rms(&dl[SETTLE..])) - db(rms(&reverb));
        assert!(
            near_dr > 12.0,
            "near source should be mostly direct, D/R {near_dr:.1} dB"
        );
    }

    #[test]
    fn room_zero_is_open_air() {
        let x = noise(SETTLE + 4_096);
        let p = SpaceParams {
            room: 0.0,
            ..Default::default()
        };
        let (l, _) = render(p, &impulse(SETTLE + 48_000, SETTLE));
        let tail = rms(&l[SETTLE + 4_000..]);
        assert!(tail < 1e-6, "no reverb tail in open air, got {tail}");
        let (l, _) = render(SpaceParams { room: 1.0, ..p }, &x);
        assert!(rms(&l[SETTLE..]) > 0.01);
    }

    fn notch_hz(h: &[f32]) -> f32 {
        let mut best = (0.0, f32::MAX);
        let mut f = 4_500.0;
        while f <= 12_500.0 {
            let m = mag_at(h, f);
            if m < best.1 {
                best = (f, m);
            }
            f += 50.0;
        }
        best.0
    }

    #[test]
    fn elevation_moves_the_pinna_notch_and_tilts_brightness() {
        let at = |deg: f32| {
            ir_left(SpaceParams {
                elev: elev_unit(deg),
                ..Default::default()
            })
        };
        let (down, level, up) = (at(-40.0), at(0.0), at(40.0));
        let notches = [notch_hz(&down), notch_hz(&level), notch_hz(&up)];
        assert!(
            notches[0] + 1_000.0 < notches[1] && notches[1] + 1_000.0 < notches[2],
            "notch should climb with elevation: {notches:?} Hz"
        );
        assert!((5_000.0..7_000.0).contains(&notches[0]), "{notches:?}");
        assert!((8_500.0..11_000.0).contains(&notches[2]), "{notches:?}");
        for (h, f) in [(&down, notches[0]), (&up, notches[2])] {
            let depth = db(mag_at(h, f)) - db(mag_at(h, f * 0.7));
            assert!(depth < -8.0, "notch at {f} Hz only {depth:.1} dB deep");
        }

        let hf = |h: &[f32]| 10.0 * band_energy(h, 4_000.0, 14_000.0).log10();
        let tilt = hf(&at(45.0)) - hf(&at(-45.0));
        assert!(
            tilt > 6.0,
            "above should be clearly brighter than below: {tilt:.1} dB"
        );
        let lf = |h: &[f32]| 10.0 * band_energy(h, 200.0, 1_000.0).log10();
        assert!(
            (lf(&up) - lf(&down)).abs() < 3.0,
            "elevation should barely move the lows"
        );
    }

    #[test]
    fn behind_is_darker_than_in_front() {
        let front = ir_left(SpaceParams::default());
        let back = ir_left(SpaceParams {
            azim: azim_unit(180.0),
            ..Default::default()
        });
        let hf = |h: &[f32]| 10.0 * band_energy(h, 3_500.0, 12_000.0).log10();
        let dip = hf(&front) - hf(&back);
        assert!(dip > 4.0, "rear should be duller by > 4 dB, got {dip:.1}");
        let lf = |h: &[f32]| 10.0 * band_energy(h, 100.0, 800.0).log10();
        assert!((lf(&front) - lf(&back)).abs() < 1.0);
    }

    #[test]
    fn sweeping_azimuth_round_the_head_never_clicks() {
        // 200 Hz at −6 dBFS: the steepest clean step is ~0.013 × the ear gain.
        let x = sine(SR as usize * 4, 200.0, 0.5);
        let blocks = x.len() / 64;
        let p = SpaceParams {
            room: 0.3,
            ..Default::default()
        };
        let (l, r) = render_moving(p, &x, |b, s| {
            // Two full turns, crossing the back (unit 1 → 0) each time.
            let u = (0.5 + 2.0 * b as f32 / blocks as f32).fract();
            s.set_param(SPACE_UI_AZIM, u);
        });
        let (sl, sr) = (max_step(&l[SETTLE..]), max_step(&r[SETTLE..]));
        assert!(sl < 0.03 && sr < 0.03, "sweep steps L {sl:.4} R {sr:.4}");
        assert!(rms(&l[SETTLE..]) > 0.05 && rms(&r[SETTLE..]) > 0.05);
    }

    #[test]
    fn abrupt_moves_are_smoothed() {
        let x = sine(SR as usize, 200.0, 0.5);
        let cases: [(usize, f32, f32); 8] = [
            (SPACE_UI_AZIM, azim_unit(-90.0), azim_unit(90.0)),
            (SPACE_UI_AZIM, azim_unit(-170.0), azim_unit(170.0)),
            (SPACE_UI_ELEV, 0.0, 1.0),
            (SPACE_UI_DIST, 0.0, 1.0),
            (SPACE_UI_DIST, 1.0, 0.0),
            (SPACE_UI_ROOM, 0.0, 1.0),
            (SPACE_UI_SPREAD, 0.0, 1.0),
            (SPACE_UI_RANGE, 0.0, 1.0),
        ];
        for (index, from, to) in cases {
            let mut p = SpaceParams {
                doppler: 0.0,
                ..Default::default()
            };
            p.set(index, from);
            let (l, r) = render_moving(p, &x, |b, s| {
                if b == 200 {
                    s.set_param(index, to);
                }
            });
            let steps = max_step(&l[SETTLE..]).max(max_step(&r[SETTLE..]));
            assert!(steps < 0.03, "param {index} {from} → {to}: step {steps:.4}");
        }
        // Doppler on: a 0.5 m → 10 m jump glides the delay instead of skipping.
        let p = SpaceParams {
            doppler: 1.0,
            dist: 0.0,
            room: 0.0,
            ..Default::default()
        };
        let (l, r) = render_moving(p, &x, |b, s| {
            if b == 200 {
                s.set_param(SPACE_UI_DIST, 1.0);
            }
        });
        let steps = max_step(&l[SETTLE..]).max(max_step(&r[SETTLE..]));
        assert!(steps < 0.03, "doppler glide step {steps:.4}");
    }

    #[test]
    fn enable_and_disable_crossfade() {
        let x = sine(SR as usize / 2, 200.0, 0.5);
        let mut s = SpaceSpatializer::new(SR);
        s.set_params(dry(SpaceParams {
            azim: azim_unit(90.0),
            ..Default::default()
        }));
        let mut l = x.clone();
        let mut r = x.clone();
        for (b, (cl, cr)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
            match b {
                10 => s.set_enabled(true),
                200 => s.set_enabled(false),
                _ => {}
            }
            s.process_stereo(cl, cr);
        }
        let steps = max_step(&l).max(max_step(&r));
        assert!(steps < 0.03, "toggle step {steps:.4}");
        assert!(!s.active(), "fully faded out after disable");
        let tail = 300 * 64;
        assert_eq!(
            &l[tail..tail + 64],
            &x[tail..tail + 64],
            "bypass is bit exact"
        );
    }

    #[test]
    fn spread_widens_without_changing_loudness() {
        let x = noise(SETTLE + 24_000);
        let corr_and_level = |spread: f32| {
            let (l, r) = render(
                dry(SpaceParams {
                    spread,
                    ..Default::default()
                }),
                &x,
            );
            let (l, r) = (&l[SETTLE..], &r[SETTLE..]);
            let c = l.iter().zip(r).map(|(a, b)| a * b).sum::<f32>()
                / (l.iter().map(|v| v * v).sum::<f32>() * r.iter().map(|v| v * v).sum::<f32>())
                    .sqrt();
            (c, db(rms(l)), db(rms(r)))
        };
        let (c0, l0, r0) = corr_and_level(0.0);
        let (c1, l1, r1) = corr_and_level(1.0);
        assert!(
            c0 > 0.99 && c1 < 0.6,
            "spread should decorrelate the ears: {c0:.2} → {c1:.2}"
        );
        assert!(
            (l1 - l0).abs() < 1.5 && (r1 - r0).abs() < 1.5,
            "level {l0:.1}/{r0:.1} → {l1:.1}/{r1:.1}"
        );
        assert!(
            (l1 - r1).abs() < 0.5,
            "a wide source in front stays centered"
        );
    }

    #[test]
    fn front_level_matches_the_dry_bus() {
        // Entering 3D SPACE at the default spot should not jump in loudness.
        let x: Vec<f32> = (0..SETTLE + 24_000)
            .map(|i| 0.5 * (2.0 * (i as f32 * 220.0 / SR).fract() - 1.0))
            .collect();
        let (l, r) = render(dry(SpaceParams::default()), &x);
        let change = db(rms(&l[SETTLE..])) - db(rms(&x[SETTLE..]));
        assert!(
            change.abs() < 2.0,
            "front at 1 m changes level by {change:.1} dB"
        );
        assert!((db(rms(&l[SETTLE..])) - db(rms(&r[SETTLE..]))).abs() < 0.01);
    }

    #[test]
    fn output_stays_finite_and_bounded_everywhere() {
        let x = noise(4_096);
        for azim in [0.0f32, 0.3, 0.5, 0.8, 1.0] {
            for elev in [0.0f32, 0.5, 1.0] {
                for dist in [0.0f32, 1.0] {
                    let p = SpaceParams {
                        azim,
                        elev,
                        dist,
                        room: 1.0,
                        spread: 1.0,
                        doppler: 1.0,
                        range: 1.0,
                    };
                    let (l, r) = render(p, &x);
                    assert!(
                        l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 6.0),
                        "{p:?}"
                    );
                }
            }
        }
        let mut s = SpaceSpatializer::new(SR);
        s.set_param(SPACE_UI_AZIM, f32::NAN);
        assert_eq!(s.params().azim, 0.5, "non-finite input is ignored");
    }

    #[test]
    fn slider_labels_and_indices_line_up() {
        assert!(SPACE_SLIDER_COUNT <= 8);
        assert_eq!(SPACE_SLIDER_LABELS.len(), SPACE_SLIDER_COUNT);
        for banned in ["MORPH", "TONE", "ATTACK"] {
            assert!(
                !SPACE_SLIDER_LABELS.contains(&banned),
                "{banned} is not a spatial control"
            );
        }
        for (index, label) in [
            (SPACE_UI_AZIM, "AZIM"),
            (SPACE_UI_ELEV, "ELEV"),
            (SPACE_UI_DIST, "DIST"),
            (SPACE_UI_RANGE, "RANGE"),
            (SPACE_UI_ROOM, "ROOM"),
            (SPACE_UI_SPREAD, "SPREAD"),
            (SPACE_UI_DOPPLER, "DOPPLER"),
            (SPACE_UI_LEVEL, "LEVEL"),
        ] {
            assert_eq!(SPACE_SLIDER_LABELS[index], label);
        }
        assert_eq!(
            SPACE_PARAM_COUNT, SPACE_UI_LEVEL,
            "LEVEL is the only non-packed row"
        );

        let mut p = SpaceParams::default();
        for index in 0..SPACE_PARAM_COUNT {
            p.set(index, 0.37);
            assert_eq!(p.get(index), 0.37, "set/get index {index}");
        }
        let mut p = SpaceParams::default();
        assert_eq!(p.value_text(SPACE_UI_AZIM), "FRONT");
        p.azim = 0.75;
        assert_eq!(p.value_text(SPACE_UI_AZIM), "R 90");
        p.azim = 0.25;
        assert_eq!(p.value_text(SPACE_UI_AZIM), "L 90");
        p.azim = 1.0;
        assert_eq!(p.value_text(SPACE_UI_AZIM), "BACK");
        assert_eq!(p.value_text(SPACE_UI_ELEV), "EAR LEVEL");
        p.elev = elev_unit(30.0);
        assert_eq!(p.value_text(SPACE_UI_ELEV), "UP 30");
        assert_eq!(p.value_text(SPACE_UI_DIST), "1.0 m");
        assert_eq!(p.value_text(SPACE_UI_RANGE), "EDGE 10 m");
        p.room = 0.0;
        assert_eq!(p.value_text(SPACE_UI_ROOM), "OPEN AIR");
        assert_eq!(p.value_text(SPACE_UI_SPREAD), "POINT");
        assert_eq!(p.value_text(SPACE_UI_DOPPLER), "OFF");
        let mut p = SpaceParams::default();
        for index in 0..SPACE_PARAM_COUNT {
            for unit in [0.0, 0.13, 0.5, 0.77, 1.0] {
                p.set(index, unit);
                let text = p.value_text(index);
                assert!(
                    !text.is_empty()
                        && text.len() <= 10
                        && text.bytes().all(|b| (32..=126).contains(&b)),
                    "index {index} unit {unit}: {text:?} must be short ASCII"
                );
            }
        }
    }

    #[test]
    fn pad_mapping_round_trips() {
        for azim in [0.05f32, 0.25, 0.5, 0.6, 0.75, 0.95] {
            for dist in [0.0f32, 0.4, 1.0] {
                let (x, y) = space_polar_to_pad(azim, dist);
                let (a, d) = space_pad_to_polar(x, y);
                assert!((a.unwrap() - azim).abs() < 1e-4 && (d - dist).abs() < 1e-4);
            }
        }
        let (a, _) = space_pad_to_polar(1.0, 0.0);
        assert!((a.unwrap() - 0.75).abs() < 1e-6, "pad right = source right");
        let (a, _) = space_pad_to_polar(0.0, 1.0);
        assert!((a.unwrap() - 0.5).abs() < 1e-6, "pad top = front");
        assert_eq!(space_pad_to_polar(0.0, 0.0), (None, 0.0));
    }

    #[test]
    fn sample_rate_changes_keep_the_itd_in_seconds() {
        for sr in [44_100.0f32, 96_000.0] {
            let mut s = SpaceSpatializer::new(sr);
            s.set_param(SPACE_UI_AZIM, azim_unit(90.0));
            s.set_param(SPACE_UI_ROOM, 0.0);
            s.set_enabled(true);
            let n = (sr * 0.1) as usize;
            let at = n / 2;
            let mut l = impulse(n, at);
            let mut r = l.clone();
            s.process_stereo(&mut l, &mut r);
            let gap_ms = (onset(&l[at..]) as f32 - onset(&r[at..]) as f32) / sr * 1e3;
            assert!(
                (gap_ms - SPACE_ITD_MAX_S * 1e3).abs() < 0.05,
                "{sr}: {gap_ms:.3} ms"
            );
        }
    }

    /// `cargo test -p jambox-core --release --lib space::tests::cpu_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn cpu_cost() {
        let x = noise(SR as usize * 10);
        let p = SpaceParams {
            room: 0.6,
            spread: 0.6,
            doppler: 1.0,
            ..Default::default()
        };
        let mut s = SpaceSpatializer::new(SR);
        s.set_params(p);
        s.set_enabled(true);
        let mut l = x.clone();
        let mut r = x.clone();
        let t = std::time::Instant::now();
        for (b, (cl, cr)) in l.chunks_mut(128).zip(r.chunks_mut(128)).enumerate() {
            s.set_param(SPACE_UI_AZIM, (b as f32 * 0.002).fract());
            s.process_stereo(cl, cr);
        }
        let secs = t.elapsed().as_secs_f64();
        let ns = secs * 1e9 / x.len() as f64;
        println!(
            "3D SPACE: {ns:.1} ns/sample, {:.2}% of one core at 48 kHz (sum {})",
            100.0 * secs / 10.0,
            rms(&l) + rms(&r)
        );
    }
}
