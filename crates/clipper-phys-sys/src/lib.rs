//! FFI to Clipper `phys_dsp.c` + `phys_symp.c` (DaisySP / Rings fixed-point, MIT).
//!
//! Sized from the amalgam on the host; keep in sync with `c_phys/phys_amalg.c`.

#![allow(non_camel_case_types)]

pub const PX_MODAL_SIZE: usize = 116;
pub const PX_STRING_SIZE: usize = 2656;
pub const PX_SYMP_SIZE: usize = 4292;
pub const PX_MODAL_BLK_SIZE: usize = 228;
pub const PX_STRING_BLK_SIZE: usize = 56;
pub const PX_NSYMP: usize = 3;

extern "C" {
    pub fn clipper_px_modal_sizeof() -> usize;
    pub fn clipper_px_string_sizeof() -> usize;
    pub fn clipper_px_symp_sizeof() -> usize;
    pub fn clipper_px_modal_blk_sizeof() -> usize;
    pub fn clipper_px_string_blk_sizeof() -> usize;

    pub fn clipper_px_modal_reset(m: *mut u8, seed: u32);
    pub fn clipper_px_string_reset(s: *mut u8, seed: u32);
    pub fn clipper_px_symp_reset(y: *mut u8, seed: u32);
    pub fn clipper_px_modal_trig(m: *mut u8);
    pub fn clipper_px_string_trig(s: *mut u8);

    pub fn clipper_px_modal_block(
        b: *mut u8,
        m: *mut u8,
        f0: u32,
        structure: i32,
        brightness: i32,
        damping: i32,
        accent: i32,
        pos: i32,
        bow: i32,
    );
    pub fn clipper_px_memb_block(
        b: *mut u8,
        m: *mut u8,
        f0: u32,
        harm: i32,
        brightness: i32,
        damping: i32,
        accent: i32,
        pos: i32,
        bend: i32,
    );
    pub fn clipper_px_modal_run(
        b: *const u8,
        m: *mut u8,
        out: *mut i32,
        aux: *mut i32,
        n: u32,
    );
    pub fn clipper_px_string_block(
        b: *mut u8,
        s: *mut u8,
        f0: u32,
        structure: i32,
        brightness: i32,
        damping: i32,
        accent: i32,
        bow: i32,
        pos: i32,
    );
    pub fn clipper_px_string_excite(b: *const u8, s: *mut u8, aux: *mut i32, n: u32);
    pub fn clipper_px_string_run(
        b: *const u8,
        s: *mut u8,
        inp: *const i32,
        out: *mut i32,
        n: u32,
    );
    pub fn clipper_px_symp_block(
        y: *mut u8,
        f: *const u32,
        brightness: i32,
        damping: i32,
        amount: i32,
    );
    pub fn clipper_px_symp_run(y: *mut u8, inp: *const i32, out: *mut i32, n: u32);
    pub fn clipper_px_m(a: i32, b: i32, sh: i32) -> i32;
}

/// Safe wrappers (unsafe confined to this crate).
pub fn modal_reset(buf: &mut [u8], seed: u32) {
    assert!(buf.len() >= PX_MODAL_SIZE);
    unsafe { clipper_px_modal_reset(buf.as_mut_ptr(), seed) }
}
pub fn string_reset(buf: &mut [u8], seed: u32) {
    assert!(buf.len() >= PX_STRING_SIZE);
    unsafe { clipper_px_string_reset(buf.as_mut_ptr(), seed) }
}
pub fn symp_reset(buf: &mut [u8], seed: u32) {
    assert!(buf.len() >= PX_SYMP_SIZE);
    unsafe { clipper_px_symp_reset(buf.as_mut_ptr(), seed) }
}
pub fn modal_trig(buf: &mut [u8]) {
    unsafe { clipper_px_modal_trig(buf.as_mut_ptr()) }
}
pub fn string_trig(buf: &mut [u8]) {
    unsafe { clipper_px_string_trig(buf.as_mut_ptr()) }
}

pub fn modal_block(
    blk: &mut [u8],
    st: &mut [u8],
    f0: u32,
    structure: i32,
    brightness: i32,
    damping: i32,
    accent: i32,
    pos: i32,
    bow: i32,
) {
    unsafe {
        clipper_px_modal_block(
            blk.as_mut_ptr(),
            st.as_mut_ptr(),
            f0,
            structure,
            brightness,
            damping,
            accent,
            pos,
            bow,
        )
    }
}

pub fn memb_block(
    blk: &mut [u8],
    st: &mut [u8],
    f0: u32,
    harm: i32,
    brightness: i32,
    damping: i32,
    accent: i32,
    pos: i32,
    bend: i32,
) {
    unsafe {
        clipper_px_memb_block(
            blk.as_mut_ptr(),
            st.as_mut_ptr(),
            f0,
            harm,
            brightness,
            damping,
            accent,
            pos,
            bend,
        )
    }
}

pub fn modal_run(blk: &[u8], st: &mut [u8], out: &mut [i32], aux: &mut [i32], n: u32) {
    unsafe {
        clipper_px_modal_run(
            blk.as_ptr(),
            st.as_mut_ptr(),
            out.as_mut_ptr(),
            aux.as_mut_ptr(),
            n,
        )
    }
}

pub fn string_block(
    blk: &mut [u8],
    st: &mut [u8],
    f0: u32,
    structure: i32,
    brightness: i32,
    damping: i32,
    accent: i32,
    bow: i32,
    pos: i32,
) {
    unsafe {
        clipper_px_string_block(
            blk.as_mut_ptr(),
            st.as_mut_ptr(),
            f0,
            structure,
            brightness,
            damping,
            accent,
            bow,
            pos,
        )
    }
}

pub fn string_excite(blk: &[u8], st: &mut [u8], aux: &mut [i32], n: u32) {
    unsafe { clipper_px_string_excite(blk.as_ptr(), st.as_mut_ptr(), aux.as_mut_ptr(), n) }
}

pub fn string_run(blk: &[u8], st: &mut [u8], inp: &[i32], out: &mut [i32], n: u32) {
    unsafe {
        clipper_px_string_run(
            blk.as_ptr(),
            st.as_mut_ptr(),
            inp.as_ptr(),
            out.as_mut_ptr(),
            n,
        )
    }
}

pub fn symp_block(st: &mut [u8], f: &[u32; PX_NSYMP], brightness: i32, damping: i32, amount: i32) {
    unsafe { clipper_px_symp_block(st.as_mut_ptr(), f.as_ptr(), brightness, damping, amount) }
}

pub fn symp_run(st: &mut [u8], inp: &[i32], out: &mut [i32], n: u32) {
    unsafe { clipper_px_symp_run(st.as_mut_ptr(), inp.as_ptr(), out.as_mut_ptr(), n) }
}

pub fn px_m(a: i32, b: i32, sh: i32) -> i32 {
    unsafe { clipper_px_m(a, b, sh) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_match() {
        unsafe {
            assert_eq!(clipper_px_modal_sizeof(), PX_MODAL_SIZE);
            assert_eq!(clipper_px_string_sizeof(), PX_STRING_SIZE);
            assert_eq!(clipper_px_symp_sizeof(), PX_SYMP_SIZE);
            assert_eq!(clipper_px_modal_blk_sizeof(), PX_MODAL_BLK_SIZE);
            assert_eq!(clipper_px_string_blk_sizeof(), PX_STRING_BLK_SIZE);
        }
    }
}
