//! Polyphonic wavetable voices.
//!
//! Voices are grouped by the wavetable they play, because that group is also the
//! FX insert slot: melody FX on `saw` must not wet a dry kit (see `PLAN.md`).
//!
//! Defaults (wavetable [`VoicePool`] only — not the BR engine in `br.rs`):
//! - **Random start phase**: always on at note-on (breaks chord phase-lock).
//! - **Unison**: off by default ([`VOICE_UNISON_DEFAULT`] = 0). Raise
//!   `VoiceContext::unison` for up to three detuned copies in a ±5–12¢ band,
//!   panned across stereo when WIDTH > 0. Kept off so stock patches do not
//!   suddenly bloom or beat.
//! - **Analog drift**: subtle (~1.5¢ peak) always on.

use crate::clip::MAX_CLIPS;
use crate::mix::MixSource;
use crate::wavetable::{TABLE_MASK, TABLE_SIZE};

/// Fixed polyphony. Sized for Pi 2; the array is allocated once.
pub const MAX_VOICES: usize = 16;

/// Max detuned copies per note (CPU bound for Pi). Symmetric about the key.
pub const VOICE_UNISON_MAX: usize = 3;

/// Outer half-width at full unison+detune (cents). Ticket band ±5–12¢.
pub const VOICE_UNISON_SPREAD_MAX_CENTS: f32 = 12.0;

/// Default unison amount: **off**. Raise toward 1 for a 2–3 copy choir.
pub const VOICE_UNISON_DEFAULT: f32 = 0.0;

/// Suggested mild unison (not the engine default) — ~2 copies, small CPU hit.
pub const VOICE_UNISON_MILD: f32 = 0.32;

/// Default detune when unison is enabled — with mild unison ≈ ±5–7¢ outer.
pub const VOICE_UNISON_DETUNE_DEFAULT: f32 = 0.55;

/// Slow per-voice pitch wobble on top of unison (cents peak).
const VOICE_ANALOG_DRIFT_CENTS: f32 = 1.5;

#[derive(Debug, Clone, Copy)]
struct Voice {
    active: bool,
    channel: u8,
    note: u8,
    /// Wavetable index — also the FX insert slot.
    group: usize,
    /// Live keys vs a clip slot (MIX trims).
    mix: MixSource,
    /// Clip / SEQ / song playback — isolated from the live tone knob.
    recorded: bool,
    /// Baked brightness for recorded voices (`1` = open / bypass).
    tone: f32,
    tone_lp: f32,
    tone_bp: f32,
    aa_lp: f32,
    /// Per-unison-copy wavetable phase (table units).
    phase: [f64; VOICE_UNISON_MAX],
    amp: f32,
    target_amp: f32,
    /// 0..1 note-on velocity — scales filter brightness (timbre, not just loudness).
    vel_tone: f32,
    releasing: bool,
    /// True once attack has reached the peak (ADSR decay/sustain may run).
    env_peaked: bool,
    age: u64,
    /// Extra semitones on this voice only (Kaoss Y bend on a recorded take,
    /// or the wheel value latched when a live note is released).
    bend_semis: f32,
    bend_target_semis: f32,
    /// Seconds since note-off. Drives the release pitch glide.
    release_age: f32,
    /// Baked release glide for a pad / SEQ take. `None` follows the live slider.
    release_drift_semis: Option<f32>,
    /// Held by CC64 after note-off until the pedal lifts.
    pedal: bool,
    /// Slow analog-style pitch wobble (radians).
    drift_phase: f32,
    drift_rate: f32,
}

impl Voice {
    const fn silent() -> Self {
        Self {
            active: false,
            channel: 0,
            note: 0,
            group: 0,
            mix: MixSource::Live,
            recorded: false,
            tone: 1.0,
            tone_lp: 0.0,
            tone_bp: 0.0,
            aa_lp: 0.0,
            phase: [0.0; VOICE_UNISON_MAX],
            amp: 0.0,
            target_amp: 0.0,
            vel_tone: 1.0,
            releasing: false,
            env_peaked: false,
            age: 0,
            bend_semis: 0.0,
            bend_target_semis: 0.0,
            release_age: 0.0,
            release_drift_semis: None,
            pedal: false,
            drift_phase: 0.0,
            drift_rate: 0.35,
        }
    }
}

/// Per-block modulation shared by every voice.
///
/// ADSR here is **global** for the wavetable pool (all live + clip keys share
/// one envelope). Future extension point: route by [`crate::mix::MixSource`]
/// or a bass-vs-melody target so bass lines can keep a short envelope while
/// pads swell — keep the stage math in [`advance_adsr`] and swap which
/// `VoiceContext` (or per-voice override) each note samples.
#[derive(Debug, Clone, Copy)]
pub struct VoiceContext {
    pub sample_rate: f32,
    /// Multiplier on frequency (pitch bend × vibrato).
    pub pitch_mul: f32,
    /// Pitch-wheel part of `pitch_mul` (1 = unison). A releasing live note
    /// keeps its own latched bend and drops this so the wheel can spring home.
    pub wheel_mul: f32,
    /// Signed semitones reached at the end of the release (0 = no glide).
    pub release_drift_semis: f32,
    /// Seconds in this render span — used to slew per-voice Kaoss bend.
    pub bend_slew_dt: f32,
    pub attack_sec: f32,
    /// Time from peak down to the sustain level while the key is held.
    pub decay_sec: f32,
    /// 0..1 level held after decay (1 = classic attack/release, no dip).
    pub sustain_level: f32,
    pub release_sec: f32,
    /// Live-keys MIX trim. Clip voices use `clip_gains`.
    pub live_gain: f32,
    pub clip_gains: [f32; MAX_CLIPS],
    /// Live tone knob (0 dark … 1 open). Recorded voices ignore this.
    pub live_tone: f32,
    pub tone_lfo_amount: f32,
    pub tone_lfo_rate_hz: f32,
    /// Phase at the start of this span; every live voice walks the same LFO.
    pub tone_lfo_phase: f64,
    /// 0 = dual-mono. 1 = wavetable A/B split plus keyboard pan.
    pub stereo_width: f32,
    /// Live morph 0..1. Widens A/B stereo at 0.5; ignored when A and B are the same table.
    pub morph: f32,
    /// 0 = single oscillator; 1 = full [`VOICE_UNISON_MAX`] choir. Default mild.
    pub unison: f32,
    /// 0..1 width inside the ±5–12¢ band (with unison > 0).
    pub unison_detune: f32,
}

/// Fixed-size voice allocator and renderer.
pub struct VoicePool {
    voices: [Voice; MAX_VOICES],
    serial: u64,
    /// Per-voice amplitude at velocity 127.
    voice_amp: f32,
    sustain: bool,
}

impl Default for VoicePool {
    fn default() -> Self {
        Self::new()
    }
}

impl VoicePool {
    pub fn new() -> Self {
        Self {
            voices: [Voice::silent(); MAX_VOICES],
            serial: 0,
            voice_amp: 0.48,
            sustain: false,
        }
    }

    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Voices that are still gated (not in release).
    pub fn held_count(&self) -> usize {
        self.voices
            .iter()
            .filter(|v| v.active && !v.releasing)
            .count()
    }

    /// Start (or retrigger) a live note on `group`'s wavetable.
    pub fn note_on(&mut self, channel: u8, note: u8, velocity: u8, group: usize) {
        self.start_note(
            channel,
            note,
            velocity,
            group,
            MixSource::Live,
            false,
            1.0,
            None,
        );
    }

    pub fn note_on_mix(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        group: usize,
        mix: MixSource,
    ) {
        let recorded = matches!(mix, MixSource::Clip(_));
        self.start_note(channel, note, velocity, group, mix, recorded, 1.0, None);
    }

    /// Start a clip / SEQ / song note. `tone` is baked brightness (1 = open).
    /// `drift_semis` is the take's release glide; `None` follows the live slider.
    pub fn note_on_recorded(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        group: usize,
        tone: f32,
        mix: MixSource,
        drift_semis: Option<f32>,
    ) {
        self.start_note(
            channel,
            note,
            velocity,
            group,
            mix,
            true,
            tone,
            drift_semis,
        );
    }

    fn start_note(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        group: usize,
        mix: MixSource,
        recorded: bool,
        tone: f32,
        drift_semis: Option<f32>,
    ) {
        if velocity == 0 {
            self.release_note(channel, note, recorded);
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        let vel = (velocity as f32 / 127.0).clamp(0.0, 1.0);
        let target = vel * self.voice_amp;
        // Soft hits stay darker even with the tone knob open.
        let vel_tone = vel;

        let (phases, drift_phase, drift_rate) = voice_note_on_phases(note, self.serial);

        if let Some(slot) = self.find_playing(channel, note, recorded) {
            let v = &mut self.voices[slot];
            v.group = group;
            v.mix = mix;
            v.tone = tone.clamp(0.0, 1.0);
            v.tone_lp = 0.0;
            v.tone_bp = 0.0;
            v.phase = phases;
            v.amp = 0.0;
            v.target_amp = target;
            v.vel_tone = vel_tone;
            v.releasing = false;
            v.env_peaked = false;
            v.age = self.serial;
            v.bend_semis = 0.0;
            v.bend_target_semis = 0.0;
            v.release_age = 0.0;
            v.release_drift_semis = drift_semis;
            v.pedal = false;
            v.drift_phase = drift_phase;
            v.drift_rate = drift_rate;
            return;
        }

        let slot = self.free_slot().unwrap_or_else(|| self.steal_slot());
        self.voices[slot] = Voice {
            active: true,
            channel,
            note,
            group,
            mix,
            recorded,
            tone: tone.clamp(0.0, 1.0),
            tone_lp: 0.0,
            tone_bp: 0.0,
            aa_lp: 0.0,
            phase: phases,
            amp: 0.0,
            target_amp: target,
            vel_tone,
            releasing: false,
            env_peaked: false,
            age: self.serial,
            bend_semis: 0.0,
            bend_target_semis: 0.0,
            release_age: 0.0,
            release_drift_semis: drift_semis,
            pedal: false,
            drift_phase,
            drift_rate,
        };
    }

    /// Change pitch of a held voice without resetting phase or envelope.
    pub fn retune(&mut self, channel: u8, old_note: u8, new_note: u8, recorded: bool) -> bool {
        if let Some(slot) = self.find_playing(channel, old_note, recorded) {
            self.voices[slot].note = new_note;
            return true;
        }
        false
    }

    pub fn set_voice_tone(&mut self, channel: u8, note: u8, recorded: bool, tone: f32) {
        if let Some(slot) = self.find_playing(channel, note, recorded) {
            self.voices[slot].tone = tone.clamp(0.0, 1.0);
        }
    }

    pub fn set_voice_bend(&mut self, channel: u8, note: u8, recorded: bool, semis: f32) {
        if let Some(slot) = self.find_playing(channel, note, recorded) {
            let semis = semis.clamp(-24.0, 24.0);
            self.voices[slot].bend_target_semis = semis;
            if semis.abs() < 0.01 || self.voices[slot].bend_semis.abs() < 0.01 {
                self.voices[slot].bend_semis = semis;
            }
        }
    }

    /// Release a live note and keep `bend_semis` on it for the decay.
    ///
    /// The channel wheel can then return to center without dragging this tail
    /// back to unison. Recorded notes keep the bend they already stored.
    pub fn note_off_latched(&mut self, channel: u8, note: u8, bend_semis: f32) {
        if let Some(slot) = self.find_playing(channel, note, false) {
            let v = &mut self.voices[slot];
            let bend = bend_semis.clamp(-24.0, 24.0);
            v.bend_semis = bend;
            v.bend_target_semis = bend;
            if self.sustain {
                v.pedal = true;
                return;
            }
            v.releasing = true;
            v.target_amp = 0.0;
            v.release_age = 0.0;
        }
    }

    pub fn note_off(&mut self, channel: u8, note: u8) {
        self.release_note(channel, note, false);
    }

    pub fn note_off_recorded(&mut self, channel: u8, note: u8) {
        self.release_note(channel, note, true);
    }

    fn release_note(&mut self, channel: u8, note: u8, recorded: bool) {
        if let Some(slot) = self.find_playing(channel, note, recorded) {
            let v = &mut self.voices[slot];
            if self.sustain && !recorded {
                v.pedal = true;
                return;
            }
            v.pedal = false;
            v.releasing = true;
            v.target_amp = 0.0;
        }
    }

    pub fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if on {
            return;
        }
        for v in self.voices.iter_mut() {
            if v.active && v.pedal {
                v.pedal = false;
                v.releasing = true;
                v.target_amp = 0.0;
                v.release_age = 0.0;
            }
        }
    }

    /// Release everything (panic / all-notes-off).
    pub fn all_notes_off(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active {
                v.releasing = true;
                v.target_amp = 0.0;
            }
        }
    }

    /// Release live keys only — recorded pad / SEQ voices keep ringing.
    pub fn all_notes_off_live(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active && !v.recorded {
                v.releasing = true;
                v.target_amp = 0.0;
            }
        }
    }

    /// Hard stop — no release tail. Used when the stream restarts.
    pub fn silence(&mut self) {
        self.voices = [Voice::silent(); MAX_VOICES];
    }

    fn find_playing(&self, channel: u8, note: u8, recorded: bool) -> Option<usize> {
        self.voices.iter().position(|v| {
            v.active
                && !v.releasing
                && v.recorded == recorded
                && v.channel == channel
                && v.note == note
        })
    }

    fn free_slot(&self) -> Option<usize> {
        self.voices.iter().position(|v| !v.active)
    }

    /// Prefer a releasing voice, then the quietest, then the oldest.
    fn steal_slot(&self) -> usize {
        let mut best = 0usize;
        let mut best_key = (false, f32::MAX, u64::MAX);
        for (i, v) in self.voices.iter().enumerate() {
            let key = (!v.releasing, v.amp, v.age);
            if key < best_key {
                best_key = key;
                best = i;
            }
        }
        best
    }

    /// Collect the distinct wavetable groups with sound in them.
    ///
    /// Returns how many entries of `out` were filled — no allocation.
    pub fn active_groups(&self, out: &mut [usize; MAX_VOICES]) -> usize {
        let mut n = 0;
        for v in self.voices.iter().filter(|v| v.active) {
            if !out[..n].contains(&v.group) {
                out[n] = v.group;
                n += 1;
            }
        }
        n
    }

    /// Distinct clip slots that currently have recorded voices.
    pub fn active_clip_slots(&self, out: &mut [usize; MAX_VOICES]) -> usize {
        let mut n = 0;
        for v in self.voices.iter().filter(|v| v.active) {
            if let MixSource::Clip(slot) = v.mix {
                let slot = slot as usize;
                if !out[..n].contains(&slot) {
                    out[n] = slot;
                    n += 1;
                }
            }
        }
        n
    }

    /// Sum every voice belonging to `group` into `out` (additive).
    ///
    /// Returns true if any voice in the group is still audible.
    pub fn render_group(
        &mut self,
        group: usize,
        table: &[f32; TABLE_SIZE],
        out: &mut [f32],
        ctx: VoiceContext,
    ) -> bool {
        let mut unused = [0.0f32; 0];
        self.render_group_split(group, table, out, &mut unused, ctx)
    }

    /// Live voices in `group` → stereo `out_l` / `out_r`.
    pub fn render_live_stereo(
        &mut self,
        group: usize,
        mid: &[f32; TABLE_SIZE],
        table_a: &[f32; TABLE_SIZE],
        table_b: &[f32; TABLE_SIZE],
        out_l: &mut [f32],
        out_r: &mut [f32],
        ctx: VoiceContext,
    ) -> bool {
        self.render_stereo(
            |v| v.active && v.group == group && !v.recorded,
            mid,
            table_a,
            table_b,
            out_l,
            out_r,
            ctx,
        )
    }

    /// Recorded clip voices → stereo `out_l` / `out_r`.
    pub fn render_clip_stereo(
        &mut self,
        slot: usize,
        mid: &[f32; TABLE_SIZE],
        table_a: &[f32; TABLE_SIZE],
        table_b: &[f32; TABLE_SIZE],
        out_l: &mut [f32],
        out_r: &mut [f32],
        ctx: VoiceContext,
    ) -> bool {
        let want = MixSource::clip(slot);
        self.render_stereo(
            |v| v.active && v.recorded && v.mix == want,
            mid,
            table_a,
            table_b,
            out_l,
            out_r,
            ctx,
        )
    }

    fn render_stereo(
        &mut self,
        matches: impl Fn(&Voice) -> bool,
        mid: &[f32; TABLE_SIZE],
        table_a: &[f32; TABLE_SIZE],
        table_b: &[f32; TABLE_SIZE],
        dest_l: &mut [f32],
        dest_r: &mut [f32],
        ctx: VoiceContext,
    ) -> bool {
        let mut audible = false;
        let attack_coef = exp_env_coef(ctx.attack_sec, ctx.sample_rate);
        let decay_coef = exp_env_coef(ctx.decay_sec, ctx.sample_rate);
        let release_coef = exp_env_coef(ctx.release_sec, ctx.sample_rate);
        let n = dest_l.len().min(dest_r.len());
        if n == 0 {
            return false;
        }
        let split = ctx.stereo_width > 1e-4 && !std::ptr::eq(table_a, table_b);
        let (uni_mixes, uni_muls, uni_pan_l, uni_pan_r) =
            unison_block(ctx.unison, ctx.unison_detune, ctx.stereo_width);
        let drift_inc = std::f32::consts::TAU
            / ctx.sample_rate.max(8000.0);

        for v in self.voices.iter_mut() {
            if !matches(v) {
                continue;
            }
            audible = true;
            v.bend_semis =
                crate::kaoss::slew_bend(v.bend_semis, v.bend_target_semis, ctx.bend_slew_dt);
            let (mut phase_inc, inc_step, release_age) = phase_inc_span(
                v.note,
                v.bend_semis,
                v.releasing,
                v.recorded,
                v.release_age,
                v.release_drift_semis,
                &ctx,
                n,
            );
            v.release_age = release_age;
            let use_lfo = !v.recorded && ctx.tone_lfo_amount > 0.01;
            // Recorded takes keep their baked tone; only live hits get velocity→timbre.
            let static_tone = if v.recorded {
                v.tone
            } else {
                velocity_tone(ctx.live_tone, v.vel_tone)
            };
            let filter_tone = !use_lfo && static_tone < 0.985;
            let mut tone_lp = v.tone_lp;
            let mut tone_bp = v.tone_bp;
            let mut aa_lp = v.aa_lp;
            let mut lfo_phase = ctx.tone_lfo_phase;
            let lfo_inc = std::f64::consts::TAU * ctx.tone_lfo_rate_hz.max(0.01) as f64
                / ctx.sample_rate.max(8000.0) as f64;
            let g = v.mix.gain(ctx.live_gain, &ctx.clip_gains)
                * crate::mix::note_presence(v.note);
            let (gl, gr) = crate::mix::width_gains(v.note, ctx.stereo_width);

            for i in 0..n {
                v.amp = advance_adsr(
                    v.amp,
                    v.target_amp,
                    v.releasing,
                    &mut v.env_peaked,
                    attack_coef,
                    decay_coef,
                    release_coef,
                    ctx.sustain_level,
                );

                v.drift_phase += drift_inc * v.drift_rate;
                let drift_mul =
                    cents_to_ratio(v.drift_phase.sin() * VOICE_ANALOG_DRIFT_CENTS);
                let mut s_l = 0.0f32;
                let mut s_r = 0.0f32;
                let mut any = false;
                for u in 0..VOICE_UNISON_MAX {
                    if uni_mixes[u] < 1e-5 {
                        continue;
                    }
                    any = true;
                    let s = table_lookup(mid, v.phase[u]);
                    s_l += s * uni_mixes[u] * uni_pan_l[u];
                    s_r += s * uni_mixes[u] * uni_pan_r[u];
                    v.phase[u] += phase_inc * uni_muls[u] * drift_mul;
                    wrap_table_phase(&mut v.phase[u]);
                }
                if !any {
                    let s = table_lookup(mid, v.phase[0]);
                    s_l = s;
                    s_r = s;
                    v.phase[0] += phase_inc * drift_mul;
                    wrap_table_phase(&mut v.phase[0]);
                }
                let mut mid_s = 0.5 * (s_l + s_r);
                let side_u = 0.5 * (s_l - s_r);
                mid_s = crate::osc::wavetable_alias_smooth(
                    mid_s,
                    phase_inc * drift_mul,
                    ctx.sample_rate,
                    &mut aa_lp,
                );
                if use_lfo {
                    lfo_phase += lfo_inc;
                    if lfo_phase > std::f64::consts::TAU {
                        lfo_phase %= std::f64::consts::TAU;
                    }
                    let lfo = 0.5 + 0.5 * lfo_phase.sin() as f32;
                    let tone = velocity_tone(
                        ctx.live_tone * (1.0 - ctx.tone_lfo_amount) + lfo * ctx.tone_lfo_amount,
                        v.vel_tone,
                    );
                    mid_s = tone_svf_sample(mid_s, tone, &mut tone_lp, &mut tone_bp, ctx.sample_rate);
                } else if filter_tone {
                    mid_s = tone_svf_sample(
                        mid_s,
                        static_tone,
                        &mut tone_lp,
                        &mut tone_bp,
                        ctx.sample_rate,
                    );
                }
                let side = if split {
                    let sa = table_lookup(table_a, v.phase[0]);
                    let sb = table_lookup(table_b, v.phase[0]);
                    crate::mix::morph_side(sa, sb, ctx.morph, ctx.stereo_width)
                } else {
                    0.0
                };
                let amp = v.amp * g;
                dest_l[i] += (mid_s + side_u + side) * amp * gl;
                dest_r[i] += (mid_s - side_u - side) * amp * gr;

                phase_inc += inc_step;
            }
            v.tone_lp = tone_lp;
            v.tone_bp = tone_bp;
            v.aa_lp = aa_lp;

            if v.releasing && v.amp < 0.0005 {
                *v = Voice::silent();
            }
        }
        audible
    }

    /// Live voices → `live`; clip / SEQ / song voices → `recorded`.
    ///
    /// Recorded voices apply their baked tone here so the live keys-bus filter
    /// never sees them. `recorded` may be empty (tests / live-only render).
    pub fn render_group_split(
        &mut self,
        group: usize,
        table: &[f32; TABLE_SIZE],
        live: &mut [f32],
        recorded: &mut [f32],
        ctx: VoiceContext,
    ) -> bool {
        let mut audible = false;
        let attack_coef = exp_env_coef(ctx.attack_sec, ctx.sample_rate);
        let decay_coef = exp_env_coef(ctx.decay_sec, ctx.sample_rate);
        let release_coef = exp_env_coef(ctx.release_sec, ctx.sample_rate);
        let n = live.len();
        let (uni_mixes, uni_muls, _, _) =
            unison_block(ctx.unison, ctx.unison_detune, ctx.stereo_width);
        let drift_inc = std::f32::consts::TAU / ctx.sample_rate.max(8000.0);

        for v in self.voices.iter_mut() {
            if !v.active || v.group != group {
                continue;
            }
            let dest = if v.recorded {
                if recorded.len() >= n {
                    &mut recorded[..n]
                } else {
                    continue;
                }
            } else {
                &mut live[..n]
            };
            audible = true;
            v.bend_semis = crate::kaoss::slew_bend(v.bend_semis, v.bend_target_semis, ctx.bend_slew_dt);
            let (mut phase_inc, inc_step, release_age) = phase_inc_span(
                v.note,
                v.bend_semis,
                v.releasing,
                v.recorded,
                v.release_age,
                v.release_drift_semis,
                &ctx,
                n,
            );
            v.release_age = release_age;
            let use_lfo = !v.recorded && ctx.tone_lfo_amount > 0.01;
            let static_tone = if v.recorded {
                v.tone
            } else {
                velocity_tone(ctx.live_tone, v.vel_tone)
            };
            let filter_tone = !use_lfo && static_tone < 0.985;
            let mut tone_lp = v.tone_lp;
            let mut tone_bp = v.tone_bp;
            let mut aa_lp = v.aa_lp;
            let mut lfo_phase = ctx.tone_lfo_phase;
            let lfo_inc = std::f64::consts::TAU * ctx.tone_lfo_rate_hz.max(0.01) as f64
                / ctx.sample_rate.max(8000.0) as f64;
            let g = v.mix.gain(ctx.live_gain, &ctx.clip_gains)
                * crate::mix::note_presence(v.note);

            for sample in dest.iter_mut() {
                v.amp = advance_adsr(
                    v.amp,
                    v.target_amp,
                    v.releasing,
                    &mut v.env_peaked,
                    attack_coef,
                    decay_coef,
                    release_coef,
                    ctx.sustain_level,
                );

                v.drift_phase += drift_inc * v.drift_rate;
                let drift_mul =
                    cents_to_ratio(v.drift_phase.sin() * VOICE_ANALOG_DRIFT_CENTS);
                let mut s = unison_sample(
                    &mut v.phase,
                    table,
                    phase_inc,
                    &uni_mixes,
                    &uni_muls,
                    drift_mul,
                    &mut aa_lp,
                    ctx.sample_rate,
                );
                if use_lfo {
                    lfo_phase += lfo_inc;
                    if lfo_phase > std::f64::consts::TAU {
                        lfo_phase %= std::f64::consts::TAU;
                    }
                    let lfo = 0.5 + 0.5 * lfo_phase.sin() as f32;
                    let tone = velocity_tone(
                        ctx.live_tone * (1.0 - ctx.tone_lfo_amount) + lfo * ctx.tone_lfo_amount,
                        v.vel_tone,
                    );
                    s = tone_svf_sample(s, tone, &mut tone_lp, &mut tone_bp, ctx.sample_rate);
                } else if filter_tone {
                    s = tone_svf_sample(
                        s,
                        static_tone,
                        &mut tone_lp,
                        &mut tone_bp,
                        ctx.sample_rate,
                    );
                }
                *sample += s * v.amp * g;

                phase_inc += inc_step;
            }
            v.tone_lp = tone_lp;
            v.tone_bp = tone_bp;
            v.aa_lp = aa_lp;

            if v.releasing && v.amp < 0.0005 {
                *v = Voice::silent();
            }
        }
        audible
    }

    /// Render recorded voices that belong to one clip slot.
    pub fn render_clip_slot(
        &mut self,
        slot: usize,
        table: &[f32; TABLE_SIZE],
        out: &mut [f32],
        ctx: VoiceContext,
    ) -> bool {
        let want = MixSource::clip(slot);
        let mut unused = [0.0f32; 0];
        self.render_matching(
            |v| v.recorded && v.mix == want,
            table,
            out,
            &mut unused,
            ctx,
        )
    }

    fn render_matching(
        &mut self,
        matches: impl Fn(&Voice) -> bool,
        table: &[f32; TABLE_SIZE],
        live: &mut [f32],
        recorded: &mut [f32],
        ctx: VoiceContext,
    ) -> bool {
        let mut audible = false;
        let attack_coef = exp_env_coef(ctx.attack_sec, ctx.sample_rate);
        let decay_coef = exp_env_coef(ctx.decay_sec, ctx.sample_rate);
        let release_coef = exp_env_coef(ctx.release_sec, ctx.sample_rate);
        let n = live.len();
        let (uni_mixes, uni_muls, _, _) =
            unison_block(ctx.unison, ctx.unison_detune, ctx.stereo_width);
        let drift_inc = std::f32::consts::TAU / ctx.sample_rate.max(8000.0);

        for v in self.voices.iter_mut() {
            if !v.active || !matches(v) {
                continue;
            }
            let dest = if v.recorded && recorded.len() >= n {
                &mut recorded[..n]
            } else {
                &mut live[..n]
            };
            audible = true;
            v.bend_semis = crate::kaoss::slew_bend(v.bend_semis, v.bend_target_semis, ctx.bend_slew_dt);
            let (mut phase_inc, inc_step, release_age) = phase_inc_span(
                v.note,
                v.bend_semis,
                v.releasing,
                v.recorded,
                v.release_age,
                v.release_drift_semis,
                &ctx,
                n,
            );
            v.release_age = release_age;
            let use_lfo = !v.recorded && ctx.tone_lfo_amount > 0.01;
            let static_tone = if v.recorded {
                v.tone
            } else {
                velocity_tone(ctx.live_tone, v.vel_tone)
            };
            let filter_tone = !use_lfo && static_tone < 0.985;
            let mut tone_lp = v.tone_lp;
            let mut tone_bp = v.tone_bp;
            let mut aa_lp = v.aa_lp;
            let mut lfo_phase = ctx.tone_lfo_phase;
            let lfo_inc = std::f64::consts::TAU * ctx.tone_lfo_rate_hz.max(0.01) as f64
                / ctx.sample_rate.max(8000.0) as f64;
            let g = v.mix.gain(ctx.live_gain, &ctx.clip_gains)
                * crate::mix::note_presence(v.note);

            for sample in dest.iter_mut() {
                v.amp = advance_adsr(
                    v.amp,
                    v.target_amp,
                    v.releasing,
                    &mut v.env_peaked,
                    attack_coef,
                    decay_coef,
                    release_coef,
                    ctx.sustain_level,
                );

                v.drift_phase += drift_inc * v.drift_rate;
                let drift_mul =
                    cents_to_ratio(v.drift_phase.sin() * VOICE_ANALOG_DRIFT_CENTS);
                let mut s = unison_sample(
                    &mut v.phase,
                    table,
                    phase_inc,
                    &uni_mixes,
                    &uni_muls,
                    drift_mul,
                    &mut aa_lp,
                    ctx.sample_rate,
                );
                if use_lfo {
                    lfo_phase += lfo_inc;
                    if lfo_phase > std::f64::consts::TAU {
                        lfo_phase %= std::f64::consts::TAU;
                    }
                    let lfo = 0.5 + 0.5 * lfo_phase.sin() as f32;
                    let tone = velocity_tone(
                        ctx.live_tone * (1.0 - ctx.tone_lfo_amount) + lfo * ctx.tone_lfo_amount,
                        v.vel_tone,
                    );
                    s = tone_svf_sample(s, tone, &mut tone_lp, &mut tone_bp, ctx.sample_rate);
                } else if filter_tone {
                    s = tone_svf_sample(
                        s,
                        static_tone,
                        &mut tone_lp,
                        &mut tone_bp,
                        ctx.sample_rate,
                    );
                }
                *sample += s * v.amp * g;

                phase_inc += inc_step;
            }
            v.tone_lp = tone_lp;
            v.tone_bp = tone_bp;
            v.aa_lp = aa_lp;

            if v.releasing && v.amp < 0.0005 {
                *v = Voice::silent();
            }
        }
        audible
    }
}


/// Half-width of the symmetric VoicePool unison spread in cents.
///
/// Reuses BR's modest/symmetric philosophy but lives here — do not call into
/// `br_unison_*`. DETUNE sets the ±5–12¢ band; UNISON must be up for width.
pub fn voice_unison_spread_half_cents(unison: f32, detune: f32) -> f32 {
    let u = unison.clamp(0.0, 1.0);
    let d = detune.clamp(0.0, 1.0);
    if u < 1e-3 {
        return 0.0;
    }
    (5.0 + 7.0 * d) * (0.25 + 0.75 * u.powf(0.7))
}

/// Detune for one VoicePool unison copy; mean pitch stays on the key (−1…+1).
pub fn voice_unison_voice_cents(voice_index: usize, unison: f32, detune: f32) -> f32 {
    if voice_index >= VOICE_UNISON_MAX {
        return 0.0;
    }
    let half = voice_unison_spread_half_cents(unison, detune);
    if half < 1e-6 {
        return 0.0;
    }
    let slot = voice_index as f32 - (VOICE_UNISON_MAX as f32 - 1.0) * 0.5;
    let scale = half / ((VOICE_UNISON_MAX as f32 - 1.0) * 0.5);
    slot * scale
}

/// Continuous mix gain for unison copy `voice_index` (1..3 capped).
pub fn voice_unison_mix(voice_index: usize, unison: f32) -> f32 {
    if voice_index >= VOICE_UNISON_MAX {
        return 0.0;
    }
    let unison = unison.clamp(0.0, 1.0);
    let target = 1.0 + unison.powf(0.82) * (VOICE_UNISON_MAX as f32 - 1.0);
    let t = target - voice_index as f32;
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        t * t * (3.0 - 2.0 * t)
    }
}

#[inline]
pub fn cents_to_ratio(cents: f32) -> f64 {
    2f64.powf(cents as f64 / 1200.0)
}

/// Seeded LCG → table phase in `[0, TABLE_SIZE)`.
pub fn voice_random_table_phase(seed: u32) -> f64 {
    let mut s = seed | 1;
    s = s.wrapping_mul(1664525).wrapping_add(1013904223);
    (s as f64 / (u32::MAX as f64 + 1.0)) * TABLE_SIZE as f64
}

fn voice_note_on_phases(note: u8, serial: u64) -> ([f64; VOICE_UNISON_MAX], f32, f32) {
    let base = (note as u32)
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add(serial as u32)
        .wrapping_mul(0x85EB_CA6B);
    let phases = std::array::from_fn(|u| {
        voice_random_table_phase(base.wrapping_add((u as u32).wrapping_mul(0xC2B2_AE3D)))
    });
    let drift_phase = ((note as f32 * 0.31 + serial as f32 * 0.019).fract())
        * std::f32::consts::TAU;
    let drift_rate = 0.22 + (note as f32 * 0.013).fract() * 0.28;
    (phases, drift_phase, drift_rate)
}

#[inline]
fn table_lookup(table: &[f32; TABLE_SIZE], phase: f64) -> f32 {
    let i0 = phase as usize & TABLE_MASK;
    let i1 = (i0 + 1) & TABLE_MASK;
    let frac = (phase - phase.floor()) as f32;
    table[i0] * (1.0 - frac) + table[i1] * frac
}

#[inline]
fn wrap_table_phase(phase: &mut f64) {
    if *phase >= TABLE_SIZE as f64 {
        *phase -= TABLE_SIZE as f64 * (*phase / TABLE_SIZE as f64).floor();
    } else if *phase < 0.0 {
        *phase += TABLE_SIZE as f64 * (1.0 + (-*phase / TABLE_SIZE as f64).floor());
    }
}

/// Precompute unison mix / cents / per-copy stereo pans for one note.
///
/// Unison stereo spread follows `stereo_width` so WIDTH=0 stays dual-mono.
fn unison_block(
    unison: f32,
    detune: f32,
    stereo_width: f32,
) -> (
    [f32; VOICE_UNISON_MAX],
    [f64; VOICE_UNISON_MAX],
    [f32; VOICE_UNISON_MAX],
    [f32; VOICE_UNISON_MAX],
) {
    let mut mixes = [0.0f32; VOICE_UNISON_MAX];
    let mut muls = [1.0f64; VOICE_UNISON_MAX];
    let mut pan_l = [1.0f32; VOICE_UNISON_MAX];
    let mut pan_r = [1.0f32; VOICE_UNISON_MAX];
    let mut norm = 0.0f32;
    let u_amt = unison.clamp(0.0, 1.0) * stereo_width.clamp(0.0, 1.0);
    for u in 0..VOICE_UNISON_MAX {
        mixes[u] = voice_unison_mix(u, unison);
        norm += mixes[u];
        muls[u] = cents_to_ratio(voice_unison_voice_cents(u, unison, detune));
        let pan = (u as f32 / (VOICE_UNISON_MAX as f32 - 1.0).max(1.0) - 0.5) * 0.55 * u_amt;
        let (l, r) = crate::mix::sweep_gains((0.5 + pan).clamp(0.0, 1.0));
        pan_l[u] = l;
        pan_r[u] = r;
    }
    let scale = 1.0 / norm.max(1.0).sqrt();
    for m in mixes.iter_mut() {
        *m *= scale;
    }
    (mixes, muls, pan_l, pan_r)
}

/// Sum unison taps into one mid sample; advance phases with detune × drift.
#[inline]
fn unison_sample(
    phases: &mut [f64; VOICE_UNISON_MAX],
    table: &[f32; TABLE_SIZE],
    base_inc: f64,
    mixes: &[f32; VOICE_UNISON_MAX],
    muls: &[f64; VOICE_UNISON_MAX],
    drift_mul: f64,
    aa_lp: &mut f32,
    sample_rate: f32,
) -> f32 {
    let mut s = 0.0f32;
    let mut any = false;
    for u in 0..VOICE_UNISON_MAX {
        if mixes[u] < 1e-5 {
            continue;
        }
        any = true;
        s += table_lookup(table, phases[u]) * mixes[u];
        phases[u] += base_inc * muls[u] * drift_mul;
        wrap_table_phase(&mut phases[u]);
    }
    if !any {
        s = table_lookup(table, phases[0]);
        phases[0] += base_inc * drift_mul;
        wrap_table_phase(&mut phases[0]);
    }
    crate::osc::wavetable_alias_smooth(s, base_inc * drift_mul, sample_rate, aa_lp)
}

/// Chamberlin SVF, one sample — same coefficients as the live keys-bus tone.
pub(crate) fn tone_svf_sample(
    input: f32,
    tone: f32,
    lp: &mut f32,
    bp: &mut f32,
    sample_rate: f32,
) -> f32 {
    let tone = tone.clamp(0.0, 1.0);
    if tone >= 0.985 {
        *lp = input;
        *bp = 0.0;
        return input;
    }
    let sr = sample_rate.max(8000.0);
    let fc = 90.0 * (8000.0_f32 / 90.0).powf(tone);
    let fc = fc.min(sr * 0.14);
    let f = (2.0 * std::f32::consts::PI * fc / sr).sin();
    let damp = 0.38 + 0.62 * tone;
    *lp += f * *bp;
    let hp = input - *lp - damp * *bp;
    *bp += f * hp;
    *lp
}

/// One-pole coefficient: `amp += (target - amp) * coef` reaches ~63% in `seconds`.
#[inline]
fn exp_env_coef(seconds: f32, sample_rate: f32) -> f32 {
    let n = (seconds.max(0.0005) * sample_rate).max(1.0);
    1.0 - (-1.0 / n).exp()
}

/// Velocity darkens the filter: soft hits stay muted even with tone fully open.
#[inline]
fn velocity_tone(tone: f32, vel_tone: f32) -> f32 {
    let scale = 0.28 + 0.72 * vel_tone.clamp(0.0, 1.0);
    (tone.clamp(0.0, 1.0) * scale).clamp(0.0, 1.0)
}

/// One sample of the global wavetable ADSR with exponential stage curves.
///
/// `peak` is velocity×voice amp. Sustain level 1.0 keeps the classic
/// attack→hold→release shape (decay is a no-op).
#[inline]
fn advance_adsr(
    amp: f32,
    peak: f32,
    releasing: bool,
    env_peaked: &mut bool,
    attack_coef: f32,
    decay_coef: f32,
    release_coef: f32,
    sustain_level: f32,
) -> f32 {
    if releasing {
        *env_peaked = false;
        let next = amp + (0.0 - amp) * release_coef;
        return next.max(0.0);
    }
    if !*env_peaked {
        let target = peak.max(1e-4);
        let next = amp + (target - amp) * attack_coef;
        if next >= peak * 0.995 {
            *env_peaked = true;
            return peak;
        }
        return next.max(0.0);
    }
    let sus = peak * sustain_level.clamp(0.0, 1.0);
    amp + (sus - amp) * decay_coef
}

/// Frequency ratio for a semitone offset. Unison is 1.
pub fn semis_to_ratio(semis: f32) -> f32 {
    if semis.abs() < 0.001 {
        1.0
    } else {
        2f32.powf(semis / 12.0)
    }
}

/// Glide ratio at `age` seconds into the release. 1 at the note-off.
pub fn drift_ratio(age: f32, release_sec: f32, drift_semis: f32) -> f32 {
    if drift_semis.abs() < 0.001 {
        return 1.0;
    }
    let t = (age / release_sec.max(0.02)).clamp(0.0, 1.0);
    semis_to_ratio(drift_semis * t)
}

/// Map a DRIFT slider (0..1, center 0.5) to ±12 semitones.
pub fn release_drift_semis(unit: f32) -> f32 {
    (unit.clamp(0.0, 1.0) - 0.5) * 24.0
}

/// Phase increment at the start of the block, and how much it changes per sample.
///
/// A releasing live note uses its latched bend instead of the channel wheel, then
/// adds the release glide. Held notes keep wheel × vibrato × per-voice bend.
fn phase_inc_span(
    note: u8,
    bend_semis: f32,
    releasing: bool,
    recorded: bool,
    release_age: f32,
    baked_drift_semis: Option<f32>,
    ctx: &VoiceContext,
    n: usize,
) -> (f64, f64, f32) {
    let sr = ctx.sample_rate.max(8000.0);
    let n = n.max(1);
    let dt = n as f32 / sr;
    let base = midi_to_hz(note) * TABLE_SIZE as f64 / sr as f64;
    let voice = semis_to_ratio(bend_semis);
    let wheel = ctx.wheel_mul.max(0.05);
    let drift_semis = if recorded {
        baked_drift_semis.unwrap_or(ctx.release_drift_semis)
    } else {
        ctx.release_drift_semis
    };
    let drift0 = if releasing {
        drift_ratio(release_age, ctx.release_sec, drift_semis)
    } else {
        1.0
    };
    let drift1 = if releasing {
        drift_ratio(release_age + dt, ctx.release_sec, drift_semis)
    } else {
        1.0
    };
    let body = if releasing && !recorded {
        ctx.pitch_mul / wheel
    } else {
        ctx.pitch_mul
    };
    let inc0 = base * (body * voice * drift0) as f64;
    let inc1 = base * (body * voice * drift1) as f64;
    let step = if n > 1 {
        (inc1 - inc0) / (n - 1) as f64
    } else {
        0.0
    };
    let age = if releasing { release_age + dt } else { release_age };
    (inc0, step, age)
}

#[inline]
pub fn midi_to_hz(note: u8) -> f64 {
    midi_to_hz_f(note as f32)
}

/// Continuous MIDI note → Hz (for portamento / glide).
#[inline]
pub fn midi_to_hz_f(note: f32) -> f64 {
    440.0 * 2f64.powf((note as f64 - 69.0) / 12.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wavetable::WaveBank;

    fn ctx() -> VoiceContext {
        VoiceContext {
            sample_rate: 48_000.0,
            pitch_mul: 1.0,
            wheel_mul: 1.0,
            release_drift_semis: 0.0,
            bend_slew_dt: 0.0,
            attack_sec: 0.002,
            decay_sec: 0.050,
            sustain_level: 1.0,
            release_sec: 0.010,
            live_gain: 1.0,
            clip_gains: [1.0; MAX_CLIPS],
            live_tone: 1.0,
            tone_lfo_amount: 0.0,
            tone_lfo_rate_hz: 5.0,
            tone_lfo_phase: 0.0,
            stereo_width: 0.0,
            morph: 0.0,
            unison: 0.0,
            unison_detune: 0.0,
        }
    }

    #[test]
    fn adsr_decays_to_sustain_while_held() {
        let bank = WaveBank::with_builtins();
        let mut pool = VoicePool::new();
        pool.note_on(0, 60, 127, 0);
        let mut ctx = ctx();
        ctx.attack_sec = 0.001;
        ctx.decay_sec = 0.050;
        ctx.sustain_level = 0.25;
        ctx.release_sec = 0.5;
        let mut buf = vec![0.0f32; 256];
        // Warm through attack into sustain.
        for _ in 0..40 {
            buf.iter_mut().for_each(|v| *v = 0.0);
            pool.render_group(0, bank.table(0), &mut buf, ctx);
        }
        let held = pool.held_count();
        assert_eq!(held, 1);
        let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        // Full velocity peak is ~0.48; sustain 0.25 → ~0.12 before presence/gain.
        assert!(
            peak > 0.01 && peak < 0.22,
            "held note should sit near sustain, peak={peak}"
        );
    }

    #[test]
    fn note_on_makes_sound_and_note_off_decays() {
        let bank = WaveBank::with_builtins();
        let mut pool = VoicePool::new();
        pool.note_on(0, 69, 127, 0);
        assert_eq!(pool.active_count(), 1);

        let mut buf = vec![0.0f32; 1024];
        pool.render_group(0, bank.table(0), &mut buf, ctx());
        let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01, "voice should be audible, peak={peak}");

        pool.note_off(0, 69);
        for _ in 0..64 {
            buf.iter_mut().for_each(|v| *v = 0.0);
            pool.render_group(0, bank.table(0), &mut buf, ctx());
        }
        assert_eq!(pool.active_count(), 0, "released voice should be reclaimed");
    }

    #[test]
    fn high_notes_render_louder_than_low_notes_at_same_velocity() {
        let bank = WaveBank::with_builtins();
        let mut ctx = ctx();
        ctx.attack_sec = 0.001;
        let peak_of = |note: u8| {
            let mut pool = VoicePool::new();
            pool.note_on(0, note, 127, 0);
            let mut buf = vec![0.0f32; 2048];
            // Warm past attack so amp is at target.
            pool.render_group(0, bank.table(0), &mut buf, ctx);
            buf.fill(0.0);
            pool.render_group(0, bank.table(0), &mut buf, ctx);
            buf.iter().fold(0.0f32, |m, v| m.max(v.abs()))
        };
        let low = peak_of(36);
        let mid = peak_of(60);
        let high = peak_of(84);
        assert!(low > 0.01 && mid > 0.01 && high > 0.01);
        assert!(
            high > mid && mid > low,
            "presence tilt should rise with pitch: C2={low:.4} C4={mid:.4} C6={high:.4}"
        );
        assert!(
            high / low > 1.5,
            "C6 should be clearly louder than C2 at equal velocity, ratio={}",
            high / low
        );
    }

    #[test]
    fn polyphony_is_capped_by_stealing() {
        let mut pool = VoicePool::new();
        for i in 0..(MAX_VOICES as u8 + 8) {
            pool.note_on(0, 40 + i, 100, 0);
        }
        assert_eq!(pool.active_count(), MAX_VOICES);
    }

    #[test]
    fn groups_track_distinct_wavetables() {
        let mut pool = VoicePool::new();
        pool.note_on(0, 60, 100, 0);
        pool.note_on(0, 64, 100, 2);
        pool.note_on(0, 67, 100, 2);
        let mut groups = [0usize; MAX_VOICES];
        let n = pool.active_groups(&mut groups);
        assert_eq!(n, 2);
        assert!(groups[..n].contains(&0) && groups[..n].contains(&2));
    }

    #[test]
    fn render_group_only_touches_its_own_group() {
        let bank = WaveBank::with_builtins();
        let mut pool = VoicePool::new();
        pool.note_on(0, 69, 127, 2);
        let mut buf = vec![0.0f32; 256];
        let audible = pool.render_group(0, bank.table(0), &mut buf, ctx());
        assert!(!audible);
        assert!(buf.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn retrigger_reuses_the_same_slot() {
        let mut pool = VoicePool::new();
        pool.note_on(0, 60, 100, 0);
        pool.note_on(0, 60, 120, 0);
        assert_eq!(pool.active_count(), 1);
    }

    #[test]
    fn live_and_recorded_same_note_are_independent() {
        let bank = WaveBank::with_builtins();
        let mut pool = VoicePool::new();
        pool.note_on(0, 60, 100, 0);
        pool.note_on_recorded(0, 60, 100, 0, 1.0, MixSource::clip(0), None);
        assert_eq!(pool.active_count(), 2);

        pool.note_off_recorded(0, 60);
        let mut live = vec![0.0f32; 2048];
        let mut recorded = vec![0.0f32; 2048];
        for _ in 0..64 {
            live.iter_mut().for_each(|s| *s = 0.0);
            recorded.iter_mut().for_each(|s| *s = 0.0);
            pool.render_group_split(0, bank.table(0), &mut live, &mut recorded, ctx());
        }
        assert_eq!(pool.active_count(), 1, "clip note-off must not kill the live note");
        let peak = live.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01, "live melody should still be sounding");
    }

    #[test]
    fn recorded_voices_render_onto_the_recorded_bus() {
        let bank = WaveBank::with_builtins();
        let mut pool = VoicePool::new();
        pool.note_on_recorded(0, 69, 127, 0, 1.0, MixSource::clip(0), None);
        let mut live = vec![0.0f32; 256];
        let mut recorded = vec![0.0f32; 256];
        pool.render_group_split(0, bank.table(0), &mut live, &mut recorded, ctx());
        assert!(live.iter().all(|s| *s == 0.0));
        let peak = recorded.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.01);
    }

    #[test]
    fn a4_runs_at_concert_pitch() {
        assert!((midi_to_hz(69) - 440.0).abs() < 1e-9);
    }

    fn zero_crossings(buf: &[f32]) -> usize {
        buf.windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count()
    }

    #[test]
    fn latched_bend_stays_through_the_release() {
        let bank = WaveBank::with_builtins();
        let mut ctx = ctx();
        ctx.attack_sec = 0.001;
        ctx.release_sec = 1.0;
        ctx.pitch_mul = 1.0;
        ctx.wheel_mul = 1.0;
        let mut plain = VoicePool::new();
        plain.note_on(0, 69, 127, 0);
        let mut bent = VoicePool::new();
        bent.note_on(0, 69, 127, 0);
        let mut warm = vec![0.0f32; 2048];
        plain.render_group(0, bank.table(0), &mut warm, ctx);
        bent.render_group(0, bank.table(0), &mut warm, ctx);
        plain.note_off_latched(0, 69, 0.0);
        bent.note_off_latched(0, 69, 12.0);
        let mut a = vec![0.0f32; 2048];
        let mut b = vec![0.0f32; 2048];
        plain.render_group(0, bank.table(0), &mut a, ctx);
        bent.render_group(0, bank.table(0), &mut b, ctx);
        let za = zero_crossings(&a).max(1);
        let zb = zero_crossings(&b);
        let ratio = zb as f32 / za as f32;
        assert!(
            (ratio - 2.0).abs() < 0.25,
            "octave bend should survive note-off, crossings {za} vs {zb}"
        );
    }

    #[test]
    fn release_drift_glides_away_from_the_latched_pitch() {
        let bank = WaveBank::with_builtins();
        let mut ctx = ctx();
        ctx.attack_sec = 0.001;
        ctx.release_sec = 0.50;
        ctx.release_drift_semis = 12.0;
        let mut pool = VoicePool::new();
        pool.note_on(0, 57, 127, 0);
        let mut warm = vec![0.0f32; 2048];
        pool.render_group(0, bank.table(0), &mut warm, ctx);
        pool.note_off_latched(0, 57, 0.0);
        let mut early = vec![0.0f32; 1024];
        pool.render_group(0, bank.table(0), &mut early, ctx);
        let mut buf = vec![0.0f32; 1024];
        // ~0.4s into a 0.5s release: most of the upward glide has happened.
        for _ in 0..18 {
            buf.iter_mut().for_each(|s| *s = 0.0);
            pool.render_group(0, bank.table(0), &mut buf, ctx);
        }
        let z0 = zero_crossings(&early).max(1);
        let z1 = zero_crossings(&buf);
        assert!(
            z1 > z0 + z0 / 3,
            "pitch should rise across the release, crossings {z0} → {z1}"
        );
    }

    #[test]
    fn recorded_release_uses_baked_drift_not_the_live_slider() {
        let bank = WaveBank::with_builtins();
        let mut ctx = ctx();
        ctx.attack_sec = 0.001;
        ctx.release_sec = 0.50;
        ctx.release_drift_semis = 0.0;
        let mut pool = VoicePool::new();
        pool.note_on_recorded(0, 57, 127, 0, 1.0, MixSource::clip(0), Some(12.0));
        let mut live = vec![0.0f32; 1024];
        let mut recorded = vec![0.0f32; 1024];
        pool.render_group_split(0, bank.table(0), &mut live, &mut recorded, ctx);
        pool.note_off_recorded(0, 57);
        recorded.fill(0.0);
        pool.render_group_split(0, bank.table(0), &mut live, &mut recorded, ctx);
        let early = recorded.clone();
        for _ in 0..18 {
            recorded.fill(0.0);
            pool.render_group_split(0, bank.table(0), &mut live, &mut recorded, ctx);
        }
        let z0 = zero_crossings(&early).max(1);
        let z1 = zero_crossings(&recorded);
        assert!(
            z1 > z0 + z0 / 3,
            "a pad should glide on its saved drift while the slider sits at center, crossings {z0} → {z1}"
        );
    }

    #[test]
    fn high_note_alias_smooth_lowers_hf_energy() {
        let bank = WaveBank::with_builtins();
        let mut pool = VoicePool::new();
        pool.note_on(0, 90, 127, 0);
        let mut ctx = ctx();
        ctx.attack_sec = 0.001;
        let mut buf = vec![0.0f32; 8192];
        pool.render_group(0, bank.table(1), &mut buf, ctx);
        let sr = ctx.sample_rate;
        let fund = crate::osc::goertzel_mag(&buf, sr, midi_to_hz(90) as f32).max(1e-8);
        let hiss = crate::osc::goertzel_mag(&buf, sr, 10_500.0);
        assert!(
            hiss / fund < 0.45,
            "SYN high-note HF/fund {}",
            hiss / fund
        );
    }

    #[test]
    fn random_start_phase_is_seeded_and_varies() {
        let a = voice_random_table_phase(1);
        let b = voice_random_table_phase(1);
        let c = voice_random_table_phase(2);
        assert!((a - b).abs() < 1e-12, "same seed must be deterministic");
        assert!((a - c).abs() > 1.0, "different seeds should land elsewhere");
        assert!(a >= 0.0 && a < TABLE_SIZE as f64);

        let mut pool_a = VoicePool::new();
        let mut pool_b = VoicePool::new();
        pool_a.note_on(0, 60, 127, 0);
        pool_b.note_on(0, 67, 127, 0);
        let pa = pool_a.voices.iter().find(|v| v.active).unwrap().phase[0];
        let pb = pool_b.voices.iter().find(|v| v.active).unwrap().phase[0];
        assert!(
            (pa - pb).abs() > 1.0,
            "different notes should not share a locked phase ({pa} vs {pb})"
        );
        assert!(pa > 1e-6 || pb > 1e-6, "phase should not reset to zero");
    }

    #[test]
    fn voice_unison_cents_are_symmetric_and_centered() {
        for unison in [0.25f32, 0.5, 1.0] {
            for detune in [0.35f32, 0.7, 1.0] {
                let cents: [f32; VOICE_UNISON_MAX] =
                    std::array::from_fn(|i| voice_unison_voice_cents(i, unison, detune));
                let mean = cents.iter().sum::<f32>() / VOICE_UNISON_MAX as f32;
                assert!(
                    mean.abs() < 1e-4,
                    "unison must stay centered, mean={mean} u={unison} d={detune}"
                );
                let half = voice_unison_spread_half_cents(unison, detune);
                assert!(half <= VOICE_UNISON_SPREAD_MAX_CENTS + 1e-3);
                assert!(cents.iter().all(|c| c.abs() <= half + 1e-3));
                assert!(voice_unison_mix(0, unison) >= voice_unison_mix(1, unison));
            }
        }
        assert!(voice_unison_spread_half_cents(0.0, 1.0) < 1e-5);
        let mild = voice_unison_spread_half_cents(VOICE_UNISON_MILD, VOICE_UNISON_DETUNE_DEFAULT);
        assert!(
            mild >= 4.0 && mild <= 9.0,
            "mild unison should sit mid ±5–12¢ band, half={mild}"
        );
    }

    #[test]
    fn mild_unison_widens_stereo_vs_mono_center() {
        let bank = WaveBank::with_builtins();
        let mut ctx = ctx();
        ctx.attack_sec = 0.001;
        ctx.stereo_width = 1.0;
        ctx.unison = 1.0;
        ctx.unison_detune = 1.0;
        let mut pool = VoicePool::new();
        pool.note_on(0, 60, 127, 0);
        let mut l = vec![0.0f32; 2048];
        let mut r = vec![0.0f32; 2048];
        // Warm attack.
        pool.render_live_stereo(0, bank.table(0), bank.table(0), bank.table(0), &mut l, &mut r, ctx);
        l.fill(0.0);
        r.fill(0.0);
        pool.render_live_stereo(0, bank.table(0), bank.table(0), bank.table(0), &mut l, &mut r, ctx);
        let diff: f32 = l.iter().zip(r.iter()).map(|(a, b)| (a - b).abs()).sum();
        assert!(
            diff > 1.0,
            "full unison should create L/R difference, diff={diff}"
        );
    }
}
