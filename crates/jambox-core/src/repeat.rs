//! Sample-clocked note-repeat lanes owned by touch contacts.

use crate::transport::{Transport, PPQ};

pub const MAX_REPEAT_LANES: usize = 8;
pub const MAX_REPEAT_EVENTS_PER_BLOCK: usize = 64;
/// Hardware pad repeat owners (`base | note`). Screen fingers use small ids.
pub const HW_REPEAT_OWNER_BASE: u32 = 0x1000;
/// Phase offset notches per division (0 = on-grid, 4 = opposite phase / alternate).
pub const REPEAT_OFFSET_STEPS: u8 = 8;

/// Repeat-lane owner for a hardware drum pad note.
pub const fn hw_repeat_owner(note: u8) -> u32 {
    HW_REPEAT_OWNER_BASE | (note & 0x7f) as u32
}

/// Inverse of [`hw_repeat_owner`]. `None` for screen-finger owners.
pub const fn note_from_hw_repeat_owner(owner: u32) -> Option<u8> {
    if owner & !0x7f == HW_REPEAT_OWNER_BASE {
        Some((owner & 0x7f) as u8)
    } else {
        None
    }
}

/// Samples of phase shift for `offset` in `0..REPEAT_OFFSET_STEPS`.
pub fn phase_shift_samples(offset: u8, grid: f64) -> f64 {
    let o = (offset % REPEAT_OFFSET_STEPS) as f64;
    (o / REPEAT_OFFSET_STEPS as f64) * grid
}

/// First frame `>= at` on the absolute grid shifted by `offset` notches.
pub fn first_phased_frame(at: u64, grid: f64, offset: u8) -> u64 {
    if grid <= 0.0 {
        return at;
    }
    let phase = phase_shift_samples(offset, grid);
    let k = ((at as f64 - phase) / grid).ceil().max(0.0);
    let mut frame = (k * grid + phase).round().max(0.0) as u64;
    if frame < at {
        frame = ((k + 1.0) * grid + phase).round().max(0.0) as u64;
    }
    frame
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatDivision {
    Quarter,
    Eighth,
    EighthTriplet,
    Sixteenth,
    /// Three hits in the space of two quarter notes (1/4 triplet).
    QuarterTriplet,
    /// Half note (two beats).
    Half,
    /// Whole note (one 4/4 bar).
    Whole,
}

impl RepeatDivision {
    pub const fn ticks(self) -> u64 {
        match self {
            Self::Quarter => PPQ as u64,
            Self::Eighth => PPQ as u64 / 2,
            Self::EighthTriplet => PPQ as u64 / 3,
            Self::Sixteenth => PPQ as u64 / 4,
            Self::QuarterTriplet => PPQ as u64 * 2 / 3,
            Self::Half => PPQ as u64 * 2,
            Self::Whole => PPQ as u64 * 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepeatEvent {
    pub frame: u32,
    pub owner: u32,
    pub channel: u8,
    pub note: u8,
    pub velocity: u8,
}

#[derive(Debug, Clone, Copy)]
struct RepeatLane {
    active: bool,
    owner: u32,
    channel: u8,
    note: u8,
    velocity: u8,
    division: RepeatDivision,
    /// Stored so a later UI can show live phase; scheduling already baked it in.
    #[allow(dead_code)]
    offset: u8,
    next_frame: u64,
}

impl RepeatLane {
    const fn silent() -> Self {
        Self {
            active: false,
            owner: 0,
            channel: 9,
            note: 36,
            velocity: 110,
            division: RepeatDivision::Quarter,
            offset: 0,
            next_frame: 0,
        }
    }
}

pub struct RepeatRack {
    lanes: [RepeatLane; MAX_REPEAT_LANES],
}

impl Default for RepeatRack {
    fn default() -> Self {
        Self::new()
    }
}

impl RepeatRack {
    pub const fn new() -> Self {
        Self {
            lanes: [RepeatLane::silent(); MAX_REPEAT_LANES],
        }
    }

    pub fn active_count(&self) -> usize {
        self.lanes.iter().filter(|lane| lane.active).count()
    }

    pub fn contains(&self, owner: u32) -> bool {
        self.lanes
            .iter()
            .any(|lane| lane.active && lane.owner == owner)
    }

    /// Arm a lane after an immediate first hit. Subsequent hits land on the
    /// absolute musical grid (plus phase offset) strictly after `at_frame`.
    pub fn start(
        &mut self,
        owner: u32,
        channel: u8,
        note: u8,
        velocity: u8,
        division: RepeatDivision,
        offset: u8,
        at_frame: u64,
        transport: &Transport,
    ) {
        self.stop(owner);
        let slot = self.lanes.iter().position(|lane| !lane.active).unwrap_or(0);
        let grid = transport.ticks_to_samples(division.ticks()).max(1.0);
        let next_frame = first_phased_frame(at_frame.saturating_add(1), grid, offset);
        self.lanes[slot] = RepeatLane {
            active: true,
            owner,
            channel: channel & 0x0f,
            note: note & 0x7f,
            velocity: velocity.clamp(1, 127),
            division,
            offset: offset % REPEAT_OFFSET_STEPS,
            next_frame: next_frame.max(at_frame.saturating_add(1)),
        };
    }

    /// Grid-locked variant of [`start`]: if `at_frame` is within
    /// `QUANTIZE_LATE_WINDOW` of the previous (phase-shifted) grid line the
    /// caller should hit now (returns `true`) and the lane continues from the
    /// next line; otherwise nothing plays until the next phased line.
    pub fn start_quantized(
        &mut self,
        owner: u32,
        channel: u8,
        note: u8,
        velocity: u8,
        division: RepeatDivision,
        offset: u8,
        at_frame: u64,
        transport: &Transport,
    ) -> bool {
        const QUANTIZE_LATE_WINDOW: f64 = 0.15;
        let grid = transport.ticks_to_samples(division.ticks()).max(1.0);
        let phase = phase_shift_samples(offset, grid);
        let pos = (at_frame as f64 - phase) / grid;
        let fire_now = offset % REPEAT_OFFSET_STEPS == 0 && pos - pos.floor() <= QUANTIZE_LATE_WINDOW;
        if fire_now {
            self.start(
                owner, channel, note, velocity, division, offset, at_frame, transport,
            );
            return true;
        }
        self.stop(owner);
        let slot = self.lanes.iter().position(|lane| !lane.active).unwrap_or(0);
        let next_frame = first_phased_frame(at_frame, grid, offset);
        self.lanes[slot] = RepeatLane {
            active: true,
            owner,
            channel: channel & 0x0f,
            note: note & 0x7f,
            velocity: velocity.clamp(1, 127),
            division,
            offset: offset % REPEAT_OFFSET_STEPS,
            next_frame: next_frame.max(at_frame),
        };
        false
    }

    pub fn stop(&mut self, owner: u32) {
        for lane in &mut self.lanes {
            if lane.active && lane.owner == owner {
                *lane = RepeatLane::silent();
            }
        }
    }

    pub fn stop_all(&mut self) {
        self.lanes = [RepeatLane::silent(); MAX_REPEAT_LANES];
    }

    pub fn collect(
        &mut self,
        transport: &Transport,
        block_start: u64,
        frames: u32,
        out: &mut [RepeatEvent],
    ) -> usize {
        let block_end = block_start.saturating_add(frames as u64);
        let mut len = 0;
        for lane in &mut self.lanes {
            if !lane.active {
                continue;
            }
            let step = transport
                .ticks_to_samples(lane.division.ticks())
                .round()
                .max(1.0) as u64;
            while lane.next_frame < block_end && len < out.len() {
                if lane.next_frame >= block_start {
                    out[len] = RepeatEvent {
                        frame: (lane.next_frame - block_start) as u32,
                        owner: lane.owner,
                        channel: lane.channel,
                        note: lane.note,
                        velocity: lane.velocity,
                    };
                    len += 1;
                }
                lane.next_frame = lane.next_frame.saturating_add(step);
            }
        }
        len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transport() -> Transport {
        let mut transport = Transport::new(48_000.0);
        transport.set_bpm(120.0);
        transport
    }

    #[test]
    fn hardware_repeat_owners_round_trip_pad_notes() {
        assert_eq!(hw_repeat_owner(36), HW_REPEAT_OWNER_BASE | 36);
        assert_eq!(note_from_hw_repeat_owner(hw_repeat_owner(51)), Some(51));
        assert_eq!(note_from_hw_repeat_owner(3), None);
    }

    #[test]
    fn quarter_repeat_is_anchored_to_the_next_beat() {
        let transport = transport();
        let mut rack = RepeatRack::new();
        rack.start(7, 9, 36, 110, RepeatDivision::Quarter, 0, 1_000, &transport);
        let mut events = [RepeatEvent {
            frame: 0,
            owner: 0,
            channel: 0,
            note: 0,
            velocity: 0,
        }; MAX_REPEAT_EVENTS_PER_BLOCK];
        assert_eq!(rack.collect(&transport, 0, 24_000, &mut events), 0);
        assert_eq!(rack.collect(&transport, 24_000, 256, &mut events), 1);
        assert_eq!(events[0].owner, 7);
        assert_eq!(events[0].frame, 0);
    }

    #[test]
    fn quarter_triplet_lands_after_two_thirds_of_a_beat() {
        let transport = transport();
        let mut rack = RepeatRack::new();
        rack.start(2, 9, 36, 110, RepeatDivision::QuarterTriplet, 0, 0, &transport);
        let mut events = [RepeatEvent {
            frame: 0,
            owner: 0,
            channel: 0,
            note: 0,
            velocity: 0,
        }; MAX_REPEAT_EVENTS_PER_BLOCK];
        let step = transport
            .ticks_to_samples(RepeatDivision::QuarterTriplet.ticks())
            .round() as u64;
        assert_eq!(rack.collect(&transport, 0, step as u32, &mut events), 0);
        assert_eq!(rack.collect(&transport, step, 256, &mut events), 1);
        assert_eq!(events[0].owner, 2);
    }

    #[test]
    fn stop_cancels_future_hits() {
        let transport = transport();
        let mut rack = RepeatRack::new();
        rack.start(3, 9, 36, 100, RepeatDivision::Eighth, 0, 0, &transport);
        rack.stop(3);
        let mut events = [RepeatEvent {
            frame: 0,
            owner: 0,
            channel: 0,
            note: 0,
            velocity: 0,
        }; MAX_REPEAT_EVENTS_PER_BLOCK];
        assert_eq!(rack.collect(&transport, 12_000, 512, &mut events), 0);
    }

    #[test]
    fn offset_four_is_opposite_phase_for_alternate_kick_snare() {
        let transport = transport();
        let grid = transport
            .ticks_to_samples(RepeatDivision::Eighth.ticks())
            .round() as u64;
        let mut kick = RepeatRack::new();
        let mut snare = RepeatRack::new();
        // Both start at 0; kick on-grid, snare opposite phase (offset 4 / 8).
        assert!(kick.start_quantized(
            1,
            9,
            36,
            110,
            RepeatDivision::Eighth,
            0,
            0,
            &transport,
        ));
        assert!(!snare.start_quantized(
            2,
            9,
            45,
            110,
            RepeatDivision::Eighth,
            4,
            0,
            &transport,
        ));
        let mut ke = [RepeatEvent {
            frame: 0,
            owner: 0,
            channel: 0,
            note: 0,
            velocity: 0,
        }; MAX_REPEAT_EVENTS_PER_BLOCK];
        let mut se = ke;
        // Snare's first hit is half an eighth later.
        assert_eq!(snare.collect(&transport, 0, (grid / 2) as u32, &mut se), 0);
        assert_eq!(
            snare.collect(&transport, grid / 2, 64, &mut se),
            1,
            "snare should fire at opposite phase"
        );
        assert_eq!(se[0].owner, 2);
        // Kick's next after the immediate fire lands on the next eighth.
        assert_eq!(kick.collect(&transport, 0, grid as u32, &mut ke), 0);
        assert_eq!(kick.collect(&transport, grid, 64, &mut ke), 1);
        assert_eq!(ke[0].owner, 1);
    }
}
