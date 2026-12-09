# Pi 4B 64-bit (lab default)

PiDI’s official hardware target is the **Pi 4 Model B / 64-bit Raspberry Pi OS
(Bookworm)**. Lab SSH deploy, local cross-builds, and CI all default to
**`dist/aarch64`**.

Legacy **Pi 2 / armv7** bins under `dist/armv7` remain in the tree for
opt-in rebuilds (`-Arch armv7` / `ARCHES=armv7`), but CI no longer builds or
publishes them. On-device SET→UPDATE still picks the stage dir that matches
the running binary (`aarch64` → `dist/aarch64`, otherwise `dist/armv7`), or
override with `PIDI_DIST_ARCH`.

## Flash a fresh 64-bit image

1. Use Raspberry Pi Imager → **Raspberry Pi OS (64-bit)** Bookworm for Pi 4.
2. Use a **new** SD card. Do not migrate the Pi 2 card.
3. Enable SSH / set the login user in Imager advanced options.
4. Boot, then on the Pi:

```bash
# From a checkout of this repo on the Pi, or scp the script:
sudo bash deploy/setup-pi.sh
```

`setup-pi.sh` installs ALSA + SDL/KMSDRM runtime packages, realtime limits,
and enables `midi-engine` / `jambox-engine` / `pidi-native` units (rewritten
for `$USER` / `$HOME` when not `pi`). On **aarch64** it also runs
`deploy/enable-hifiberry.sh` (exclusive I2S for the DAC+ADC Pro HAT). Override
with `ENABLE_HIFIBERRY=0` on a headless aarch64 box without the HAT, or
`ENABLE_HIFIBERRY=1` on armv7 if you ever attach one.

After setup (or after SD firstboot), **reboot once** so `aplay -l` shows
`sndrpihifiberry` only (no Headphones). The unit ships with `--output hifiberry`;
the engine opens play+capture duplex on that `hw:CARD=` device.

## Build aarch64 engines (PC)

Bookworm-safe glibc floor: Ubuntu 22.04 WSL or Docker (same as CI).

```powershell
.\deploy\build-pi-bins.ps1 -Arch aarch64
# legacy: .\deploy\build-pi-bins.ps1 -Arch armv7
```

```bash
./deploy/build-pi-bins.sh                 # aarch64 (default)
ARCHES=armv7 ./deploy/build-pi-bins.sh    # legacy Pi 2
```

Stages `dist/aarch64/{midi-engine,jambox-engine,pidi-native}` + `VERSION`.

## Deploy to the Pi 4

```powershell
python deploy_master.py
# or
python apps/pidi/scripts/deploy/deploy_native.py
```

```bash
USE_STAGED=1 WITH_JAMBOX=1 ./deploy/deploy.sh <user>@<pi-ip>
# PI_DIST_ARCH defaults to aarch64; set PI_DIST_ARCH=armv7 for a legacy Pi
```

After first deploy, mask LightDM so KMSDRM can own the panel (see
`setup-pi.sh` output), then restart the units.

## HiFiBerry (DAC+ADC Pro)

Canonical script: `deploy/enable-hifiberry.sh` (idempotent).

| Path | What runs it |
|------|----------------|
| Fresh Pi after `setup-pi.sh` | auto on aarch64 |
| Pi 4 SD firstboot | `_pidi_pi4_firstboot.sh` |
| SD image prep | `_prepare_pi4_sd*.sh` patches `config.txt` offline (`SKIP_RUNTIME=1`) |
| Manual / repair | `sudo bash deploy/enable-hifiberry.sh` |

It sets `dtparam=audio=off`, `dtoverlay=vc4-kms-v3d,noaudio`,
`dtoverlay=hifiberry-dacplusadcpro`, forces `--output hifiberry` on the unit,
and unmutes Digital when the card is already loaded.

### HiFiBerry practices checklist (Trello ZKLTzBJE)

| Practice | Status |
|----------|--------|
| `dtparam=audio=off` | Done (`enable-hifiberry.sh` + SD prep / firstboot) |
| `dtoverlay=vc4-kms-v3d,noaudio` | Done |
| `dtoverlay=hifiberry-dacplusadcpro` | Done (`force_eeprom_read=0` only if EEPROM fights — not default) |
| Lock play+capture to **48 kHz** | Done in `jambox-engine` (`PREFERRED_SAMPLE_RATE`; capture mirrors output on the HAT) |
| Drive DAC **Digital** from a global UI volume slider | **Not yet** — no global volume chrome; engine unmutes Digital to 0 dB / 85% on open |
| Line-in mixes with synth (no auto-pause) | Done (`CaptureRing` → engine `input_level`) |
| Direct ALSA (no desktop PipeWire mixer) | Done (`cpal` / ALSA; unit `--output hifiberry`) |

## Still open (later OS-image tickets)

These are **not** part of the dual-arch / HiFiBerry bring-up:

- Geekworm X728 battery monitoring and `x728off`
- Seamless Plymouth → UI boot (no cursor flash)
- Minimal Buildroot/Yocto image

## Arch cheat sheet

| Short   | Rust target                     | Stage dir       | Multiarch |
|---------|---------------------------------|-----------------|-----------|
| aarch64 | `aarch64-unknown-linux-gnu`     | `dist/aarch64`  | arm64     |
| armv7   | `armv7-unknown-linux-gnueabihf` | `dist/armv7`    | armhf     |
