#!/usr/bin/env python3
"""Record from Windows USB PnP capture while a Pi BR play script runs.

Usage (from worktree, PowerShell)::
    python deploy/br_usb_record.py --out path.wav --seconds 28 --preset 0 --gesture pad
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import threading
import time
import wave
from pathlib import Path

import numpy as np
import sounddevice as sd

ROOT = Path(__file__).resolve().parents[1]
PI_TALK = ROOT / "deploy" / "pi_talk.py"
PLAY = ROOT / "deploy" / "br_cs80_play.py"


def find_usb_device() -> tuple[int, int]:
    """Return (device_index, sample_rate) for Microphone (USB PnP Audio Device)."""
    # Prefer MME (hostapi 0) — WDM-KS on this box often fails to open.
    candidates: list[tuple[int, int, int]] = []  # score, index, sr
    for i, d in enumerate(sd.query_devices()):
        name = d["name"]
        if d["max_input_channels"] < 1:
            continue
        if "USB PnP" not in name:
            continue
        host = d["hostapi"]
        score = 40 if host == 0 else (30 if host == 1 else (20 if host == 2 else 5))
        candidates.append((score, i, int(d["default_samplerate"])))
    if not candidates:
        raise SystemExit("USB PnP Audio Device not found")
    candidates.sort(reverse=True)
    _, idx, sr = candidates[0]
    return idx, sr


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--seconds", type=float, default=28.0)
    ap.add_argument("--preset", type=int, default=0)
    ap.add_argument("--gesture", default="pad")
    ap.add_argument("--device", type=int, default=-1)
    ap.add_argument("--params", default="", help='BR knob overrides, e.g. "17=0,18=0"')
    ap.add_argument("--engine", default="br", choices=["br", "syn"])
    args = ap.parse_args()

    if args.device >= 0:
        idx = args.device
        sr = int(sd.query_devices(idx)["default_samplerate"])
    else:
        idx, sr = find_usb_device()
    info = sd.query_devices(idx)
    ch = min(2, int(info["max_input_channels"]))
    n = int(args.seconds * sr)
    print(f"device={idx} {info['name']} sr={sr} ch={ch} secs={args.seconds}", flush=True)

    buf: dict[str, np.ndarray] = {}
    err: list[BaseException] = []

    def record() -> None:
        try:
            rec = sd.rec(n, samplerate=sr, channels=ch, device=idx, dtype="float32")
            sd.wait()
            buf["rec"] = rec
        except BaseException as e:  # noqa: BLE001
            err.append(e)

    remote = f"/tmp/br_cs80_play_{args.preset}_{args.gesture}.py"
    put = subprocess.run(
        [sys.executable, str(PI_TALK), "put", str(PLAY), remote],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if put.returncode != 0:
        print(put.stdout, put.stderr, file=sys.stderr)
        raise SystemExit(f"put failed: {put.returncode}")

    t = threading.Thread(target=record, daemon=True)
    t.start()
    time.sleep(0.45)
    # pi_talk py does not forward env; set BR_* on the remote shell.
    remote_cmd = (
        f"BR_PRESET={int(args.preset)} BR_GESTURE={args.gesture} BR_PARAMS='{args.params}' BR_ENGINE={args.engine} "
        f"python3 {remote}; ec=$?; rm -f {remote}; exit $ec"
    )
    play = subprocess.run(
        [sys.executable, str(PI_TALK), "run", "--", remote_cmd],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    print(play.stdout, end="" if play.stdout.endswith("\n") else "\n", flush=True)
    if play.stderr:
        print(play.stderr, file=sys.stderr, flush=True)
    t.join(timeout=args.seconds + 15)
    if err:
        raise SystemExit(f"record failed: {err[0]}")
    if "rec" not in buf:
        raise SystemExit("no audio captured")

    rec = buf["rec"]
    peak = float(np.abs(rec).max())
    rms = float(np.sqrt((rec**2).mean()))
    clip = float((np.abs(rec) >= 0.999).mean())
    print(f"peak={peak:.4f} rms={rms:.4f} clip_frac={clip:.4f}", flush=True)

    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    pcm = (np.clip(rec, -1.0, 1.0) * 32767.0).astype(np.int16)
    with wave.open(str(out), "wb") as w:
        w.setnchannels(ch)
        w.setsampwidth(2)
        w.setframerate(sr)
        w.writeframes(pcm.tobytes())
    print(f"wrote {out} ({out.stat().st_size} bytes) play_exit={play.returncode}", flush=True)
    return 0 if play.returncode == 0 else play.returncode


if __name__ == "__main__":
    raise SystemExit(main())
