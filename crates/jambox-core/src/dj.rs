//! Two-deck DJ mixer: varispeed playback from RAM, cue, beat loops and
//! hold-to-capture loops, one-knob filter, equal-power crossfader, and
//! tempo/phase SYNC.
//!
//! Tracks arrive as `Arc<DjTrack>` built on a loader thread. The audio thread
//! only swaps pointers and hands replaced tracks back to the caller, so nothing
//! is allocated or freed in [`DjMixer::render`].
//!
//! Every discontinuity is masked: play/pause and cue use a short gain ramp,
//! position jumps (loop wrap, halve, seek, sync align) use an
//! equal-power crossfade between the old and new read heads.

use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

use crate::dj_analysis::{detect_beat_grid, overview, BeatGrid, DJ_OVERVIEW_BINS};

pub const DJ_DECKS: usize = 2;
/// Tempo fader span: ±16 % varispeed (pitch follows). SYNC may set a value
/// beyond it; TEMPO moves then only bring the deck back toward the range.
pub const DJ_TEMPO_RANGE: f32 = 0.16;
/// Loop length is `2^exp` beats: 1/32 .. 8.
pub const DJ_LOOP_EXP_MIN: i8 = -5;
pub const DJ_LOOP_EXP_MAX: i8 = 3;
pub const DJ_LOOP_EXP_DEFAULT: i8 = 2;
/// LOOP held at least this long captures a free loop from the press to the
/// release; shorter is a tap (beat loop).
pub const DJ_LOOP_HOLD_SEC: f64 = 0.3;
const PLAY_FADE_SEC: f32 = 0.005;
const JUMP_FADE_SEC: f32 = 0.003;
const PARAM_SMOOTH_SEC: f32 = 0.015;
const RATE_SMOOTH_SEC: f64 = 0.06;
const FILTER_COEF_EVERY: usize = 16;
/// Shortest loop worth engaging (right at the track start there may be no room).
const MIN_LOOP_FRAMES: f64 = 32.0;
/// Shortest loop crossfade (~0.3 ms): still an equal-power fade, not a cut.
const MIN_LOOP_XF: u32 = 16;
/// Phase-lock: correct a beat-phase error over about this long, at most ±1 %.
const PLL_SEC: f64 = 0.5;
const PLL_MAX: f64 = 0.01;
/// Master soft-clip knee; below it the mix is untouched.
const LIMIT_KNEE: f32 = 0.85;

/// Default control values (0..1). Level/master use a squared taper.
pub const DJ_DEFAULT_LEVEL: f32 = 0.85;
pub const DJ_DEFAULT_MASTER: f32 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DjButton {
    Play,
    Cue,
    Sync,
    Loop,
}

impl DjButton {
    pub const ALL: [DjButton; 4] = [Self::Play, Self::Cue, Self::Sync, Self::Loop];

    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "play" => Some(Self::Play),
            "cue" => Some(Self::Cue),
            "sync" => Some(Self::Sync),
            "loop" => Some(Self::Loop),
            _ => None,
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Cue => "cue",
            Self::Sync => "sync",
            Self::Loop => "loop",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DjParam {
    Crossfader,
    Master,
    /// Shared Bank B sampler level (touch / `dj_param`; not on K1–K8).
    Sampler,
    Level(u8),
    Filter(u8),
    Tempo(u8),
}

impl DjParam {
    pub fn parse(name: &str, deck: u8) -> Option<Self> {
        let deck = deck.min(DJ_DECKS as u8 - 1);
        match name {
            "xfade" | "crossfader" => Some(Self::Crossfader),
            "master" => Some(Self::Master),
            "sampler" => Some(Self::Sampler),
            "level" => Some(Self::Level(deck)),
            "filter" => Some(Self::Filter(deck)),
            "tempo" => Some(Self::Tempo(deck)),
            _ => None,
        }
    }

    pub fn default_value(self) -> f32 {
        match self {
            Self::Level(_) => DJ_DEFAULT_LEVEL,
            Self::Master => DJ_DEFAULT_MASTER,
            Self::Sampler => crate::dj_sampler::DJ_DEFAULT_SAMPLER,
            Self::Crossfader | Self::Filter(_) | Self::Tempo(_) => 0.5,
        }
    }

    /// `(name, deck)` for the `dj_param` request; inverse of [`Self::parse`].
    pub fn wire(self) -> (&'static str, u8) {
        match self {
            Self::Crossfader => ("xfade", 0),
            Self::Master => ("master", 0),
            Self::Sampler => ("sampler", 0),
            Self::Level(d) => ("level", d),
            Self::Filter(d) => ("filter", d),
            Self::Tempo(d) => ("tempo", d),
        }
    }
}

/// MPK K1–K8 (CC 70–77) and the on-screen slider order. The MPK's top knob
/// row (K1–K4) carries deck A, the bottom row (K5–K8) deck B.
pub const DJ_KNOB_PARAMS: [DjParam; 8] = [
    DjParam::Crossfader,
    DjParam::Level(0),
    DjParam::Filter(0),
    DjParam::Tempo(0),
    DjParam::Master,
    DjParam::Level(1),
    DjParam::Filter(1),
    DjParam::Tempo(1),
];

/// MPK Bank A pads: 40–43 (top row, pads 5–8) = deck A, 36–39 (bottom row,
/// pads 1–4) = deck B, each PLAY, CUE, SYNC, LOOP.
pub fn dj_pad_for_note(note: u8) -> Option<(u8, DjButton)> {
    match note {
        40..=43 => DjButton::from_index((note - 40) as usize).map(|b| (0, b)),
        36..=39 => DjButton::from_index((note - 36) as usize).map(|b| (1, b)),
        _ => None,
    }
}

/// On-screen 2×4 grid: cells 0–3 top row (pads 5–8, deck A), 4–7 bottom row
/// (pads 1–4, deck B), so the screen mirrors the MPK.
pub fn dj_grid_cell(index: usize) -> Option<(u8, DjButton)> {
    match index {
        0..=3 => DjButton::from_index(index).map(|b| (0, b)),
        4..=7 => DjButton::from_index(index - 4).map(|b| (1, b)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DjCommand {
    Pad {
        deck: u8,
        button: DjButton,
        down: bool,
    },
    /// Bank B sampler pad (slot 0..7).
    SamplePad {
        slot: u8,
        down: bool,
    },
    /// Per-slot launch mode (`oneshot` / `gate` / `loop`).
    SampleMode {
        slot: u8,
        mode: crate::dj_sampler::DjSampleMode,
    },
    Param {
        param: DjParam,
        value: f32,
    },
    /// Length for the next loop (`2^exp` beats). Ignored while a loop runs.
    LoopBase {
        deck: u8,
        exp: i8,
    },
    /// Move the playhead to `pos` (0..1 of the track). Exits any loop.
    Seek {
        deck: u8,
        pos: f32,
    },
    /// Move TEMPO by `delta` of full fader travel from wherever it is now
    /// (hardware knob or touch drag), so a control that disagrees with the
    /// value never makes it jump. Ends continuous sync.
    TempoNudge {
        deck: u8,
        delta: f32,
    },
}

/// Knob travel (0..1) below which XFADE is fully deck A: CC 32 of 127.
pub const DJ_XFADE_KNOB_LO: f32 = 32.0 / 127.0;
/// Knob travel above which XFADE is fully deck B: CC 96 of 127.
pub const DJ_XFADE_KNOB_HI: f32 = 96.0 / 127.0;
/// Flat spot at each end and the centre, as a fraction of the active travel.
/// One CC step is 1/64 of it, so CC 63–65 all land on exactly 50/50.
const XFADE_SNAP: f32 = 0.02;

/// XFADE knob/slider travel (0..1) to crossfader position (0..1): the middle
/// half of the travel (CC 32–96) covers the whole fade, so the deck can be
/// slammed with a short flick. Continuous, clamped outside the window, with
/// small flats at A, centre and B.
pub fn xfade_from_knob(travel: f32) -> f32 {
    if !travel.is_finite() {
        return 0.5;
    }
    let t = ((travel - DJ_XFADE_KNOB_LO) / (DJ_XFADE_KNOB_HI - DJ_XFADE_KNOB_LO)).clamp(0.0, 1.0);
    let (lo_end, lo_mid, hi_mid, hi_end) = (
        XFADE_SNAP,
        0.5 - XFADE_SNAP,
        0.5 + XFADE_SNAP,
        1.0 - XFADE_SNAP,
    );
    if t <= lo_end {
        0.0
    } else if t < lo_mid {
        0.5 * (t - lo_end) / (lo_mid - lo_end)
    } else if t <= hi_mid {
        0.5
    } else if t < hi_end {
        0.5 + 0.5 * (t - hi_mid) / (hi_end - hi_mid)
    } else {
        1.0
    }
}

/// Equal-power crossfader gains `(a, b)` for `x` in 0..1.
pub fn crossfader_gains(x: f32) -> (f32, f32) {
    let t = x.clamp(0.0, 1.0) * FRAC_PI_2;
    (t.cos(), t.sin())
}

/// Tempo fader 0..1 → playback rate (center = 1.0, ±16 %). A tiny center
/// detent absorbs the MPK's 64/127 ≠ 0.5.
pub fn tempo_ratio(unit: f32) -> f64 {
    tempo_ratio_unclamped(unit.clamp(0.0, 1.0) as f64)
}

/// [`tempo_ratio`] without the 0..1 clamp, for values SYNC put past the range.
pub fn tempo_ratio_unclamped(unit: f64) -> f64 {
    let mut x = (unit - 0.5) * 2.0;
    if x.abs() < 0.008 {
        x = 0.0;
    }
    1.0 + x * DJ_TEMPO_RANGE as f64
}

/// Fader position for a playback rate; outside 0..1 past the range.
pub fn tempo_unit(ratio: f64) -> f64 {
    0.5 + (ratio - 1.0) / (2.0 * DJ_TEMPO_RANGE as f64)
}

pub fn loop_label(exp: i8) -> &'static str {
    match exp.clamp(DJ_LOOP_EXP_MIN, DJ_LOOP_EXP_MAX) {
        -5 => "1/32",
        -4 => "1/16",
        -3 => "1/8",
        -2 => "1/4",
        -1 => "1/2",
        0 => "1",
        1 => "2",
        2 => "4",
        _ => "8",
    }
}

pub fn loop_beats(exp: i8) -> f64 {
    2f64.powi(exp.clamp(DJ_LOOP_EXP_MIN, DJ_LOOP_EXP_MAX) as i32)
}

/// Decoded track plus offline analysis, shared read-only with the audio thread.
#[derive(Debug)]
pub struct DjTrack {
    /// Interleaved stereo.
    pub samples: Vec<f32>,
    pub frames: usize,
    pub sample_rate: u32,
    pub grid: Option<BeatGrid>,
    pub overview: Vec<u8>,
}

impl DjTrack {
    /// Analyze on the calling (non-audio) thread. Mono input is duplicated.
    pub fn new(mut samples: Vec<f32>, channels: u16, sample_rate: u32) -> Self {
        if channels == 1 {
            let mono = std::mem::take(&mut samples);
            samples = mono.iter().flat_map(|s| [*s, *s]).collect();
        }
        if samples.len() % 2 == 1 {
            samples.pop();
        }
        let grid = detect_beat_grid(&samples, sample_rate);
        let overview = overview(&samples, DJ_OVERVIEW_BINS);
        Self {
            frames: samples.len() / 2,
            samples,
            sample_rate,
            grid,
            overview,
        }
    }

    /// Build with a known grid (tests, benches). Stereo interleaved input.
    pub fn with_grid(samples: Vec<f32>, sample_rate: u32, grid: Option<BeatGrid>) -> Self {
        let overview = overview(&samples, DJ_OVERVIEW_BINS);
        Self {
            frames: samples.len() / 2,
            samples,
            sample_rate,
            grid,
            overview,
        }
    }

    pub fn duration_secs(&self) -> f64 {
        self.frames as f64 / self.sample_rate.max(1) as f64
    }

    #[inline]
    fn frame(&self, i: isize) -> (f32, f32) {
        if i < 0 || i as usize >= self.frames {
            (0.0, 0.0)
        } else {
            let k = i as usize * 2;
            (self.samples[k], self.samples[k + 1])
        }
    }

    /// 4-point cubic Hermite read at a fractional frame.
    #[inline]
    pub fn read(&self, pos: f64) -> (f32, f32) {
        let i = pos.floor();
        let f = (pos - i) as f32;
        let i = i as isize;
        let (l0, r0) = self.frame(i - 1);
        let (l1, r1) = self.frame(i);
        let (l2, r2) = self.frame(i + 1);
        let (l3, r3) = self.frame(i + 2);
        (hermite(f, l0, l1, l2, l3), hermite(f, r0, r1, r2, r3))
    }
}

#[inline]
fn hermite(t: f32, y0: f32, y1: f32, y2: f32, y3: f32) -> f32 {
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + y1
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Smoothed {
    pub(crate) value: f32,
    pub(crate) target: f32,
}

impl Smoothed {
    pub(crate) fn new(v: f32) -> Self {
        Self {
            value: v,
            target: v,
        }
    }

    #[inline]
    pub(crate) fn step(&mut self, a: f32) -> f32 {
        self.value += a * (self.target - self.value);
        self.value
    }

    pub(crate) fn snap(&mut self) {
        self.value = self.target;
    }
}

/// One-knob DJ filter: 0.5 = bypass, below = low-pass, above = high-pass.
/// Stereo TPT state-variable filter, wet-blended in around the center so the
/// LP↔HP switch is inaudible.
#[derive(Debug, Clone)]
pub struct DjFilter {
    sr: f32,
    knob: Smoothed,
    ic1: [f32; 2],
    ic2: [f32; 2],
    g: f32,
    k: f32,
    highpass: bool,
    wet: f32,
    countdown: usize,
}

impl DjFilter {
    const Q: f32 = 0.9;
    const DEADZONE: f32 = 0.06;

    pub fn new(sr: f32) -> Self {
        let mut f = Self {
            sr,
            knob: Smoothed::new(0.5),
            ic1: [0.0; 2],
            ic2: [0.0; 2],
            g: 0.0,
            k: 1.0 / Self::Q,
            highpass: false,
            wet: 0.0,
            countdown: 0,
        };
        f.update_coefs();
        f
    }

    pub fn set(&mut self, unit: f32) {
        self.knob.target = unit.clamp(0.0, 1.0);
    }

    pub fn snap(&mut self) {
        self.knob.snap();
        self.update_coefs();
    }

    /// Cutoff in Hz and mode for a knob position (`None` = bypass).
    pub fn cutoff_for(unit: f32) -> Option<(f32, bool)> {
        let x = (unit.clamp(0.0, 1.0) - 0.5) * 2.0;
        if x.abs() < 1e-4 {
            return None;
        }
        if x < 0.0 {
            Some((20_000.0 * (60.0f32 / 20_000.0).powf(-x), false))
        } else {
            Some((20.0 * (8_000.0f32 / 20.0).powf(x), true))
        }
    }

    fn update_coefs(&mut self) {
        let unit = self.knob.value;
        let x = ((unit - 0.5) * 2.0).abs();
        let t = (x / Self::DEADZONE).clamp(0.0, 1.0);
        self.wet = t * t * (3.0 - 2.0 * t);
        if let Some((fc, hp)) = Self::cutoff_for(unit) {
            let fc = fc.min(self.sr * 0.45);
            self.g = (std::f32::consts::PI * fc / self.sr).tan();
            self.highpass = hp;
        }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32, smooth_a: f32) -> (f32, f32) {
        if self.countdown == 0 {
            self.knob.step(smooth_a * FILTER_COEF_EVERY as f32);
            self.update_coefs();
            self.countdown = FILTER_COEF_EVERY;
        }
        self.countdown -= 1;
        let g = self.g;
        let k = self.k;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let mut out = [l, r];
        for (ch, x) in out.iter_mut().enumerate() {
            let v3 = *x - self.ic2[ch];
            let v1 = a1 * self.ic1[ch] + a2 * v3;
            let v2 = self.ic2[ch] + a2 * self.ic1[ch] + a3 * v3;
            self.ic1[ch] = 2.0 * v1 - self.ic1[ch];
            self.ic2[ch] = 2.0 * v2 - self.ic2[ch];
            let filtered = if self.highpass { *x - k * v1 - v2 } else { v2 };
            *x += self.wet * (filtered - *x);
        }
        (out[0], out[1])
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct LoopState {
    /// Anchored on the grid line at or before the LOOP press. Halve / double
    /// only move the start, so the loop never reaches past the press.
    end: f64,
    exp: i8,
    /// Earliest frame the start may reach: the track start, or the cue point
    /// for a loop made during a CUE preview (only that audio was heard).
    floor: f64,
    /// Captured (held) loop: its length in frames, not on the beat grid.
    free_len: Option<f64>,
}

/// LOOP is down and not yet known to be a tap or a hold.
#[derive(Debug, Clone, Copy)]
struct LoopPress {
    clock: u64,
    pos: f64,
    floor: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DjDeckStatus {
    pub loaded: bool,
    /// Bumps on every track swap so the UI can refetch the overview.
    pub track_id: u32,
    pub playing: bool,
    pub position_sec: f32,
    pub duration_sec: f32,
    pub cue_sec: f32,
    pub has_grid: bool,
    pub bpm: f32,
    pub effective_bpm: f32,
    /// Fractional beats since the grid origin (for the phase display).
    pub beat: f32,
    pub tempo_pct: f32,
    pub level: f32,
    pub filter: f32,
    pub tempo: f32,
    pub synced: bool,
    pub loop_active: bool,
    /// LOOP held past [`DJ_LOOP_HOLD_SEC`]: release sets the loop end.
    pub loop_capturing: bool,
    /// The running loop was captured by a hold (free length).
    pub loop_captured: bool,
    /// Running loop length in beats.
    pub loop_beats: f32,
    pub loop_exp: i8,
    pub loop_start_sec: f32,
    pub loop_end_sec: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DjStatus {
    pub decks: [DjDeckStatus; DJ_DECKS],
    pub crossfader: f32,
    pub master: f32,
    pub sampler: crate::dj_sampler::DjSamplerStatus,
}

#[derive(Debug, Clone)]
pub struct DjDeck {
    track: Option<Arc<DjTrack>>,
    track_id: u32,
    pos: f64,
    playing: bool,
    env: f32,
    pending_jump: Option<f64>,
    cue: f64,
    cue_preview: bool,
    level: Smoothed,
    /// TEMPO as a playback rate (1.0 = native). SYNC writes it; while synced
    /// it keeps following the leader.
    tempo: f64,
    rate: f64,
    filter: DjFilter,
    synced: bool,
    sync_mult: f64,
    pll: f64,
    lp: Option<LoopState>,
    loop_base: i8,
    loop_press: Option<LoopPress>,
    xf_old: f64,
    xf_left: u32,
    xf_len: u32,
}

impl DjDeck {
    fn new(sr: f32) -> Self {
        Self {
            track: None,
            track_id: 0,
            pos: 0.0,
            playing: false,
            env: 0.0,
            pending_jump: None,
            cue: 0.0,
            cue_preview: false,
            level: Smoothed::new(DJ_DEFAULT_LEVEL),
            tempo: 1.0,
            rate: 1.0,
            filter: DjFilter::new(sr),
            synced: false,
            sync_mult: 1.0,
            pll: 0.0,
            lp: None,
            loop_base: DJ_LOOP_EXP_DEFAULT,
            loop_press: None,
            xf_old: 0.0,
            xf_left: 0,
            xf_len: 1,
        }
    }

    fn grid(&self) -> Option<BeatGrid> {
        self.track.as_ref().and_then(|t| t.grid)
    }

    fn frames(&self) -> f64 {
        self.track.as_ref().map(|t| t.frames as f64).unwrap_or(0.0)
    }

    /// Track frames per output frame at rate 1.
    fn sr_ratio(&self, out_sr: f64) -> f64 {
        self.track
            .as_ref()
            .map(|t| t.sample_rate as f64 / out_sr)
            .unwrap_or(1.0)
    }

    fn audible(&self) -> bool {
        self.playing || self.env > 0.0
    }

    fn loop_bounds(&self) -> Option<(f64, f64)> {
        let lp = self.lp?;
        if let Some(len) = lp.free_len {
            return Some(((lp.end - len).max(lp.floor), lp.end));
        }
        let period = self.grid()?.period();
        let beats = loop_beats(lp.exp);
        let len = beats * period;
        let start = if lp.end - len >= lp.floor {
            lp.end - len
        } else {
            // Doubling past the floor: stop at the earliest grid line still
            // above it so the loop stays on the beat.
            let unit = beats.min(1.0) * period;
            let whole = ((lp.end - lp.floor) / unit).floor().max(0.0);
            if whole > 0.0 {
                lp.end - whole * unit
            } else {
                lp.floor
            }
        };
        Some((start, lp.end))
    }

    pub fn position(&self) -> f64 {
        self.pos
    }

    pub fn beat(&self) -> Option<f64> {
        self.grid().map(|g| g.beat_at(self.pos))
    }

    /// Move the read head. Crossfades when audible, otherwise jumps.
    fn jump(&mut self, to: f64, xf_frames: u32) {
        if self.audible() && xf_frames > 1 {
            self.xf_old = self.pos;
            self.xf_left = xf_frames;
            self.xf_len = xf_frames;
        }
        self.pos = to;
    }

    fn jump_frames(&self, sr: f32) -> u32 {
        let mut n = (JUMP_FADE_SEC * sr) as u32;
        if let Some((start, end)) = self.loop_bounds() {
            // Tiny loops get a shorter fade so most of each pass is the
            // looped audio itself (a 1/32 stutter stays sharp).
            let eighth = ((end - start) / 8.0) as u32;
            n = n.min(eighth.max(MIN_LOOP_XF));
        }
        n.max(2)
    }

    /// Backward-looking loop: it ends on the grid line at or before `anchor`
    /// (the LOOP press; the loop's own resolution for sub-beat loops) and
    /// repeats audio already heard. The playhead lands where it would be had
    /// the loop started at the press. Returns false when there is no room.
    fn engage_loop(&mut self, exp: i8, floor: f64, anchor: f64, sr: f32) -> bool {
        let Some(g) = self.grid() else {
            return false;
        };
        let exp = exp.clamp(DJ_LOOP_EXP_MIN, DJ_LOOP_EXP_MAX);
        let step = loop_beats(exp).min(1.0);
        let end_beat = (g.beat_at(anchor) / step).floor() * step;
        let end = g.frame_of_beat(end_beat).min(anchor);
        let lp = LoopState {
            end,
            exp,
            floor: floor.max(0.0),
            free_len: None,
        };
        self.lp = Some(lp);
        match self.loop_bounds() {
            Some((start, end)) if end - start >= MIN_LOOP_FRAMES => {
                // Same beat phase, one loop back.
                let to = start + (self.pos - end).rem_euclid(end - start);
                let xf = self.jump_frames(sr);
                self.jump(to, xf);
                true
            }
            _ => {
                self.lp = None;
                false
            }
        }
    }

    /// Hold-to-capture: the loop is exactly `[press, now)`, no grid snap.
    /// Shorter than 1/32 beat stretches the end to that length.
    fn capture_loop(&mut self, press: LoopPress) -> bool {
        let Some(g) = self.grid() else {
            return false;
        };
        let min_len = self.min_loop_len(g.period());
        let start = press.pos.max(press.floor).max(0.0);
        let end = self.pos.max(start + min_len).min(self.frames());
        if end - start < MIN_LOOP_FRAMES {
            return false;
        }
        self.lp = Some(LoopState {
            end,
            exp: self.loop_base,
            floor: press.floor.max(0.0),
            free_len: Some(end - start),
        });
        true
    }

    fn min_loop_len(&self, period: f64) -> f64 {
        (loop_beats(DJ_LOOP_EXP_MIN) * period).max(MIN_LOOP_FRAMES)
    }

    /// Halve (`-1`) or double (`+1`) a running loop. The end stays put; only
    /// the start moves.
    fn resize_loop(&mut self, delta: i8, sr: f32) {
        let Some(lp) = self.lp else {
            return;
        };
        let next = if let Some(len) = lp.free_len {
            let Some(g) = self.grid() else {
                return;
            };
            let min_len = self.min_loop_len(g.period());
            let len = if delta < 0 {
                if len <= min_len + 1e-9 {
                    return;
                }
                (len / 2.0).max(min_len)
            } else {
                (len * 2.0).min(lp.end - lp.floor)
            };
            LoopState {
                free_len: Some(len),
                ..lp
            }
        } else {
            let exp = (lp.exp + delta).clamp(DJ_LOOP_EXP_MIN, DJ_LOOP_EXP_MAX);
            if exp == lp.exp {
                return;
            }
            LoopState { exp, ..lp }
        };
        let before = self.loop_bounds();
        self.lp = Some(next);
        let (Some((old_start, _)), Some((start, end))) = (before, self.loop_bounds()) else {
            return;
        };
        if delta > 0 && start >= old_start {
            // Already reaching back to the track start.
            self.lp = Some(lp);
            return;
        }
        if self.pos < start {
            // Halved past the playhead: same phase measured back from the end.
            let len = end - start;
            let back = (end - self.pos).rem_euclid(len);
            let to = if back > 0.0 { end - back } else { start };
            let xf = self.jump_frames(sr);
            self.jump(to, xf);
        }
    }

    /// Playback carries on from inside the loop. A beat loop's length
    /// becomes the next loop's; a captured one leaves it alone.
    fn exit_loop(&mut self) {
        if let Some(lp) = self.lp.take() {
            if lp.free_len.is_none() {
                self.loop_base = lp.exp;
            }
        }
    }
}

/// Both decks plus crossfader, master, and the Bank B sampler.
#[derive(Debug, Clone)]
pub struct DjMixer {
    sr: f32,
    decks: [DjDeck; DJ_DECKS],
    crossfader: Smoothed,
    master: Smoothed,
    sampler: crate::dj_sampler::DjSampler,
    clock: u64,
    status: DjStatus,
}

impl DjMixer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate,
            decks: [DjDeck::new(sample_rate), DjDeck::new(sample_rate)],
            crossfader: Smoothed::new(0.5),
            master: Smoothed::new(DJ_DEFAULT_MASTER),
            sampler: crate::dj_sampler::DjSampler::new(),
            clock: 0,
            status: DjStatus::default(),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        for deck in &mut self.decks {
            let knob = deck.filter.knob.target;
            deck.filter = DjFilter::new(sample_rate);
            deck.filter.set(knob);
            deck.filter.snap();
        }
    }

    pub fn deck(&self, index: usize) -> &DjDeck {
        &self.decks[index.min(DJ_DECKS - 1)]
    }

    pub fn status(&self) -> DjStatus {
        self.status
    }

    pub fn is_idle(&self) -> bool {
        self.decks.iter().all(|d| !d.audible()) && self.sampler.is_idle()
    }

    pub fn sampler(&self) -> &crate::dj_sampler::DjSampler {
        &self.sampler
    }

    /// Swap a deck's track. Returns the previous one so the caller can free it
    /// off the audio thread.
    pub fn set_track(
        &mut self,
        deck: usize,
        track: Option<Arc<DjTrack>>,
        track_id: u32,
    ) -> Option<Arc<DjTrack>> {
        let sr = self.sr;
        let d = &mut self.decks[deck.min(DJ_DECKS - 1)];
        let tempo = d.tempo;
        let level = d.level;
        let filter_knob = d.filter.knob.target;
        let old = std::mem::replace(&mut *d, DjDeck::new(sr)).track;
        d.tempo = tempo;
        d.rate = tempo;
        d.level = level;
        d.filter.set(filter_knob);
        d.filter.snap();
        d.track = track;
        d.track_id = track_id;
        old
    }

    /// Swap a sampler slot's PCM. Returns the previous buffer for off-audio free.
    pub fn set_sample(
        &mut self,
        slot: usize,
        pcm: Option<Arc<Vec<f32>>>,
    ) -> Option<Arc<Vec<f32>>> {
        self.sampler.set_pcm(slot, pcm)
    }

    pub fn apply(&mut self, command: DjCommand) {
        self.apply_inner(command);
        self.publish_status();
    }

    fn apply_inner(&mut self, command: DjCommand) {
        match command {
            DjCommand::Param { param, value } => self.set_param(param, value),
            DjCommand::LoopBase { deck, exp } => {
                let d = &mut self.decks[(deck as usize).min(DJ_DECKS - 1)];
                d.loop_base = exp.clamp(DJ_LOOP_EXP_MIN, DJ_LOOP_EXP_MAX);
            }
            DjCommand::Seek { deck, pos } => self.seek(deck as usize, pos),
            DjCommand::TempoNudge { deck, delta } => self.nudge_tempo(deck as usize, delta),
            DjCommand::SamplePad { slot, down } => {
                self.sampler
                    .trigger((slot as usize).min(crate::dj_sampler::DJ_SAMPLER_SLOTS - 1), down);
            }
            DjCommand::SampleMode { slot, mode } => {
                self.sampler
                    .set_mode((slot as usize).min(crate::dj_sampler::DJ_SAMPLER_SLOTS - 1), mode);
            }
            DjCommand::Pad { deck, button, down } => {
                let deck = (deck as usize).min(DJ_DECKS - 1);
                match button {
                    DjButton::Play => {
                        if down {
                            self.press_play(deck);
                        }
                    }
                    DjButton::Cue => self.press_cue(deck, down),
                    DjButton::Sync => {
                        if down {
                            self.press_sync(deck);
                        }
                    }
                    DjButton::Loop => self.press_loop(deck, down),
                }
            }
        }
    }

    fn set_param(&mut self, param: DjParam, value: f32) {
        let value = value.clamp(0.0, 1.0);
        match param {
            DjParam::Crossfader => self.crossfader.target = value,
            DjParam::Master => self.master.target = value,
            DjParam::Sampler => self.sampler.set_level(value),
            DjParam::Level(d) => self.decks[(d as usize).min(DJ_DECKS - 1)].level.target = value,
            DjParam::Filter(d) => self.decks[(d as usize).min(DJ_DECKS - 1)].filter.set(value),
            DjParam::Tempo(d) => {
                let d = &mut self.decks[(d as usize).min(DJ_DECKS - 1)];
                d.synced = false;
                d.tempo = tempo_ratio(value);
            }
        }
    }

    /// Relative TEMPO move: no jump however far the control is from the value.
    /// Past the range (from SYNC) it can only head back toward it.
    fn nudge_tempo(&mut self, deck: usize, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        let d = &mut self.decks[deck.min(DJ_DECKS - 1)];
        d.synced = false;
        let from = tempo_unit(d.tempo);
        let to = (from + delta as f64).clamp(from.min(0.0), from.max(1.0));
        d.tempo = tempo_ratio_unclamped(to);
    }

    fn seek(&mut self, deck: usize, pos: f32) {
        let deck = deck.min(DJ_DECKS - 1);
        let sr = self.sr;
        let mult = self.decks[deck].sync_mult;
        let leader_phase = {
            let o = &self.decks[1 - deck];
            o.playing.then(|| o.beat()).flatten()
        };
        let d = &mut self.decks[deck];
        if d.track.is_none() {
            return;
        }
        d.loop_press = None;
        d.exit_loop();
        let frames = d.frames();
        let unit = if pos.is_finite() {
            pos.clamp(0.0, 1.0)
        } else {
            0.0
        } as f64;
        let mut to = (unit * frames).min((frames - 1.0).max(0.0));
        // A synced deck stays on the leader's beat: nudge by under half a beat.
        if let (true, true, Some(g), Some(lead)) = (d.synced, d.playing, d.grid(), leader_phase) {
            let mut err = (lead * mult).rem_euclid(1.0) - g.beat_at(to).rem_euclid(1.0);
            if err >= 0.5 {
                err -= 1.0;
            } else if err < -0.5 {
                err += 1.0;
            }
            to += err * g.period();
            if to < 0.0 {
                to += g.period();
            }
            d.pll = 0.0;
        }
        if d.playing {
            let xf = d.jump_frames(sr);
            d.pending_jump = None;
            d.jump(to, xf);
        } else if d.audible() {
            // Still fading out: relocate once silent.
            d.pending_jump = Some(to);
        } else {
            d.pending_jump = None;
            d.pos = to;
        }
    }

    fn press_play(&mut self, deck: usize) {
        let d = &mut self.decks[deck];
        if d.track.is_none() {
            return;
        }
        if d.cue_preview {
            // CUE held + PLAY: keep playing when CUE is released.
            d.cue_preview = false;
            return;
        }
        if d.playing {
            d.playing = false;
        } else {
            if d.pos >= d.frames() {
                return;
            }
            d.playing = true;
            d.pending_jump = None;
            self.align_on_start(deck);
        }
    }

    fn press_cue(&mut self, deck: usize, down: bool) {
        let sr = self.sr;
        let d = &mut self.decks[deck];
        if d.track.is_none() {
            return;
        }
        if down && d.lp.is_some() {
            d.resize_loop(-1, sr);
            return;
        }
        if down {
            // The playhead is about to move: a LOOP held now captures nothing.
            d.loop_press = None;
            if d.playing {
                // Return to the cue point and stop (fade out, then relocate).
                d.playing = false;
                d.pending_jump = Some(d.cue);
            } else {
                let at = d.pending_jump.take().unwrap_or(d.pos);
                d.cue = at;
                d.pos = at;
                d.playing = true;
                d.cue_preview = true;
            }
        } else if d.cue_preview {
            d.cue_preview = false;
            d.playing = false;
            d.pending_jump = Some(d.cue);
        }
    }

    fn press_sync(&mut self, deck: usize) {
        let sr = self.sr;
        if self.decks[deck].lp.is_some() {
            self.decks[deck].resize_loop(1, sr);
            return;
        }
        if self.decks[deck].synced {
            // Keeps the matched TEMPO; only stops following the leader.
            self.decks[deck].synced = false;
            return;
        }
        let other = 1 - deck;
        let (Some(mine), Some(theirs)) = (self.decks[deck].grid(), self.decks[other].grid()) else {
            return;
        };
        let leader_bpm = theirs.bpm * self.decks[other].rate;
        let mut best = 1.0;
        for mult in [0.5, 1.0, 2.0] {
            let ratio = leader_bpm * mult / mine.bpm;
            if (ratio.ln()).abs() < (leader_bpm * best / mine.bpm).ln().abs() {
                best = mult;
            }
        }
        self.decks[other].synced = false;
        let d = &mut self.decks[deck];
        d.synced = true;
        d.sync_mult = best;
        d.pll = 0.0;
        d.tempo = leader_bpm * best / mine.bpm;
        d.rate = d.tempo;
        if self.decks[other].playing && self.decks[deck].playing {
            self.align_phase(deck, true);
        }
    }

    /// Tap: a backward beat loop ending at the press. Hold
    /// ([`DJ_LOOP_HOLD_SEC`] or more): playback runs on, and the release
    /// closes a loop from the press to the release.
    fn press_loop(&mut self, deck: usize, down: bool) {
        let sr = self.sr;
        let clock = self.clock;
        let d = &mut self.decks[deck];
        if d.track.is_none() || d.grid().is_none() {
            return;
        }
        if down {
            if d.lp.is_some() {
                d.exit_loop();
                d.loop_press = None;
                return;
            }
            let floor = if d.cue_preview { d.cue } else { 0.0 };
            // A loop made while previewing keeps playing when CUE is let go,
            // like CUE held + PLAY.
            d.cue_preview = false;
            d.loop_press = Some(LoopPress {
                clock,
                pos: d.pos,
                floor,
            });
            return;
        }
        let Some(press) = d.loop_press.take() else {
            return;
        };
        let held = clock.wrapping_sub(press.clock) as f64 / sr as f64;
        if held >= DJ_LOOP_HOLD_SEC {
            d.capture_loop(press);
        } else {
            let base = d.loop_base;
            d.engage_loop(base, press.floor, press.pos, sr);
        }
    }

    /// Beat-phase error of `deck` against the other deck, in follower beats.
    fn phase_error(&self, deck: usize) -> Option<f64> {
        let d = &self.decks[deck];
        let o = &self.decks[1 - deck];
        let target = (o.beat()? * d.sync_mult).rem_euclid(1.0);
        let mine = d.beat()?.rem_euclid(1.0);
        let mut err = target - mine;
        if err >= 0.5 {
            err -= 1.0;
        } else if err < -0.5 {
            err += 1.0;
        }
        Some(err)
    }

    fn align_phase(&mut self, deck: usize, crossfade: bool) {
        let Some(err) = self.phase_error(deck) else {
            return;
        };
        let Some(g) = self.decks[deck].grid() else {
            return;
        };
        let xf = if crossfade {
            (JUMP_FADE_SEC * self.sr) as u32
        } else {
            0
        };
        let d = &mut self.decks[deck];
        let to = (d.pos + err * g.period()).max(0.0);
        d.jump(to, xf);
        d.pll = 0.0;
    }

    fn align_on_start(&mut self, deck: usize) {
        if self.decks[deck].synced && self.decks[1 - deck].playing {
            // Silent before the fade-in, so no crossfade is needed.
            self.align_phase(deck, false);
        }
    }

    fn target_rate(&self, deck: usize) -> f64 {
        let d = &self.decks[deck];
        if d.synced {
            let o = &self.decks[1 - deck];
            if let (Some(mine), Some(theirs)) = (d.grid(), o.grid()) {
                return o.tempo * theirs.bpm * d.sync_mult / mine.bpm;
            }
        }
        d.tempo
    }

    fn update_pll(&mut self, deck: usize) {
        let ok = {
            let d = &self.decks[deck];
            let o = &self.decks[1 - deck];
            d.synced && d.playing && o.playing && d.lp.is_none() && o.lp.is_none() && !d.cue_preview
        };
        if !ok {
            self.decks[deck].pll = 0.0;
            return;
        }
        let Some(err) = self.phase_error(deck) else {
            return;
        };
        let Some(g) = self.decks[deck].grid() else {
            return;
        };
        let frames_err = err * g.period();
        let correct = frames_err / (PLL_SEC * self.sr as f64);
        self.decks[deck].pll = correct.clamp(-PLL_MAX, PLL_MAX);
    }

    /// Mix both decks into `out_l` / `out_r` (additive). Allocation-free.
    pub fn render(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let n = out_l.len().min(out_r.len());
        let sr = self.sr;
        let out_sr = sr as f64;
        let param_a = 1.0 - (-1.0 / (PARAM_SMOOTH_SEC * sr)).exp();
        let rate_a = 1.0 - (-1.0 / (RATE_SMOOTH_SEC * sr as f64)).exp();
        let env_step = 1.0 / (PLAY_FADE_SEC * sr).max(1.0);
        let loop_xf = |d: &DjDeck| d.jump_frames(sr);

        let targets = [self.target_rate(0), self.target_rate(1)];
        for deck in 0..DJ_DECKS {
            // Continuous sync shows up as the follower's TEMPO value.
            self.decks[deck].tempo = targets[deck];
            self.update_pll(deck);
        }

        let mut xf_a = self.crossfader;
        let mut master = self.master;
        if self.is_idle() {
            xf_a.snap();
            master.snap();
        }
        let xf_start = xf_a;
        let master_start = master;

        for (deck_index, d) in self.decks.iter_mut().enumerate() {
            let Some(track) = d.track.clone() else {
                continue;
            };
            let rate_target = targets[deck_index] * (1.0 + d.pll);
            if !d.audible() {
                d.level.snap();
                d.filter.snap();
                d.rate = rate_target;
                if let Some(to) = d.pending_jump.take() {
                    d.pos = to;
                }
                continue;
            }
            let sr_ratio = d.sr_ratio(out_sr);
            let frames = track.frames as f64;
            let mut xfc = xf_start;
            let mut mst = master_start;
            for i in 0..n {
                let target_env = if d.playing { 1.0 } else { 0.0 };
                if d.env < target_env {
                    d.env = (d.env + env_step).min(1.0);
                } else if d.env > target_env {
                    d.env = (d.env - env_step).max(0.0);
                }
                if d.env <= 0.0 && !d.playing {
                    if let Some(to) = d.pending_jump.take() {
                        d.pos = to;
                    }
                    d.xf_left = 0;
                    break;
                }

                let (mut l, mut r) = track.read(d.pos);
                if d.xf_left > 0 {
                    let t = 1.0 - d.xf_left as f32 / d.xf_len as f32;
                    let (gn, go) = ((t * FRAC_PI_2).sin(), (t * FRAC_PI_2).cos());
                    let (ol, or) = track.read(d.xf_old);
                    l = l * gn + ol * go;
                    r = r * gn + or * go;
                }

                d.rate += (rate_target - d.rate) * rate_a;
                let inc = d.rate * sr_ratio;
                d.pos += inc;
                if d.xf_left > 0 {
                    d.xf_old += inc;
                    d.xf_left -= 1;
                }
                if let Some((start, end)) = d.loop_bounds() {
                    let len = end - start;
                    if len > 0.0 && d.pos >= end {
                        let to = start + (d.pos - end).rem_euclid(len);
                        let xf = loop_xf(d);
                        d.jump(to, xf);
                    } else if len > 0.0 && d.xf_left == 0 && d.pos + loop_xf(d) as f64 * inc >= end
                    {
                        // Fade the outgoing head out by the loop end, so audio
                        // past the LOOP press never plays; the incoming head
                        // arrives at the start in step with it.
                        let remaining = end - d.pos;
                        let xf = ((remaining / inc).ceil() as u32).max(2);
                        d.jump(start - remaining, xf);
                    }
                }
                if d.pos >= frames {
                    d.pos = frames;
                    d.playing = false;
                    d.cue_preview = false;
                }

                let (fl, fr) = d.filter.process(l, r, param_a);
                let lvl = d.level.step(param_a);
                let x = xfc.step(param_a);
                let m = mst.step(param_a);
                let (ga, gb) = crossfader_gains(x);
                let side = if deck_index == 0 { ga } else { gb };
                let g = lvl * lvl * side * master_gain(m) * d.env;
                out_l[i] += fl * g;
                out_r[i] += fr * g;
            }
        }
        // Advance shared smoothers once per block for the next block.
        for _ in 0..n {
            xf_a.step(param_a);
            master.step(param_a);
        }
        self.crossfader = xf_a;
        self.master = master;

        // Bank B one-shots sit over the decks, before the soft clip.
        self.sampler
            .mix(out_l, out_r, param_a, sr, master_gain(self.master.target));

        if !self.is_idle() {
            for i in 0..n {
                out_l[i] = soft_limit(out_l[i]);
                out_r[i] = soft_limit(out_r[i]);
            }
        }

        self.clock = self.clock.wrapping_add(n as u64);
        self.publish_status();
    }

    fn publish_status(&mut self) {
        let mut status = DjStatus {
            crossfader: self.crossfader.target,
            master: self.master.target,
            sampler: self.sampler.status(),
            ..DjStatus::default()
        };
        for (i, d) in self.decks.iter().enumerate() {
            let s = &mut status.decks[i];
            s.track_id = d.track_id;
            s.level = d.level.target;
            s.filter = d.filter.knob.target;
            s.tempo = tempo_unit(d.tempo).clamp(0.0, 1.0) as f32;
            s.tempo_pct = ((d.tempo - 1.0) * 100.0) as f32;
            s.synced = d.synced;
            s.loop_exp = d.lp.map(|l| l.exp).unwrap_or(d.loop_base);
            let Some(track) = d.track.as_ref() else {
                continue;
            };
            let tsr = track.sample_rate.max(1) as f64;
            s.loaded = true;
            s.playing = d.playing;
            s.position_sec = (d.pos / tsr) as f32;
            s.duration_sec = track.duration_secs() as f32;
            s.cue_sec = (d.cue / tsr) as f32;
            if let Some(g) = track.grid {
                s.has_grid = true;
                s.bpm = g.bpm as f32;
                // TEMPO, not the live rate: phase-lock wobble would make it flicker.
                s.effective_bpm = (g.bpm * d.tempo) as f32;
                s.beat = g.beat_at(d.pos) as f32;
            }
            s.loop_capturing = d.lp.is_none()
                && d.loop_press.is_some_and(|p| {
                    self.clock.wrapping_sub(p.clock) as f64 / self.sr as f64 >= DJ_LOOP_HOLD_SEC
                });
            if let Some((start, end)) = d.loop_bounds() {
                s.loop_active = true;
                s.loop_captured = d.lp.is_some_and(|l| l.free_len.is_some());
                if let Some(g) = track.grid {
                    s.loop_beats = ((end - start) / g.period()) as f32;
                }
                s.loop_start_sec = (start / tsr) as f32;
                s.loop_end_sec = (end / tsr) as f32;
            }
        }
        self.status = status;
    }
}

/// Squared taper, unity at the default master position.
#[inline]
pub fn master_gain(unit: f32) -> f32 {
    let u = unit.clamp(0.0, 1.0);
    u * u / (DJ_DEFAULT_MASTER * DJ_DEFAULT_MASTER)
}

#[inline]
fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= LIMIT_KNEE {
        x
    } else {
        let room = 1.0 - LIMIT_KNEE;
        (LIMIT_KNEE + room * ((a - LIMIT_KNEE) / room).tanh()).copysign(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const SR: u32 = 48_000;
    const BLOCK: usize = 256;

    fn sine(freq: f64, secs: f64, amp: f32) -> Vec<f32> {
        let frames = (secs * SR as f64) as usize;
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s = (TAU * freq * i as f64 / SR as f64).sin() as f32 * amp;
            out.push(s);
            out.push(s);
        }
        out
    }

    fn grid(bpm: f64, first_beat: f64) -> Option<BeatGrid> {
        Some(BeatGrid {
            bpm,
            first_beat,
            sample_rate: SR as f64,
        })
    }

    fn mixer_with(deck: usize, track: DjTrack) -> DjMixer {
        let mut m = DjMixer::new(SR as f32);
        m.set_track(deck, Some(Arc::new(track)), 1);
        // Center crossfader would scale the deck by 0.707; open it fully.
        m.apply(DjCommand::Param {
            param: DjParam::Crossfader,
            value: if deck == 0 { 0.0 } else { 1.0 },
        });
        m.crossfader.snap();
        m
    }

    fn pad(m: &mut DjMixer, deck: u8, button: DjButton, down: bool) {
        m.apply(DjCommand::Pad { deck, button, down });
    }

    fn tap(m: &mut DjMixer, deck: u8, button: DjButton) {
        pad(m, deck, button, true);
        pad(m, deck, button, false);
    }

    /// Render `frames` into memory (never to disk) and return the left channel.
    fn render(m: &mut DjMixer, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        let mut l = [0.0f32; BLOCK];
        let mut r = [0.0f32; BLOCK];
        let mut left = frames;
        while left > 0 {
            let n = left.min(BLOCK);
            l[..n].fill(0.0);
            r[..n].fill(0.0);
            m.render(&mut l[..n], &mut r[..n]);
            out.extend_from_slice(&l[..n]);
            left -= n;
        }
        out
    }

    fn max_step(samples: &[f32]) -> f32 {
        samples
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn zero_crossing_hz(x: &[f32]) -> f64 {
        let crossings = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f64 * SR as f64 / x.len() as f64
    }

    #[test]
    fn crossfader_is_equal_power() {
        for i in 0..=100 {
            let (a, b) = crossfader_gains(i as f32 / 100.0);
            assert!((a * a + b * b - 1.0).abs() < 1e-5, "x={i}");
        }
        assert_eq!(crossfader_gains(0.0), (1.0, 0.0));
        let (a, b) = crossfader_gains(1.0);
        assert!(a.abs() < 1e-6 && (b - 1.0).abs() < 1e-6);
        let (a, b) = crossfader_gains(0.5);
        assert!((a - 0.70710677).abs() < 1e-5 && (b - 0.70710677).abs() < 1e-5);
        // Monotonic: A only falls, B only rises.
        let mut prev = crossfader_gains(0.0);
        for i in 1..=100 {
            let g = crossfader_gains(i as f32 / 100.0);
            assert!(g.0 <= prev.0 && g.1 >= prev.1);
            prev = g;
        }
    }

    fn filter_gain(knob: f32, freq: f64) -> f32 {
        let mut f = DjFilter::new(SR as f32);
        f.set(knob);
        f.snap();
        let x = sine(freq, 1.0, 0.5);
        let mut out = Vec::new();
        for frame in x.chunks(2) {
            out.push(f.process(frame[0], frame[1], 0.01).0);
        }
        let skip = out.len() / 2;
        rms(&out[skip..]) / rms(&x.iter().step_by(2).copied().collect::<Vec<_>>()[skip..])
    }

    #[test]
    fn filter_center_is_bit_transparent() {
        let mut f = DjFilter::new(SR as f32);
        f.set(0.5);
        f.snap();
        let x = sine(997.0, 0.2, 0.7);
        for frame in x.chunks(2) {
            let (l, r) = f.process(frame[0], frame[1], 0.01);
            assert_eq!(l, frame[0]);
            assert_eq!(r, frame[1]);
        }
    }

    #[test]
    fn filter_left_is_lowpass_right_is_highpass() {
        let db = |g: f32| 20.0 * g.max(1e-9).log10();
        // Left of center: low-pass.
        assert!(db(filter_gain(0.1, 5_000.0)) < -30.0);
        assert!(db(filter_gain(0.1, 50.0)) > -3.0);
        // Right of center: high-pass.
        assert!(db(filter_gain(0.9, 100.0)) < -30.0);
        assert!(db(filter_gain(0.9, 10_000.0)) > -3.0);
        // Cutoffs move monotonically away from the center.
        let (lp_a, _) = DjFilter::cutoff_for(0.4).unwrap();
        let (lp_b, _) = DjFilter::cutoff_for(0.1).unwrap();
        assert!(lp_b < lp_a);
        let (hp_a, hp) = DjFilter::cutoff_for(0.6).unwrap();
        let (hp_b, _) = DjFilter::cutoff_for(0.95).unwrap();
        assert!(hp && hp_b > hp_a);
        assert!(DjFilter::cutoff_for(0.5).is_none());
    }

    #[test]
    fn filter_sweep_through_center_has_no_clicks() {
        let mut f = DjFilter::new(SR as f32);
        let x = sine(220.0, 2.0, 0.5);
        let mut out = Vec::new();
        let n = x.len() / 2;
        for (i, frame) in x.chunks(2).enumerate() {
            // Full sweep LP → center → HP in two seconds.
            f.set(i as f32 / n as f32);
            out.push(f.process(frame[0], frame[1], 0.002).0);
        }
        let slope = (TAU * 220.0 / SR as f64 * 0.5) as f32;
        assert!(max_step(&out) < slope * 3.0, "step {}", max_step(&out));
    }

    #[test]
    fn tempo_knob_is_plus_minus_sixteen_percent() {
        assert!((tempo_ratio(0.0) - 0.84).abs() < 1e-6);
        assert!((tempo_ratio(1.0) - 1.16).abs() < 1e-6);
        assert_eq!(tempo_ratio(0.5), 1.0);
        assert_eq!(tempo_ratio(64.0 / 127.0), 1.0, "MPK center detent");
        for unit in [0.0, 0.2, 0.75, 1.0] {
            assert!((tempo_unit(tempo_ratio(unit)) - unit as f64).abs() < 1e-6);
        }
    }

    #[test]
    fn varispeed_shifts_pitch_and_speed_together() {
        for (knob, ratio) in [(1.0f32, 1.16f64), (0.0, 0.84), (0.5, 1.0)] {
            let mut m = mixer_with(0, DjTrack::with_grid(sine(440.0, 10.0, 0.5), SR, None));
            m.apply(DjCommand::Param {
                param: DjParam::Tempo(0),
                value: knob,
            });
            tap(&mut m, 0, DjButton::Play);
            let _ = render(&mut m, SR as usize / 2);
            let start = m.deck(0).position();
            let out = render(&mut m, SR as usize * 2);
            let advanced = m.deck(0).position() - start;
            assert!(
                (advanced / (2.0 * SR as f64) - ratio).abs() < 1e-4,
                "knob {knob}: advanced {advanced}"
            );
            let hz = zero_crossing_hz(&out);
            assert!((hz - 440.0 * ratio).abs() < 1.0, "knob {knob}: {hz} Hz");
        }
    }

    #[test]
    fn play_pause_and_cue_are_click_free() {
        let mut m = mixer_with(0, DjTrack::with_grid(sine(330.0, 10.0, 0.8), SR, None));
        let mut out = Vec::new();
        tap(&mut m, 0, DjButton::Play);
        out.extend(render(&mut m, 10_007));
        tap(&mut m, 0, DjButton::Play); // pause
        out.extend(render(&mut m, 4_000));
        tap(&mut m, 0, DjButton::Play);
        out.extend(render(&mut m, 9_000));
        tap(&mut m, 0, DjButton::Cue); // back to cue (0) and stop
        out.extend(render(&mut m, 4_000));
        assert!(!m.deck(0).playing);
        assert_eq!(m.deck(0).position(), 0.0);
        pad(&mut m, 0, DjButton::Cue, true); // hold-preview from the cue
        out.extend(render(&mut m, 6_000));
        pad(&mut m, 0, DjButton::Cue, false);
        out.extend(render(&mut m, 4_000));
        assert_eq!(m.deck(0).position(), 0.0, "preview returns to the cue");
        let slope = (TAU * 330.0 / SR as f64 * 0.8 * 0.85 * 0.85) as f32;
        assert!(
            max_step(&out) < slope * 1.5,
            "max step {} vs sine slope {slope}",
            max_step(&out)
        );
    }

    #[test]
    fn cue_is_set_where_the_deck_was_stopped() {
        let mut m = mixer_with(0, DjTrack::with_grid(sine(330.0, 10.0, 0.5), SR, None));
        tap(&mut m, 0, DjButton::Play);
        let _ = render(&mut m, 20_000);
        tap(&mut m, 0, DjButton::Play);
        let _ = render(&mut m, 2_000);
        let stopped_at = m.deck(0).position();
        tap(&mut m, 0, DjButton::Cue);
        let _ = render(&mut m, 2_000);
        assert_eq!(m.deck(0).cue, stopped_at);
        assert_eq!(m.deck(0).position(), stopped_at);
    }

    const PERIOD_120: f64 = 24_000.0;

    fn looping_mixer(first_beat: f64) -> DjMixer {
        mixer_with(
            0,
            DjTrack::with_grid(sine(200.0, 60.0, 0.5), SR, grid(120.0, first_beat)),
        )
    }

    fn seek_and_play(m: &mut DjMixer, deck: usize, frame: f64) {
        m.decks[deck].pos = frame;
        tap(m, deck as u8, DjButton::Play);
    }

    #[test]
    fn loop_ends_at_the_press_and_repeats_what_was_heard() {
        let first = 1_234.0;
        let mut m = looping_mixer(first);
        let press = first + 10.3 * PERIOD_120;
        seek_and_play(&mut m, 0, press);
        tap(&mut m, 0, DjButton::Loop);
        let (start, end) = m.deck(0).loop_bounds().expect("loop");
        assert_eq!(
            end,
            first + 10.0 * PERIOD_120,
            "end snaps back to the passed beat"
        );
        assert_eq!(end - start, 4.0 * PERIOD_120, "4-beat default");
        let p = m.deck(0).position();
        assert!(
            (p - (start + 0.3 * PERIOD_120)).abs() < 1e-6,
            "jumps one loop back, same beat phase: {p}"
        );
        for _ in 0..40 {
            let _ = render(&mut m, 7_919);
            let p = m.deck(0).position();
            assert!(p >= start - 200.0 && p < end, "playhead {p} left the loop");
        }
        let status = m.status().decks[0];
        assert!(status.loop_active && !status.loop_captured);
        assert_eq!(loop_label(status.loop_exp), "4");
        // Second tap exits and the deck plays on past the loop end.
        tap(&mut m, 0, DjButton::Loop);
        let _ = render(&mut m, 5 * PERIOD_120 as usize);
        assert!(m.deck(0).position() > end);
    }

    #[test]
    fn halve_and_double_keep_the_end_and_move_the_start() {
        let first = 777.0;
        let mut m = looping_mixer(first);
        m.apply(DjCommand::LoopBase { deck: 0, exp: 0 });
        seek_and_play(&mut m, 0, first + 10.7 * PERIOD_120);
        tap(&mut m, 0, DjButton::Loop);
        let end = first + 10.0 * PERIOD_120;
        assert_eq!(
            m.deck(0).loop_bounds().unwrap(),
            (first + 9.0 * PERIOD_120, end)
        );
        for exp in (DJ_LOOP_EXP_MIN..0).rev() {
            let before = m.deck(0).position();
            tap(&mut m, 0, DjButton::Cue); // CUE = HALVE while looping
            let (s, e) = m.deck(0).loop_bounds().unwrap();
            let len = loop_beats(exp) * PERIOD_120;
            assert_eq!(e, end, "end fixed at exp {exp}");
            assert!((e - s - len).abs() < 1e-9);
            let p = m.deck(0).position();
            assert!(p >= s && p < e);
            let want = end - (end - before).rem_euclid(len);
            assert!(
                (p - want).abs() < 1e-6 || before >= s,
                "halving keeps the phase inside the loop"
            );
            // Every loop edge is a grid line at that resolution.
            let edges = (s - first) / len;
            assert!((edges - edges.round()).abs() < 1e-9);
            let _ = render(&mut m, 3_001);
        }
        tap(&mut m, 0, DjButton::Cue);
        assert_eq!(
            m.status().decks[0].loop_exp,
            DJ_LOOP_EXP_MIN,
            "1/32 is the floor"
        );
        assert_eq!(loop_label(DJ_LOOP_EXP_MIN), "1/32");
        assert_eq!(loop_label(-4), "1/16");
        for _ in 0..12 {
            tap(&mut m, 0, DjButton::Sync); // SYNC = DOUBLE while looping
        }
        assert_eq!(
            m.status().decks[0].loop_exp,
            DJ_LOOP_EXP_MAX,
            "8 beats is the ceiling"
        );
        assert_eq!(
            m.deck(0).loop_bounds().unwrap(),
            (first + 2.0 * PERIOD_120, end)
        );
    }

    #[test]
    fn doubling_stops_at_the_track_start_on_the_beat() {
        let first = 777.0;
        let mut m = looping_mixer(first);
        m.apply(DjCommand::LoopBase { deck: 0, exp: 0 });
        seek_and_play(&mut m, 0, first + 2.5 * PERIOD_120);
        tap(&mut m, 0, DjButton::Loop);
        let end = first + 2.0 * PERIOD_120;
        tap(&mut m, 0, DjButton::Sync); // 2 beats: fits
        assert_eq!(m.deck(0).loop_bounds().unwrap(), (first, end));
        tap(&mut m, 0, DjButton::Sync); // 4 beats would start before 0
        assert_eq!(
            m.deck(0).loop_bounds().unwrap(),
            (first, end),
            "clamped to the first beat"
        );
        assert_eq!(m.status().decks[0].loop_exp, 1, "no phantom doubling");
        // Before the first full beat: the loop is the lead-in from frame 0.
        let mut m = looping_mixer(first);
        seek_and_play(&mut m, 0, first + 0.5);
        tap(&mut m, 0, DjButton::Loop);
        assert_eq!(m.deck(0).loop_bounds(), Some((0.0, first)));
        // No room at all before the press: LOOP does nothing.
        let mut m = looping_mixer(10.0);
        seek_and_play(&mut m, 0, 10.5);
        tap(&mut m, 0, DjButton::Loop);
        assert!(m.deck(0).loop_bounds().is_none());
        assert!(!m.status().decks[0].loop_active);
    }

    #[test]
    fn a_32nd_note_stutter_is_sharp_and_click_free() {
        let bpm = 174.0;
        let track = DjTrack::with_grid(sine(200.0, 30.0, 0.5), SR, grid(bpm, 0.0));
        let mut m = mixer_with(0, track);
        m.apply(DjCommand::LoopBase {
            deck: 0,
            exp: DJ_LOOP_EXP_MIN,
        });
        seek_and_play(&mut m, 0, 20.37 * 60.0 * SR as f64 / bpm);
        let steady = render(&mut m, 9_600);
        tap(&mut m, 0, DjButton::Loop);
        let s = m.status().decks[0];
        assert_eq!(loop_label(s.loop_exp), "1/32");
        let (start, end) = m.deck(0).loop_bounds().unwrap();
        let len = end - start;
        assert!(
            (len - 60.0 * SR as f64 / bpm / 32.0).abs() < 1e-6,
            "{len} frames"
        );
        let xf = m.deck(0).jump_frames(SR as f32);
        assert!(
            xf as f64 <= len / 8.0 && xf >= MIN_LOOP_XF,
            "fade {xf} of a {len}-frame loop"
        );
        let out = render(&mut m, SR as usize);
        let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
        assert!(
            rms(&out) > 0.85 * rms(&steady),
            "fades must not eat the loop: {} vs {}",
            rms(&out),
            rms(&steady)
        );
        assert!(max_step(&out) < 0.05, "click: step {}", max_step(&out));
        for _ in 0..50 {
            let _ = render(&mut m, 997);
            let p = m.deck(0).position();
            assert!(p >= start - len && p < end, "stays in the 1/32 loop: {p}");
        }
        tap(&mut m, 0, DjButton::Loop);
        assert!(!m.status().decks[0].loop_active);
    }

    #[test]
    fn loop_during_cue_preview_survives_the_cue_release() {
        let mut m = looping_mixer(0.0);
        let cue = 4.0 * PERIOD_120;
        m.decks[0].pos = cue;
        pad(&mut m, 0, DjButton::Cue, true); // sets the cue, previews from it
        let _ = render(&mut m, (2.6 * PERIOD_120) as usize);
        tap(&mut m, 0, DjButton::Loop);
        let (start, end) = m.deck(0).loop_bounds().expect("loop over the preview");
        assert_eq!(end, 6.0 * PERIOD_120, "end on the beat before the press");
        assert_eq!(start, cue, "4 beats would reach before the cue: clamped");
        tap(&mut m, 0, DjButton::Sync); // DOUBLE can't reach past it either
        assert_eq!(m.deck(0).loop_bounds().unwrap(), (cue, end));
        pad(&mut m, 0, DjButton::Cue, false);
        let s = m.status().decks[0];
        assert!(s.playing && s.loop_active, "CUE release keeps the loop");
        for _ in 0..10 {
            let _ = render(&mut m, 9_001);
            let p = m.deck(0).position();
            assert!(p >= start - 200.0 && p < end, "playhead {p}");
        }
        assert_eq!(m.deck(0).cue, cue, "cue point unchanged");
    }

    #[test]
    fn held_loop_during_cue_preview_captures_the_previewed_audio() {
        let mut m = looping_mixer(0.0);
        let cue = 4.0 * PERIOD_120 + 1_111.0;
        m.decks[0].pos = cue;
        pad(&mut m, 0, DjButton::Cue, true);
        let _ = render(&mut m, 10_000);
        let press = m.deck(0).position();
        pad(&mut m, 0, DjButton::Loop, true);
        let _ = render(&mut m, 8_000);
        // Letting go of CUE mid-capture keeps playing (like CUE + PLAY).
        pad(&mut m, 0, DjButton::Cue, false);
        let _ = render(&mut m, 12_000);
        assert!(m.status().decks[0].playing);
        assert!(m.status().decks[0].loop_capturing);
        let release = m.deck(0).position();
        assert!((release - (press + 20_000.0)).abs() < 1e-6, "played on normally");
        pad(&mut m, 0, DjButton::Loop, false);
        assert_eq!(m.deck(0).loop_bounds(), Some((press, release)));
        for _ in 0..4 {
            tap(&mut m, 0, DjButton::Sync); // DOUBLE stops at the cue
        }
        assert_eq!(m.deck(0).loop_bounds(), Some((cue, release)));
        let _ = render(&mut m, 30_000);
        let p = m.deck(0).position();
        assert!(p >= cue && p < release, "loops the preview: {p}");
        assert_eq!(m.deck(0).cue, cue);
    }

    /// A loud constant "vocal" starts right after the press; before it, a
    /// quiet sine. Nothing louder than the sine may come out once the press's
    /// own 3 ms fade is over, whatever HALVE / DOUBLE does.
    #[test]
    fn loop_never_plays_past_the_press_under_any_halve_double_sequence() {
        let first = 501.0;
        let lead_in = 9.37 * PERIOD_120;
        let press = (first + lead_in).floor() as usize;
        let mut pcm = sine(200.0, 30.0, 0.2);
        for (i, s) in pcm.iter_mut().enumerate() {
            if i / 2 >= press {
                *s = 0.9;
            }
        }
        let mut seed = 0x2545_f491_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for round in 0..12 {
            let mut m = mixer_with(0, DjTrack::with_grid(pcm.clone(), SR, grid(120.0, first)));
            m.apply(DjCommand::LoopBase {
                deck: 0,
                exp: (next() % 8) as i8 + DJ_LOOP_EXP_MIN,
            });
            let start_at = press - 4_000;
            m.decks[0].pos = start_at as f64;
            tap(&mut m, 0, DjButton::Play);
            let _ = render(&mut m, press - start_at);
            assert_eq!(m.deck(0).position(), press as f64);
            tap(&mut m, 0, DjButton::Loop);
            let mut out = render(&mut m, 200);
            out.clear();
            for _ in 0..40 {
                let button = if next() % 2 == 0 {
                    DjButton::Cue
                } else {
                    DjButton::Sync
                };
                tap(&mut m, 0, button);
                let (s, e) = m.deck(0).loop_bounds().expect("still looping");
                assert!(
                    e <= press as f64 && s >= 0.0 && s < e,
                    "round {round}: {s}..{e}"
                );
                out.extend(render(&mut m, 200 + (next() % 9_000) as usize));
                assert!(
                    m.deck(0).position() < press as f64,
                    "round {round}: playhead past press"
                );
            }
            let loudest = out.iter().fold(0.0f32, |a, s| a.max(s.abs()));
            assert!(
                loudest < 0.2 * 1.5,
                "round {round}: audio past the press leaked ({loudest})"
            );
        }
    }

    #[test]
    fn loop_length_changes_are_click_free() {
        let mut m = looping_mixer(0.0);
        seek_and_play(&mut m, 0, 8.6 * PERIOD_120);
        let _ = render(&mut m, 2_000);
        tap(&mut m, 0, DjButton::Loop);
        let mut out = Vec::new();
        for _ in 0..5 {
            out.extend(render(&mut m, 9_000));
            tap(&mut m, 0, DjButton::Cue);
        }
        out.extend(render(&mut m, 9_000));
        tap(&mut m, 0, DjButton::Loop);
        out.extend(render(&mut m, 9_000));
        let slope = (TAU * 200.0 / SR as f64 * 0.5) as f32;
        // Equal-power crossfades of an in-phase-agnostic sine stay well below
        // a hard edge (up to 2× amplitude).
        assert!(
            max_step(&out) < 0.05,
            "max step {} (sine slope {slope})",
            max_step(&out)
        );
    }

    #[test]
    fn held_loop_captures_exactly_from_press_to_release() {
        let first = 321.0;
        let mut m = looping_mixer(first);
        m.apply(DjCommand::LoopBase { deck: 0, exp: 0 });
        seek_and_play(&mut m, 0, first + 16.37 * PERIOD_120);
        let _ = render(&mut m, 5_003);
        let press = m.deck(0).position();
        pad(&mut m, 0, DjButton::Loop, true);
        // Still a possible tap: nothing loops, nothing shows yet.
        let _ = render(&mut m, (0.2 * SR as f64) as usize);
        assert!(!m.status().decks[0].loop_capturing);
        let _ = render(&mut m, (0.57 * SR as f64) as usize + 17);
        let s = m.status().decks[0];
        assert!(s.loop_capturing && !s.loop_active, "capturing while held");
        let release = m.deck(0).position();
        let held = release - press;
        assert!(
            (held - (0.77 * SR as f64).floor() - 17.0).abs() < 300.0,
            "playback ran on normally while held: {held}"
        );
        pad(&mut m, 0, DjButton::Loop, false);
        assert_eq!(m.deck(0).loop_bounds(), Some((press, release)), "no beat snap");
        let s = m.status().decks[0];
        assert!(s.loop_active && s.loop_captured && !s.loop_capturing);
        assert!((s.loop_beats as f64 - held / PERIOD_120).abs() < 1e-4);
        let mut out = Vec::new();
        for _ in 0..30 {
            out.extend(render(&mut m, 3_001));
            let p = m.deck(0).position();
            assert!(p >= press && p < release, "loops [press, release): {p}");
        }
        assert!(max_step(&out) < 0.05, "wraps are crossfaded: {}", max_step(&out));

        // HALVE / DOUBLE move only the start.
        tap(&mut m, 0, DjButton::Cue);
        let (s0, e0) = m.deck(0).loop_bounds().unwrap();
        assert_eq!(e0, release);
        assert!((e0 - s0 - held / 2.0).abs() < 1e-6);
        tap(&mut m, 0, DjButton::Sync);
        tap(&mut m, 0, DjButton::Sync);
        let (s1, e1) = m.deck(0).loop_bounds().unwrap();
        assert_eq!(e1, release);
        assert!((e1 - s1 - held * 2.0).abs() < 1e-6);
        for _ in 0..20 {
            tap(&mut m, 0, DjButton::Sync);
        }
        assert_eq!(m.deck(0).loop_bounds(), Some((0.0, release)), "clamped at the track start");
        for _ in 0..40 {
            tap(&mut m, 0, DjButton::Cue);
        }
        let (s2, e2) = m.deck(0).loop_bounds().unwrap();
        assert!(
            (e2 - s2 - PERIOD_120 / 32.0).abs() < 1e-6,
            "1/32 beat is the shortest: {}",
            e2 - s2
        );
        let xf = m.deck(0).jump_frames(SR as f32);
        assert!(xf as f64 <= (e2 - s2) / 8.0 && xf >= MIN_LOOP_XF, "fade {xf}");

        // Tap LOOP exits; the captured length doesn't become the next tap loop's.
        tap(&mut m, 0, DjButton::Loop);
        let s = m.status().decks[0];
        assert!(!s.loop_active && s.playing);
        assert_eq!(s.loop_exp, 0);
        let p = m.deck(0).position();
        let _ = render(&mut m, 10_000);
        assert!(m.deck(0).position() > p + 9_000.0, "plays on from inside the loop");
    }

    #[test]
    fn too_short_a_capture_stretches_to_a_32nd() {
        let mut m = looping_mixer(0.0);
        m.decks[0].pos = 10.123 * PERIOD_120;
        let at = m.deck(0).position();
        // Paused: the playhead doesn't move during the hold.
        pad(&mut m, 0, DjButton::Loop, true);
        let _ = render(&mut m, (0.4 * SR as f64) as usize);
        pad(&mut m, 0, DjButton::Loop, false);
        assert_eq!(
            m.deck(0).loop_bounds(),
            Some((at, at + PERIOD_120 / 32.0)),
            "end extended to the minimum"
        );
    }

    #[test]
    fn tap_loop_lands_as_if_engaged_at_the_press() {
        let first = 900.0;
        let mut m = looping_mixer(first);
        seek_and_play(&mut m, 0, first + 10.3 * PERIOD_120);
        pad(&mut m, 0, DjButton::Loop, true);
        // A real finger stays down a little while.
        let _ = render(&mut m, (0.12 * SR as f64) as usize);
        let now = m.deck(0).position();
        pad(&mut m, 0, DjButton::Loop, false);
        let (start, end) = m.deck(0).loop_bounds().expect("tap loop");
        assert_eq!(end, first + 10.0 * PERIOD_120, "end on the beat at or before the press");
        assert_eq!(end - start, 4.0 * PERIOD_120);
        let want = start + (now - end).rem_euclid(end - start);
        assert!((m.deck(0).position() - want).abs() < 1e-6, "same beat phase");
        assert!(!m.status().decks[0].loop_captured);
    }

    #[test]
    fn tapped_loop_latches() {
        let mut m = looping_mixer(0.0);
        seek_and_play(&mut m, 0, 4.0 * PERIOD_120);
        tap(&mut m, 0, DjButton::Loop);
        let _ = render(&mut m, (6.0 * PERIOD_120) as usize);
        let (start, end) = m.deck(0).loop_bounds().expect("latched");
        tap(&mut m, 0, DjButton::Loop);
        let p = m.deck(0).position();
        assert!(
            p >= start && p < end,
            "latched exit continues from inside the loop"
        );
    }

    #[test]
    fn loop_needs_a_beat_grid() {
        let mut m = mixer_with(0, DjTrack::with_grid(sine(200.0, 5.0, 0.5), SR, None));
        tap(&mut m, 0, DjButton::Play);
        tap(&mut m, 0, DjButton::Loop);
        assert!(m.deck(0).loop_bounds().is_none());
    }

    fn seek(m: &mut DjMixer, deck: u8, pos: f32) {
        m.apply(DjCommand::Seek { deck, pos });
    }

    #[test]
    fn seek_while_playing_crossfades_without_clicks() {
        let mut m = mixer_with(0, DjTrack::with_grid(sine(330.0, 20.0, 0.8), SR, None));
        tap(&mut m, 0, DjButton::Play);
        let mut out = render(&mut m, 10_007);
        // Scrub targets land at arbitrary sine phases.
        for pos in [0.5, 0.123_45, 0.9, 0.0] {
            seek(&mut m, 0, pos);
            let frames = m.deck(0).frames();
            let p = m.deck(0).position();
            assert!((p - pos as f64 * frames).abs() < 4.0, "seek {pos}: at {p}");
            out.extend(render(&mut m, 7_000));
            assert!(m.deck(0).playing, "seeking keeps the deck playing");
        }
        let slope = (TAU * 330.0 / SR as f64 * 0.8 * 0.85 * 0.85) as f32;
        assert!(
            max_step(&out) < slope * 1.6,
            "max step {} vs sine slope {slope}",
            max_step(&out)
        );
    }

    #[test]
    fn seek_while_paused_moves_silently_and_clamps() {
        let mut m = mixer_with(0, DjTrack::with_grid(sine(330.0, 10.0, 0.8), SR, None));
        let frames = m.deck(0).frames();
        seek(&mut m, 0, 0.25);
        assert_eq!(m.deck(0).position(), 0.25 * frames);
        assert!(render(&mut m, 2_000).iter().all(|s| *s == 0.0));
        seek(&mut m, 0, 7.0);
        assert!(m.deck(0).position() < frames, "past the end clamps inside");
        seek(&mut m, 0, f32::NAN);
        assert_eq!(m.deck(0).position(), 0.0);
        // Seeking during the stop fade relocates once silent.
        seek(&mut m, 0, 0.5);
        tap(&mut m, 0, DjButton::Play);
        let _ = render(&mut m, 4_000);
        tap(&mut m, 0, DjButton::Play);
        seek(&mut m, 0, 0.0);
        let _ = render(&mut m, 2_000);
        assert!(!m.deck(0).playing);
        assert_eq!(m.deck(0).position(), 0.0);
    }

    #[test]
    fn seek_exits_loops_and_cancels_a_capture() {
        let mut m = looping_mixer(0.0);
        seek_and_play(&mut m, 0, 8.6 * PERIOD_120);
        tap(&mut m, 0, DjButton::Loop);
        assert!(m.status().decks[0].loop_active);
        seek(&mut m, 0, 0.75);
        assert!(!m.status().decks[0].loop_active);
        let _ = render(&mut m, 30_000);
        assert!(m.deck(0).position() > 0.75 * m.deck(0).frames());

        // Mid-capture: the seek drops it, so releasing LOOP makes no loop.
        pad(&mut m, 0, DjButton::Loop, true);
        let _ = render(&mut m, SR as usize);
        assert!(m.status().decks[0].loop_capturing);
        seek(&mut m, 0, 0.1);
        let landed = m.deck(0).position();
        pad(&mut m, 0, DjButton::Loop, false);
        let s = m.status().decks[0];
        assert!(!s.loop_active && !s.loop_capturing);
        assert!(m.deck(0).position() - landed < 1.0, "no jump back after a seek");
    }

    #[test]
    fn seek_on_a_synced_deck_stays_on_the_beat() {
        let mut m = sync_pair(120.0, 126.0);
        tap(&mut m, 1, DjButton::Sync);
        let _ = render(&mut m, SR as usize);
        seek(&mut m, 1, 0.4321);
        let _ = render(&mut m, 2_000);
        assert!(
            phase_err_ms(&m, 1) < 0.5,
            "seek lands in phase: {} ms",
            phase_err_ms(&m, 1)
        );
        let target = 0.4321 * m.deck(1).frames();
        let period = m.deck(1).grid().unwrap().period();
        assert!(
            (m.deck(1).position() - target).abs() < period * 0.5 + 2_000.0 * 1.06,
            "nudged by under half a beat"
        );
    }

    fn phase_err_ms(m: &DjMixer, follower: usize) -> f64 {
        let err = m.phase_error(follower).unwrap();
        let period = m.deck(follower).grid().unwrap().period();
        (err * period / SR as f64 * 1000.0).abs()
    }

    fn sync_pair(bpm_a: f64, bpm_b: f64) -> DjMixer {
        let mut m = DjMixer::new(SR as f32);
        m.set_track(
            0,
            Some(Arc::new(DjTrack::with_grid(
                sine(100.0, 120.0, 0.3),
                SR,
                grid(bpm_a, 500.0),
            ))),
            1,
        );
        m.set_track(
            1,
            Some(Arc::new(DjTrack::with_grid(
                sine(150.0, 120.0, 0.3),
                SR,
                grid(bpm_b, 9_000.0),
            ))),
            2,
        );
        m.decks[0].pos = 3.0 * SR as f64;
        m.decks[1].pos = 7.37 * SR as f64;
        tap(&mut m, 0, DjButton::Play);
        tap(&mut m, 1, DjButton::Play);
        let _ = render(&mut m, SR as usize);
        m
    }

    #[test]
    fn sync_matches_tempo_and_phase() {
        let mut m = sync_pair(120.0, 126.0);
        assert!(
            phase_err_ms(&m, 1) > 5.0,
            "test needs a phase offset to start"
        );
        tap(&mut m, 1, DjButton::Sync);
        let _ = render(&mut m, SR as usize);
        let s = m.status();
        assert!(s.decks[1].synced);
        assert!(
            (s.decks[1].effective_bpm - 120.0).abs() < 0.01,
            "{}",
            s.decks[1].effective_bpm
        );
        assert!(
            phase_err_ms(&m, 1) < 0.5,
            "aligned: {} ms",
            phase_err_ms(&m, 1)
        );
        let _ = render(&mut m, 20 * SR as usize);
        assert!(phase_err_ms(&m, 1) < 0.5, "still aligned after 20 s");
        // Leader tempo move: the follower tracks it and stays locked.
        m.apply(DjCommand::Param {
            param: DjParam::Tempo(0),
            value: 0.9,
        });
        let _ = render(&mut m, 5 * SR as usize);
        let s = m.status();
        assert!((s.decks[0].effective_bpm - s.decks[1].effective_bpm).abs() < 0.02);
        assert!(
            phase_err_ms(&m, 1) < 2.0,
            "locked after a tempo move: {}",
            phase_err_ms(&m, 1)
        );
        // SYNC again stops following but keeps the matched tempo.
        let matched = m.status().decks[1].effective_bpm;
        tap(&mut m, 1, DjButton::Sync);
        let _ = render(&mut m, SR as usize);
        assert!(!m.status().decks[1].synced);
        assert!((m.status().decks[1].effective_bpm - matched).abs() < 0.01);
    }

    fn nudge(m: &mut DjMixer, deck: u8, delta: f32) {
        m.apply(DjCommand::TempoNudge { deck, delta });
    }

    #[test]
    fn sync_writes_the_matching_tempo_value() {
        let mut m = sync_pair(120.0, 107.0);
        tap(&mut m, 1, DjButton::Sync);
        let s = m.status().decks[1];
        let want = (120.0 / 107.0 - 1.0) * 100.0;
        assert!(s.synced);
        assert!(
            (s.tempo_pct as f64 - want).abs() < 0.01,
            "{} %",
            s.tempo_pct
        );
        assert!((s.tempo_pct - 12.15).abs() < 0.01);
        assert!(
            (s.tempo as f64 - tempo_unit(120.0 / 107.0)).abs() < 1e-5,
            "fader shows it"
        );
        assert!((s.effective_bpm - 120.0).abs() < 0.01);
        assert!(
            (s.bpm - 107.0).abs() < 1e-3,
            "the track's own tempo is unchanged"
        );
        // Continuous sync: the leader moves, the follower's TEMPO follows.
        m.apply(DjCommand::Param {
            param: DjParam::Tempo(0),
            value: tempo_unit(1.05) as f32,
        });
        let _ = render(&mut m, 512);
        let s = m.status().decks[1];
        assert!(s.synced);
        assert!(
            (s.effective_bpm - 126.0).abs() < 0.02,
            "{}",
            s.effective_bpm
        );
    }

    #[test]
    fn moving_tempo_after_sync_starts_from_the_synced_value() {
        let mut m = sync_pair(120.0, 107.0);
        tap(&mut m, 1, DjButton::Sync);
        let synced = m.status().decks[1].tempo_pct;
        // One MPK knob step down, wherever the physical knob is.
        nudge(&mut m, 1, -1.0 / 127.0);
        let s = m.status().decks[1];
        assert!(!s.synced, "taking TEMPO drops continuous sync");
        let step = 2.0 * DJ_TEMPO_RANGE * 100.0 / 127.0;
        assert!(
            (synced - s.tempo_pct - step).abs() < 0.01,
            "{synced} → {}",
            s.tempo_pct
        );
        // The leader no longer drags it along.
        m.apply(DjCommand::Param {
            param: DjParam::Tempo(0),
            value: 0.9,
        });
        let _ = render(&mut m, 512);
        assert!((m.status().decks[1].tempo_pct - s.tempo_pct).abs() < 1e-4);
        // Easing all the way back lands exactly on the native tempo (detent).
        for _ in 0..200 {
            nudge(&mut m, 1, -1.0 / 127.0);
            if m.status().decks[1].tempo_pct <= 0.0 {
                break;
            }
        }
        let s = m.status().decks[1];
        assert_eq!(s.tempo_pct, 0.0);
        assert!((s.effective_bpm - 107.0).abs() < 1e-3);
    }

    #[test]
    fn tempo_nudges_glide_without_clicks() {
        let mut m = sync_pair(120.0, 107.0);
        tap(&mut m, 0, DjButton::Play); // follower alone
        tap(&mut m, 1, DjButton::Sync);
        let mut out = render(&mut m, 4_800);
        for _ in 0..20 {
            nudge(&mut m, 1, -1.0 / 127.0);
            out.extend(render(&mut m, 480));
        }
        let slope = (TAU * 150.0 * 1.2 / SR as f64 * 0.3) as f32;
        assert!(max_step(&out) < slope * 3.0, "step {}", max_step(&out));
    }

    #[test]
    fn sync_past_the_range_keeps_the_match_and_only_eases_back() {
        let mut m = sync_pair(125.0, 100.0);
        tap(&mut m, 1, DjButton::Sync);
        let s = m.status().decks[1];
        assert!((s.tempo_pct - 25.0).abs() < 0.01, "{}", s.tempo_pct);
        assert_eq!(s.tempo, 1.0, "fader pinned at the end");
        assert!((s.effective_bpm - 125.0).abs() < 0.01);
        nudge(&mut m, 1, 0.1);
        assert!(
            (m.status().decks[1].tempo_pct - 25.0).abs() < 0.01,
            "no further out"
        );
        nudge(&mut m, 1, -0.1);
        let pct = m.status().decks[1].tempo_pct;
        assert!((pct - (25.0 - 0.1 * 32.0)).abs() < 0.01, "{pct}");
    }

    #[test]
    fn an_absolute_tempo_set_also_ends_sync() {
        let mut m = sync_pair(120.0, 107.0);
        tap(&mut m, 1, DjButton::Sync);
        m.apply(DjCommand::Param {
            param: DjParam::Tempo(1),
            value: 0.5,
        });
        let s = m.status().decks[1];
        assert!(!s.synced);
        assert_eq!(s.tempo_pct, 0.0);
    }

    #[test]
    fn sync_uses_half_or_double_time_when_closer() {
        let mut m = sync_pair(87.0, 174.0);
        tap(&mut m, 1, DjButton::Sync);
        let _ = render(&mut m, 2 * SR as usize);
        let s = m.status();
        assert!(
            (s.decks[1].effective_bpm - 174.0).abs() < 0.02,
            "{}",
            s.decks[1].effective_bpm
        );
        assert!(phase_err_ms(&m, 1) < 0.5);
    }

    #[test]
    fn synced_deck_snaps_phase_when_it_starts() {
        let mut m = sync_pair(124.0, 125.0);
        tap(&mut m, 1, DjButton::Play); // pause follower
        let _ = render(&mut m, 2_000);
        tap(&mut m, 1, DjButton::Sync);
        m.decks[1].pos += 3_333.0;
        tap(&mut m, 1, DjButton::Play);
        let _ = render(&mut m, 512);
        assert!(phase_err_ms(&m, 1) < 0.5);
    }

    #[test]
    fn only_one_deck_follows() {
        let mut m = sync_pair(120.0, 126.0);
        tap(&mut m, 1, DjButton::Sync);
        tap(&mut m, 0, DjButton::Sync);
        let s = m.status();
        assert!(s.decks[0].synced && !s.decks[1].synced);
    }

    #[test]
    fn param_wire_names_round_trip() {
        for param in DJ_KNOB_PARAMS {
            let (name, deck) = param.wire();
            assert_eq!(DjParam::parse(name, deck), Some(param));
        }
    }

    #[test]
    fn xfade_knob_covers_the_fade_in_the_middle_half() {
        let cc = |v: u8| xfade_from_knob(v as f32 / 127.0);
        for v in 0..=33 {
            assert_eq!(cc(v), 0.0, "CC {v} is fully deck A");
        }
        for v in 95..=127 {
            assert_eq!(cc(v), 1.0, "CC {v} is fully deck B");
        }
        for v in 63..=65 {
            assert_eq!(cc(v), 0.5, "CC {v} snaps to the centre");
        }
        let (a, b) = crossfader_gains(cc(64));
        assert!(
            (a - b).abs() < 1e-6 && (a * a + b * b - 1.0).abs() < 1e-6,
            "equal power"
        );
        // Monotonic, and never more than ~1/30 of the fade per CC step.
        let mut last = 0.0;
        for v in 0..=127 {
            let x = cc(v);
            assert!(x >= last, "CC {v}");
            assert!(x - last < 0.04, "CC {v} jumps {}", x - last);
            last = x;
        }
        assert!(
            (cc(48) - 0.25).abs() < 0.03,
            "CC 48 is a quarter: {}",
            cc(48)
        );
        assert!(
            (cc(80) - 0.75).abs() < 0.03,
            "CC 80 is three quarters: {}",
            cc(80)
        );
        assert_eq!(xfade_from_knob(-1.0), 0.0);
        assert_eq!(xfade_from_knob(2.0), 1.0);
        assert_eq!(xfade_from_knob(f32::NAN), 0.5);
    }

    #[test]
    fn knob_rows_put_deck_a_on_top_and_deck_b_below() {
        assert_eq!(
            DJ_KNOB_PARAMS,
            [
                DjParam::Crossfader,
                DjParam::Level(0),
                DjParam::Filter(0),
                DjParam::Tempo(0),
                DjParam::Master,
                DjParam::Level(1),
                DjParam::Filter(1),
                DjParam::Tempo(1),
            ]
        );
    }

    #[test]
    fn pads_and_grid_cells_mirror_the_mpk() {
        assert_eq!(dj_pad_for_note(40), Some((0, DjButton::Play)));
        assert_eq!(dj_pad_for_note(41), Some((0, DjButton::Cue)));
        assert_eq!(dj_pad_for_note(42), Some((0, DjButton::Sync)));
        assert_eq!(dj_pad_for_note(43), Some((0, DjButton::Loop)));
        assert_eq!(dj_pad_for_note(36), Some((1, DjButton::Play)));
        assert_eq!(dj_pad_for_note(39), Some((1, DjButton::Loop)));
        assert_eq!(dj_pad_for_note(35), None);
        assert_eq!(dj_pad_for_note(44), None); // Bank B → sampler, not decks
        // Screen top row = pads 5–8 (deck A), bottom row = pads 1–4 (deck B).
        assert_eq!(dj_grid_cell(0), Some((0, DjButton::Play)));
        assert_eq!(dj_grid_cell(4), Some((1, DjButton::Play)));
        for note in 36u8..=43 {
            let pad = dj_pad_for_note(note).unwrap();
            let cell = if note >= 40 { note - 40 } else { note - 36 + 4 };
            assert_eq!(dj_grid_cell(cell as usize), Some(pad));
        }
    }

    #[test]
    fn swapped_track_comes_back_for_the_caller_to_free() {
        let mut m = DjMixer::new(SR as f32);
        let a = Arc::new(DjTrack::with_grid(sine(100.0, 1.0, 0.1), SR, None));
        assert!(m.set_track(0, Some(Arc::clone(&a)), 1).is_none());
        let old = m.set_track(0, None, 2).expect("old track");
        assert!(Arc::ptr_eq(&old, &a));
    }

    #[test]
    fn two_loud_decks_stay_under_full_scale() {
        let mut m = DjMixer::new(SR as f32);
        for deck in 0..2 {
            m.set_track(
                deck,
                Some(Arc::new(DjTrack::with_grid(
                    sine(100.0, 3.0, 1.0),
                    SR,
                    None,
                ))),
                deck as u32 + 1,
            );
            m.apply(DjCommand::Param {
                param: DjParam::Level(deck as u8),
                value: 1.0,
            });
            tap(&mut m, deck as u8, DjButton::Play);
        }
        m.apply(DjCommand::Param {
            param: DjParam::Master,
            value: 1.0,
        });
        let out = render(&mut m, SR as usize);
        assert!(out.iter().all(|s| s.abs() <= 1.0));
    }
}
