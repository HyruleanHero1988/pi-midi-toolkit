#!/usr/bin/env python3
"""Compare BR USB captures to CS-80 ref windows (~1:00) and emit scores + spectrograms."""

from __future__ import annotations

import json
import wave
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np
from scipy import signal

STORE = Path(
    r"C:\Users\Raymond\AppData\Local\Cursor\AgentStores\cursor_agent_stores"
    r"\bc-8370cf18-53d7-4951-a156-51faf25ceb68\files\media\cs80-ref"
)


def read_wav(path: Path) -> tuple[np.ndarray, int]:
    with wave.open(str(path), "rb") as w:
        sr = w.getframerate()
        ch = w.getnchannels()
        n = w.getnframes()
        raw = w.readframes(n)
    data = np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
    if ch > 1:
        data = data.reshape(-1, ch)
    else:
        data = data.reshape(-1, 1)
    return data, sr


def mono(x: np.ndarray) -> np.ndarray:
    return x.mean(axis=1) if x.ndim == 2 else x


def normalize(x: np.ndarray) -> np.ndarray:
    peak = np.max(np.abs(x)) + 1e-12
    return x / peak


def features(x: np.ndarray, sr: int) -> dict:
    y = normalize(mono(x))
    # Focus mid body after onset
    if len(y) > sr * 2:
        y = y[int(0.5 * sr) : int(min(len(y), 12 * sr))]
    # Spectral centroid / rolloff / flatness over frames
    nper = 2048
    nover = 1024
    f, t, z = signal.stft(y, fs=sr, nperseg=nper, noverlap=nover)
    mag = np.abs(z) + 1e-12
    freqs = f[:, None]
    centroid = np.sum(freqs * mag, axis=0) / np.sum(mag, axis=0)
    cum = np.cumsum(mag, axis=0)
    total = cum[-1] + 1e-12
    rolloff = np.array(
        [freqs[np.searchsorted(cum[:, i] / total[i], 0.85), 0] for i in range(mag.shape[1])]
    )
    geo = np.exp(np.mean(np.log(mag), axis=0))
    arith = np.mean(mag, axis=0)
    flatness = geo / (arith + 1e-12)
    # HF ratio (brightness proxy) 2–8 kHz vs 100–800 Hz
    band = lambda lo, hi: np.mean(mag[(f >= lo) & (f < hi)], axis=0)
    low = band(80, 400)
    mid = band(400, 2000)
    high = band(2000, 8000)
    # Amp envelope (slow)
    env = np.abs(signal.hilbert(y))
    env_s = signal.savgol_filter(env, min(len(env) // 20 * 2 + 1, 4001) | 1, 3)
    attack = float(np.argmax(env_s > 0.2 * env_s.max()) / sr) if env_s.max() > 0 else 0.0
    # Stereo width if available
    width = 0.0
    if x.ndim == 2 and x.shape[1] >= 2:
        l, r = normalize(x[:, 0]), normalize(x[:, 1])
        n = min(len(l), len(r))
        corr = np.corrcoef(l[:n], r[:n])[0, 1]
        width = float(1.0 - max(-1.0, min(1.0, corr)))
    return {
        "centroid_hz": float(np.median(centroid)),
        "rolloff_hz": float(np.median(rolloff)),
        "flatness": float(np.median(flatness)),
        "low_energy": float(np.median(low)),
        "mid_energy": float(np.median(mid)),
        "high_energy": float(np.median(high)),
        "brightness": float(np.median(high) / (np.median(low) + 1e-12)),
        "attack_s": attack,
        "width": width,
        "rms": float(np.sqrt(np.mean(y**2))),
    }


def score_pair(ref: dict, cap: dict) -> dict:
    """Heuristic 0–100 fidelity for CS-80-like timbre/gesture (not mix match)."""

    def close(a, b, scale):
        return float(np.exp(-abs(np.log((a + 1e-9) / (b + 1e-9))) / scale))

    dims = {
        "centroid": close(ref["centroid_hz"], cap["centroid_hz"], 0.55),
        "rolloff": close(ref["rolloff_hz"], cap["rolloff_hz"], 0.65),
        "brightness": close(ref["brightness"], cap["brightness"], 0.8),
        "flatness": 1.0 - min(1.0, abs(ref["flatness"] - cap["flatness"]) / 0.25),
        "width": 1.0 - min(1.0, abs(ref["width"] - cap["width"]) / 0.7),
        "attack": 1.0 - min(1.0, abs(ref["attack_s"] - cap["attack_s"]) / 1.5),
        "low_mid_balance": close(
            (ref["low_energy"] + 1e-12) / (ref["mid_energy"] + 1e-12),
            (cap["low_energy"] + 1e-12) / (cap["mid_energy"] + 1e-12),
            0.7,
        ),
    }
    # Weight toward timbre dims that matter for CS-80 pad/brass character
    weights = {
        "centroid": 0.18,
        "rolloff": 0.14,
        "brightness": 0.16,
        "flatness": 0.12,
        "width": 0.12,
        "attack": 0.14,
        "low_mid_balance": 0.14,
    }
    total = sum(dims[k] * weights[k] for k in weights) * 100.0
    return {"score": round(total, 1), "dims": {k: round(v, 3) for k, v in dims.items()}}


def spectrogram(path: Path, out_png: Path, title: str, max_sec: float = 12.0) -> None:
    x, sr = read_wav(path)
    y = normalize(mono(x))
    y = y[: int(max_sec * sr)]
    f, t, z = signal.spectrogram(y, fs=sr, nperseg=2048, noverlap=1536)
    mag = 20 * np.log10(np.abs(z) + 1e-10)
    fig, ax = plt.subplots(figsize=(10, 4))
    ax.pcolormesh(t, f, mag, shading="auto", cmap="magma", vmin=-90, vmax=-10)
    ax.set_ylim(0, 8000)
    ax.set_ylabel("Hz")
    ax.set_xlabel("s")
    ax.set_title(title)
    fig.tight_layout()
    fig.savefig(out_png, dpi=120)
    plt.close(fig)


def main() -> None:
    refs = {
        "flight": STORE / "03-Flight-to-LAPD-ref-55-75s.wav",
        "pilot": STORE / "12-Pilot-ref-55-75s.wav",
    }
    caps = {
        "swell": STORE / "br-capture-swell-pad.wav",
        "roar": STORE / "br-capture-roar-drone.wav",
        "engine": STORE / "br-capture-engine-pad.wav",
    }
    ref_f = {k: features(*read_wav(p)) for k, p in refs.items()}
    cap_f = {k: features(*read_wav(p)) for k, p in caps.items()}

    pairs = [
        ("flight", "swell", "Flight~1:00 vs SWELL pad"),
        ("flight", "engine", "Flight~1:00 vs ENGINE pad"),
        ("pilot", "swell", "Pilot~1:00 vs SWELL pad"),
        ("pilot", "engine", "Pilot~1:00 vs ENGINE pad"),
        ("pilot", "roar", "Pilot~1:00 vs ROAR drone"),
        ("flight", "roar", "Flight~1:00 vs ROAR drone"),
    ]
    results = []
    for rk, ck, label in pairs:
        s = score_pair(ref_f[rk], cap_f[ck])
        results.append({"label": label, "ref": rk, "cap": ck, **s})

    for name, path in {**refs, **caps}.items():
        spectrogram(path, STORE / f"spec-{name}.png", name)

    out = {
        "ref_features": ref_f,
        "cap_features": cap_f,
        "pairs": results,
        "best_per_ref": {
            "flight": max((r for r in results if r["ref"] == "flight"), key=lambda r: r["score"]),
            "pilot": max((r for r in results if r["ref"] == "pilot"), key=lambda r: r["score"]),
        },
    }
    (STORE / "br-fidelity-scores.json").write_text(json.dumps(out, indent=2), encoding="utf-8")
    print(json.dumps(out["best_per_ref"], indent=2))
    for r in results:
        print(f"{r['score']:5.1f}  {r['label']}  {r['dims']}")


if __name__ == "__main__":
    main()
