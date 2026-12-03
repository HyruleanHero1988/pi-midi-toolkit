# PiDI BR mode reference

What each BR preset and slider does to the sound, in plain words. FX labels match the engine: the **DRIVE** bar changes drive, not brilliance. Ranges, defaults, and preset values are taken from current `master` (`crates/jambox-core/src/br.rs`, `crates/pidi-native` BR UI).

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
| Double-tap reset | Restores that slider to the **currently selected preset** factory value (within 300 ms) |

Signal path, in order. There is no slider for the limiter; it is always on. Brilliance is a light metallic edge on the voice itself, applied before this chain, even though its slider lives on the FX page.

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

1. **Open BR from the HOME tile.** The tile is labeled **BR**. BR is **not** in the top jam tab row (SYN, FM, SEQ, PAD, KAO, CHD) so **POWER** and **REC** stay fully visible on the 800×480 bar. That change landed in [PR #132](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/132).
2. **Pick a preset, then a page.** SWELL, ROAR, and ENGINE sit on the left; OSC, TONE, and FX on the right. Picking a preset reloads every slider from that factory patch and writes the preset hint on the status line (for example `SWELL — Slow brass — hold chords, ride filter`).
3. **Play from the keybed or the on-screen keyboard.** OCT- and OCT+ shift the on-screen keys. If a hardware keybed is connected, the on-screen keys do not play. Playing harder is louder (velocity). A sustain pedal holds notes. Hardware knobs 1–8 follow the sliders on the current page, in the same order as on screen, including the corrected FX wiring. On FX, knobs 7 and 8 do nothing because those two rows are blank.

Opening BR turns on the BR engine and turns off FM. BR stays the melody engine if you leave for SEQ or most other pages; it turns off when you switch to SYNTH or FM. There is no SAVE button for BR patches, and these sliders are not stored in the session file, so a tweak lasts until you pick another preset or restart PiDI.

## Presets

Three factory starting points, defined in `BR_PRESETS`. The table shows the on-screen 0–1 value and what the engine turns that into. SWELL is also `BrPatch::default()`. Unison width is a tight cluster around the played note (a few cents, never the old sour +37-cent ghost).

### SWELL

Hint in the code: "Slow brass — hold chords, ride filter." This is the long, blooming pad. Hold three- or four-note chords and keep the keys down so the 0.41 s volume fade-in and the 1.18 s filter fade-in can finish. Then ride **FILTER** (TONE page) while the chord holds. The 6.22 s release means the chord keeps singing after you lift. Mid register works well; very low notes plus a chord can fill all 6 voice slots once releases overlap.

### ROAR

Hint in the code: "Low oppressive drone — few notes, long release." This is the closest factory match to a heavy engine in your chest. Play few notes, in the low register, and let them overlap. Attack is almost instant (32 ms), release is 9.12 s, unison is high (target 3.64 copies, with the fourth one mostly in), sub and drive are high, and the filter is darker. Use few notes on purpose: that long tail will occupy all 6 slots if you keep stacking.

### ENGINE

Hint in the code: "Distant motorway pad — wide, filtered, saturated." This is the far-away highway: widest keyboard pan, most chorus and reverb, and a higher high-pass that thins the mud so it feels more distant. Pitch swoop is the biggest of the three. Hold long notes or simple intervals, mid-to-low register. STACK at 0.25 adds a half-strength octave-up saw, not silence.

| Slider | SWELL | ROAR | ENGINE |
| --- | --- | --- | --- |
| DETUNE | 0.28 (~4.3¢ span w/ SPREAD) | 0.22 (~6.5¢) | 0.35 (~4.7¢) |
| PWM | 0.38 (width 0.41) | 0.55 (width 0.55) | 0.42 (width 0.44) |
| UNISON | 0.72 (target 3.16 copies) | 0.88 (target 3.64) | 0.62 (target 2.86) |
| SPREAD | 0.38 | 0.48 | 0.52 |
| WIDTH | 0.82 | 0.65 | 0.92 |
| SUB | 0.22 | 0.72 | 0.45 |
| STACK | 0.35 (+12 at 78%) | 0.55 (+12 full, +24 ~3%) | 0.25 (+12 at 50%) |
| LEVEL | 0.78 (gain 0.78) | 0.85 (gain 0.82) | 0.72 (gain 0.75) |
| FILTER | −17% LP (SWELL) | −8% LP (ROAR) | +11% HP (ENGINE) |
| RES | 0.48 | 0.62 | 0.35 |
| FIL ENV | 0.72 (peak 6985 Hz) | 0.55 (peak 4386 Hz) | 0.48 (peak 7033 Hz) |
| FIL A | 0.68 (1.18 s) | 0.35 (0.16 s) | 0.55 (0.54 s) |
| AMP A | 0.62 (0.41 s) | 0.22 (0.032 s) | 0.48 (0.17 s) |
| AMP R | 0.88 (6.22 s) | 0.95 (9.12 s) | 0.75 (3.05 s) |
| ATK PITCH | +~4.2 st | +~1.8 st | +~5.4 st |
| REL PITCH | centre | centre | slight up |
| BRILL | 0.18 | 0.32 | 0.12 |
| DRIVE | 0.52 (pre 9.8) | 0.78 (pre 14.7) | 0.65 (pre 12.2) |
| CHORUS | 0.48 (0.32 Hz, 8.8 ms) | 0.38 (0.28 Hz, 7.6 ms) | 0.72 (0.40 Hz, 11.6 ms) |
| GLUE | 0.55 (3.75:1) | 0.32 (2.60:1) | 0.52 (3.60:1) |
| VERB | 0.58 | 0.72 | 0.82 |
| DAMP | 0.72 (1660 Hz) | 0.82 (1210 Hz) | 0.65 (1975 Hz) |

## OSC page

On-screen labels, in order: DETUNE, PWM, UNISON, SPREAD, WIDTH, SUB, STACK, LEVEL. The raw tone is a fixed mix of 62% sawtooth and 38% pulse; that mix is not a slider. A sawtooth is a buzzy wave with lots of harmonics. A pulse is a hollow on/off wave whose thickness PWM changes. The waves are band-limited so high notes and thick unison stay less scratchy, and a tiny slow pitch wobble (about ±2.2 cents, no slider) is always on, like slight analog drift (`BR_ANALOG_DRIFT_CENTS`).

| Label | Range | What it does | Up / down | For big sounds |
| --- | --- | --- | --- | --- |
| DETUNE | 0–1, primary unison width control (with UNISON up). Symmetric copies span up to **~48 cents** outer-to-outer at full; curve is **`detune^1.85`** so the bottom of the knob is fine-grained and tight (Volca-style), the top opens into a CS-80/Vangelis smear. SPREAD adds a little extra width. | Moves all detuned copies outward together while keeping the mean pitch on the key. | Up: wider, lusher ensemble. Down: nearly unison, one pitch. | Factory values sit in the low “tight brass” zone (~0.22–0.35). Safe to push toward 1.0 for stacked-oscillator thickness. |
| PWM | 0–1 maps to pulse width 0.10–0.92. Only the 38% pulse part of the mix changes. | Sets how wide the pulse wave's “on” portion is. Near 0.50 it is closer to a square (hollow). Toward either end it gets thinner and more nasal. | Up or down away from the middle: thinner, reedier, more buzz. Toward the middle: rounder and hollower. | A little off-center (the presets sit around 0.38–0.55) keeps the brass from sounding too polite. |
| UNISON | 0–1 continuous. Target copies = 1 + knob × 3 (1.0 to 4.0). Extra copies fade in smoothly via `unison_voice_mix` (smoothstep); there is no hard step at 0.17 or 0.50. The fourth copy is fully in only near the top. | How many slightly detuned copies of each note sound at once, like a small choir on one key. Each copy is also panned a little left or right by a fixed amount (not the WIDTH slider). Loudness is scaled so adding copies thickens the sound without jumping as hard in volume. | Up: bigger, thicker, more CPU. Down: thinner and clearer, cheaper on the Pi. | The presets already sit in the “big” zone (0.62–0.88). 4 copies times 6 notes is the budget cap. |
| SPREAD | 0–1, secondary width on top of **DETUNE** (about **24%** of the width blend). Same symmetric cap as DETUNE. | Fine-tunes how far apart the unison copies sit. DETUNE is the main “stacked oscillator detune” knob; SPREAD nudges the ensemble a bit wider without jumping to a second melody. | Up: wider chorus. Down: huddle on the pitch. | Use with UNISON and DETUNE turned up. |
| WIDTH | 0–1. This is not a general stereo widener. | Pans by keyboard position: C4 (middle C) stays centered; lower notes lean left, higher notes lean right. At 0, every note is centered. Even at 1 the pan is gentle (about halfway, not hard-left / hard-right). Drive keeps that left/right image instead of collapsing it to mono. | Up: low and high notes pull apart across the speakers. Down: the image collapses to the center. | Turn up for a landscape that feels wide. Chorus and unison already add their own stereo, so this is extra left/right geography. |
| SUB | 0–1 maps to gain of knob × 0.55. Off when that gain is at or below 0.01 (knob about 0.02 or lower). | Adds a simple low square under the note — the rumble an octave down. That is the motorcycle chest-thump. | Up: more weight and growl in the low end. Down: lighter, less bass. | Raise this for engine growl. ROAR is already 0.72. Watch the speakers; this is a lot of low energy. |
| STACK | 0–1, continuous, no dead zone. A saw one octave up fades in from 0 to 0.50; a second saw two octaves up fades in from 0.50 to 1.00. Each layer is mixed at 42%. | Stacks extra sawtooths at higher octaves on the same key, so one finger sounds like several octaves at once. | Up: brighter, bigger, more “orchestra.” Down: thinner, just the main tone. | SWELL at 0.35 is a strong +1 octave. ENGINE at 0.25 is a half-strength +1 octave. The +2 octave layer only really appears above 0.50. |
| LEVEL | 0–1 maps to a voice gain of 0.35–0.90, applied before the FX chain. | How loud this voice is going into drive, chorus, glue, and reverb. The limiter after that will catch peaks, so turning LEVEL all the way up may get denser rather than much louder. | Up: hotter into the drive and compressor. Down: cleaner headroom, quieter. | Leave room for drive and glue to work. The presets already sit high (0.72–0.85). |

## TONE page

On-screen labels, in order: **FILTER**, **RES**, **FIL ENV**, **FIL A**, **AMP A**, **AMP R**, **ATK PITCH**, **REL PITCH**. Hardware **K1–K8** on the MPK follow that same order on whichever BR page is selected. Think of the filter as a tone knob that can move by itself when you press or release a key. An envelope is just a timed fade: attack is how long it takes to fade in, release is how long it takes to fade out after you lift.

| Label | Range | What it does | Up / down | For big sounds |
| --- | --- | --- | --- | --- |
| FILTER | **Bipolar DJ filter** (FX punch curves): centre = **open** (small dead zone, CC 64). **Left** = LP darkens (**same 90 Hz–8 kHz LPF** as FX). **Right** = HP thins (**same 40 Hz–4 kHz SVF HPF** as FX). Status shows `0`, `-85%` (LP), or `+72%` (HP). Resonant **2-pole LP + RES** before drive; HP SVF runs first. Double-tap resets to centre. | One-handed tone sweep like the Kaoss FILTER program. | Left: muffled / distant. Right: thin / motorway. Centre: full brass weight. | FIL ENV still blooms on top of the DJ position. |
| RES | 0–1 maps to a resonance amount of 0–3.8 (feedback ×0.48 on the filter state, softened with `tanh` so full throw growls without self-oscillation). | Emphasizes the frequencies right around the LP cutoff, adding a focused peak — a honk or growl in the midrange. | Up: more nasal, more growl, more “engine harmonic.” Down: smoother, less pointed. | ROAR sits at 0.62 for a reason. A little resonance is the difference between a pad and a snarl. |
| FIL ENV | 0–1. At the peak of the fade-in, cutoff is multiplied by 1 + 2.5 × this knob (up to 3.5×), then clamped to 16000 Hz. | How much the filter opens as you hold the note (and closes as you release). At 0, the filter stays on the LP setting. The release of this fade uses AMP R's time, not FIL A. | Up: the note starts darker and blooms brighter. Down: less movement; more static tone. | High FIL ENV plus a slow FIL A is the classic brass swell. SWELL uses 0.72. |
| FIL A | 0–1 maps exponentially from 0.02 s to 8.0 s. | How long the filter takes to open after you press a key. | Up: a slower brightness swell (more cinematic). Down: the tone opens quickly. | For a slower swell, turn this up. SWELL is already 1.18 s; the top of the knob is 8 s. |
| AMP A | 0–1 maps exponentially from 0.008 s to 4.5 s. | How long the volume takes to fade in after you press a key. | Up: a slower, softer rise. Down: a faster, more immediate hit. ROAR is 32 ms, almost a switch-on. | Long AMP A plus long FIL A is the slow brass arrival. Short AMP A is the engine already at speed. |
| AMP R | 0–1 maps exponentially from 0.05 s to 12.0 s. This time also fades the filter closed. | How long volume (and the filter bloom) take to fade out after you lift, or after sustain is released. | Up: a long tail that hangs in the reverb. Down: a quicker stop. | Long tails feel huge, but they also occupy the 6 voice slots. ROAR at 9.12 s needs few notes. |
| ATK PITCH | **Bipolar attack swoop** (engine param 15, unchanged on the wire): centre = **0 st** (CC 64, 6% dead zone). Up to **±11 st** at the ends. Re-arms on held notes when you move the slider. | Positive: start sharp, glide down into the held note. Negative: start flat, glide up. | Away from centre: wider attack portamento. Centre: in tune from the attack. | Factory presets keep legacy positive swoops (mapped onto the top half). Double-tap resets to centre. |
| REL PITCH | **Bipolar release glide** (param 10): centre = **0 st**. On **note off**, pitch glides **up** or **down** up to **±11 st** over the same time as **AMP R** (amp release). | Mirrors ATK PITCH but on the tail after you lift. | Up: release bends sharp. Down: release falls flat. | Pair with long AMP R for Vangelis-style falls. Double-tap resets to centre. |

## FX page

> **FX labels now match the sliders.** The DRIVE bar changes drive, CHORUS changes chorus, and so on, including hardware knobs 1–6 via `br_ui_param_index` ([PR #133](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/133)). If your Pi still feels like DRIVE is changing brilliance, it is running a build from before that fix — redeploy current master.

On-screen labels, in order: DRIVE, CHORUS, GLUE, VERB, DAMP, BRILL. Rows 7 and 8 are blank. Chain after the voice: drive, then chorus, then glue (compressor), then dark reverb, then a limiter with no slider. The limiter starts catching peaks above 0.88. Chorus is off below 0.001; reverb is off below 0.01. Brilliance is a voice effect (a light metallic shimmer), not a post-effect, even though it lives on this page.

| Label | Range | What it does | Up / down | For big sounds |
| --- | --- | --- | --- | --- |
| DRIVE | 0–1 maps to a pre-gain of **1 + knob^1.1 × 18**, then soft clip and stereo-linked auto-level. Chords automatically get poly headroom so they do not grind as hard as a single loud note. | Pushes the signal into saturation so extra harmonics appear — grit, heat, and the sense that something is working too hard. This is the exhaust rasp. Stereo width survives this stage, so WIDTH and unison panning still read after you turn drive up. | Up: dirtier, more harmonic edge, louder into the later effects. Down: cleaner, more polite. | Turn this up for motorcycle growl. ROAR is 0.78 (pre-gain about 14.7). The limiter will hold the ceiling. |
| CHORUS | 0–1. Off below 0.001. Rate is a slow 0.12–0.50 Hz swirl (one cycle every 2–8 seconds). Delay sits around 22 ms with only 1 ms of wobble, and three staggered BBD-style taps spread the sound left and right. The wet mix eases in gently from the bottom of the slider. | A slow, small pitch/time wobble that makes one sound feel like several, and spreads it across the speakers. This is motion and ensemble thickening, not a room. | Up: more swirl, more stereo, a slightly detuned shimmer. Down: more still and centered. Off at 0. | ENGINE uses 0.72 for that wide motorway wash. Too much can feel seasick; too little feels dry and close. |
| GLUE | 0–1. Threshold falls from about 0.66 to 0.12 as the knob rises; ratio rises from 1:1 to ~6.5:1 (`1 + knob × 5.5`). Attack is about 4 ms, release about 65 ms. | A compressor that evens out loud and quiet parts so the sound feels solid and “glued” together, more like a finished record than a raw wave. | Up: more even, more dense, peaks get squashed harder. Down: more dynamics, more up-and-down in level. | Factory glue spans 0.52–0.68 (ROAR is 0.68 at ~4.4:1). That helps sound loud without the limiter doing all the work. |
| VERB | 0–1. Off below 0.01. Size is 0.25–0.95; the delay line itself is 1.8 s long. | How much of the dark reverb is mixed in, and how large that space is. Reverb is the sound of the note continuing in a room or a canyon after the dry sound. | Up: wetter, bigger, further away. Down: drier and closer. Off at 0. | High reverb is the mountain-road distance. ENGINE is 0.82. Pair it with DAMP so the space stays dark, not bright and splashy. |
| DAMP | 0–1 crossfades the reverb wet path from bright delay taps toward a low-passed tail (~140 Hz–9.3 kHz on the feedback path). Higher knob means a darker, shorter-in-feel tail. | A tone control on the reverb wet only (not the dry voice). This is why the engine calls it a dark verb: the reflections lose treble. | Up: darker, gloomier, more distant space. Down: brighter, more audible shimmer in the tail. | Keep this high for far-away mountains. ROAR is the darkest at knob 0.82. |
| BRILL | 0–1. Off at or below 0.02. | Ring-mod shimmer at ~2.02× the note; depth is strong but soft-clipped (`tanh`) so full throw is clearly audible without pure hash. | Up: metallic “razor” edge. Down: plainer tone. | ROAR is the brightest factory patch at 0.32; a little goes farther than before. |

## Recipes

Start from a preset, then change only the sliders below. The names here are the words on the bars.

### More motorcycle growl

Start from ROAR (or ENGINE if you already like the distance). Play few notes in the low register.

1. Raise SUB toward 0.80–1.00 for more octave-down rumble.
2. Raise DRIVE toward 0.85–1.00 for exhaust rasp.
3. Raise RES toward 0.70–0.85 so the filter snarls around the cutoff.
4. Nudge **FILTER** left a little (ROAR is already slightly LP) if it is still too open.
5. Raise UNISON toward 1.00 if you want all four copies fully in.
6. Keep AMP A short (ROAR's 0.22 is already 32 ms) so it feels like the engine is already at speed.

### Slower swell

Start from SWELL. Hold chords and wait for the fade-in to finish before you change anything else.

1. Raise AMP A toward 0.75–1.00 (up to 4.5 s) so volume arrives more slowly.
2. Raise FIL A toward 0.80–1.00 (up to 8 s) so brightness blooms even later.
3. Raise or keep FIL ENV high (0.72 or above) so that slow filter move is dramatic.
4. Raise AMP R if you want the chord to hang longer after you lift (up to 12 s at 1.00).

### Darker and farther away

Start from ENGINE, which is already the distant motorway pad.

1. Nudge **FILTER** left so less treble comes from the dry sound.
2. Nudge **FILTER** right (ENGINE preset is already HP-heavy) to thin the close-up bass.
3. Raise VERB toward 0.90–1.00.
4. Raise DAMP so the tail gets darker (closer to ROAR's 0.82 / 1210 Hz, or higher).
5. Lower BRILL toward 0.05 or below to kill the metallic edge.
6. Optionally lower LEVEL a little so the reverb, not the dry attack, is what you notice.

### Wider

Start from ENGINE, already the widest factory patch, or add width to ROAR without losing the growl.

1. Raise WIDTH toward 1.00 so low notes sit left and high notes sit right.
2. Raise SPREAD and keep UNISON high. Both are safe to turn up now; the copies stay in a tight cluster.
3. Raise DETUNE a little if you want that cluster a bit looser.
4. Raise CHORUS toward ENGINE's 0.72 or a bit higher.

## On-device slider audit (`br-audit`)

Headless sweep of every BR param (min / mid / max from a neutral patch; no WAV files). Metrics include RMS, stereo width, spectral centroid/bands, crest, and reverb tail tilt. Prints a plain-text **PASS / WEAK / DEAD** table to stdout. CI enforces all **PASS** via `cargo test -p jambox-core br_audit_all_sliders_pass`.

From Ray’s PC (after deploy):

```bash
python deploy/pi_talk.py run -- /home/pi/pi-midi-toolkit/bin/jambox-engine br-audit
```

On a `ray` home install, swap the path to `/home/ray/pi-midi-toolkit/bin/jambox-engine` if that is where `deploy_master.py` drops binaries.

**UI dependencies:** when **UNISON** is low, **DETUNE** and **SPREAD** labels dim and show `↑U`; the status line says “raise UNISON”. **PWM** always affects the pulse component of the CS-80 blend (no extra hint).

## Known limits

- **6** sounding notes at once. A new note takes a free slot first so a releasing tail can keep ringing; when all six are busy, it steals the oldest release, then the oldest held note. Unavoidable steals fade in over **8 ms** (`BR_STEAL_FADE_SEC`) and keep the current amp level instead of clicking. Long AMP R values (especially ROAR at 9.12 s) will fill the six slots if you play too many keys.
- At most **4** unison copies per note, blended continuously. That is still the main CPU cost. If the unit gets noisy or stutters, drop UNISON first, then play fewer overlapping notes.
- There is no true 8-voice, dual-layer CS-80 mode in this code. One note is one voice, plus unison copies, a sub, and optional octave saws — not two independently patched layers.
- **DETUNE** and **SPREAD** matter most when more than one unison copy is audible.
- Filter release is locked to **AMP R**. **ATK PITCH** attack time scales with swoop amount; **REL PITCH** follows **AMP R** on release. The dry/wet oscillator mix (62% saw, 38% pulse), the small analog drift, and the limiter have no sliders.
- BR patches are not saved in the session and have no SAVE button. Double-tap restores the **selected preset's** value for that slider, not always SWELL.

Values and labels are from current `master`: `crates/jambox-core/src/br.rs` and the pidi-native BR UI. FX label wiring was fixed in [PR #133](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/133). [PR #134](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/134) is open and only adds navigation regression tests; it does not change the FX page.

## Sources

- [crates/jambox-core/src/br.rs](https://github.com/HyruleanHero1988/pi-midi-toolkit/blob/master/crates/jambox-core/src/br.rs)
- [crates/pidi-native/src/model.rs](https://github.com/HyruleanHero1988/pi-midi-toolkit/blob/master/crates/pidi-native/src/model.rs)
- [crates/pidi-native/src/scene.rs](https://github.com/HyruleanHero1988/pi-midi-toolkit/blob/master/crates/pidi-native/src/scene.rs)