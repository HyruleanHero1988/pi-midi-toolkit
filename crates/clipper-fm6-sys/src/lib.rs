//! FFI to Clipper `fm6_core.c` (msfa / Dexed fixed-point, Apache-2.0).

#![allow(non_camel_case_types)]

/// Sized from host build of `c_fm6/fm6_amalg.c` (fm6_note_t = 296 on this ABI).
pub const FM6_NOTE_SIZE: usize = 320;
/// fm6_lfo_t is small; pad for ABI safety.
pub const FM6_LFO_SIZE: usize = 64;
pub const FM6_PATCH_SIZE: usize = 156; // 155 + NUL
pub const FM6_PACKED_SIZE: usize = 128;
pub const FM6_CTL: usize = 32;
pub const FM6_NFACTORY: usize = 8;

extern "C" {
    fn clipper_fm6_note_sizeof() -> usize;
    fn clipper_fm6_lfo_sizeof() -> usize;
    fn clipper_fm6_unpack(packed128: *const u8, out155: *mut u8);
    fn clipper_fm6_note_init(
        note: *mut u8,
        patch155: *const u8,
        midinote: i32,
        vel: i32,
        fresh: i32,
    );
    fn clipper_fm6_note_key(note: *mut u8, patch155: *const u8, down: i32);
    fn clipper_fm6_note_done(note: *const u8, patch155: *const u8, alg: u32) -> i32;
    fn clipper_fm6_note_compute_block(
        note: *mut u8,
        patch155: *const u8,
        out_q24: *mut i32,
        lfo_val: i32,
        lfo_delay: i32,
        pitch16: i32,
        fine: i32,
        alg: u32,
        fb: i32,
        dt: *const i32,
        modlvl: i32,
    ) -> i32;
    fn clipper_fm6_lfo_reset(lfo: *mut u8, patch155: *const u8);
    fn clipper_fm6_lfo_sample(lfo: *mut u8) -> i32;
    fn clipper_fm6_lfo_delay_ramp(lfo: *mut u8) -> i32;
    fn clipper_fm6_lfo_key(lfo: *mut u8);
    fn clipper_fm6_spread(note: *mut u8, r: u32, pitch16: i32, fine: i32, trnsp: i32);
    fn clipper_fm6_nfactory() -> u32;
    fn clipper_fm6_factory_packed(i: u32) -> *const u8;
}

pub fn note_sizeof() -> usize {
    unsafe { clipper_fm6_note_sizeof() }
}
pub fn lfo_sizeof() -> usize {
    unsafe { clipper_fm6_lfo_sizeof() }
}
pub fn nfactory() -> u32 {
    unsafe { clipper_fm6_nfactory() }
}

pub fn factory_packed(i: u32) -> [u8; FM6_PACKED_SIZE] {
    let mut out = [0u8; FM6_PACKED_SIZE];
    unsafe {
        let src = clipper_fm6_factory_packed(i);
        std::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), FM6_PACKED_SIZE);
    }
    out
}

pub fn unpack(packed128: &[u8; FM6_PACKED_SIZE], out155: &mut [u8]) {
    assert!(out155.len() >= 155);
    unsafe { clipper_fm6_unpack(packed128.as_ptr(), out155.as_mut_ptr()) }
}

pub fn note_init(note: &mut [u8], patch155: &[u8], midinote: i32, vel: i32, fresh: bool) {
    assert!(note.len() >= note_sizeof());
    assert!(patch155.len() >= 155);
    unsafe {
        clipper_fm6_note_init(
            note.as_mut_ptr(),
            patch155.as_ptr(),
            midinote,
            vel,
            if fresh { 1 } else { 0 },
        )
    }
}

pub fn note_key(note: &mut [u8], patch155: &[u8], down: bool) {
    unsafe {
        clipper_fm6_note_key(
            note.as_mut_ptr(),
            patch155.as_ptr(),
            if down { 1 } else { 0 },
        )
    }
}

pub fn note_done(note: &[u8], patch155: &[u8], alg: u32) -> bool {
    unsafe { clipper_fm6_note_done(note.as_ptr(), patch155.as_ptr(), alg) != 0 }
}

pub fn note_compute_block(
    note: &mut [u8],
    patch155: &[u8],
    out_q24: &mut [i32],
    lfo_val: i32,
    lfo_delay: i32,
    pitch16: i32,
    fine: i32,
    alg: u32,
    fb: i32,
    dt: &[i32; 6],
    modlvl: i32,
) -> bool {
    assert!(out_q24.len() >= FM6_CTL);
    unsafe {
        clipper_fm6_note_compute_block(
            note.as_mut_ptr(),
            patch155.as_ptr(),
            out_q24.as_mut_ptr(),
            lfo_val,
            lfo_delay,
            pitch16,
            fine,
            alg,
            fb,
            dt.as_ptr(),
            modlvl,
        ) != 0
    }
}

pub fn lfo_reset(lfo: &mut [u8], patch155: &[u8]) {
    unsafe { clipper_fm6_lfo_reset(lfo.as_mut_ptr(), patch155.as_ptr()) }
}
pub fn lfo_sample(lfo: &mut [u8]) -> i32 {
    unsafe { clipper_fm6_lfo_sample(lfo.as_mut_ptr()) }
}
pub fn lfo_delay_ramp(lfo: &mut [u8]) -> i32 {
    unsafe { clipper_fm6_lfo_delay_ramp(lfo.as_mut_ptr()) }
}
pub fn lfo_key(lfo: &mut [u8]) {
    unsafe { clipper_fm6_lfo_key(lfo.as_mut_ptr()) }
}

pub fn spread(note: &mut [u8], r: u32, pitch16: i32, fine: i32, trnsp: i32) {
    unsafe { clipper_fm6_spread(note.as_mut_ptr(), r, pitch16, fine, trnsp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_fit_buffers() {
        assert!(note_sizeof() <= FM6_NOTE_SIZE);
        assert!(lfo_sizeof() <= FM6_LFO_SIZE);
        assert_eq!(nfactory(), FM6_NFACTORY as u32);
    }

    #[test]
    fn tine_ep_renders_nonzero() {
        let packed = factory_packed(0);
        let mut patch = [0u8; FM6_PATCH_SIZE];
        unpack(&packed, &mut patch);
        let mut note = [0u8; FM6_NOTE_SIZE];
        let mut lfo = [0u8; FM6_LFO_SIZE];
        note_init(&mut note, &patch, 60, 100, true);
        lfo_reset(&mut lfo, &patch);
        lfo_key(&mut lfo);
        let lv = lfo_sample(&mut lfo);
        let ld = lfo_delay_ramp(&mut lfo);
        let alg = patch[134] as u32;
        let fb = patch[135] as i32;
        let dt = [0i32; 6];
        let mut out = [0i32; 32];
        assert!(note_compute_block(
            &mut note, &patch, &mut out, lv, ld, 60 * 16, 0, alg, fb, &dt, 0
        ));
        let peak = out.iter().map(|x| x.abs()).max().unwrap_or(0);
        assert!(peak > 100, "peak {peak}");
    }
}
