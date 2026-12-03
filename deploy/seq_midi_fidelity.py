#!/usr/bin/env python3
"""Inject a drum+melody pattern into live SEQ via jambox.sock and score fidelity.

Arms REC through the engine UI relay (no mock touch), plays timed note_on/off
as a second client so pidi-native records via MidiNotice, dumps the take, then
compares note-ons to an expected 16th-grid pattern.

Run on the Pi::
    python3 deploy/seq_midi_fidelity.py
Or via SSH::
    python deploy/pi_talk.py py deploy/seq_midi_fidelity.py
"""

from __future__ import annotations

import json
import os
import socket
import sys
import time
from dataclasses import dataclass
from typing import Iterable

SOCK = os.environ.get("JAMBOX_SOCK", "/tmp/jambox.sock")
DUMP_PATH = os.environ.get(
    "SEQ_DUMP_PATH", "/home/ray/.local/share/pidi/takes/seq_dump.json"
)
BPM = 120.0
PPQ = 960
BAR_BEATS = 4
BAR_SEC = (60.0 / BPM) * BAR_BEATS  # 2.0s at 120
SETTLE = 0.35


@dataclass(frozen=True)
class Hit:
    t: float  # seconds from take start
    channel: int
    note: int
    velocity: int = 110
    dur: float = 0.05


def seconds_to_ticks(seconds: float, bpm: float = BPM) -> int:
    beats = seconds * (bpm / 60.0)
    return int(round(beats * PPQ))


# Simple four-on-the-floor + snare + closed hats, plus a short C-major melody.
EXPECTED_HITS: list[Hit] = [
    # kicks on 1 + 3
    Hit(0.00, 9, 36),
    Hit(1.00, 9, 36),
    # snares on 2 + 4
    Hit(0.50, 9, 38),
    Hit(1.50, 9, 38),
    # hats on 8ths
    *[Hit(i * 0.25, 9, 42, 90) for i in range(8)],
    # melody (voice ch 0)
    Hit(0.00, 0, 60, 100, 0.20),
    Hit(0.50, 0, 64, 100, 0.20),
    Hit(1.00, 0, 67, 100, 0.20),
    Hit(1.50, 0, 72, 100, 0.20),
]


def expected_note_ons() -> list[tuple[int, int, int]]:
    """(tick, channel, note) after drum 16th quantize + free melody timing."""
    step = BAR_SEC / 16.0
    out: list[tuple[int, int, int]] = []
    seen_drums: set[tuple[int, int, int]] = set()
    for h in EXPECTED_HITS:
        if h.channel == 9:
            step_i = int(round(h.t / step)) % 16
            t = step_i * step
            key = (seconds_to_ticks(t), h.channel, h.note)
            if key in seen_drums:
                continue
            seen_drums.add(key)
            out.append(key)
        else:
            out.append((seconds_to_ticks(h.t), h.channel, h.note))
    out.sort()
    return out


class JamClient:
    def __init__(self, name: str = "seq_fidelity") -> None:
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(5.0)
        self.sock.connect(SOCK)
        self._send({"cmd": "hello", "protocol": 1, "client": name, "realtime_owner": False})
        self._recv_line()

    def close(self) -> None:
        try:
            self.sock.close()
        except OSError:
            pass

    def _send(self, obj: dict) -> None:
        self.sock.sendall((json.dumps(obj) + "\n").encode("utf-8"))

    def _recv_line(self) -> dict:
        buf = b""
        while b"\n" not in buf:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise RuntimeError("socket closed")
            buf += chunk
            if len(buf) > 1_000_000:
                raise RuntimeError("oversized reply")
        line, _ = buf.split(b"\n", 1)
        return json.loads(line.decode("utf-8", "replace"))

    def ui(self, action: str) -> None:
        self._send({"cmd": "ui", "action": action})
        reply = self._recv_line()
        if "error" in reply:
            raise RuntimeError(f"ui {action}: {reply}")

    def tempo(self, bpm: float) -> None:
        self._send({"cmd": "tempo", "bpm": bpm})
        reply = self._recv_line()
        if "error" in reply:
            raise RuntimeError(f"tempo: {reply}")

    def note(self, on: bool, channel: int, note: int, velocity: int = 110) -> None:
        cmd = "note_on" if on else "note_off"
        payload = {"cmd": cmd, "channel": channel, "note": note}
        if on:
            payload["velocity"] = velocity
        self._send(payload)
        reply = self._recv_line()
        if "error" in reply:
            raise RuntimeError(f"{cmd}: {reply}")


def play_pattern(client: JamClient, hits: Iterable[Hit]) -> None:
    ordered = sorted(hits, key=lambda h: h.t)
    t0 = time.monotonic()
    pending_offs: list[tuple[float, int, int]] = []
    i = 0
    while i < len(ordered) or pending_offs:
        now = time.monotonic() - t0
        while pending_offs and pending_offs[0][0] <= now:
            _, ch, note = pending_offs.pop(0)
            client.note(False, ch, note)
        while i < len(ordered) and ordered[i].t <= now:
            h = ordered[i]
            client.note(True, h.channel, h.note, h.velocity)
            pending_offs.append((h.t + h.dur, h.channel, h.note))
            pending_offs.sort(key=lambda x: x[0])
            i += 1
        time.sleep(0.005)
    # drain remaining offs
    for _, ch, note in pending_offs:
        client.note(False, ch, note)


def score(actual_events: list[dict], expected: list[tuple[int, int, int]]) -> dict:
    actual_ons = [
        (int(e["tick"]), int(e["channel"]), int(e["note"]))
        for e in actual_events
        if e.get("on") and not e.get("touch")
    ]
    actual_ons.sort()
    exp = sorted(expected)

    # Match within ± half a 16th at the dump BPM (tick tolerance).
    tol = PPQ // 8  # 16th / 2 = 32nd = PPQ/8
    matched = []
    missing = []
    used = [False] * len(actual_ons)
    for et, ech, en in exp:
        found = None
        for i, (at, ach, an) in enumerate(actual_ons):
            if used[i]:
                continue
            if ach == ech and an == en and abs(at - et) <= tol:
                found = i
                break
        if found is None:
            missing.append({"tick": et, "channel": ech, "note": en})
        else:
            used[found] = True
            at, ach, an = actual_ons[found]
            matched.append(
                {
                    "expected": {"tick": et, "channel": ech, "note": en},
                    "actual": {"tick": at, "channel": ach, "note": an},
                    "tick_delta": at - et,
                }
            )
    extra = [
        {"tick": at, "channel": ach, "note": an}
        for i, (at, ach, an) in enumerate(actual_ons)
        if not used[i]
    ]
    score_pct = 100.0 * len(matched) / max(len(exp), 1)
    return {
        "expected_count": len(exp),
        "actual_on_count": len(actual_ons),
        "matched": matched,
        "missing": missing,
        "extra": extra,
        "score_pct": round(score_pct, 1),
        "ok": not missing and not extra,
    }


def main() -> int:
    if os.path.exists(DUMP_PATH):
        os.remove(DUMP_PATH)

    client = JamClient()
    try:
        client.tempo(BPM)
        time.sleep(SETTLE)
        # Drive pidi SEQ tempo too (engine tempo alone does not rewrite seq.bpm).
        client.ui(f"seq_bpm:{BPM:.0f}")
        time.sleep(SETTLE)
        client.ui("seq_clear")
        time.sleep(SETTLE)
        client.ui("seq_rec")
        time.sleep(SETTLE)
        play_pattern(client, EXPECTED_HITS)
        # Hold a little past the bar so trim/snap sees a full bar.
        time.sleep(0.25)
        client.ui("seq_rec")
        time.sleep(SETTLE)
        client.ui("seq_dump")
        time.sleep(SETTLE)
    finally:
        client.close()

    for _ in range(20):
        if os.path.exists(DUMP_PATH):
            break
        time.sleep(0.1)
    if not os.path.exists(DUMP_PATH):
        print(json.dumps({"ok": False, "error": f"missing dump {DUMP_PATH}"}, indent=2))
        return 2

    dump = json.loads(open(DUMP_PATH, encoding="utf-8").read())
    result = score(dump.get("events") or [], expected_note_ons())
    report = {
        "ok": result["ok"],
        "score_pct": result["score_pct"],
        "dump_state": dump.get("state"),
        "dump_bpm": dump.get("bpm"),
        "dump_length_ticks": dump.get("length_ticks"),
        "dump_total_len": dump.get("total_len"),
        "dump_event_count": len(dump.get("events") or []),
        "expected": [
            {"tick": t, "channel": c, "note": n} for t, c, n in expected_note_ons()
        ],
        "result": result,
    }
    print(json.dumps(report, indent=2))
    return 0 if result["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
