//! Yamaha DX7 voice SysEx (128-byte packed payload).

use super::patch::{pack_155_to_128, unpack_128_to_155, DX7_PACKED_BYTES, DX7_PATCH_BYTES};

pub const DX7_VOICE_SYSEX_HDR: [u8; 5] = [0x43, 0x00, 0x09, 0x20, 0x00];

pub fn sysex_checksum(data: &[u8]) -> u8 {
    let sum: u32 = data.iter().map(|&b| u32::from(b)).sum();
    ((128 - (sum & 0x7f)) & 0x7f) as u8
}

/// Build a single-voice dump (`F0 43 00 09 20 00` + 128 bytes + checksum + `F7`).
pub fn encode_voice_sysex(packed: &[u8; DX7_PACKED_BYTES]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(8 + 128);
    msg.push(0xf0);
    msg.extend_from_slice(&DX7_VOICE_SYSEX_HDR);
    msg.extend_from_slice(packed);
    msg.push(sysex_checksum(packed));
    msg.push(0xf7);
    msg
}

pub fn encode_voice_from_155(patch155: &[u8]) -> Vec<u8> {
    let packed = pack_155_to_128(patch155);
    encode_voice_sysex(&packed)
}

/// Parse a voice dump. Accepts optional outer `F0`/`F7`.
pub fn decode_voice_sysex(msg: &[u8]) -> Result<[u8; DX7_PACKED_BYTES], &'static str> {
    let body = if msg.first() == Some(&0xf0) {
        &msg[1..]
    } else {
        msg
    };
    let end = body.iter().position(|&b| b == 0xf7).unwrap_or(body.len());
    let body = &body[..end];
    if body.len() < DX7_VOICE_SYSEX_HDR.len() + DX7_PACKED_BYTES + 1 {
        return Err("sysex too short");
    }
    if body[..DX7_VOICE_SYSEX_HDR.len()] != DX7_VOICE_SYSEX_HDR {
        return Err("bad header");
    }
    let off = DX7_VOICE_SYSEX_HDR.len();
    let mut packed = [0u8; DX7_PACKED_BYTES];
    packed.copy_from_slice(&body[off..off + DX7_PACKED_BYTES]);
    let chk = body[off + DX7_PACKED_BYTES];
    if chk != sysex_checksum(&packed) {
        return Err("bad checksum");
    }
    Ok(packed)
}

pub fn unpack_sysex_to_155(msg: &[u8]) -> Result<[u8; DX7_PATCH_BYTES], &'static str> {
    let packed = decode_voice_sysex(msg)?;
    let mut out = [0u8; DX7_PATCH_BYTES];
    unpack_128_to_155(&packed, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::patch::algorithm;
    use dx7_msfa_sys::{factory_packed, DX7_PATCH_SIZE};

    #[test]
    fn factory_packed_roundtrip_sysex() {
        let packed = factory_packed(0);
        let msg = encode_voice_sysex(&packed);
        let back = decode_voice_sysex(&msg).expect("decode");
        assert_eq!(back, packed);
        let mut a = [0u8; DX7_PATCH_SIZE];
        let mut b = [0u8; DX7_PATCH_SIZE];
        unpack_128_to_155(&packed, &mut a);
        unpack_128_to_155(&back, &mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn pack_unpack_155_roundtrip_via_sysex() {
        let packed = factory_packed(0);
        let mut patch = [0u8; DX7_PATCH_BYTES];
        unpack_128_to_155(&packed, &mut patch);
        let repack = pack_155_to_128(&patch);
        let msg = encode_voice_sysex(&repack);
        let decoded = decode_voice_sysex(&msg).unwrap();
        let mut round = [0u8; DX7_PATCH_BYTES];
        unpack_128_to_155(&decoded, &mut round);
        assert_eq!(algorithm(&patch), algorithm(&round));
        assert_eq!(patch[145..155], round[145..155]);
    }
}