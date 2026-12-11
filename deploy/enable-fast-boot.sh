#!/usr/bin/env bash
# Quieter, faster appliance boot straight into PiDI (no cursor / console flash).
#
# Live Pi:
#   sudo bash deploy/enable-fast-boot.sh
#
# Offline SD (mounted boot + root):
#   BOOT=/mnt/pi4boot ROOT=/mnt/pi4root SKIP_RUNTIME=1 sudo bash deploy/enable-fast-boot.sh
#
# Target: cold boot → continuous PiDI logo → usable UI, no mouse cursor, under ~15s
# on a healthy Pi 4B + SD. Ray validates on hardware (cloud cannot).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
THEME_SRC="${THEME_SRC:-$SCRIPT_DIR/plymouth/pidi}"
SKIP_RUNTIME="${SKIP_RUNTIME:-0}"
BOOT="${BOOT:-}"
ROOT="${ROOT:-}"

if [[ -z "$BOOT" ]]; then
  if [[ -d /boot/firmware ]]; then BOOT=/boot/firmware
  elif [[ -d /boot ]]; then BOOT=/boot
  else echo "ERROR: no /boot (set BOOT=...)" >&2; exit 1; fi
fi
if [[ -z "$ROOT" ]]; then ROOT=/; fi

CFG="$BOOT/config.txt"
CMDLINE="$BOOT/cmdline.txt"
if [[ ! -f "$CFG" ]]; then
  echo "ERROR: missing $CFG" >&2
  exit 1
fi
if [[ ! -f "$CMDLINE" ]]; then
  echo "ERROR: missing $CMDLINE" >&2
  exit 1
fi

if [[ "$(id -u)" -ne 0 ]]; then
  exec sudo -E bash "$0" "$@"
fi

echo "==> PiDI fast boot / seamless splash"

echo "==> config.txt (disable firmware rainbow + boot_delay=0)"
BACKUP_CFG="${CFG}.bak-fastboot-$(date +%Y%m%d%H%M%S)"
cp -a "$CFG" "$BACKUP_CFG"
python3 - "$CFG" <<'PY'
from pathlib import Path
import sys
cfg = Path(sys.argv[1])
text = cfg.read_text(encoding="utf-8", errors="replace")
lines = text.splitlines(keepends=True)
keys = {
    "disable_splash": "disable_splash=1",
    "boot_delay": "boot_delay=0",
    "boot_delay_ms": None,  # drop if present; prefer boot_delay=0
}
out = []
seen = {k: False for k in ("disable_splash", "boot_delay")}
for raw in lines:
    s = raw.rstrip("\r\n").strip()
    if s.startswith("disable_splash="):
        if not seen["disable_splash"]:
            out.append("disable_splash=1\n")
            seen["disable_splash"] = True
        continue
    if s.startswith("boot_delay_ms="):
        continue
    if s.startswith("boot_delay="):
        if not seen["boot_delay"]:
            out.append("boot_delay=0\n")
            seen["boot_delay"] = True
        continue
    out.append(raw if raw.endswith("\n") else raw + "\n")
if not seen["disable_splash"]:
    out.append("\n# PiDI: hide firmware rainbow splash\n")
    out.append("disable_splash=1\n")
if not seen["boot_delay"]:
    out.append("boot_delay=0\n")
new = "".join(out)
if new != text:
    cfg.write_text(new, encoding="utf-8")
    print("config.txt updated")
else:
    print("config.txt already correct")
PY

echo "==> cmdline.txt (quiet splash, no console cursor/logo)"
BACKUP_CMD="${CMDLINE}.bak-fastboot-$(date +%Y%m%d%H%M%S)"
cp -a "$CMDLINE" "$BACKUP_CMD"
python3 - "$CMDLINE" <<'PY'
from pathlib import Path
import sys
path = Path(sys.argv[1])
raw = path.read_text(encoding="utf-8", errors="replace").strip()
# cmdline is typically one line
parts = [p for p in raw.split() if p]
# Tokens we manage:
want = [
    "quiet",
    "splash",
    "loglevel=0",
    "vt.global_cursor_default=0",
    "logo.nologo",
    "consoleblank=0",
]
# Remove prior managed tokens / conflicting loglevel / splash off
managed_keys = {"quiet", "splash", "nosplash", "loglevel", "vt.global_cursor_default", "logo.nologo", "consoleblank"}
kept = []
for p in parts:
    key = p.split("=", 1)[0]
    if p in ("quiet", "splash", "nosplash", "logo.nologo") or key in (
        "loglevel",
        "vt.global_cursor_default",
        "consoleblank",
    ):
        continue
    kept.append(p)
# Prefer keeping serial console if present; don't invent one.
new_parts = kept + want
new = " ".join(new_parts) + "\n"
if new != path.read_text(encoding="utf-8", errors="replace"):
    path.write_text(new, encoding="utf-8")
    print("cmdline.txt updated")
else:
    print("cmdline.txt already correct")
print("cmdline:", new.strip())
PY

THEME_DST="$ROOT/usr/share/plymouth/themes/pidi"
echo "==> Plymouth theme → $THEME_DST"
mkdir -p "$THEME_DST"
install -m 644 "$THEME_SRC/pidi.plymouth" "$THEME_DST/pidi.plymouth"
install -m 644 "$THEME_SRC/pidi.script" "$THEME_DST/pidi.script"
install -m 644 "$THEME_SRC/splash.png" "$THEME_DST/splash.png"

if [[ "$SKIP_RUNTIME" != "1" ]]; then
  export DEBIAN_FRONTEND=noninteractive
  if ! command -v plymouth >/dev/null 2>&1; then
    echo "==> install plymouth + themes"
    apt-get update -qq
    apt-get install -y --no-install-recommends plymouth plymouth-themes || true
  fi
  if command -v plymouth-set-default-theme >/dev/null 2>&1; then
    plymouth-set-default-theme -R pidi || plymouth-set-default-theme pidi || true
  elif [[ -x /usr/sbin/plymouth-set-default-theme ]]; then
    /usr/sbin/plymouth-set-default-theme -R pidi || true
  else
    mkdir -p "$ROOT/etc/plymouth"
    cat >"$ROOT/etc/plymouth/plymouthd.conf" <<EOF
[Daemon]
Theme=pidi
ShowDelay=0
DeviceTimeout=8
EOF
    if command -v update-initramfs >/dev/null 2>&1; then
      update-initramfs -u || true
    fi
  fi

  echo "==> mask desktop / unused appliance noise"
  for unit in lightdm gdm3 sddm bluetooth ModemManager triggerhappy apt-daily.timer apt-daily-upgrade.timer \
    NetworkManager-wait-online.service systemd-networkd-wait-online.service; do
    systemctl stop "$unit" 2>/dev/null || true
    systemctl disable "$unit" 2>/dev/null || true
    systemctl mask "$unit" 2>/dev/null || true
  done

  echo "==> refresh pidi-native unit (retain splash on handoff)"
  UNIT_SRC="$SCRIPT_DIR/pidi-native.service"
  if [[ -f "$UNIT_SRC" ]]; then
    USER_NAME="${SUDO_USER:-${USER:-pi}}"
    HOME_DIR="$(getent passwd "$USER_NAME" | cut -d: -f6)"
    HOME_DIR="${HOME_DIR:-/home/$USER_NAME}"
    APP_DIR="${APP_DIR:-$HOME_DIR/pi-midi-toolkit}"
    DATA_ROOT="$HOME_DIR/.local/share/pidi"
    tmp="$(mktemp)"
    sed \
      -e "s|^User=pi$|User=$USER_NAME|" \
      -e "s|^Group=pi$|Group=$USER_NAME|" \
      -e "s|/home/pi/pi-midi-toolkit|$APP_DIR|g" \
      -e "s|/home/pi/.local/share/pidi|$DATA_ROOT|g" \
      "$UNIT_SRC" >"$tmp"
    install -m 644 "$tmp" /etc/systemd/system/pidi-native.service
    rm -f "$tmp"
    systemctl daemon-reload
  fi
fi

echo
echo "DONE. Reboot to measure:"
echo "  sudo reboot"
echo "  # after boot:"
echo "  systemd-analyze"
echo "  systemd-analyze blame | head"
echo "Target: continuous PiDI logo → UI, no cursor, cold boot under ~15s."
