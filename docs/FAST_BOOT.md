# Fast, seamless boot (no cursor flash)

Trello: https://trello.com/c/LC3EaWzq

Goal: power on → continuous **PiDI** logo → usable UI. No mouse cursor, no
console text, no desktop chrome. Target cold boot under **~15 s** on Pi 4B.

## What ships

| Piece | Role |
|-------|------|
| `deploy/enable-fast-boot.sh` | `config.txt` + `cmdline.txt`, Plymouth theme, mask noisy units |
| `deploy/plymouth/pidi/` | Full-bleed 800×480 splash (`splash.png` from repo root) |
| `deploy/pidi-native.service` | `ExecStartPre=plymouth quit --retain-splash` |
| `pidi-native` | Hides SDL cursor before window map; first frame is `scene::boot_splash()` |

## Install on the lab Pi

```bash
cd ~/pi-midi-toolkit
sudo bash deploy/enable-fast-boot.sh
sudo reboot
```

After reboot:

```bash
systemd-analyze
systemd-analyze blame | head
# Watch a cold boot: logo should never drop to a cursor / tty
```

## Defaults chosen

- cmdline: `quiet splash loglevel=0 vt.global_cursor_default=0 logo.nologo consoleblank=0`
- config: `disable_splash=1`, `boot_delay=0`
- Mask: LightDM/GDM, bluetooth, ModemManager, triggerhappy, apt daily timers, wait-online
- Handoff: Plymouth `--retain-splash` then app-drawn “PiDI / loading” until the real UI builds
- Cursor: `sdl.mouse().show_cursor(false)` before and after window create (KMSDRM)

## Ray should check

1. Cold boot: logo continuous, no cursor in the corner, no tty text.
2. `systemd-analyze` total under ~15 s (note SD speed; USB SSD is optional later).
3. If Plymouth missing on Lite: script installs `plymouth` + regenerates initramfs.
