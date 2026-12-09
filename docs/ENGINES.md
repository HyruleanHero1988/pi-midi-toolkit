# PiDI swappable synth engines (Clipper porting guide)

PiDI separates **UI** (remote control) from **jambox-core** (DSP + MIDI) and **jambox-engine** (realtime I/O). Keys-bus audio never passes through the kiosk process. Clipper FM-1 ([`isod89/clipper-fm1`](https://github.com/isod89/clipper-fm1), GPL-3.0-only) uses a fixed `engine_t` vtable per algorithm; PiDI mirrors that with enum dispatch in `jambox-core::engines` so the audio callback stays allocation-free.

## Faithful-port rule (required)

Every Clipper ENG port must sound like Clipper. No approximations, simplifications, or caveat handoffs.

- Keep GPL-3.0-only headers from Clipper sources.
- Reproduce fixed-point integer math (**Q15/Q32**), same rounding, wraparound, and saturation — not f32 stand-ins. Shared primitives live in `engines/clipper/q15.rs` + `tables.rs` (from `tools/gen_tables.py`).
- Preserve per-part / per-voice state when Clipper does (e.g. `str_lfo[NPART]`, `unison_spread` / `*_spread`).
- Match presets, parameter curves, envelopes, filters, and tables.
- Add **golden-vector** tests from the C algorithm for fixed inputs; keep Pi 4 CPU benches. Pi headroom is not a reason to simplify.
- Hardware-only mismatches (FM-1 keyboard vs Pi audio / host sample rate vs Clipper `FS=44100`): match as closely as possible and explain exactly why in the PR body — never silently.
- ACID / ANALOG remaining fidelity work is ticketed in [`CLIPPER_FIDELITY.md`](CLIPPER_FIDELITY.md) (Q15 ladder/mono, `fmod_tick` MODEL family, goldens, UI/protocol gaps).

## Architecture mapping (Clipper → PiDI)

| Clipper | PiDI |
|--------|------|
| `engine_t` (`core.h`) | `ClipperEngineId` + engine module (`eng_*.c` → `engines/clipper/*.rs`) |
| `P_E0..P_E7` (0..127) | `CLIPPER_PARAM_COUNT` (8); UI + MPK K1–K8 via `clipper_param` |
| `voice_t::s[]`, `ph[]` | Per-voice state struct (e.g. `LofiVoiceState`) |
| `eng_arena` on engine switch | `ClipperSynth::prepare_switch` (notes off, params reset) |
| `voice.c` allocation | `ClipperSynth` fixed pool (`MAX_CLIPPER_VOICES` = 8) |
| Existing Pi modes (wavetable, FM, BR) | Unchanged DSP; `KeysBackend` + `FmEnable` / `BrEnable` flags |

**Runtime selection:** `KeysBackend` (`Wavetable`, `Fm`, `Br`, `Space`, `Clipper`) via `keys_backend` / mode flags. Switching backends calls `all_notes_off` on the previous bus (same glitch policy as FM ↔ BR today). Clipper engine changes inside ENG mode use `clipper_engine` + `prepare_switch`.

**MPK knobs:** In ENG mode the engine uses `knob_map "engines"`; K1–K8 (CC 70–77) are handled in the kiosk like BR sliders and sent as `clipper_param`.

## Adding a new Clipper engine

1. **Read Clipper** — `firmware/src/eng_<name>.c` + any `*_tables.h`. Keep GPL-3.0-only file headers and copyright when copying logic.
2. **Implement** — `crates/jambox-core/src/engines/clipper/<name>.rs` with `note_on`, `render_block`, optional custom amp (STEP env, etc.).
3. **Register** — Extend `ClipperEngineId`, set `is_ported()`, `param_labels()`, `default_params()`, and add an arm in `ClipperSynth::render_stereo`.
4. **Catalog** — Update `CLIPPER_ENGINE_CATALOG` in `catalog.rs` (`ported: true`, effort note).
5. **UI** — Engine picker on **ENGINES** home tile (`UiMode::Eng`) already lists all engines via PREV/NEXT; ported engines should expose eight row labels.
6. **Bench** — Extend `jambox-engine bench --clipper` or add a `#[test]` timing guard in `synth.rs` (no WAV rendering in CI).

Constraints: no `dyn` or heap allocs in `render`; use pre-sized scratch inside `ClipperSynth` (`scratch[MAX_CLIPPER_BLOCK]`).

## Ported in this series

| Engine | Clipper # | Module | Listen for |
|--------|-----------|--------|------------|
| **LOFI** | 3 | `engines/clipper/lofi.rs` | Chip/8-bit character: pulse, triangle, saw, noise, WRAM tables; SWEEP bend; STEP mode with CRSH decay; ARP patterns. Default preset flavour: **GAME LEAD** / **8BIT ARP** (CHIP=2, WAVE=0). |
| **NOISE** | 11 | `engines/clipper/noise.rs` | Filtered noise: ANLG / DUST / LFSR / META; COLR white→pink→brown; resonant SVF; drift; crush. Default flavour: **WIND** (MODE=0, COLR=64, FREQ=70, RES=100, TRK=127, DRFT=70). In LFSR/META modes, DENS selects register length and CRSH is clock offset (semitones). |
| **ACID** | 14 | `engines/clipper/acid.rs` | TB-303-style: SAW/SQR → ladder → HPF/drive; filter ENV/DEC; accent (vel≥120) + SWP capacitor. Default: **ACID LINE**. Q15 ladder + mono landed [#193](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/193); open items: [`CLIPPER_FIDELITY.md`](CLIPPER_FIDELITY.md) **CF-ACID-5…7**. |
| **ANALOG** | 0 | `engines/clipper/analog.rs` | Dual osc (SAW/SQR/TRI/SIN/PWM) + noise + drive + `fmod_tick` MODELs (default SVF LPF); DTN/MIX/KTR. Q15 + full MODEL family [#194](https://github.com/HyruleanHero1988/pi-midi-toolkit/pull/194); open items: [`CLIPPER_FIDELITY.md`](CLIPPER_FIDELITY.md) **CF-ANALOG-5…8**. |
| **STRINGS** | 15 | `engines/clipper/strings.rs` | Ensemble: 16'/8'/4' divide-down + 3 chorus taps (ENS/RATE) + SVF. Default: **SOLINA**. Q15/Q32 + `strings_spread` (Clipper 1.2 UNISON); one `ClipperSynth` = one part LFO. |
| **PHASE** | 2 | `engines/clipper/phase.rs` | CZ-style phase distortion: WAVE/WAVE2, DCW+ENV bend, DTN second line (MIX/RING), SUB. Q15/Q32 + `phase_spread`. |
| **DIGITAL** | 1 | `engines/clipper/digital.rs` | 4-op FM, 8 algorithms, ratios, INDEX+mod envelope, FB. Q15/Q32 + `digital_spread`. |
| **FORMANT** | 5 | `engines/clipper/formant.rs` | Glottal pulse → cascade resonators (A E I O U); TALK/SHIFT/BUZZ/BRTH/Q/RAND. Q30 `fres_coef` + shared breath LFSR. |
| **DRAWBAR** | 7 | `engines/clipper/drawbar.rs` | Tonewheel organ: 9 sine partials, REG + SUB/BODY/TOP, PERC/CLICK/DRV, dual-rotor ROTR. Q15/`sine_lut` + per-part `DrawbarTrkState`. Default: **SOUL ORGAN**. |
| **TRIO** | 6 | `engines/clipper/trio.rs` | 3 osc (saw/pulse/tri/noise/combos) + RING/SYNC into multimode SVF; INT2/INT3/DTN. Q15 polyBLEP + `trio_spread`. Default: **FAT BASS**. |
| **WAVE** | 13 | `engines/clipper/wave.rs` | Wavetable morph from Clipper `WT_SPEC` spectra + mip IFFT; POS/DTN/SUB; SVF+drive. Default: **WT BASIC**. |
| **JUNO** | 21 | `engines/clipper/juno.rs` | DCO saw/pulse/S+P + sub/noise, HPF positions, Q15 Zavalishin ladder; `juno_spread`. CHOR is FX-side. Default: **JUNO 106 PAD**. |
| **VPS** | 17 | `engines/clipper/vps.rs` | Vector phaseshaping: D/V bent-phase sine, VENV formant sweep, OSC2+SUB into SVF. Q15/Q32 + `vps_spread`. Default: **VPS LEAD**. |
| **TERRAIN** | 18 | `engines/clipper/terrain.rs` | Wave-terrain orbit over Clipper `terrain_tables.h` (8×32×32); ORB/DRIFT; SVF. Default: **TERRAIN**. |
| **MACRO** | 16 | `engines/clipper/macro_osc.rs` | Plaits-style CHORD/SWARM/ADDTV/SPEECH + LPG; Q15; `macro_spread` + per-part `mac_t`. Default: **CHORD STAB**. |
| **VECTOR** | 22 | `engines/clipper/vector.rs` | 4-corner morph over Clipper `VEC_WAVE` mips; MOVE paths; SVF. Default: **VS PAD**. |
| **WSEQ** | 20 | `engines/clipper/wseq.rs` | Wave sequencing over Clipper FMX waves; XFADE/LOOP; 120 BPM default; `wseq_spread`. Default: **WAVE STEPS**. |
| **FMX** | 19 | `engines/clipper/fmx.rs` | WAVE/PM/FM/RING + factory. |
| **FM6** | 9 | `engines/clipper/fm6.rs` + `clipper-fm6-sys` | msfa 6-op + factory. |
| **HYBRID** | 12 | `engines/clipper/hybrid.rs` | 3-osc factory patches (CLIPPER default). |
| **GRAIN** | 8 | `engines/clipper/grain.rs` | Granular over SAMPLE ROM; VOX CLOUD defaults. |
| **SAMPLE** | 4 | `engines/clipper/sample.rs` | IMA ADPCM over Clipper VOX/GLASS/PAD/AIR ROM. Default: **SAMPLE CHOIR**. |
| **PHYS** | 10 | `engines/clipper/phys.rs` | Modal / KS / membrane / sympathetic; Clipper `phys_dsp.c`/`phys_symp.c` fixed-point. Default: **BELL TREE**. |

## All 23 Clipper engines (effort hints)

Indices match Clipper `ENGINES[]` / editor protocol (`core.h`).

| # | Name | Ported | Effort |
|---|------|--------|--------|
| 0 | ANALOG | **yes** | Done |
| 1 | DIGITAL | **yes** | Done |
| 2 | PHASE | **yes** | Done |
| 3 | LOFI | **yes** | Done |
| 4 | SAMPLE | **yes** | Done (IMA ADPCM ROM) |
| 5 | FORMANT | **yes** | Done |
| 6 | TRIO | **yes** | Done |
| 7 | DRAWBAR | **yes** | Done |
| 8 | GRAIN | **yes** | Done (granular over SAMPLE ROM) |
| 9 | FM6 | | Large — msfa 6-op |
| 10 | PHYS | **yes** | Done (DaisySP/Rings Q fixed-point) |
| 11 | NOISE | **yes** | Done |
| 12 | HYBRID | **yes** | Done (vendored factory patches) |
| 13 | WAVE | **yes** | Done |
| 14 | ACID | **yes** | Done |
| 15 | STRINGS | **yes** | Done |
| 16 | MACRO | **yes** | Done |
| 17 | VPS | **yes** | Done |
| 18 | TERRAIN | **yes** | Done |
| 19 | FMX | **yes** | Done (WAVE/PM/FM/RING + factory) |
| 20 | WSEQ | **yes** | Done |
| 21 | JUNO | **yes** | Done |
| 22 | VECTOR | **yes** | Done |

Full strings live in `CLIPPER_ENGINE_CATALOG` (`jambox-core/src/engines/catalog.rs`).

## CPU check (offline)

On a dev host (not the Pi):

```bash
cargo test -p jambox-core lofi_bench_headroom_pi4_block -- --nocapture
cargo test -p jambox-core noise_bench_headroom_pi4_block -- --nocapture
cargo test -p jambox-core acid_bench_headroom_pi4_block -- --nocapture
cargo test -p jambox-core analog_bench_headroom_pi4_block -- --nocapture
cargo test -p jambox-core strings_bench_headroom_pi4_block -- --nocapture
cargo test -p jambox-core phase_bench_headroom_pi4_block -- --nocapture
# or, when ALSA deps are available:
cargo run -p jambox-engine -- bench --clipper --block 256 --seconds 5 --voices 8
```

Report **% of one core** and **worst block µs** vs block budget (e.g. 256 @ 48 kHz ≈ 5333 µs).

## Licensing

PiDI is **GPL-3.0-or-later**. Files ported from Clipper remain **GPL-3.0-only** with Clipper copyright notices in the file header (see `lofi.rs`).