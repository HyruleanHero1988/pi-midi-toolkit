# PiDI 3D SPACE mode (binaural headphones)

3D SPACE places the keys as one sound source around your head on headphones.
It is a structural binaural model: interaural time and level differences, a
head-shadow filter, pinna-style elevation notches, distance cues and a room.
There are no measured HRTF tables, so every cue moves smoothly and stays strong.

## How to open it

1. From **HOME**, tap the **3D SPACE** tile (short nav label **3D**).
2. Use **headphones**. On speakers the time and level cues smear together.
3. Play from the on-screen keyboard, a USB keybed, or MIDI routed like SYNTH mode.

Entering **3D** turns on the wavetable melody path (not FM or BR) and
spatializes the **keys bus** only. Drums and mic punch stay where they are.
The wavetable sound itself (MORPH, TONE, ATTACK, …) is set on the SYNTH page
and carries over unchanged.

## Controls

![3D SPACE page](screens/27-space.png)

The pad on the right is a **top-down view**: your head is in the middle with
the nose pointing up (**FRONT**), **L** and **R** are your ears, and the rim is
the **RANGE** edge. Touch or drag anywhere to place the source; distance from
the head sets **DIST**. A touch on the head itself keeps the current direction.
The orange dot grows when the source is above ear level and darkens below it.

Hardware knobs **K1–K8** follow the rows top to bottom. Double-tap a row to
reset it.

| Knob | Row | What it does |
| --- | --- | --- |
| K1 | **AZIM** | Direction round the head: `FRONT`, `R 90`, `BACK`, `L 90`. Centre of the slider is front. |
| K2 | **ELEV** | Height from `DOWN 90` to `UP 90`. Centre is ear level. |
| K3 | **DIST** | Distance from 0.5 m (at the head) out to the RANGE edge, log spaced. |
| K4 | **RANGE** | How far the rim of the pad is: `EDGE 2.5 m` … `EDGE 40 m`. |
| K5 | **ROOM** | Reverb time `0.3 s` … `3.0 s`. Fully left is `OPEN AIR` (no reverb). |
| K6 | **SPREAD** | Source width, `POINT` up to `90 WIDE`. Loudness stays the same. |
| K7 | **DOPPLER** | Off by default. Turns on the propagation delay so moving the source bends pitch. |
| K8 | **LEVEL** | Keys loudness (same engine parameter as SYNTH **LEVEL**). |

**OCT− / OCT+** shift the on-screen keyboard.

## What each cue does

All values are at 48 kHz. Every parameter is smoothed: direction as a 3D
vector (so it never swings the long way round), distance in log space, and
every per-sample value is linearly ramped across 16-sample control blocks.

**Left / right**
- **ITD:** Woodworth model, `(a/c)(asin p + p)`, head radius 8.75 cm, up to
  **0.66 ms** (about 31 samples) at 90°. Cubic (Catmull-Rom) fractional delay
  lines, so sweeping never clicks or zippers.
- **ILD:** equal-power pan law (75 % depth), plus a Brown–Duda first-order
  head-shadow shelf per ear. At 90° the far ear loses up to 20 dB above
  about 1.2 kHz and the near ear gains 3 dB. White noise at 90° measures about
  25 dB louder in the near ear.

**Front / back**
- A high-shelf dip of up to 7 dB above 2.8 kHz as the source moves behind you.

**Elevation**
- Two pinna-style notches. The main one sweeps **5.6 kHz → 10.5 kHz** as the
  source rises from −45° to +60° (−18 dB, Q 2.2). A second one sits at 1.5× with
  half the depth. Both get shallower overhead.
- A brightness tilt above 2.8 kHz: up to +6 dB above you (half of it applied as
  an overall cut so overhead is brighter, not louder) and up to −9 dB below.
- Lateral cues fade naturally toward the zenith and nadir.

**Distance**
- Gain: inverse distance with a soft near-field clamp at 0.5 m and a soft
  floor of about −30 dB. 0 dB at 1 m, about +4 dB at the head.
- Air absorption: a one-pole low-pass at `16 kHz × (1 m / d)^0.7`, down to 1.2 kHz.
- Direct-to-reverb ratio: the room send grows with distance up to 12 m, so far
  sources are mostly room. With ROOM at 0.5 and RANGE 10 m, D/R measures
  +24 dB at 0.5 m, +14 dB at 1 m, +3 dB at 2 m, −8 dB at 5 m and −18 dB at 10 m.

**Room**
- A 4-line feedback delay network (Hadamard mix, damped loops, 12 ms
  pre-delay, two diffusers). It is fed the mono source, so it does not carry
  the direction cues, like a real diffuse field.

**Spread**
- The source splits into a point source plus two decorrelated copies placed
  up to ±45° to each side. Each copy goes through its own 3-stage all-pass
  chain with the direct term removed. Total energy is held constant, so the
  sound widens without getting louder or comb-filtering.

**Doppler**
- With DOPPLER above 0, the source is delayed by its propagation time
  (`distance / 343 m/s`, scaled by DOPPLER). The delay glides at most 25 % per
  sample, so fast moves bend pitch instead of skipping. **This adds latency:**
  about 29 ms at 10 m and 115 ms at 40 m, so leave it off for tight playing.

**Entering / leaving**
- The spatializer crossfades in and out over 20 ms. When off it is
  bypassed bit-exact.

## CPU

One spatialized keys bus (all features on, three sub-sources and the room)
costs about **130 ns per sample** on an x86 cloud core, which is **0.6 % of
one core** at 48 kHz. A Pi 5 (Cortex-A76) should be roughly 2–3× slower,
about **1–2 % of one core**. Measure on the device with:

```bash
cargo test -p jambox-core --release --lib space::tests::cpu_cost -- --ignored --nocapture
```

## Tests

`cargo test -p jambox-core --lib space::` covers:
- left/right orientation, ITD range and median-plane zero ITD;
- mirror symmetry, and distance monotonic and continuous (including 0.49 → 0.51);
- air absorption and direct/reverb ratio versus distance;
- the pinna notch climbing with elevation, brightness tilt, and the rear dip;
- click-free azimuth sweeps through front and back, abrupt jumps, and enable/disable;
- spread loudness and decorrelation, labels, packing, pad mapping and sample-rate independence.

`engine.rs` tests check the packed params reach the spatializer and that a
note at `R 90` is louder on the right through the whole engine. `pidi-native`
tests check the rows, knob mapping, pad placement and layout.

Headless **3D SPACE audit** (memory only, no WAV files): sweeps AZIM at several
DIST settings plus ELEV and SPREAD, and reports PASS / WEAK / FAIL for ILD, ITD,
balance, HF elevation tilt, and spread decorrelation.

- Pi / shell: `jambox-engine space-audit`
- CI: `cargo test -p jambox-core space_audit_all_sliders_pass`

## Extending to multiple sources

The engine collapses the keys bus to mono and places one source. To place each
voice separately, run one `SpaceSpatializer` per voice group on the dry
pre-pan signal and sum the binaural outputs into `key_bus`. Share one `Room`
between them to keep the cost down. See `JamboxEngine::render_span` (search
`space`) and `crates/jambox-core/src/space.rs`.
