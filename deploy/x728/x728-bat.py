#!/usr/bin/env python3
"""Read Geekworm X728 fuel gauge (MAX17040-compatible @ I2C 0x36).

One-shot by default; --watch loops. No GPIO / no buzzer.

Usage:
  x728-bat.py            # human lines
  x728-bat.py --json     # {"voltage": 3.85, "percent": 72}
  x728-bat.py --watch
"""
from __future__ import annotations

import argparse
import json
import struct
import sys
import time

I2C_BUS = 1
I2C_ADDR = 0x36


def _open_bus():
    try:
        from smbus2 import SMBus  # type: ignore

        return SMBus(I2C_BUS)
    except ImportError:
        pass
    try:
        from smbus import SMBus  # type: ignore

        return SMBus(I2C_BUS)
    except ImportError as exc:
        raise SystemExit(
            "need python3-smbus or python3-smbus2 (apt install python3-smbus)"
        ) from exc


def read_voltage(bus) -> float:
    raw = bus.read_word_data(I2C_ADDR, 2)
    swapped = struct.unpack("<H", struct.pack(">H", raw))[0]
    return swapped * 1.25 / 1000.0 / 16.0


def read_capacity(bus) -> float:
    raw = bus.read_word_data(I2C_ADDR, 4)
    swapped = struct.unpack("<H", struct.pack(">H", raw))[0]
    pct = swapped / 256.0
    if pct > 100.0:
        pct = 100.0
    if pct < 0.0:
        pct = 0.0
    return pct


def sample(bus) -> dict:
    return {
        "voltage": round(read_voltage(bus), 3),
        "percent": round(read_capacity(bus), 1),
        "i2c": f"1:{hex(I2C_ADDR)}",
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--json", action="store_true", help="print one JSON object")
    ap.add_argument("--watch", action="store_true", help="loop every 2s")
    ap.add_argument("--interval", type=float, default=2.0)
    args = ap.parse_args()

    bus = _open_bus()
    try:
        while True:
            data = sample(bus)
            if args.json:
                print(json.dumps(data), flush=True)
            else:
                print(
                    f"Voltage: {data['voltage']:5.2f} V  Battery: {data['percent']:5.1f} %",
                    flush=True,
                )
            if not args.watch:
                return 0
            time.sleep(max(0.2, args.interval))
    except OSError as exc:
        print(f"x728-bat: I2C read failed ({exc}) — is the X728 fuel gauge at 0x36?", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
