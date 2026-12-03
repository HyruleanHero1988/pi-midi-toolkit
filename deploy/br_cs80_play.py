#!/usr/bin/env python3
"""Enable BR on the live engine and play CS-80-like gestures for USB capture.

Run on the Pi via::
    python deploy/pi_talk.py py deploy/br_cs80_play.py

Env:
  BR_PRESET  0=SWELL 1=ROAR 2=ENGINE (default 0)
  BR_GESTURE pad | drone | brass (default pad)
"""

from __future__ import annotations

import json
import os
import socket
import sys
import time

SOCK = os.environ.get("JAMBOX_SOCK", "/tmp/jambox.sock")
PRESET = int(os.environ.get("BR_PRESET", "0"))
GESTURE = os.environ.get("BR_GESTURE", "pad").strip().lower()


class Jam:
    def __init__(self) -> None:
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(5.0)
        self.sock.connect(SOCK)
        self._req({"cmd": "hello", "protocol": 1, "client": "br_cs80", "realtime_owner": False})

    def close(self) -> None:
        try:
            self.sock.close()
        except OSError:
            pass

    def _req(self, obj: dict) -> dict:
        self.sock.sendall((json.dumps(obj) + "\n").encode())
        buf = b""
        while b"\n" not in buf:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise RuntimeError("socket closed")
            buf += chunk
            if len(buf) > 1_000_000:
                raise RuntimeError("oversized reply")
        line, _ = buf.split(b"\n", 1)
        reply = json.loads(line.decode("utf-8", "replace"))
        if isinstance(reply, dict) and "error" in reply:
            raise RuntimeError(f"{obj.get('cmd')}: {reply}")
        return reply

    def synth(self, param: str, value: float) -> None:
        self._req({"cmd": "synth", "param": param, "value": float(value)})

    def note(self, on: bool, note: int, velocity: int = 110, channel: int = 0) -> None:
        if on:
            self._req(
                {
                    "cmd": "note_on",
                    "channel": channel,
                    "note": int(note),
                    "velocity": int(velocity),
                }
            )
        else:
            self._req({"cmd": "note_off", "channel": channel, "note": int(note)})

    def status(self) -> dict:
        return self._req({"cmd": "status"})


def enable_br(j: Jam, preset: int) -> None:
    j.synth("fm_enable", 0.0)
    j.synth("br_enable", 1.0)
    j.synth("br_preset", float(preset % 3))
    # Soften a touch so USB capture has headroom (LEVEL is last OSC param index 7).
    # pack = index + unit*0.01 → 7.0075 ≈ LEVEL 0.75
    j.synth("br_param", 7.0 + 0.75 * 0.01)
    # BR_PARAMS="17=0,18=0.2" → per-capture knob overrides (index=unit).
    for item in filter(None, os.environ.get("BR_PARAMS", "").split(",")):
        idx, unit = item.split("=")
        j.synth("br_param", int(idx) + max(0.0, min(1.0, float(unit))) * 0.01)


def hold_chord(j: Jam, notes: list[int], hold: float, velocity: int = 105) -> None:
    for n in notes:
        j.note(True, n, velocity)
        time.sleep(0.04)
    time.sleep(hold)
    for n in reversed(notes):
        j.note(False, n)
        time.sleep(0.03)
    # Let release sing
    time.sleep(min(2.5, hold * 0.35))


def play_pad(j: Jam) -> None:
    """Slow blooming brass/pad chords — Flight-to-LAPD / Pilot territory."""
    # Mid-low CS-80 register; staggered entries mimic filter/amp swell.
    hold_chord(j, [48, 55, 60], 4.5, 100)  # C3 G3 C4
    hold_chord(j, [45, 52, 57, 64], 5.0, 95)  # A2 E3 A3 E4
    hold_chord(j, [43, 50, 55, 62], 5.5, 100)  # G2 D3 G3 D4
    hold_chord(j, [48, 52, 55, 60], 6.0, 90)  # C major soft close


def play_drone(j: Jam) -> None:
    """ROAR-style few-note oppressive low hold."""
    hold_chord(j, [36, 43], 6.0, 110)
    hold_chord(j, [33, 40, 45], 7.0, 105)
    hold_chord(j, [36, 48], 5.0, 100)


def play_brass(j: Jam) -> None:
    """Shorter brass hits with long tails — gesture closer to score accents."""
    for notes in (
        [55, 59, 62],
        [53, 57, 60],
        [48, 55, 60, 64],
        [50, 57, 62],
    ):
        hold_chord(j, list(notes), 3.2, 108)


def play_layer(j: Jam) -> None:
    """Layering diagnostic: A alone, B alone, A+B, then a triad.

    Fixed timeline (seconds from gesture start) so analysis can slice it:
    0–3 C3, 3.5–6.5 G3, 7–11 C3+G3, 11.5–16.5 C3 E3 G3.
    """

    def seg(notes: list[int], hold: float, gap: float = 0.5) -> None:
        for n in notes:
            j.note(True, n, 100)
        time.sleep(hold)
        for n in notes:
            j.note(False, n)
        time.sleep(gap)

    seg([48], 3.0)
    seg([55], 3.0)
    seg([48, 55], 4.0)
    seg([48, 52, 55], 5.0, 2.0)


def main() -> int:
    print(f"preset={PRESET} gesture={GESTURE}", flush=True)
    j = Jam()
    try:
        if os.environ.get("BR_ENGINE", "br") == "syn":
            j.synth("fm_enable", 0.0)
            j.synth("br_enable", 0.0)
        else:
            enable_br(j, PRESET)
        time.sleep(0.25)
        if GESTURE == "layer":
            play_layer(j)
        elif GESTURE == "drone":
            play_drone(j)
        elif GESTURE == "brass":
            play_brass(j)
        else:
            play_pad(j)
        st = j.status().get("status") or {}
        print(
            json.dumps(
                {
                    "active_voices": st.get("active_voices"),
                    "peak": st.get("peak"),
                    "br_pre_limit_peak": st.get("br_pre_limit_peak"),
                    "br_out_peak": st.get("br_out_peak"),
                }
            ),
            flush=True,
        )
    finally:
        # panic-off a useful range
        for n in range(24, 84):
            try:
                j.note(False, n)
            except Exception:
                pass
        j.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
