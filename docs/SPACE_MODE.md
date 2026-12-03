# PiDI 3D SPACE mode (binaural headphones)

Binaural spatial audio for headphones: the keys/synth bus is filtered with MIT KEMAR head-related transfer functions (HRTFs) so one virtual source can be placed around the listener’s head.

## How to open it

1. From **HOME**, tap the **3D SPACE** tile (short nav label **3D**).
2. Use **headphones**. Speaker playback will not match the HRTF tuning.
3. Play from the on-screen keyboard, a USB keybed, or MIDI routed like SYNTH mode.

Entering **3D** turns on the wavetable melody path (not FM or BR) and enables binaural processing on the **keys bus** only. Drums and mic punch stay in place in the stereo field.

## Controls

| Control | What it does |
| --- | --- |
| **XY pad** (left) | Source position. **X** = left/right; **Y** = front/back (center of pad = your head). Orange dot shows the source. |
| **LEVEL** | Voice loudness on the keys bus (same engine parameter as SYNTH **LEVEL**). |
| **MORPH** / **TONE** | Wavetable morph and tone — same as SYNTH. |
| **ELEV** | Height **−40° … +90°** (KEMAR elevation range, clamped). |
| **DIST** | Distance: quieter level, darker highs (air absorption), and more diffuse “far” reverb wet. |
| **ATTACK** | Amp attack time for live keys. |
| **OCT− / OCT+** | On-screen keyboard octave. |

Hardware knobs **K1–K8** follow the on-screen slider order (LEVEL → MORPH → TONE → ELEV → DIST → ATTACK).

## HRTF data and limits

- **Dataset:** MIT KEMAR **compact** set ([`compact.zip`](https://sound.media.mit.edu/resources/KEMAR/compact.zip)).
- **License / attribution:** Copyright 1994 MIT Media Laboratory — free use with **citation** of Gardner & Martin, *HRTF Measurements of a KEMAR Dummy-Head Microphone*, MIT Media Lab, 1994. See `scripts/build_kemar_hrtf.py` and `crates/jambox-core/src/kemar_hrtf_data.rs` (generated offline; nothing is downloaded at runtime).
- **Embedded grid:** 7 elevations × 7 azimuths, 64-tap FIRs per ear @ 48 kHz, bilinear interpolation + smoothed coefficient crossfades while you drag the source.
- **ITD:** Fractional interaural delay (~±32 samples max) before the FIRs.

**What to expect by ear**

- **Left/right** and **near-front** cues are the strongest.
- **Front vs back** and **height** are weaker — a generic dummy head cannot match your anatomy.
- **DIST** adds obvious dulling and wash; use it for “far” sources, not subtle room tone.

## CPU (Raspberry Pi 4 class)

Per active block, one spatialized keys bus costs about **~130 MACs/sample** (2×64-tap FIR + ITD + distance one-pole/Reverb), or **~6.2M MACs/s** at 48 kHz mono-in → stereo-out — small next to wavetable voices. Each additional independent source would duplicate that cost (today: **one** bus-wide source).

## Extending to multiple sources

Today the engine collapses the keys bus to mono and applies one HRTF. To spatialize each voice separately:

1. Instantiate one `SpaceSpatializer` (or a lighter per-voice FIR state) per `VoicePool` group.
2. Feed each group’s pre-pan dry signal before `mix_group_fx`, or skip stereo width when SPACE is on.
3. Sum binaural L/R outputs into `key_bus` instead of replacing after the fact.

See `JamboxEngine::render_span` (search `space_enabled`) and `crates/jambox-core/src/space.rs`.