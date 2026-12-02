#!/usr/bin/env python3
"""Bake MIT KEMAR compact HRTFs into jambox-core static FIR tables.

Source: https://sound.media.mit.edu/resources/KEMAR/compact.zip
Copyright 1994 MIT Media Laboratory — cite Gardner & Martin when used.

Run from repo root:
  python3 scripts/build_kemar_hrtf.py [--kemar-dir PATH] [--out PATH]

If --kemar-dir is omitted, downloads compact.zip into a temp directory.
"""

from __future__ import annotations

import argparse
import math
import re
import struct
import tempfile
import urllib.request
import wave
import zipfile
from pathlib import Path

KEMAR_URL = "https://sound.media.mit.edu/resources/KEMAR/compact.zip"
OUT_DEFAULT = Path("crates/jambox-core/src/kemar_hrtf_data.rs")

# Coarse grid for Pi-friendly lookup + bilinear interpolation.
ELEVATIONS = [-40, -20, 0, 20, 40, 60, 90]
AZIMUTHS = [0, 30, 60, 90, 120, 150, 180]
TAP_LEN = 64
TARGET_SR = 48_000
SOURCE_SR = 44_100


def read_stereo_wav(path: Path) -> tuple[list[float], list[float]]:
    with wave.open(str(path), "rb") as w:
        if w.getnchannels() != 2:
            raise ValueError(f"expected stereo WAV: {path}")
        n = w.getnframes()
        raw = w.readframes(n)
        if w.getsampwidth() == 2:
            ints = struct.unpack(f"<{n * 2}h", raw)
            l = [x / 32768.0 for x in ints[0::2]]
            r = [x / 32768.0 for x in ints[1::2]]
        elif w.getsampwidth() == 3:
            # 24-bit little-endian
            l, r = [], []
            for i in range(n):
                off = i * 6
                bl = raw[off : off + 3]
                br = raw[off + 3 : off + 6]
                il = int.from_bytes(bl, "little", signed=True)
                ir = int.from_bytes(br, "little", signed=True)
                l.append(il / 8388608.0)
                r.append(ir / 8388608.0)
        else:
            raise ValueError(f"unsupported sample width in {path}")
        return l, r


def resample_linear(samples: list[float], src_sr: float, dst_sr: float) -> list[float]:
    if abs(src_sr - dst_sr) < 1.0:
        return samples
    ratio = dst_sr / src_sr
    out_len = max(1, int(round(len(samples) * ratio)))
    out: list[float] = []
    for i in range(out_len):
        src = i / ratio
        i0 = int(math.floor(src))
        i1 = min(i0 + 1, len(samples) - 1)
        frac = src - i0
        out.append(samples[i0] * (1.0 - frac) + samples[i1] * frac)
    return out


def window_truncate(samples: list[float], taps: int) -> list[float]:
    out = samples[:taps]
    if len(out) < taps:
        out.extend([0.0] * (taps - len(out)))
    # Hann on tail to tame truncation buzz when coefficients move.
    for i in range(taps):
        w = 0.5 * (1.0 - math.cos(2.0 * math.pi * i / max(taps - 1, 1)))
        out[i] *= w
    peak = max(max(abs(x) for x in out), 1e-9)
    return [x / peak for x in out]


def elevation_dir(root: Path, elev: int) -> Path:
    return root / f"elev{elev}"


def available_azimuths(root: Path, elev: int) -> list[int]:
    folder = elevation_dir(root, elev)
    if not folder.is_dir():
        return []
    elev_s = str(elev)
    pat = re.compile(rf"^H{re.escape(elev_s)}e(\d+)a\.wav$")
    out: list[int] = []
    for p in folder.glob("H*.wav"):
        m = pat.match(p.name)
        if m:
            out.append(int(m.group(1)))
    return sorted(out)


def find_wav(root: Path, elev: int, az: int) -> Path:
    folder = elevation_dir(root, elev)
    name = f"H{elev}e{az:03}a.wav"
    p = folder / name
    if p.is_file():
        return p
    avail = available_azimuths(root, elev)
    if not avail:
        raise FileNotFoundError(f"no HRTF files for elevation {elev}")
    nearest = min(avail, key=lambda a: abs(a - az))
    p = folder / f"H{elev}e{nearest:03}a.wav"
    if p.is_file():
        return p
    raise FileNotFoundError(f"missing KEMAR elev={elev} az={az}")


def load_hrtf(root: Path, elev: int, az: int) -> tuple[list[float], list[float]]:
    path = find_wav(root, elev, az)
    l, r = read_stereo_wav(path)
    l = window_truncate(resample_linear(l, SOURCE_SR, TARGET_SR), TAP_LEN)
    r = window_truncate(resample_linear(r, SOURCE_SR, TARGET_SR), TAP_LEN)
    return l, r


def mirror_for_left(az: int, l: list[float], r: list[float]) -> tuple[list[float], list[float]]:
    """Map left-hemisphere angles using front-half measurements + L/R swap."""
    if az <= 180:
        return l, r
    # compact only has 0..180; left side uses mirrored azimuth
    return r, l


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--kemar-dir", type=Path)
    parser.add_argument("--out", type=Path, default=OUT_DEFAULT)
    args = parser.parse_args()

    root = args.kemar_dir
    if root is None:
        tmp = Path(tempfile.mkdtemp(prefix="kemar_"))
        zpath = tmp / "compact.zip"
        print(f"Downloading {KEMAR_URL} ...")
        urllib.request.urlretrieve(KEMAR_URL, zpath)
        with zipfile.ZipFile(zpath) as zf:
            zf.extractall(tmp)
        root = tmp

    pairs: list[tuple[int, int, list[float], list[float]]] = []
    for elev in ELEVATIONS:
        for az in AZIMUTHS:
            l, r = load_hrtf(root, elev, az)
            pairs.append((elev, az, l, r))

    lines: list[str] = []
    lines.append("//! MIT KEMAR compact HRTF FIR tables — generated by `scripts/build_kemar_hrtf.py`.")
    lines.append("//!")
    lines.append("//! Source: https://sound.media.mit.edu/resources/KEMAR/compact.zip")
    lines.append("//! Copyright 1994 MIT Media Laboratory. Authors must be cited in research/commercial use.")
    lines.append("//! Gardner & Martin, *HRTF Measurements of a KEMAR Dummy-Head Microphone*, MIT Media Lab, 1994.")
    lines.append("")
    lines.append(f"pub const KEMAR_HRTF_SR: f32 = {TARGET_SR}.0;")
    lines.append(f"pub const KEMAR_HRTF_TAPS: usize = {TAP_LEN};")
    lines.append(f"pub const KEMAR_ELEVATIONS: [i16; {len(ELEVATIONS)}] = {ELEVATIONS};")
    lines.append(f"pub const KEMAR_AZIMUTHS: [i16; {len(AZIMUTHS)}] = {AZIMUTHS};")
    lines.append("")
    lines.append("/// Left-ear FIR for each (elevation, azimuth) grid point.")
    lines.append(
        f"pub static KEMAR_HRTF_L: [[f32; KEMAR_HRTF_TAPS]; {len(pairs)}] = ["
    )
    for elev, az, l, _ in pairs:
        coef = ", ".join(f"{x:.8e}" for x in l)
        lines.append(f"    // elev {elev}°, az {az}°")
        lines.append(f"    [{coef}],")
    lines.append("];")
    lines.append("")
    lines.append("/// Right-ear FIR for each (elevation, azimuth) grid point.")
    lines.append(
        f"pub static KEMAR_HRTF_R: [[f32; KEMAR_HRTF_TAPS]; {len(pairs)}] = ["
    )
    for elev, az, _, r in pairs:
        coef = ", ".join(f"{x:.8e}" for x in r)
        lines.append(f"    // elev {elev}°, az {az}°")
        lines.append(f"    [{coef}],")
    lines.append("];")
    lines.append("")
    lines.append("/// Grid index: `elev_index * KEMAR_AZIMUTHS.len() + az_index`.")
    lines.append("#[allow(dead_code)]")
    lines.append("pub const KEMAR_HRTF_GRID: &str = \"elev×az\";")

    out_path = args.out
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"Wrote {out_path} ({len(pairs)} HRIR pairs, {TAP_LEN} taps @ {TARGET_SR} Hz)")


if __name__ == "__main__":
    main()