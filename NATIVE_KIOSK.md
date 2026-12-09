# Native jambox kiosk

Status: **active kiosk** (SDL/KMSDRM + GLES2)

Rust-only appliance UI for the Pi TFT70. `jambox-engine` + `pidi-native` are the
runtime.

**Screen reference (native captures):** [docs/index.html](docs/index.html)

![HOME](docs/screens/00-home.png)


## Architecture

- `pidi-native` — SDL/KMSDRM + GLES2, mode shell, touch (prefer `--touch evdev`)
- `jambox-engine` — audio, MIDI, transport, clips, KAOSS, repeats
- On-disk phrases/presets/songs stay readable; adapters live in Rust

## Modes

| Mode | Status |
|---|---|
| KAOSS + drums | Full-width pad (Tk layout); axes/cursor; scale/key/oct/gate pickers, HOLD, FULL PAD, CELLS/GLOW, trail/ripples, WIPE FX, CH, OUT; Kaoss CC#12/13/92 when OUT is USB/BOTH. SEQ records pad XY/program/gate and plays them back through the touch engine. On-screen drums live on SEQ. |
| Nav shell / HOME | Top chrome (PiDI / HOME / POWER / jam tabs); Home 5-col HOME_TILES (Mix + MAP; scroll if needed) |
| PADS | Launch/stop from `phrases/pad-XX.json`; PLAY/EDIT; REC/TRIG/MODE/CLEAR; SEQ→PAD; OUT cycle; **QNT** BAR/BEAT/OFF |
| SYNTH | Morph A/B wave pick, tone/level/atk/rel, **FLANGE** mix + **RATE**, vibrato, scope, kit macros, C4–B4 keys, **SAVE AS** (bake morph→`user-wavetables/` + `.fx.json`); Settings **FLANGE** insert on voice/bus |
| SEQ | Backbone REC → engine loop clip; KEEP/DROP/UNDO; len×2/÷2/EXTEND; →PAD; PLAY/STOP/CLEAR/BPM; **QNT** BAR/BEAT/OFF. Top-chrome **REC/STOP** arms recording from any mode. Armed REC captures SYNTH keys, drums, CHORDS, KAOSS gestures, and incoming MIDI. First take auto-trims leading/trailing dead air (Tk parity). |
| MIX | LIVE / KIT plus SEQ **DRM** / **KEY** / **KSS**, then **MIC** (USB capture), then 16 pad levels. SEQ drums, keys, and Kaoss share one clip but mix independently. |
| FX | Eight master-bus punch-in pads: RPT, TAPE, LPF, HPF, SEND, SLICE, DROP, CRUSH. **GRAB** freezes the last ~4s of the master into a loop; **SET** opens punch options (**PRIO**, RPT mode, GRID, AFTERTOUCH, DRY). Slide Y to set amount, tap to arm. Songs / SEQ / live / mic all hear punch-in. [Punch-in reference](docs/index.html#punch). |
| EFFECTS | Insert rack (BUS / VOICE / DRUMS): DRIVE, DELAY, REVERB, FLANGE, CHORUS, PHASER wet mixes. Per-effect **EDIT** opens fine-tune knobs (delay time/fb, reverb size, flanger/chorus/phaser rate·depth·fb). Mix trims live on MIX. |
| CHORDS | Omnichord-style circle-of-fifths buttons (MAJ/min/7 + combos), wide **strumplate** with vertical pluck lines (swipe left→right), 2×4 **palette**, **PROGS** (named progressions in the chosen key), LOCAL/USB/BOTH. Block chords (buttons/palette) and harp strums record into SEQ / pad REC while those are armed. |
| ARP | Authored relative-step arpeggiator (MPK Mini orders: UP / DOWN / IN↑ / IN↓ / EX↑ / EX↓ / RAND / ORD), time division, extra octaves, gate, LATCH. Play a root to run the pattern; once latched, the next key retargets the root without stopping the loop. Held-chord “keys are the pool” arp is a later separate mode. |
| SONGS | List `songs/*.mid`, SMF→clip PLAY/STOP/LOOP, SAVE SEQ, OUT cycle |
| PRESETS | 8 slots save/load synth + pad bank to `user-presets/` |
      <p class="lede">Appliance hub: panic, audio reopen, Wi‑Fi, font, software update, and doors into LOG / PORTS.</p>
| LOG | Engine counters + recent action lines |
| Session | Autosave `settings.json` (synth/kaoss/tempo/OUT prefs) |

## Appliance-oriented hooks

Map, WIFI, and UPDATE call host tools when present (`midi-engine`, `nmcli`,
in-process GitHub OTA). The USB Wi‑Fi dongle is powered while SET → WIFI or UPDATE is open, or
while SET → NET is latched for SSH (`pi-wifi-power.sh` + `uhubctl`). Ethernet
and USB MIDI stay up. On a Windows host those actions report they belong on the Pi. Bin deploy
remains `deploy/build-pi-bins.sh` / `deploy/deploy.sh`.

**SET→PROBE** appends one cheap health line every ~2s to `probe.log` (xruns,
callback µs, reconnects, loadavg, throttle flags). Toggle it off the same
button; leave it on during a play session if the box is choking.

## User data (do not wipe)

All user-editable appliance content lives under one XDG-style root:

```text
${PIDI_DATA_ROOT:-${XDG_DATA_HOME:-$HOME/.local/share}/pidi}/
  settings.json
  probe.log             # SET→PROBE local health samples
  songs/
  phrases/              # pad-01.json …
  user-presets/
  user-wavetables/      # SAVE AS + .fx.json
  .wifi-credentials
  takes/
```

Code, factory wavetables, and engines stay in `PIDI_REPO_ROOT` (the git tree).
SET→UPDATE must never touch the data root. Migrate an existing lab box with
`./deploy/migrate-user-data.sh`.

## Remaining non-parity (vs Tk)

Map remap *editing* (learn/map JSON UI) is still thinner than full `midi-engine`
learn workflows — Map mode starts/stops thru and lists ports. Wavetable
hot-reload after SAVE AS refreshes the UI bank; the running engine picks up
new tables on next MorphPair / restart if indices drift.

## Run (host)

```bash
cargo test -p pidi-native -p jambox-protocol -p jambox-core
cargo run -p jambox-engine -- run --null-audio --tcp --control 127.0.0.1:17890
cargo run -p pidi-native -- --tcp --control 127.0.0.1:17890 --display dummy --frames 30
```

## Pi appliance

OTA: SET → UPDATE overlays `master`, then copies staged
`dist/aarch64/{midi-engine,jambox-engine,pidi-native}` onto `bin/`
(or `dist/armv7` on a legacy 32-bit card). Bins are not in git; use
deploy, CI workflow artifacts, or release tarballs (`bins-aarch64-<sha>`).
Audio engines restart; the
kiosk stays on the panel and re-execs itself if `pidi-native` was
replaced (never `systemctl stop` / `pkill` the UI — that blanks KMSDRM
and kills the installer). After crate changes land on `master`, CI
rebuilds the aarch64 ELFs and publishes artifacts (see
`.github/workflows/build-pi-bins.yml`).

Manual cross-build (WSL Ubuntu 22.04 / Debian, or a cloud-agent VM):

```bash
PACKAGES=jambox-engine,pidi-native ./deploy/build-pi-bins.sh
```

Deploy bins to `~/pi-midi-toolkit/bin/`, then:

```bash
sudo systemctl stop lightdm
sudo systemctl mask lightdm   # keep KMSDRM free
sudo systemctl enable --now jambox-engine pidi-native
```

Unit defaults: `--display sdl --touch evdev`. Optional:

- `--evdev /dev/input/event4` if autodetect picks ADS7846
- `--phrases /path/to/phrases`
`PIDI_DATA_ROOT` — appliance user-data root (`songs/`, `phrases/`,
  `user-presets/`, `user-wavetables/`, `settings.json`). systemd sets this to
  `%h/.local/share/pidi`. Specific `PIDI_*_DIR` / `PIDI_SETTINGS_PATH` /
  `JAMBOX_USER_WAVETABLES` still win when set.
- `PIDI_PRESETS_DIR`, `PIDI_SONGS_DIR`, `PIDI_PHRASES_DIR`, `JAMBOX_USER_WAVETABLES`

Migrate existing Tk / cwd libraries into the data root with
`deploy/migrate-user-data.sh` (idempotent; never deletes the originals).

## Touch notes

Type-B `ABS_MT_*` only. Legacy `ABS_X`/`ABS_Y` ignored. Prefer FT5x06/Goodix
over ADS7846 when autodetecting.

## TFT idle blanking

`pidi-native` dims the panel backlight after a configurable idle timeout
(`screensaver::IdleWatch`, default 3 min). Touch always resets the timer and
wakes a blanked screen (first tap after wake is consumed). **Hardware MIDI**
(note on/off, CC, pitch bend, channel/poly pressure) also resets the idle timer
(rate-limited ~250 ms); a note that wakes the panel still reaches
`jambox-engine`. MIDI clock and active sensing do not count as activity.
Sysfs backlight under `/sys/class/backlight/` — not HDMI DPMS.
