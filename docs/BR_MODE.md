# PiDI BR mode reference

What each BR preset and slider does to the sound, in plain words, with every range, default, and preset value taken from the PiDI code on branch `cursor/br-mode-fixes-99d6` (PR #133).

## Contents

- [What BR mode is](#what-br-mode-is)
- [How to open and play it](#how-to-open-and-play-it)
- [Presets](#presets)
  - [SWELL](#swell)
  - [ROAR](#roar)
  - [ENGINE](#engine)
- [OSC page](#osc-page)
- [TONE page](#tone-page)
- [FX page](#fx-page)
- [Recipes](#recipes)
  - [More motorcycle growl](#more-motorcycle-growl)
  - [Slower swell](#slower-swell)
  - [Darker and farther away](#darker-and-farther-away)
  - [Wider](#wider)
- [Known limits](#known-limits)

## What BR mode is

BR is PiDI's Blade Runner-styled polyphonic synth: a CS-80-inspired brass and pad voice with a loud, dark effects chain. The CS-80 was a 1977 Yamaha analog synth; Vangelis used one on the original Blade Runner score. The aim here is that huge, slow, unforgiving sound — and Ray's target: an impossibly powerful motorcycle going flat out through far-away mountain roads, flying cars; loud, oppressive, unforgiving.

Every slider is a 0 to 1 knob. The bar on screen is just a fill; the status line under the top bar prints the label and the 0.00–1.00 value when you move a slider. The engine then maps that number into real units (cents, hertz, seconds) using the formulas below. This page lists both.

| | |
| --- | --- |
| Note slots | 6 (`MAX_BR_VOICES`) |
| Unison copies per note | Up to 4 (`BR_UNISON_MAX`), blended continuously |
| Pages | OSC, TONE, FX — 8 full-row sliders each (FX uses 6) |
| Presets | SWELL (default on boot), ROAR, ENGINE |
| Double-tap reset | Restores that slider to the **currently selected preset** factory value (SWELL, ROAR, or ENGINE) |

Signal path, in order. There is no slider for the limiter; it is always on.

```mermaid
flowchart LR
  osc["Oscillators<br/>Saw + pulse, unison, sub, stack, brilliance"]
  filt["Filter<br/>High-pass, then resonant low-pass"]
  amp["Amp<br/>Fade in / fade out"]
  drive[Drive]
  chorus[Chorus]
  glue["Glue<br/>Compressor"]
  verb[Dark reverb]
  lim["Limiter<br/>Always on"]
  osc --> filt --> amp --> drive --> chorus --> glue --> verb --> lim
```

What makes this sound big is several slightly out-of-tune copies of each note (unison, detune, spread), extra low and high octaves (sub, stack), a slow fade-in of loudness and brightness, a small pitch swoop down into the note, grit from drive, motion and width from chorus, a compressor that holds the level steady (glue), and a dark reverb at the end so the sound sits far away. The limiter lets you push all of that without the output exploding.

## How to open and play it

1. **Open BR from the HOME tile.** The tile is labeled **BR**. PR #132 (still open) removes BR from the top jam tab row so HOME stays the primary entry. Until that lands, `master` may also show a BR tab in the top row beside SYN, FM, SEQ, PAD, KAO, and CHD — that extra tab can crowd **REC** on the 800×480 bar.
2. **Pick a preset, then a page.** SWELL, ROAR, and ENGINE sit on the left; OSC, TONE, and FX on the right. Picking a preset reloads every slider from that factory patch and writes the preset hint on the status line (for example `SWELL — Slow brass — hold chords, ride filter`).
3. **Play from the keybed or the on-screen keyboard.** OCT- and OCT+ shift the on-screen keys. If a hardware keybed is connected, the on-screen keys do not play. Playing harder is louder (velocity). A sustain pedal holds notes. Hardware knobs 1–8 follow the sliders on the current page, in the same order as on screen. On FX, knobs 7 and 8 do nothing because those two rows are blank.

Opening BR turns on the BR engine and turns off FM. BR stays the melody engine if you leave for SEQ or most other pages; it turns off when you switch to SYNTH or FM. There is no SAVE button for BR patches, and these sliders are not stored in the session file, so a tweak lasts until you pick another preset or restart PiDI.

## Presets

Three factory starting points, defined in `BR_PRESETS`. The table shows the on-screen 0–1 value and what the engine turns that into. `BrPatch::default()` is SWELL.

### SWELL

Hint in the code: "Slow brass — hold chords, ride filter." This is the long, blooming pad. Hold three- or four-note chords and keep the keys down so the 0.41 s volume fade-in and the 1.18 s filter fade-in can finish. Then ride the LP slider (TONE page) while the chord holds. The 6.22 s release means the chord keeps singing after you lift. Mid register works well; very low notes plus a chord can fill all 6 voice slots once releases overlap.

### ROAR

Hint in the code: "Low oppressive drone — few notes, long release." This is the closest factory match to a heavy engine in your chest. Play few notes, in the low register, and let them overlap. Attack is almost instant (32 ms), release is 9.12 s, unison is high (target 3.64 voices, fourth copy at ~70% mix), sub and drive are high, and the filter is darker. Use few notes on purpose: that long tail will occupy all 6 slots if you keep stacking.

### ENGINE

Hint in the code: "Distant motorway pad — wide, filtered, saturated." This is the far-away highway: widest keyboard pan, largest unison spacing, most chorus and reverb, and a higher high-pass that thins the mud so it feels more distant. Pitch swoop is the biggest of the three. Hold long notes or simple intervals, mid-to-low register. **STACK 0.25** now feeds a **+12 semitone** saw layer at **50%** of full stack gain (`stack_octave_gain` smoothstep), not silence.

| Slider | SWELL | ROAR | ENGINE |
| --- | --- | --- | --- |
| DETUNE | 0.42 (12.2 cents) | 0.28 (9.2 cents) | 0.55 (15.1 cents) |
| PWM | 0.38 (width 0.41) | 0.55 (width 0.55) | 0.42 (width 0.44) |
| UNISON | 0.72 (target 3.16 voices) | 0.88 (target 3.64) | 0.62 (target 2.86) |
| SPREAD | 0.55 (24.8 cents) | 0.72 (32.4 cents) | 0.85 (38.3 cents) |
| WIDTH | 0.82 | 0.65 | 0.92 |
| SUB | 0.22 | 0.72 | 0.45 |
| STACK | 0.35 (+12 at 78%) | 0.55 (+12 full, +24 ~3%) | 0.25 (+12 at 50%) |
| LEVEL | 0.78 (gain 0.78) | 0.85 (gain 0.82) | 0.72 (gain 0.75) |
| LP | 0.35 (2495 Hz base) | 0.28 (1847 Hz base) | 0.42 (3197 Hz base) |
| RES | 0.48 | 0.62 | 0.35 |
| HP | 0.12 (58 Hz) | 0.08 (46 Hz) | 0.22 (90 Hz) |
| FIL ENV | 0.72 (peak 6986 Hz) | 0.55 (peak 4386 Hz) | 0.48 (peak 7033 Hz) |
| FIL A | 0.68 (1.18 s) | 0.35 (0.16 s) | 0.55 (0.54 s) |
| AMP A | 0.62 (0.41 s) | 0.22 (0.032 s) | 0.48 (0.17 s) |
| AMP R | 0.88 (6.22 s) | 0.95 (9.12 s) | 0.75 (3.05 s) |
| PITCH | 0.45 (0.25 st, 0.23 s) | 0.22 (0.12 st, 0.15 s) | 0.55 (0.30 st, 0.26 s) |
| BRILL | 0.18 | 0.32 | 0.12 |
| DRIVE | 0.52 (pre 9.8) | 0.78 (pre 14.7) | 0.65 (pre 12.2) |
| CHORUS | 0.48 (0.32 Hz, 8.8 ms) | 0.38 (0.28 Hz, 7.6 ms) | 0.72 (0.40 Hz, 11.6 ms) |
| GLUE | 0.55 (3.75:1) | 0.68 (4.40:1) | 0.52 (3.60:1) |
| VERB | 0.58 | 0.72 | 0.82 |
| DAMP | 0.72 (1660 Hz) | 0.82 (1210 Hz) | 0.65 (1975 Hz) |

## OSC page

On-screen labels, in order: DETUNE, PWM, UNISON, SPREAD, WIDTH, SUB, STACK, LEVEL. The raw tone is a fixed mix of 62% sawtooth and 38% pulse; that mix is not a slider. A sawtooth is a buzzy wave with lots of harmonics. A pulse is a hollow on/off wave whose thickness PWM changes.

| Label | Range | What it does | Up / down | For big sounds |
| --- | --- | --- | --- | --- |
| DETUNE | 0–1 maps to 3–25 cents of extra offset (100 cents = one piano key). Always at least 3 cents in the formula. Applied per unison copy on top of SPREAD. | Adds a wavy pitch offset to each unison copy so the copies do not sit in a perfectly even grid. | Up: thicker, more out-of-tune. Down: tighter. | Leave it well above 0 when UNISON is high. The first copy gets no DETUNE scatter, so at UNISON 0 the note is on pitch. |
| PWM | 0–1 maps to pulse width 0.10–0.92. Only the 38% pulse part of the mix changes. | Sets how wide the pulse wave's “on” portion is. Near 0.50 it is closer to a square (hollow). | Up or down away from the middle: thinner, reedier. Toward the middle: rounder and hollower. | Presets sit around 0.38–0.55. |
| UNISON | 0–1 continuous. Engine uses `unison_voice_mix`: **target = 1 + knob × 3** (1.0–4.0). Each of the 4 copies gets gain = smoothstep(target − voice_index), then the sum is normalized. | Voices fade in smoothly from the bottom of the knob — at 0.05 the second copy is already ~7% in; no step at ~0.17. Fourth copy reaches full mix only near the top. | Up: thicker, more CPU. Down: thinner. Cap remains 4 copies. | 0.72–0.88 on the presets is already “big.” 4 copies × 6 notes is the budget cap. |
| SPREAD | 0–1 maps to 0–45 cents of spacing between copies, centered on the copies UNISON actually sounds (`unison_cents`). | How far apart in pitch the unison copies are placed. | Up: wider chorused smear. Down: copies huddle. | Use with UNISON high. ENGINE uses 38.3 cents. |
| WIDTH | 0–1. Keyboard pan, not a generic widener. | Low notes lean left, high notes lean right; 0 = centered (`width_gains`). | Up: landscape stereo. Down: mono center. | ENGINE is 0.92. |
| SUB | 0–1 maps to gain `knob × 0.55`. Off below ~0.02 (`sub_gain > 0.01`). | Square one octave below the note. | Up: chest rumble. Down: lighter. | ROAR 0.72. |
| STACK | 0–1 continuous via `stack_octave_gain`. **+12 st:** knob 0.0–0.5 smoothstepped; **+24 st:** 0.5–1.0 smoothstepped. Layer level × **0.42** before mix. No 0.20 / 0.33 cutoff. Octaves track the played pitch, not a detuned unison copy. | One finger stacks higher octave saws. At 0.25 you get half-strength +12; at 0.35 ~78% +12; +24 only grows above 0.5. | Up: brighter, bigger. Down: thinner. | SWELL 0.35 adds strong +12 only; ROAR 0.55 is full +12. |
| LEVEL | 0–1 maps to voice gain 0.35–0.90 before FX. | Loudness into drive / chorus / glue / verb. Limiter follows. | Up: hotter. Down: headroom. | Presets 0.72–0.85. |

## TONE page

On-screen labels, in order: LP, RES, HP, FIL ENV, FIL A, AMP A, AMP R, PITCH.

| Label | Range | What it does | Up / down | For big sounds |
| --- | --- | --- | --- | --- |
| LP | 0–1 → base 80 Hz–10580 Hz (`knob^1.4`). Peak cutoff × (1 + 2.5 × FIL ENV), clamp 40–16000 Hz. | Low-pass brightness. | Up: brighter. Down: darker. | “Ride filter” on SWELL. |
| RES | 0–1 → resonance 0–3.2 (feedback × 0.35). | Peak at cutoff — growl. | Up: snarl. Down: smooth. | ROAR 0.62. |
| HP | 0–1 → 20–340 Hz. Before LP. | Removes rumble. | Up: thinner/distant. Down: weight. | ENGINE 90 Hz. |
| FIL ENV | 0–1. Peak multiplier up to 3.5× base cutoff. Release follows AMP R. | Filter opens while key held. | Up: bloom. Down: static. | SWELL 0.72. |
| FIL A | 0–1 → 0.02–8.0 s exponential. | Filter attack time. | Up: slower swell. Down: fast open. | SWELL 1.18 s. |
| AMP A | 0–1 → 0.008–4.5 s exponential. | Volume attack. | Up: soft rise. Down: hit. | ROAR 32 ms. |
| AMP R | 0–1 → 0.05–12.0 s exponential; also filter release. | Tail length. | Up: huge tails, voice hogging. Down: short. | ROAR 9.12 s — few notes. |
| PITCH | 0–1 → swoop 0–0.55 st above target; time **0.08 + 0.6 × offset** s. | Note starts sharp, slides down. | Up: more scoop. Down: tighter pitch. | ENGINE 0.30 st / 0.26 s. |

## FX page

On-screen order: **DRIVE, CHORUS, GLUE, VERB, DAMP, BRILL** (rows 7–8 blank). Labels match engine parameters via `br_ui_param_index` (PR #133). Hardware knobs K1–K6 follow the same order.

Chain after the voice: **drive → chorus → glue (compressor) → dark reverb → limiter** (limiter has no slider). Brilliance is applied on the voice before this chain (ring-mod touch), but its slider lives on the FX page.

| Label | Param | Range | What it does | Up / down | For big sounds |
| --- | --- | --- | --- | --- | --- |
| DRIVE | 17 | 0–1 → pre-gain **1 + knob^1.1 × 18**, then `soft_saturate`. | Saturation / heat. | Up: rasp. Down: clean. | ROAR 0.78 (~14.7× pre). |
| CHORUS | 18 | Off &lt; 0.001. **0.12–0.50 Hz** LFO; **22 ms** base delay plus shallow **1 ms** modulation; three staggered BBD-style taps (no comb feedback). Wet mix uses the same perceptual curve as SYN insert chorus; stereo width from panning the taps, not wet+dry polarity flip. | Slow ensemble thickening. | Up: lush width. Down: dry. Gentle from the bottom of the slider. | ENGINE 0.72. |
| GLUE | 19 | Threshold **0.18–0.73**; ratio **1:1–6:1** (`1 + knob×5`). | Compressor “glue.” | Up: denser, less peak. Down: more dynamic. | Presets 0.52–0.68. |
| VERB | 20 | Off &lt; 0.01. Size **0.25–0.95**; **1.8 s** delay line. | Dark reverb mix. | Up: farther. Down: close. | ENGINE 0.82. |
| DAMP | 21 | Maps to LP on reverb wet only: **400 Hz–4900 Hz** (`400 + (1−knob)×4500`). | Dark tail. | Up: gloomier tail. Down: brighter tail. | ROAR 0.82 → 1210 Hz. |
| BRILL | 16 | Off ≤ **0.05**. Ring-mod via **2.02×** note frequency. | Metallic edge on the voice. | Up: razor. Down: off. | ROAR 0.32; keep low for distance. |

## Recipes

Start from a preset, then adjust only the sliders named below.

### More motorcycle growl

Start from **ROAR**. Few low notes.

1. Raise **SUB** toward 0.80–1.00.
2. Raise **DRIVE** toward 0.85–1.00.
3. Raise **RES** toward 0.70–0.85; lower **LP** slightly if needed.
4. Raise **UNISON** toward 1.00 (all four copies in).
5. Keep **AMP A** short (ROAR is already 32 ms).

### Slower swell

Start from **SWELL**. Hold chords.

1. Raise **AMP A** toward 0.75–1.00 (up to 4.5 s).
2. Raise **FIL A** toward 0.80–1.00 (up to 8 s).
3. Keep **FIL ENV** high (0.72+).
4. Raise **AMP R** for longer tails (up to 12 s at 1.00).

### Darker and farther away

Start from **ENGINE**.

1. Lower **LP**.
2. Raise **HP** if you want less chest (already 90 Hz).
3. Raise **VERB** toward 0.90–1.00.
4. Raise **DAMP** for darker tail (toward ROAR's 0.82).
5. Lower **BRILL** toward 0.05.
6. Optionally lower **LEVEL** so reverb dominates.

### Wider

Start from **ENGINE** or widen **ROAR**.

1. Raise **WIDTH** toward 1.00.
2. Raise **SPREAD** (0.85–1.00) with **UNISON** high.
3. Raise **DETUNE** slightly.
4. Raise **CHORUS** toward 0.72+.

## Known limits

- **6** sounding notes at once. A new note takes any **inactive** slot first so a releasing tail keeps ringing; when all six are busy, allocation steals the **oldest release** (highest `release_age`), then the oldest held note. Unavoidable steals ramp output over **8 ms** (`BR_STEAL_FADE_SEC`) and keep the current amp level instead of snapping to zero. Long **AMP R** fills slots quickly.
- Up to **4** unison copies per note, blended continuously — still the main CPU cost. Drop **UNISON** first if the Pi glitches.
- Not a dual-layer CS-80: one voice slot per note plus unison, sub, and stack layers.
- **DETUNE** / **SPREAD** matter most when multiple unison copies are audible.
- Filter release follows **AMP R**. Pitch swoop time follows **PITCH** amount. Oscillator mix 62/38 and the limiter have no sliders.
- BR patches are not session-saved; no SAVE button. **Double-tap** (within 300 ms) restores the **selected preset's** value for that slider, not always SWELL.

Values and behavior are from `crates/jambox-core/src/br.rs` and the pidi-native BR UI as of PR #133. Navigation note for the top jam row follows PR #132 (open).

## Sources

- [crates/jambox-core/src/br.rs](https://github.com/HyruleanHero1988/pi-midi-toolkit/blob/cursor/br-mode-fixes-99d6/crates/jambox-core/src/br.rs)
- [crates/pidi-native/src/model.rs](https://github.com/HyruleanHero1988/pi-midi-toolkit/blob/cursor/br-mode-fixes-99d6/crates/pidi-native/src/model.rs)
- [docs/BR_MODE.md](BR_MODE.md) — this file
- [PR #133](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/133) — FX mapping, unison/stack curves, preset reset
- [PR #132](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/132) — remove BR from top jam tabs (HOME entry)