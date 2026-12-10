//! Yamaha DX7 voice SysEx (128-byte packed payload).

use super::patch::{pack_155_to_128, unpack_128_to_155, DX7_PACKED_BYTES, DX7_PATCH_BYTES};

pub const DX7_VOICE_SYSEX_HDR: [u8; 5] = [0x43, 0x00, 0x09, 0x20, 0x00];
/// 32-voice bulk dump (`F0 43 09 09 20 00 00` + 4096 bytes + checksum + `F7`).
pub const DX7_BANK_SYSEX_HDR: [u8; 7] = [0x43, 0x09, 0x09, 0x20, 0x00, 0x00, 0x00];
pub const DX7_BANK_VOICES: usize = 32;
pub const DX7_BANK_BYTES: usize = DX7_BANK_VOICES * DX7_PACKED_BYTES;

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

pub fn encode_bank_sysex(voices: &[[u8; DX7_PACKED_BYTES]; DX7_BANK_VOICES]) -> Vec<u8> {
    let mut flat = [0u8; DX7_BANK_BYTES];
    for (i, v) in voices.iter().enumerate() {
        flat[i * DX7_PACKED_BYTES..(i + 1) * DX7_PACKED_BYTES].copy_from_slice(v);
    }
    let mut msg = Vec::with_capacity(10 + DX7_BANK_BYTES);
    msg.push(0xf0);
    msg.extend_from_slice(&DX7_BANK_SYSEX_HDR);
    msg.extend_from_slice(&flat);
    msg.push(sysex_checksum(&flat));
    msg.push(0xf7);
    msg
}

pub fn decode_bank_sysex(msg: &[u8]) -> Result<[[u8; DX7_PACKED_BYTES]; DX7_BANK_VOICES], &'static str> {
    let body = if msg.first() == Some(&0xf0) {
        &msg[1..]
    } else {
        msg
    };
    let end = body.iter().position(|&b| b == 0xf7).unwrap_or(body.len());
    let body = &body[..end];
    if body.len() < DX7_BANK_SYSEX_HDR.len() + DX7_BANK_BYTES + 1 {
        return Err("bank sysex too short");
    }
    if body[..DX7_BANK_SYSEX_HDR.len()] != DX7_BANK_SYSEX_HDR {
        return Err("bad bank header");
    }
    let off = DX7_BANK_SYSEX_HDR.len();
    let mut flat = [0u8; DX7_BANK_BYTES];
    flat.copy_from_slice(&body[off..off + DX7_BANK_BYTES]);
    let chk = body[off + DX7_BANK_BYTES];
    if chk != sysex_checksum(&flat) {
        return Err("bad bank checksum");
    }
    let mut out = [[0u8; DX7_PACKED_BYTES]; DX7_BANK_VOICES];
    for i in 0..DX7_BANK_VOICES {
        out[i].copy_from_slice(&flat[i * DX7_PACKED_BYTES..(i + 1) * DX7_PACKED_BYTES]);
    }
    Ok(out)
}

/// Parse a `.syx` blob (single voice or 32-voice bank).
pub enum Dx7SysexPayload {
    Voice([u8; DX7_PACKED_BYTES]),
    Bank([[u8; DX7_PACKED_BYTES]; DX7_BANK_VOICES]),
}

pub fn decode_sysex_file(raw: &[u8]) -> Result<Dx7SysexPayload, &'static str> {
  if let Ok(v) = decode_voice_sysex(raw) {
        return Ok(Dx7SysexPayload::Voice(v));
    }
    if let Ok(b) = decode_bank_sysex(raw) {
        return Ok(Dx7SysexPayload::Bank(b));
    }
    Err("unrecognized dx7 sysex")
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
    fn bank_sysex_roundtrip() {
        let packed = factory_packed(0);
        let mut bank = [[0u8; DX7_PACKED_BYTES]; DX7_BANK_VOICES];
        bank[0] = packed;
        let msg = encode_bank_sysex(&bank);
        let back = decode_bank_sysex(&msg).expect("bank");
        assert_eq!(back[0], packed);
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