//! Finger-drumming practice: metronome, call/response, timing score, tempo ladder.
//!
//! Defaults (MVP):
//! - BPM 70, subdivision 1/4, count-in 1 bar, moderate click volume
//! - Call 1 bar + response gap 1 bar (2-bar cycle)
//! - Tempo ladder +3 BPM after 2 clean loops; −3 after a miss streak
//! - Timing windows: green ≤30 ms, yellow ≤60 ms, else red

use crate::seq_cue::SeqCueClick;

/// Default practice tempo — easy to start slow.
pub const DEFAULT_BPM: f32 = 70.0;
/// Moderate click level (scaled into [`SeqCueClick`] amps).
pub const DEFAULT_CLICK_VOLUME: f32 = 0.55;
pub const DEFAULT_COUNT_IN_BARS: u8 = 1;
pub const CALL_BARS: u8 = 1;
pub const RESPONSE_BARS: u8 = 1;
pub const BEATS_PER_BAR: u32 = 4;
pub const LADDER_UP_BPM: f32 = 3.0;
pub const LADDER_DOWN_BPM: f32 = 3.0;
pub const LADDER_CLEAN_NEEDED: u8 = 2;
pub const LADDER_MISS_STREAK: u8 = 1;
/// Loop accuracy ≥ this counts as a clean loop for the tempo ladder.
pub const CLEAN_SCORE: f32 = 80.0;
/// Loop accuracy below this counts as a miss for the tempo ladder.
pub const MISS_SCORE: f32 = 50.0;
pub const GREEN_WINDOW_MS: f32 = 30.0;
pub const YELLOW_WINDOW_MS: f32 = 60.0;
pub const MAX_PATTERN_HITS: usize = 32;
pub const PRESET_COUNT: usize = 5;
/// Max scored hit events reported to the UI per loop (ring).
pub const MAX_FEEDBACK: usize = 8;

/// Kick / snare / closed-hat MIDI notes (MPK pad map).
pub const NOTE_KICK: u8 = 36;
pub const NOTE_SNARE: u8 = 45;
pub const NOTE_HAT: u8 = 39;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum PracticeSubdivision {
    #[default]
    Quarter = 1,
    Eighth = 2,
    Sixteenth = 4,
}

impl PracticeSubdivision {
    pub const ALL: [PracticeSubdivision; 3] = [
        PracticeSubdivision::Quarter,
        PracticeSubdivision::Eighth,
        PracticeSubdivision::Sixteenth,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Quarter => "1/4",
            Self::Eighth => "1/8",
            Self::Sixteenth => "1/16",
        }
    }

    pub fn clicks_per_beat(self) -> u32 {
        self as u32
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            2 => Self::Eighth,
            4 => Self::Sixteenth,
            _ => Self::Quarter,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Quarter => Self::Eighth,
            Self::Eighth => Self::Sixteenth,
            Self::Sixteenth => Self::Quarter,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum PracticePhase {
    #[default]
    Idle = 0,
    CountIn = 1,
    Call = 2,
    Response = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum TimingGrade {
    #[default]
    None = 0,
    Green = 1,
    Yellow = 2,
    Red = 3,
}

impl TimingGrade {
    pub fn from_error_ms(abs_ms: f32) -> Self {
        if abs_ms <= GREEN_WINDOW_MS {
            Self::Green
        } else if abs_ms <= YELLOW_WINDOW_MS {
            Self::Yellow
        } else {
            Self::Red
        }
    }
}

/// One expected pad hit inside a 1-bar call pattern (16th-grid index 0..15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternHit {
    pub step_16: u8,
    pub note: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct PracticePreset {
    pub id: u8,
    pub name: &'static str,
    pub hits: &'static [PatternHit],
}

/// Alternating 8ths: Kick / Snare.
static ALT8: &[PatternHit] = &[
    PatternHit {
        step_16: 0,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 2,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 4,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 6,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 8,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 10,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 12,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 14,
        note: NOTE_SNARE,
    },
];

/// Alternating 16ths: Kick / Snare.
static ALT16: &[PatternHit] = &[
    PatternHit {
        step_16: 0,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 1,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 2,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 3,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 4,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 5,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 6,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 7,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 8,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 9,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 10,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 11,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 12,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 13,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 14,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 15,
        note: NOTE_SNARE,
    },
];

/// Basic kick-snare-hat groove (8th hats).
static KSH_BASIC: &[PatternHit] = &[
    PatternHit {
        step_16: 0,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 0,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 2,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 4,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 4,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 6,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 8,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 8,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 10,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 12,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 12,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 14,
        note: NOTE_HAT,
    },
];

/// Kick-snare with 16th hats.
static KSH_16: &[PatternHit] = &[
    PatternHit {
        step_16: 0,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 0,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 1,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 2,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 3,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 4,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 4,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 5,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 6,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 7,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 8,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 8,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 9,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 10,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 11,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 12,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 12,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 13,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 14,
        note: NOTE_HAT,
    },
    PatternHit {
        step_16: 15,
        note: NOTE_HAT,
    },
];

/// Paradiddle-ish RLRR LRLL on Kick/Snare (16ths).
static PARADIDDLE: &[PatternHit] = &[
    PatternHit {
        step_16: 0,
        note: NOTE_KICK,
    }, // R
    PatternHit {
        step_16: 1,
        note: NOTE_SNARE,
    }, // L
    PatternHit {
        step_16: 2,
        note: NOTE_KICK,
    }, // R
    PatternHit {
        step_16: 3,
        note: NOTE_KICK,
    }, // R
    PatternHit {
        step_16: 4,
        note: NOTE_SNARE,
    }, // L
    PatternHit {
        step_16: 5,
        note: NOTE_KICK,
    }, // R
    PatternHit {
        step_16: 6,
        note: NOTE_SNARE,
    }, // L
    PatternHit {
        step_16: 7,
        note: NOTE_SNARE,
    }, // L
    PatternHit {
        step_16: 8,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 9,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 10,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 11,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 12,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 13,
        note: NOTE_KICK,
    },
    PatternHit {
        step_16: 14,
        note: NOTE_SNARE,
    },
    PatternHit {
        step_16: 15,
        note: NOTE_SNARE,
    },
];

pub const PRACTICE_PRESETS: [PracticePreset; PRESET_COUNT] = [
    PracticePreset {
        id: 0,
        name: "Alt8",
        hits: ALT8,
    },
    PracticePreset {
        id: 1,
        name: "Alt16",
        hits: ALT16,
    },
    PracticePreset {
        id: 2,
        name: "KSH",
        hits: KSH_BASIC,
    },
    PracticePreset {
        id: 3,
        name: "KSH16",
        hits: KSH_16,
    },
    PracticePreset {
        id: 4,
        name: "Para",
        hits: PARADIDDLE,
    },
];

pub fn practice_preset(id: u8) -> PracticePreset {
    PRACTICE_PRESETS[id as usize % PRESET_COUNT]
}

/// Snapshot for the UI / status wire.
#[derive(Debug, Clone, Copy, Default)]
pub struct PracticeStatus {
    pub active: bool,
    pub phase: u8,
    pub bpm: f32,
    pub subdivision: u8,
    pub click_volume: f32,
    pub count_in_bars: u8,
    pub preset: u8,
    /// Last hit signed error in ms (early negative, late positive).
    pub last_error_ms: f32,
    pub last_grade: u8,
    /// Accuracy of the most recently completed response loop (0..100).
    pub last_score: f32,
    pub clean_streak: u8,
    pub miss_streak: u8,
    pub loops_completed: u32,
    /// Beat index within the current bar (0..beats_per_bar-1).
    pub beat: u8,
    /// 0 = listening/call, 1 = your turn (response).
    pub your_turn: bool,
}

/// One scheduled practice event inside the current audio block.
#[derive(Debug, Clone, Copy)]
pub enum PracticeEvent {
    Click {
        frame: u32,
        accent: bool,
    },
    /// Pattern note during the call phase (engine triggers the drum voice).
    CallNote {
        frame: u32,
        note: u8,
        velocity: u8,
    },
}

/// Matches a user pad hit against the expected response grid.
#[derive(Debug, Clone, Copy)]
pub struct HitFeedback {
    pub note: u8,
    pub error_ms: f32,
    pub grade: TimingGrade,
}

struct ExpectedSlot {
    /// Absolute sample frame of the expected hit (session-relative).
    frame: u64,
    note: u8,
    matched: bool,
}

/// Real-time practice runner. No allocation after [`PracticeEngine::new`].
pub struct PracticeEngine {
    sample_rate: f64,
    bpm: f32,
    subdivision: PracticeSubdivision,
    click_volume: f32,
    count_in_bars: u8,
    preset: u8,
    phase: PracticePhase,
    /// Sample frames since practice start (0 while idle).
    pos: u64,
    /// Absolute frame where the current phase began.
    phase_start: u64,
    click: SeqCueClick,
    status: PracticeStatus,
    /// Expected hits for the active response bar.
    expected: [ExpectedSlot; MAX_PATTERN_HITS],
    expected_n: usize,
    /// Per-hit grades accumulated in the current response.
    hit_grades: [TimingGrade; MAX_PATTERN_HITS],
    hit_n: usize,
    /// Extra unmatched user hits in the response (count against score).
    extras: u16,
    clean_streak: u8,
    miss_streak: u8,
    loops_completed: u32,
    last_score: f32,
    last_error_ms: f32,
    last_grade: TimingGrade,
    /// Scratch for collect().
    event_scratch: [PracticeEvent; 64],
    /// Pre/post mix scratch so click volume stays alloc-free on the audio path.
    click_scratch: [f32; 8192],
}

impl PracticeEngine {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        Self {
            sample_rate: sr as f64,
            bpm: DEFAULT_BPM,
            subdivision: PracticeSubdivision::Quarter,
            click_volume: DEFAULT_CLICK_VOLUME,
            count_in_bars: DEFAULT_COUNT_IN_BARS,
            preset: 0,
            phase: PracticePhase::Idle,
            pos: 0,
            phase_start: 0,
            click: SeqCueClick::new(sr),
            status: PracticeStatus {
                bpm: DEFAULT_BPM,
                subdivision: PracticeSubdivision::Quarter as u8,
                click_volume: DEFAULT_CLICK_VOLUME,
                count_in_bars: DEFAULT_COUNT_IN_BARS,
                ..PracticeStatus::default()
            },
            expected: std::array::from_fn(|_| ExpectedSlot {
                frame: 0,
                note: 0,
                matched: false,
            }),
            expected_n: 0,
            hit_grades: [TimingGrade::None; MAX_PATTERN_HITS],
            hit_n: 0,
            extras: 0,
            clean_streak: 0,
            miss_streak: 0,
            loops_completed: 0,
            last_score: 0.0,
            last_error_ms: 0.0,
            last_grade: TimingGrade::None,
            event_scratch: [PracticeEvent::Click {
                frame: 0,
                accent: false,
            }; 64],
            click_scratch: [0.0; 8192],
        }
    }

    pub fn status(&self) -> PracticeStatus {
        self.status
    }

    pub fn phase(&self) -> PracticePhase {
        self.phase
    }

    pub fn active(&self) -> bool {
        self.phase != PracticePhase::Idle
    }

    pub fn bpm(&self) -> f32 {
        self.bpm
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(40.0, 200.0);
        self.sync_status();
    }

    pub fn set_subdivision(&mut self, sub: PracticeSubdivision) {
        self.subdivision = sub;
        self.sync_status();
    }

    pub fn set_click_volume(&mut self, vol: f32) {
        self.click_volume = vol.clamp(0.0, 1.0);
        self.sync_status();
    }

    pub fn set_count_in_bars(&mut self, bars: u8) {
        self.count_in_bars = bars.min(4);
        self.sync_status();
    }

    pub fn set_preset(&mut self, id: u8) {
        self.preset = id % PRESET_COUNT as u8;
        self.sync_status();
    }

    pub fn start(&mut self) {
        self.pos = 0;
        self.phase_start = 0;
        self.clean_streak = 0;
        self.miss_streak = 0;
        self.loops_completed = 0;
        self.last_score = 0.0;
        self.last_error_ms = 0.0;
        self.last_grade = TimingGrade::None;
        self.hit_n = 0;
        self.extras = 0;
        self.expected_n = 0;
        if self.count_in_bars > 0 {
            self.phase = PracticePhase::CountIn;
        } else {
            self.enter_call();
        }
        self.sync_status();
    }

    pub fn stop(&mut self) {
        self.phase = PracticePhase::Idle;
        self.pos = 0;
        self.phase_start = 0;
        self.expected_n = 0;
        self.sync_status();
    }

    fn samples_per_beat(&self) -> f64 {
        60.0 / self.bpm.max(1.0) as f64 * self.sample_rate
    }

    fn samples_per_16th(&self) -> f64 {
        self.samples_per_beat() / 4.0
    }

    fn samples_per_bar(&self) -> f64 {
        self.samples_per_beat() * BEATS_PER_BAR as f64
    }

    fn phase_len_samples(&self) -> u64 {
        let bars = match self.phase {
            PracticePhase::Idle => 0u32,
            PracticePhase::CountIn => self.count_in_bars.max(1) as u32,
            PracticePhase::Call => CALL_BARS as u32,
            PracticePhase::Response => RESPONSE_BARS as u32,
        };
        (self.samples_per_bar() * bars as f64).round().max(1.0) as u64
    }

    fn enter_call(&mut self) {
        self.phase = PracticePhase::Call;
        self.phase_start = self.pos;
    }

    fn enter_response(&mut self) {
        self.phase = PracticePhase::Response;
        self.phase_start = self.pos;
        self.build_expected();
        self.hit_n = 0;
        self.extras = 0;
    }

    fn build_expected(&mut self) {
        let preset = practice_preset(self.preset);
        let s16 = self.samples_per_16th();
        let mut n = 0usize;
        for hit in preset.hits.iter().take(MAX_PATTERN_HITS) {
            self.expected[n] = ExpectedSlot {
                frame: self.phase_start + (hit.step_16 as f64 * s16).round() as u64,
                note: hit.note,
                matched: false,
            };
            n += 1;
        }
        self.expected_n = n;
    }

    /// Collect click + call-note events for `[pos, pos + frames)` without advancing.
    /// Call [`Self::advance`] after the audio block so user hits in this block still score.
    pub fn collect(&mut self, frames: u32) -> &[PracticeEvent] {
        let mut n = 0usize;
        if self.phase == PracticePhase::Idle || frames == 0 {
            return &self.event_scratch[..0];
        }

        let block_start = self.pos;
        let phase_end = self.phase_start.saturating_add(self.phase_len_samples());
        let block_end = block_start
            .saturating_add(frames as u64)
            .min(phase_end);
        let spb = self.samples_per_beat();
        let clicks_per_beat = self.subdivision.clicks_per_beat().max(1);
        let click_period = (spb / clicks_per_beat as f64).max(1.0);

        // Clicks across the (possibly truncated) block span.
        let first_idx = (block_start as f64 / click_period).floor() as i64;
        let last_idx = (block_end as f64 / click_period).ceil() as i64 + 1;
        for idx in first_idx..last_idx {
            if idx < 0 {
                continue;
            }
            let abs = (idx as f64 * click_period).round() as u64;
            if abs < block_start || abs >= block_end {
                continue;
            }
            let beat_in_bar = ((idx as u64 / clicks_per_beat as u64) % BEATS_PER_BAR as u64) as u8;
            let sub = (idx as u64 % clicks_per_beat as u64) == 0;
            // Accent on beat 1 of each bar (and only the downbeat click).
            let accent = sub && beat_in_bar == 0;
            if n < self.event_scratch.len() {
                self.event_scratch[n] = PracticeEvent::Click {
                    frame: (abs - block_start) as u32,
                    accent,
                };
                n += 1;
            }
        }

        // Call-phase pattern notes (only while still in Call).
        if self.phase == PracticePhase::Call {
            let preset = practice_preset(self.preset);
            let s16 = self.samples_per_16th();
            for hit in preset.hits {
                let abs = self.phase_start + (hit.step_16 as f64 * s16).round() as u64;
                if abs < block_start || abs >= block_end {
                    continue;
                }
                if n < self.event_scratch.len() {
                    self.event_scratch[n] = PracticeEvent::CallNote {
                        frame: (abs - block_start) as u32,
                        note: hit.note,
                        velocity: 100,
                    };
                    n += 1;
                }
            }
        }

        self.sync_status();
        &self.event_scratch[..n]
    }

    /// Advance the practice clock after the block has been rendered/applied.
    pub fn advance(&mut self, frames: u32) {
        if self.phase == PracticePhase::Idle || frames == 0 {
            return;
        }
        self.pos = self.pos.saturating_add(frames as u64);
        while self.phase != PracticePhase::Idle {
            let end = self.phase_start.saturating_add(self.phase_len_samples());
            if self.pos < end {
                break;
            }
            match self.phase {
                PracticePhase::CountIn => self.enter_call(),
                PracticePhase::Call => self.enter_response(),
                PracticePhase::Response => {
                    self.finish_response();
                    self.enter_call();
                }
                PracticePhase::Idle => break,
            }
        }
        self.sync_status();
    }

    /// Mix the practice click into the master mono span (volume-scaled).
    pub fn trigger_click(&mut self, frame_in_block: u32, accent: bool) {
        self.click.trigger_in_block(frame_in_block, accent);
    }

    pub fn mix_click_span(&mut self, out: &mut [f32], span_off: usize) {
        if self.click_volume <= 0.001 {
            return;
        }
        let n = out.len().min(self.click_scratch.len());
        self.click_scratch[..n].copy_from_slice(&out[..n]);
        self.click.mix_span(&mut out[..n], span_off);
        let vol = self.click_volume;
        for i in 0..n {
            let added = out[i] - self.click_scratch[i];
            out[i] = self.click_scratch[i] + added * vol;
        }
    }

    /// Score a live drum pad hit. Returns feedback when practice is in Response.
    pub fn on_user_hit(&mut self, note: u8, absolute_practice_frame: u64) -> Option<HitFeedback> {
        if self.phase != PracticePhase::Response {
            return None;
        }
        let window = (YELLOW_WINDOW_MS as f64 / 1000.0 * self.sample_rate).round() as i64;
        // Prefer nearest unmatched expected hit of the same note; fall back to any note.
        let mut best: Option<(usize, i64)> = None;
        for i in 0..self.expected_n {
            if self.expected[i].matched {
                continue;
            }
            let delta = absolute_practice_frame as i64 - self.expected[i].frame as i64;
            if delta.abs() > window * 2 {
                continue;
            }
            let same = self.expected[i].note == note;
            let score = delta.abs() + if same { 0 } else { window };
            match best {
                None => best = Some((i, score)),
                Some((_, s)) if score < s => best = Some((i, score)),
                _ => {}
            }
        }

        let Some((idx, _)) = best else {
            self.extras = self.extras.saturating_add(1);
            let fb = HitFeedback {
                note,
                error_ms: YELLOW_WINDOW_MS * 2.0,
                grade: TimingGrade::Red,
            };
            self.last_error_ms = fb.error_ms;
            self.last_grade = fb.grade;
            self.sync_status();
            return Some(fb);
        };

        self.expected[idx].matched = true;
        let delta = absolute_practice_frame as i64 - self.expected[idx].frame as i64;
        let error_ms = delta as f32 / self.sample_rate as f32 * 1000.0;
        let grade = if self.expected[idx].note != note {
            TimingGrade::Red
        } else {
            TimingGrade::from_error_ms(error_ms.abs())
        };
        if self.hit_n < MAX_PATTERN_HITS {
            self.hit_grades[self.hit_n] = grade;
            self.hit_n += 1;
        }
        self.last_error_ms = error_ms;
        self.last_grade = grade;
        self.sync_status();
        Some(HitFeedback {
            note,
            error_ms,
            grade,
        })
    }

    /// Current practice sample position (for scoring absolute frames).
    pub fn position(&self) -> u64 {
        self.pos
    }

    fn finish_response(&mut self) {
        let expected = self.expected_n.max(1) as f32;
        let mut points = 0.0f32;
        let mut matched = 0u32;
        for i in 0..self.expected_n {
            if self.expected[i].matched {
                matched += 1;
                // Find grade for this match — approximate via hit_grades order.
            }
        }
        for i in 0..self.hit_n {
            points += match self.hit_grades[i] {
                TimingGrade::Green => 1.0,
                TimingGrade::Yellow => 0.6,
                TimingGrade::Red => 0.2,
                TimingGrade::None => 0.0,
            };
        }
        let miss_penalty = (self.expected_n as u32).saturating_sub(matched) as f32;
        let extra_penalty = self.extras as f32 * 0.3;
        let score = ((points - extra_penalty) / expected * 100.0)
            .clamp(0.0, 100.0)
            - miss_penalty / expected * 20.0;
        let score = score.clamp(0.0, 100.0);
        self.last_score = score;
        self.loops_completed = self.loops_completed.saturating_add(1);

        if score >= CLEAN_SCORE {
            self.clean_streak = self.clean_streak.saturating_add(1);
            self.miss_streak = 0;
            if self.clean_streak >= LADDER_CLEAN_NEEDED {
                self.bpm = (self.bpm + LADDER_UP_BPM).min(200.0);
                self.clean_streak = 0;
            }
        } else if score < MISS_SCORE {
            self.miss_streak = self.miss_streak.saturating_add(1);
            self.clean_streak = 0;
            if self.miss_streak >= LADDER_MISS_STREAK {
                self.bpm = (self.bpm - LADDER_DOWN_BPM).max(40.0);
                self.miss_streak = 0;
            }
        } else {
            self.clean_streak = 0;
            self.miss_streak = 0;
        }
    }

    fn sync_status(&mut self) {
        let phase_local = self.pos.saturating_sub(self.phase_start);
        let beat = if self.samples_per_beat() > 1.0 {
            ((phase_local as f64 / self.samples_per_beat()) as u32 % BEATS_PER_BAR) as u8
        } else {
            0
        };
        self.status = PracticeStatus {
            active: self.active(),
            phase: self.phase as u8,
            bpm: self.bpm,
            subdivision: self.subdivision as u8,
            click_volume: self.click_volume,
            count_in_bars: self.count_in_bars,
            preset: self.preset,
            last_error_ms: self.last_error_ms,
            last_grade: self.last_grade as u8,
            last_score: self.last_score,
            clean_streak: self.clean_streak,
            miss_streak: self.miss_streak,
            loops_completed: self.loops_completed,
            beat,
            your_turn: self.phase == PracticePhase::Response,
        };
    }
}

/// Grade a timing error without a full engine (unit tests / UI helpers).
pub fn grade_error_ms(error_ms: f32) -> TimingGrade {
    TimingGrade::from_error_ms(error_ms.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_starter_presets() {
        assert_eq!(PRACTICE_PRESETS.len(), 5);
        assert_eq!(PRACTICE_PRESETS[0].name, "Alt8");
        assert_eq!(PRACTICE_PRESETS[1].name, "Alt16");
        assert_eq!(PRACTICE_PRESETS[2].name, "KSH");
        assert_eq!(PRACTICE_PRESETS[3].name, "KSH16");
        assert_eq!(PRACTICE_PRESETS[4].name, "Para");
        assert!(!ALT8.is_empty());
        assert_eq!(ALT16.len(), 16);
    }

    #[test]
    fn timing_windows() {
        assert_eq!(grade_error_ms(0.0), TimingGrade::Green);
        assert_eq!(grade_error_ms(30.0), TimingGrade::Green);
        assert_eq!(grade_error_ms(31.0), TimingGrade::Yellow);
        assert_eq!(grade_error_ms(60.0), TimingGrade::Yellow);
        assert_eq!(grade_error_ms(61.0), TimingGrade::Red);
        assert_eq!(grade_error_ms(-25.0), TimingGrade::Green);
    }

    #[test]
    fn defaults_match_mvp() {
        let p = PracticeEngine::new(48_000.0);
        assert!((p.bpm() - 70.0).abs() < 0.01);
        assert_eq!(p.subdivision, PracticeSubdivision::Quarter);
        assert_eq!(p.count_in_bars, 1);
        assert!((p.click_volume - DEFAULT_CLICK_VOLUME).abs() < 0.01);
    }

    #[test]
    fn start_begins_with_count_in_then_call() {
        let mut p = PracticeEngine::new(48_000.0);
        p.set_bpm(120.0); // 0.5s/beat, 2s/bar at 48k → 96_000 samples/bar
        p.start();
        assert_eq!(p.phase(), PracticePhase::CountIn);
        // One bar of count-in at 120 BPM / 48k = 96_000 samples.
        let _ = p.collect(96_000);
        p.advance(96_000);
        assert_eq!(p.phase(), PracticePhase::Call);
        let _ = p.collect(96_000);
        p.advance(96_000);
        assert_eq!(p.phase(), PracticePhase::Response);
    }

    #[test]
    fn collect_emits_accent_on_beat_one() {
        let mut p = PracticeEngine::new(48_000.0);
        p.set_bpm(120.0);
        p.set_count_in_bars(0);
        p.start();
        assert_eq!(p.phase(), PracticePhase::Call);
        let events = p.collect(512);
        let clicks: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                PracticeEvent::Click { frame, accent } => Some((*frame, *accent)),
                _ => None,
            })
            .collect();
        assert!(!clicks.is_empty());
        assert!(clicks.iter().any(|(_, a)| *a), "beat 1 should accent");
    }

    #[test]
    fn call_phase_emits_pattern_notes() {
        let mut p = PracticeEngine::new(48_000.0);
        p.set_bpm(120.0);
        p.set_count_in_bars(0);
        p.set_preset(0); // Alt8
        p.start();
        // Full bar of call.
        let mut notes = 0;
        let mut remaining = 96_000u32;
        while remaining > 0 {
            let chunk = remaining.min(2048);
            for e in p.collect(chunk) {
                if matches!(e, PracticeEvent::CallNote { .. }) {
                    notes += 1;
                }
            }
            p.advance(chunk);
            remaining -= chunk;
        }
        assert_eq!(notes, ALT8.len());
    }

    #[test]
    fn response_scores_tight_hit_green() {
        let mut p = PracticeEngine::new(48_000.0);
        p.set_bpm(120.0);
        p.set_count_in_bars(0);
        p.set_preset(0);
        p.start();
        // Skip call bar.
        let _ = p.collect(96_000);
        p.advance(96_000);
        assert_eq!(p.phase(), PracticePhase::Response);
        let expected_frame = p.expected[0].frame;
        let note = p.expected[0].note;
        let fb = p.on_user_hit(note, expected_frame).expect("feedback");
        assert_eq!(fb.grade, TimingGrade::Green);
        assert!(fb.error_ms.abs() < 1.0);
    }

    #[test]
    fn tempo_ladder_climbs_after_clean_loops() {
        let mut p = PracticeEngine::new(48_000.0);
        p.set_bpm(70.0);
        p.set_count_in_bars(0);
        p.set_preset(0);
        p.start();
        let start_bpm = p.bpm();
        // Simulate two perfect response finishes.
        for _ in 0..LADDER_CLEAN_NEEDED {
            // Jump to response, mark all expected matched with green, finish.
            let _ = p.collect(96_000); // call -> response at 120? wait bpm is 70
            // Recalculate bar length at 70 BPM.
            break;
        }
        // Direct unit path:
        p.phase = PracticePhase::Response;
        p.build_expected();
        for i in 0..p.expected_n {
            p.expected[i].matched = true;
            if p.hit_n < MAX_PATTERN_HITS {
                p.hit_grades[p.hit_n] = TimingGrade::Green;
                p.hit_n += 1;
            }
        }
        p.finish_response();
        p.phase = PracticePhase::Response;
        p.build_expected();
        p.hit_n = 0;
        for i in 0..p.expected_n {
            p.expected[i].matched = true;
            if p.hit_n < MAX_PATTERN_HITS {
                p.hit_grades[p.hit_n] = TimingGrade::Green;
                p.hit_n += 1;
            }
        }
        p.finish_response();
        assert!(
            (p.bpm() - (start_bpm + LADDER_UP_BPM)).abs() < 0.01,
            "bpm {} vs {}",
            p.bpm(),
            start_bpm + LADDER_UP_BPM
        );
    }

    #[test]
    fn tempo_ladder_drops_after_miss() {
        let mut p = PracticeEngine::new(48_000.0);
        p.set_bpm(70.0);
        p.phase = PracticePhase::Response;
        p.build_expected();
        // Leave everything unmatched → low score.
        p.finish_response();
        assert!(
            (p.bpm() - (70.0 - LADDER_DOWN_BPM)).abs() < 0.01,
            "bpm={}",
            p.bpm()
        );
    }

    #[test]
    fn subdivision_cycles() {
        assert_eq!(
            PracticeSubdivision::Quarter.next(),
            PracticeSubdivision::Eighth
        );
        assert_eq!(
            PracticeSubdivision::Eighth.next(),
            PracticeSubdivision::Sixteenth
        );
        assert_eq!(
            PracticeSubdivision::Sixteenth.next(),
            PracticeSubdivision::Quarter
        );
    }
}
