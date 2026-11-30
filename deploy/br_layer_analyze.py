#!/usr/bin/env python3
"""Score chord layering vs flip-flop on a `--gesture layer` capture.

For each note we band-pass harmonics unique to it (not shared with the
other note), take the Hilbert envelope, and compare:

* ``wobble``  — std of the envelope in dB (how much a note's level swings)
* ``anticorr`` — correlation of C vs G envelopes in the 2-note section;
  strongly negative means the notes take turns (flip-flop / capture).

Usage::
    python deploy/br_layer_analyze.py cap1.wav [cap2.wav ...]
"""

from __future__ import annotations

import sys
import wave

import numpy as np
from scipy.signal import butter, hilbert, sosfiltfilt

C3 = 130.81
G3 = 196.00
# Harmonics of C3 / G3 that do not land within ~4 % of the other note's series.
C_HARM = [1, 2, 4, 5]
G_HARM = [1, 3, 5, 7]


def load(path: str) -> tuple[np.ndarray, int]:
    with wave.open(path, "rb") as w:
        sr = w.getframerate()
        ch = w.getnchannels()
        raw = np.frombuffer(w.readframes(w.getnframes()), dtype=np.int16)
    x = raw.astype(np.float32) / 32768.0
    if ch > 1:
        x = x.reshape(-1, ch).mean(axis=1)
    return x, sr


def onset(x: np.ndarray, sr: int) -> int:
    win = int(0.01 * sr)
    env = np.sqrt(np.convolve(x * x, np.ones(win) / win, mode="same"))
    floor = np.median(env[: int(0.3 * sr)]) + 1e-5
    idx = np.argmax(env > max(floor * 8.0, 0.01))
    return int(idx)


def band_env(x: np.ndarray, sr: int, f0: float, harms: list[int]) -> np.ndarray:
    total = np.zeros_like(x)
    for h in harms:
        fc = f0 * h
        bw = max(8.0, fc * 0.035)
        sos = butter(4, [fc - bw, fc + bw], btype="band", fs=sr, output="sos")
        total += np.abs(hilbert(sosfiltfilt(sos, x))) ** 2
    env = np.sqrt(total)
    # 5 ms smoothing: keep fast (10–50 Hz) flip-flop, drop carrier ripple.
    win = int(0.005 * sr)
    return np.convolve(env, np.ones(win) / win, mode="same")


def seg(x: np.ndarray, sr: int, t0: int, a: float, b: float) -> np.ndarray:
    return x[t0 + int(a * sr) : t0 + int(b * sr)]


def db(e: np.ndarray) -> np.ndarray:
    return 20.0 * np.log10(e + 1e-6)


def report(path: str) -> dict:
    x, sr = load(path)
    t0 = onset(x, sr)
    ec = band_env(x, sr, C3, C_HARM)
    eg = band_env(x, sr, G3, G_HARM)
    # Skip attack: windows sit in the sustained part of each segment.
    solo_c = seg(ec, sr, t0, 1.5, 2.9)
    solo_g = seg(eg, sr, t0, 5.0, 6.4)
    duo_c = seg(ec, sr, t0, 8.5, 10.9)
    duo_g = seg(eg, sr, t0, 8.5, 10.9)
    tri_c = seg(ec, sr, t0, 13.5, 16.4)
    tri_g = seg(eg, sr, t0, 13.5, 16.4)
    out = {
        "file": path,
        "onset_s": round(t0 / sr, 3),
        "solo_c_wobble_db": float(np.std(db(solo_c))),
        "solo_g_wobble_db": float(np.std(db(solo_g))),
        "duo_c_wobble_db": float(np.std(db(duo_c))),
        "duo_g_wobble_db": float(np.std(db(duo_g))),
        "duo_level_c_vs_solo_db": float(np.mean(db(duo_c)) - np.mean(db(solo_c))),
        "duo_level_g_vs_solo_db": float(np.mean(db(duo_g)) - np.mean(db(solo_g))),
        "duo_anticorr": float(np.corrcoef(db(duo_c), db(duo_g))[0, 1]),
        "tri_c_wobble_db": float(np.std(db(tri_c))),
        "tri_g_wobble_db": float(np.std(db(tri_g))),
        "tri_anticorr": float(np.corrcoef(db(tri_c), db(tri_g))[0, 1]),
    }
    return out


def main() -> int:
    for p in sys.argv[1:]:
        r = report(p)
        print(r["file"])
        for k, v in r.items():
            if k != "file":
                print(f"  {k:26s} {v:+.3f}" if isinstance(v, float) else f"  {k}: {v}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
