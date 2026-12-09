# Clipper fidelity follow-ups (ACID / ANALOG)

Trackable work items for the two ENG ports that [`ENGINES.md`](ENGINES.md) still calls out with *fidelity follow-up* notes. This file is the backlog; DSP landings are referenced by PR where they exist on `master`.

**Faithful-port rule (from ENGINES.md):** GPL-3.0-only headers, Q15/Q32 math with the same rounding and saturation as Clipper C, golden vectors from the C algorithm for fixed inputs, Pi 4 CPU benches — no f32 stand-ins in the hot path.

| Clipper source | PiDI module | Shared primitives |
|----------------|-------------|-------------------|
| `firmware/src/eng_acid.c` | `crates/jambox-core/src/engines/clipper/acid.rs` | `q15.rs` (`ladder_*`, `hy_saw`, `acid_block_k`, …) |
| `firmware/src/eng_analog.c` | `crates/jambox-core/src/engines/clipper/analog.rs` | `q15.rs` (`fmod_coef`, `fmod_tick`, osc helpers, …) |
| `firmware/src/dsp.c` | `crates/jambox-core/src/engines/clipper/q15.rs` | `fmod_tick` MODEL family (`FM_SVF` … `FM_HP`) |

**Merged fidelity baseline:** [#193](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/193) (ACID Q15 ladder + mono/poly), [#194](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/194) (ANALOG Q15 + full `fmod_tick`), rolled to `master` in [#220](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/220).

---

## ACID (engine #14) — Q15 ladder + mono

TB-303-style path: polyBLEP saw/square → four-pole ladder → HPF + drive; filter ENV/DEC; accent (`vel ≥ 120`) + SWP capacitor. Mono is the factory default (Clipper `poly=1` + `V_LEGATO`).

### Tickets

| ID | Status | Title | Scope | Acceptance |
|----|--------|-------|-------|------------|
| **CF-ACID-1** | **done** | Q15 ladder DSP | Port `ladder_coef`, `ladder_tick`, `hy_saw`, HPF, drive, and `acid_block_k` / `DECAY_K` envelope refresh at `CLIPPER_CTL` from `eng_acid.c`. | `acid.rs` uses only `q15` helpers; block-rate coef refresh matches C; `cargo test -p jambox-core acid_block_k_monotonic ladder_tick_finite`. |
| **CF-ACID-2** | **done** | Live accent + SWP | Accent from **live** velocity each block (`vel ≥ 120`), not latch-only; SWP capacitor + accent gain on filter/resonance. | `acid_note_on` / `acid_render_block` tests: `accent_restarts_aenv`, `live_accent_follows_velocity`. |
| **CF-ACID-3** | **done** | Mono voice law | Single lead voice: mono stack (PRIO LAST), `V_LEGATO` vs `V_MONO` retrigger, TIME glide (`ENV_LIN` / `SLIDE_T`), optional `slide_glide` from sequencer. | `ClipperSynth` mono path in `synth.rs`; tests: legato keeps `fenv`, mono retrig, glide reaches target. |
| **CF-ACID-4** | **done** | `acid_mono` poly flag | FM-style flag (default **mono**): protocol `acid_mono` / `SynthParam::AcidMono` / ENG UI; poly = per-voice ladder/env/accent (no glide). | `set_acid_mono`; poly + flag-switch tests in `synth.rs`. |
| **CF-ACID-5** | open | End-to-end golden vectors | Capture fixed note/param blocks from `eng_acid.c` (or a tiny C harness on Clipper `FS=44100`) and assert sample-identical Q15 sums in Rust at 44.1 kHz. | New `#[test]` in `acid.rs` or `tests/clipper_golden.rs`; vectors checked in; fails on any rounding drift. |
| **CF-ACID-6** | open | Host sample-rate parity | Document and test `pitch_inc_host` when `jambox-engine` ≠ 44100 Hz (Pi often 48 kHz): same MOS note should match Clipper within documented bit-exact limits or explain residual in PR. | Table in this doc + at least one host-SR golden or waived-with-reason in ENGINES faithful-port section. |
| **CF-ACID-7** | open | Glide / voice-mode IPC | Expose `set_acid_glide`, `set_acid_voice_mode`, `set_acid_slide_glide`, and GLMODE TIME (factory default) on jambox socket + ENG UI — today only `acid_mono` is on the wire. | `protocol.rs` + kiosk control; round-trip test; mono-only glide unchanged in poly. |

### Verification commands

```bash
cargo test -p jambox-core --lib clipper acid
cargo test -p jambox-core acid_bench_headroom_pi4_block -- --nocapture
```

---

## ANALOG (engine #0) — `fmod_tick` MODELs + Q15

Dual band-limited oscillators + noise + drive + Clipper FX **FILTER → MODL** (`P_FMODEL`). Default factory path uses **`FM_SVF`** (groovebox LPF); other MODELs use `fmod_tick` (Moog ladder, MS20, diode, SEM, notch, BP, HP).

### Tickets

| ID | Status | Title | Scope | Acceptance |
|----|--------|-------|-------|------------|
| **CF-ANALOG-1** | **done** | Q15 oscillators + mix | `osc_saw`, `osc_pulse`, `osc_tri_bl`, `osc_sine`, DTN/MIX/KTR, noise, drive, soft-knee @ 16000 per `eng_analog.c`. | Osc golden tests in `analog.rs`; `analog_spread` / `analog_render_block` smoke tests. |
| **CF-ANALOG-2** | **done** | Shared `fmod_coef` / `fmod_tick` | Bit-faithful port of `dsp.c`: `fmod_g`, `zdf_sat`, all eight MODEL arms, full-scale in → half-scale out (same as `tsvf_lp(x/2)` / `ladder_tick >> 1`). | `q15.rs` tests: `fmod_tick_models_impulse_golden`, `fmod_tick_ladder_models_sustain_golden` (MOOG/DIODE). |
| **CF-ANALOG-3** | **done** | Engine filter routing | `analog_render_block_model`: SVF fast-path when `model == FM_SVF`, else `fmod_tick` + shared ladder state `v.ladder[4]`. | `analog_all_fmod_models_nonzero`; non-SVF uses `fmod_tick` in render loop. |
| **CF-ANALOG-4** | **done** | `ClipperSynth::filter_model` | Track-level `P_FMODEL` for ANALOG (also WAVE / VECTOR). | `set_filter_model` / `filter_model`; render passes `self.filter_model` into analog/wave/vector. |
| **CF-ANALOG-5** | open | `P_FMODEL` product surface | Wire filter MODEL to kiosk (FX FILTER page or ENG dev control) and jambox protocol so users can pick Moog/MS20/… like Clipper hardware. | Persisted param; MODEL change does not alloc in `render`; matches Clipper MODEL order (`FM_SVF`..`FM_HP`). |
| **CF-ANALOG-6** | open | Per-MODEL sustain goldens | Extend `fmod_tick` goldens beyond MOOG/DIODE: MS20, SEM, NOTCH, BP, HP (and SVF) under sustained drive — same vectors as a C reference tick loop. | Additional rows in `fmod_tick_ladder_models_sustain_golden` or sibling test; CI stable. |
| **CF-ANALOG-7** | open | Full-block ANALOG goldens | Fixed `eng_analog.c` inputs (wave, params, note) → compare Rust `analog_render_block_model` per MODEL at 44.1 kHz. | Checked-in vectors; all eight MODELs covered for at least one factory preset (e.g. REESE on MOOG, WARM PAD on SVF). |
| **CF-ANALOG-8** | open | Residual C parity gaps | (1) PWM width from shape/mod (`m->shape`, not hardcoded 50% `pw`). (2) Track FLT mod on cutoff (`m->cutoff`). (3) Noise LFSR seed `0x1234567 + voice_age` (PiDI uses fixed seed today). | Each gap either closed with test or documented under faithful-port “hardware-only” exceptions in ENGINES.md. |

### `fmod_tick` MODEL reference (Clipper `P_FMODEL`)

| Model | Constant | Filter character | PiDI `fmod_tick` arm |
|-------|----------|------------------|----------------------|
| SVF LPF (default) | `FM_SVF` | Trapezoidal SVF low-pass | Fast path: `tsvf_lp_q` |
| Moog ladder | `FM_MOOG` | 4-pole ladder | `ladder_tick >> 1` |
| MS20 | `FM_MS20` | Sallen-key style | ZDF `z` coeffs + `zdf_sat` |
| Diode ladder | `FM_DIODE` | Diode filter | 4-stage `z` + `g1` |
| SEM | `FM_SEM` | Steiner-style | SVF core + SEM pre-distortion |
| Notch | `FM_NOTCH` | SVF notch | SVF `tsvf_*` notch tap |
| Band-pass | `FM_BP` | SVF BP | SVF band-pass |
| High-pass | `FM_HP` | SVF HP | SVF high-pass |

### Verification commands

```bash
cargo test -p jambox-core --lib clipper analog
cargo test -p jambox-core fmod_tick_models_impulse_golden fmod_tick_ladder_models_sustain_golden
cargo test -p jambox-core analog_bench_headroom_pi4_block -- --nocapture
```

---

## How to close a ticket

1. Implement in the listed Rust module(s) only — no new heap allocs in `render_block`.
2. Add or extend golden `#[test]`s from Clipper C fixed inputs.
3. Run `cargo test -p jambox-core --lib clipper`.
4. Update the **Status** column in this file and trim the italic *fidelity follow-up* line in [`ENGINES.md`](ENGINES.md) when the engine’s ENGINES row is fully caught up.
5. Note host-SR or FM-1-only deltas explicitly in the PR body (ENGINES faithful-port rule).