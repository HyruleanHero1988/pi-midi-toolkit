//! DX7 single-voice patch layout (155 bytes, msfa / Dexed order).

/// Voice parameters (155 bytes + trailing NUL written by the msfa unpack).
pub const DX7_PATCH_BYTES: usize = dx7_msfa_sys::DX7_PATCH_SIZE;
pub const DX7_PACKED_BYTES: usize = 128;
pub const DX7_OP_COUNT: usize = 6;
pub const DX7_FACTORY_COUNT: usize = 8;

pub const OP_R1: usize = 0;
pub const OP_L1: usize = 4;
pub const OP_BP: usize = 8;
pub const OP_LD: usize = 9;
pub const OP_RD: usize = 10;
pub const OP_LC: usize = 11;
pub const OP_RC: usize = 12;
pub const OP_RS: usize = 13;
pub const OP_AMS: usize = 14;
pub const OP_KVS: usize = 15;
pub const OP_OL: usize = 16;
pub const OP_MODE: usize = 17;
pub const OP_FC: usize = 18;
pub const OP_FF: usize = 19;
pub const OP_DET: usize = 20;
pub const OP_STRIDE: usize = 21;

pub const VOICE_PR1: usize = 126;
pub const VOICE_ALG: usize = 134;
pub const VOICE_FB: usize = 135;
pub const VOICE_OKS: usize = 136;
pub const VOICE_LFS: usize = 137;
pub const VOICE_LKS: usize = 141;
pub const VOICE_LFW: usize = 142;
pub const VOICE_LPMS: usize = 143;
pub const VOICE_TRNSP: usize = 144;
pub const VOICE_NAME: usize = 145;

pub const OP_NAMES: [&str; DX7_OP_COUNT] = ["6", "5", "4", "3", "2", "1"];
pub const OP_COLORS: [u32; DX7_OP_COUNT] = [0xcc241d, 0xfe8019, 0xd79921, 0x8ec07c, 0x458588, 0xb16286];

pub fn op_base(op: usize) -> usize {
    debug_assert!(op < DX7_OP_COUNT);
    op * OP_STRIDE
}

pub fn algorithm(patch: &[u8]) -> u8 {
    patch.get(VOICE_ALG).copied().unwrap_or(0) & 31
}

pub fn feedback(patch: &[u8]) -> u8 {
    patch.get(VOICE_FB).copied().unwrap_or(0) & 7
}

pub fn patch_name(patch: &[u8]) -> String {
    let mut out = String::with_capacity(10);
    for i in 0..10 {
        let b = patch.get(VOICE_NAME + i).copied().unwrap_or(b' ');
        let c = if (32..127).contains(&b) { b as char } else { ' ' };
        out.push(c);
    }
    out.trim().to_string()
}

pub fn set_patch_name(patch: &mut [u8], name: &str) {
    let bytes = name.as_bytes();
    for i in 0..10 {
        let c = bytes.get(i).copied().unwrap_or(b' ');
        patch[VOICE_NAME + i] = if (32..127).contains(&c) { c } else { b' ' };
    }
}

/// Pack 155-byte internal voice into 128-byte cartridge / sysex payload.
pub fn pack_155_to_128(patch: &[u8]) -> [u8; DX7_PACKED_BYTES] {
    let mut b = [0u8; DX7_PACKED_BYTES];
    for k in 0..DX7_OP_COUNT {
        let d = op_base(k);
        let o = k * 17;
        for i in 0..11 {
            b[o + i] = patch[d + i] & 0x7f;
        }
        b[o + 11] = (patch[d + OP_LC] & 3) | ((patch[d + OP_RC] & 3) << 2);
        b[o + 12] = (patch[d + OP_RS] & 7) | ((patch[d + OP_DET] & 15) << 3);
        b[o + 13] = (patch[d + OP_AMS] & 3) | ((patch[d + OP_KVS] & 7) << 2);
        b[o + 14] = patch[d + OP_OL] & 0x7f;
        b[o + 15] = (patch[d + OP_MODE] & 1) | ((patch[d + OP_FC] & 31) << 1);
        b[o + 16] = patch[d + OP_FF] & 0x7f;
    }
    for i in 0..9 {
        b[102 + i] = patch[VOICE_PR1 + i] & 0x7f;
    }
    // VMEM byte 110 is algorithm (index 8 of the pitch-EG / voice block).
    debug_assert_eq!(VOICE_PR1 + 8, VOICE_ALG);
    b[110] = patch[VOICE_ALG] & 31;
    b[111] = (patch[VOICE_FB] & 7) | ((patch[VOICE_OKS] & 1) << 3);
    for i in 0..4 {
        b[112 + i] = patch[VOICE_LFS + i] & 0x7f;
    }
    b[116] = (patch[VOICE_LKS] & 1)
        | ((patch[VOICE_LFW] & 7) << 1)
        | ((patch[VOICE_LPMS] & 7) << 4);
    b[117] = patch[VOICE_TRNSP] & 0x7f;
    for i in 0..10 {
        b[118 + i] = patch[VOICE_NAME + i] & 0x7f;
    }
    b
}

#[cfg(test)]
mod pack_tests {
    use super::*;
    use dx7_msfa_sys::factory_packed;

    #[test]
    fn vmem_byte_110_is_algorithm() {
        let packed = factory_packed(0);
        let mut patch = [0u8; DX7_PATCH_BYTES];
        unpack_128_to_155(&packed, &mut patch);
        patch[VOICE_ALG] = 22;
        let out = pack_155_to_128(&patch);
        assert_eq!(out[110] & 31, 22);
        let mut again = [0u8; DX7_PATCH_BYTES];
        unpack_128_to_155(&out, &mut again);
        assert_eq!(again[VOICE_ALG] & 31, 22);
    }
}

pub fn unpack_128_to_155(packed: &[u8; DX7_PACKED_BYTES], out: &mut [u8]) {
    dx7_msfa_sys::unpack(packed, out);
}