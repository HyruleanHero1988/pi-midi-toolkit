//! On-device DX7 `.syx` import/export (`dx7-banks/` under the PIDI data root).

use std::fs;
use std::path::{Path, PathBuf};

use jambox_core::{
    decode_sysex_file, encode_bank_sysex, encode_voice_from_155, pack_155_to_128,
    Dx7SysexPayload, DX7_BANK_VOICES, DX7_PACKED_BYTES, DX7_PATCH_BYTES,
};

pub fn banks_dir() -> PathBuf {
    crate::paths::dx7_banks_dir()
}

pub fn list_syx_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in [banks_dir(), crate::paths::track_library_dir()] {
        let Ok(read) = fs::read_dir(&root) else {
            continue;
        };
        for ent in read.flatten() {
            let path = ent.path();
            if path.extension().and_then(|e| e.to_str()) == Some("syx")
                || path.extension().and_then(|e| e.to_str()) == Some("SYX")
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

pub fn import_syx(path: &Path) -> Result<Dx7SysexPayload, String> {
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    decode_sysex_file(&raw).map_err(|e| e.to_string())
}

pub fn export_voice(path: &Path, patch155: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let msg = encode_voice_from_155(patch155);
    fs::write(path, msg).map_err(|e| e.to_string())
}

pub fn export_bank(path: &Path, voices: &[[u8; DX7_PACKED_BYTES]; DX7_BANK_VOICES]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let msg = encode_bank_sysex(voices);
    fs::write(path, msg).map_err(|e| e.to_string())
}

pub fn packed_from_slice(bytes: &[u8]) -> [u8; DX7_PACKED_BYTES] {
    let mut out = [0u8; DX7_PACKED_BYTES];
    let n = bytes.len().min(DX7_PACKED_BYTES);
    out[..n].copy_from_slice(&bytes[..n]);
    out
}

pub fn bank_from_user_patches(
    current: &[u8; DX7_PATCH_BYTES],
    user: &[(String, Vec<u8>)],
) -> [[u8; DX7_PACKED_BYTES]; DX7_BANK_VOICES] {
    let mut bank = [[0u8; DX7_PACKED_BYTES]; DX7_BANK_VOICES];
    let cur = pack_155_to_128(current);
    bank[0] = cur;
    for (i, (_, packed)) in user.iter().take(DX7_BANK_VOICES - 1).enumerate() {
        bank[i + 1] = packed_from_slice(packed);
    }
    bank
}