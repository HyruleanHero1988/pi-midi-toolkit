//! Binaural 3D spatializer for headphone playback (MIT KEMAR HRTFs).

#![forbid(unsafe_code)]

#[path = "kemar_hrtf_data.rs"]
mod kemar_hrtf_data;

use self::kemar_hrtf_data::{
    KEMAR_AZIMUTHS, KEMAR_ELEVATIONS, KEMAR_HRTF_L, KEMAR_HRTF_R, KEMAR_HRTF_TAPS,
};

/// On-screen rows (knob order matches).
pub const SPACE_SLIDER_COUNT: usize = 6;
pub const SPACE_SLIDER_LABELS: [&str; SPACE_SLIDER_COUNT] =
    ["LEVEL", "MORPH", "TONE", "ELEV", "DIST", "ATTACK"];

/// 0..1 UI sliders map to packed commands via these indices.
pub const SPACE_UI_LEVEL: usize = 0;
pub const SPACE_UI_MORPH: usize = 1;
pub const SPACE_UI_TONE: usize = 2;
pub const SPACE_UI_ELEV: usize = 3;
pub const SPACE_UI_DIST: usize = 4;
pub const SPACE_UI_ATTACK: usize = 5;

const ELEV_MIN_DEG: f32 = -40.0;
const ELEV_MAX_DEG: f32 = 90.0;
const ITD_MAX_SAMPLES: usize = 32;
const REVERB_TAPS: usize = 4;
const REVERB_LEN: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacePosition {
    /// Pad X 0..1 (0.5 = centered).
    pub pad_x: f32,
    /// Pad Y 0..1 (1 = in front, 0 = behind).
    pub pad_y: f32,
    /// Elevation slider 0..1 → -40°..90°.
    pub elev: f32,
    /// Distance 0..1 (0 = close, 1 = far).
    pub distance: f32,
}

impl Default for SpacePosition {
    fn default() -> Self {
        Self {
            pad_x: 0.5,
            pad_y: 1.0,
            elev: 0.52, // ~0° elevation
            distance: 0.35,
        }
    }
}

impl SpacePosition {
    pub fn azimuth_deg(&self) -> f32 {
        let x = (self.pad_x - 0.5) * 2.0;
        let y = (self.pad_y - 0.5) * 2.0;
        if x.abs() < 1e-6 && y.abs() < 1e-6 {
            return 0.0;
        }
        let mut az = x.atan2(y).to_degrees();
        if az < 0.0 {
            az += 360.0;
        }
        az
    }

    pub fn elevation_deg(&self) -> f32 {
        ELEV_MIN_DEG + self.elev.clamp(0.0, 1.0) * (ELEV_MAX_DEG - ELEV_MIN_DEG)
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn unit_to_index(value: f32, count: usize) -> (usize, usize, f32) {
    if count <= 1 {
        return (0, 0, 0.0);
    }
    let f = value.clamp(0.0, 1.0) * (count - 1) as f32;
    let i0 = f.floor() as usize;
    let i1 = (i0 + 1).min(count - 1);
    (i0, i1, f - i0 as f32)
}

fn grid_index(elev_i: usize, az_i: usize) -> usize {
    elev_i * KEMAR_AZIMUTHS.len() + az_i
}

fn blend_filters(
    elev_deg: f32,
    az_front_deg: f32,
    out_l: &mut [f32; KEMAR_HRTF_TAPS],
    out_r: &mut [f32; KEMAR_HRTF_TAPS],
) {
    let elev_unit = (elev_deg - ELEV_MIN_DEG) / (ELEV_MAX_DEG - ELEV_MIN_DEG);
    let (e0, e1, et) = unit_to_index(elev_unit, KEMAR_ELEVATIONS.len());
    // KEMAR compact azimuth is 0..180°; mirror for the rear / left hemispheres.
    let az_meas = if az_front_deg <= 180.0 {
        az_front_deg
    } else {
        360.0 - az_front_deg
    };
    let az_unit = (az_meas / 180.0).clamp(0.0, 1.0);
    let (a0, a1, at) = unit_to_index(az_unit, KEMAR_AZIMUTHS.len());

    *out_l = [0.0; KEMAR_HRTF_TAPS];
    *out_r = [0.0; KEMAR_HRTF_TAPS];
    for (ei, et_w) in [(e0, 1.0 - et), (e1, et)] {
        for (ai, at_w) in [(a0, 1.0 - at), (a1, at)] {
            let w = et_w * at_w;
            if w < 1e-6 {
                continue;
            }
            let idx = grid_index(ei, ai);
            let mut l = KEMAR_HRTF_L[idx];
            let mut r = KEMAR_HRTF_R[idx];
            if az_front_deg > 180.0 {
                std::mem::swap(&mut l, &mut r);
            }
            for t in 0..KEMAR_HRTF_TAPS {
                out_l[t] += l[t] * w;
                out_r[t] += r[t] * w;
            }
        }
    }
}

/// Woodworth-style ITD in samples at 48 kHz (head ~8.75 cm).
fn itd_samples(az_front_deg: f32, sr: f32) -> f32 {
    let az = az_front_deg.to_radians();
    let delay_s = 0.0000875 * (az.sin() + az);
    delay_s * sr
}

struct FirState {
    buf: [f32; KEMAR_HRTF_TAPS],
    pos: usize,
}

impl FirState {
    fn new() -> Self {
        Self {
            buf: [0.0; KEMAR_HRTF_TAPS],
            pos: 0,
        }
    }

    fn push(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % KEMAR_HRTF_TAPS;
    }

    fn convolve(&self, h: &[f32; KEMAR_HRTF_TAPS]) -> f32 {
        let mut acc = 0.0f32;
        for (i, &coef) in h.iter().enumerate() {
            let j = (self.pos + KEMAR_HRTF_TAPS - i - 1) % KEMAR_HRTF_TAPS;
            acc += coef * self.buf[j];
        }
        acc
    }
}

struct FractionalDelay {
    buf: [f32; ITD_MAX_SAMPLES + 4],
    pos: usize,
}

impl FractionalDelay {
    fn new() -> Self {
        Self {
            buf: [0.0; ITD_MAX_SAMPLES + 4],
            pos: 0,
        }
    }

    fn process(&mut self, x: f32, delay: f32) -> f32 {
        self.buf[self.pos] = x;
        let max_d = (ITD_MAX_SAMPLES - 1) as f32;
        let d = delay.clamp(0.0, max_d);
        let i0 = d.floor() as usize;
        let frac = d - i0 as f32;
        let mut acc = 0.0f32;
        for (k, w) in [(i0, 1.0 - frac), (i0 + 1, frac)] {
            let idx = (self.pos + self.buf.len() - k) % self.buf.len();
            acc += self.buf[idx] * w;
        }
        self.pos = (self.pos + 1) % self.buf.len();
        acc
    }
}

struct DistanceFx {
    lp: f32,
    wet: f32,
    gain: f32,
    rev_buf: [[f32; REVERB_LEN]; REVERB_TAPS],
    rev_pos: [usize; REVERB_TAPS],
    rev_fb: [f32; REVERB_TAPS],
}

impl DistanceFx {
    fn new() -> Self {
        Self {
            lp: 1.0,
            wet: 0.0,
            gain: 1.0,
            rev_buf: [[0.0; REVERB_LEN]; REVERB_TAPS],
            rev_pos: [0; REVERB_TAPS],
            rev_fb: [0.82, 0.78, 0.75, 0.71],
        }
    }

    fn set_distance(&mut self, dist: f32) {
        let d = dist.clamp(0.0, 1.0);
        self.gain = (1.0 - 0.78 * d).max(0.12);
        self.lp = 1.0 - 0.85 * d;
        self.wet = d * d * 0.55;
    }

    fn process(&mut self, mono: f32, hf_state: &mut f32) -> f32 {
        *hf_state = lerp(mono, *hf_state, self.lp);
        let dry = *hf_state * self.gain;
        let mut wet = 0.0f32;
        for t in 0..REVERB_TAPS {
            let delay = 347 + t * 971;
            let out = self.rev_buf[t][self.rev_pos[t]];
            wet += out * 0.25;
            let fed = dry + out * self.rev_fb[t];
            self.rev_buf[t][self.rev_pos[t]] = fed;
            self.rev_pos[t] = (self.rev_pos[t] + 1) % delay.min(REVERB_LEN);
        }
        dry * (1.0 - self.wet) + wet * self.wet
    }
}

/// Runs on the keys bus after wavetable voices; replaces panning with KEMAR binaural.
pub struct SpaceSpatializer {
    enabled: bool,
    position: SpacePosition,
    smooth_az: f32,
    smooth_el: f32,
    smooth_dist: f32,
    fir_l: FirState,
    fir_r: FirState,
    delay_l: FractionalDelay,
    delay_r: FractionalDelay,
    h_target_l: [f32; KEMAR_HRTF_TAPS],
    h_target_r: [f32; KEMAR_HRTF_TAPS],
    h_current_l: [f32; KEMAR_HRTF_TAPS],
    h_current_r: [f32; KEMAR_HRTF_TAPS],
    dist_fx: DistanceFx,
    hf_state: f32,
    sample_rate: f32,
}

impl SpaceSpatializer {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            enabled: false,
            position: SpacePosition::default(),
            smooth_az: 0.0,
            smooth_el: 0.0,
            smooth_dist: 0.35,
            fir_l: FirState::new(),
            fir_r: FirState::new(),
            delay_l: FractionalDelay::new(),
            delay_r: FractionalDelay::new(),
            h_target_l: [0.0; KEMAR_HRTF_TAPS],
            h_target_r: [0.0; KEMAR_HRTF_TAPS],
            h_current_l: [0.0; KEMAR_HRTF_TAPS],
            h_current_r: [0.0; KEMAR_HRTF_TAPS],
            dist_fx: DistanceFx::new(),
            hf_state: 0.0,
            sample_rate,
        };
        blend_filters(0.0, 0.0, &mut s.h_target_l, &mut s.h_target_r);
        s.h_current_l = s.h_target_l;
        s.h_current_r = s.h_target_r;
        s.dist_fx.set_distance(s.smooth_dist);
        s
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_position(&mut self, pos: SpacePosition) {
        self.position = pos;
    }

    pub fn position(&self) -> SpacePosition {
        self.position
    }

    pub fn pack_param(index: usize, unit: f32) -> f32 {
        index as f32 + unit.clamp(0.0, 1.0) * 0.01
    }

    pub fn unpack_param(packed: f32) -> (usize, f32) {
        let idx = packed.floor() as usize;
        let unit = ((packed - idx as f32) * 100.0).round() / 100.0;
        (idx, unit.clamp(0.0, 1.0))
    }

    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.enabled {
            return;
        }
        let az_target = self.position.azimuth_deg();
        let el_target = self.position.elevation_deg();
        let dist_target = self.position.distance;
        let slew = 0.0025f32; // per-sample smoothing at ~48k block sizes
        for i in 0..left.len() {
            self.smooth_az = lerp(self.smooth_az, az_target, slew);
            self.smooth_el = lerp(self.smooth_el, el_target, slew);
            self.smooth_dist = lerp(self.smooth_dist, dist_target, slew);
            self.dist_fx.set_distance(self.smooth_dist);
            blend_filters(
                self.smooth_el,
                self.smooth_az,
                &mut self.h_target_l,
                &mut self.h_target_r,
            );
            for t in 0..KEMAR_HRTF_TAPS {
                self.h_current_l[t] = lerp(self.h_current_l[t], self.h_target_l[t], 0.02);
                self.h_current_r[t] = lerp(self.h_current_r[t], self.h_target_r[t], 0.02);
            }

            let mono = 0.5 * (left[i] + right[i]);
            let wet = self.dist_fx.process(mono, &mut self.hf_state);

            let itd = itd_samples(self.smooth_az, self.sample_rate);
            let itd_abs = itd.abs();
            let (mut dl, mut dr) = (0.0f32, 0.0f32);
            if itd >= 0.0 {
                dr = itd_abs;
            } else {
                dl = itd_abs;
            }
            self.fir_l.push(self.delay_l.process(wet, dl));
            self.fir_r.push(self.delay_r.process(wet, dr));
            let out_l = self.fir_l.convolve(&self.h_current_l);
            let out_r = self.fir_r.convolve(&self.h_current_r);
            left[i] = out_l;
            right[i] = out_r;
        }
    }
}

pub fn pack_space_param(index: usize, unit: f32) -> f32 {
    SpaceSpatializer::pack_param(index, unit)
}

pub fn unpack_space_param(packed: f32) -> (usize, f32) {
    SpaceSpatializer::unpack_param(packed)
}

pub fn space_slider_index(index: usize) -> usize {
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn azimuth_center_from_front_pad() {
        let p = SpacePosition {
            pad_x: 0.5,
            pad_y: 1.0,
            ..Default::default()
        };
        assert!((p.azimuth_deg() - 0.0).abs() < 0.01);
    }

    #[test]
    fn left_right_symmetry_at_front() {
        let mut h0 = [0.0; KEMAR_HRTF_TAPS];
        let mut r0 = [0.0; KEMAR_HRTF_TAPS];
        blend_filters(0.0, 0.0, &mut h0, &mut r0);
        let mut h30 = [0.0; KEMAR_HRTF_TAPS];
        let mut r30 = [0.0; KEMAR_HRTF_TAPS];
        blend_filters(0.0, 30.0, &mut h30, &mut r30);
        let mut hl = [0.0; KEMAR_HRTF_TAPS];
        let mut rl = [0.0; KEMAR_HRTF_TAPS];
        blend_filters(0.0, 330.0, &mut hl, &mut rl);
        let err_l: f32 = h30
            .iter()
            .zip(rl.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        let err_r: f32 = r30
            .iter()
            .zip(hl.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(err_l < 0.25, "mirrored L mismatch {err_l}");
        assert!(err_r < 0.25, "mirrored R mismatch {err_r}");
    }

    #[test]
    fn filter_interpolation_is_continuous() {
        let mut a = [0.0; KEMAR_HRTF_TAPS];
        let mut b = [0.0; KEMAR_HRTF_TAPS];
        blend_filters(0.0, 0.0, &mut a, &mut b);
        let mut c = [0.0; KEMAR_HRTF_TAPS];
        let mut d = [0.0; KEMAR_HRTF_TAPS];
        blend_filters(0.1, 0.1, &mut c, &mut d);
        let jump: f32 = a
            .iter()
            .zip(c.iter())
            .map(|(x, y)| (x - y).abs())
            .sum();
        assert!(jump < 2.5, "discontinuity {jump}");
    }

    #[test]
    fn distance_reduces_gain() {
        let mut near = DistanceFx::new();
        near.set_distance(0.0);
        let mut far = DistanceFx::new();
        far.set_distance(1.0);
        assert!(far.gain < near.gain);
        assert!(far.wet > near.wet);
        assert!(far.lp < near.lp);
    }

    #[test]
    fn elevation_clamp_mapping() {
        let low = SpacePosition {
            elev: 0.0,
            ..Default::default()
        };
        let high = SpacePosition {
            elev: 1.0,
            ..Default::default()
        };
        assert!((low.elevation_deg() - ELEV_MIN_DEG).abs() < 0.01);
        assert!((high.elevation_deg() - ELEV_MAX_DEG).abs() < 0.01);
    }
}