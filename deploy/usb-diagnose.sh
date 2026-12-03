#!/usr/bin/env bash
# One-liner for Ray when LIBRARY still says no stick / mount failed.
# Run on the Pi (insert USB first): bash deploy/usb-diagnose.sh
set -euo pipefail
USER_NAME="${USER:-pi}"
echo "=== removable block devices ==="
lsblk -o NAME,RM,SIZE,FSTYPE,LABEL,MOUNTPOINT,TYPE
echo "=== udisks2 ==="
if command -v udisksctl >/dev/null; then
  udisksctl status || true
else
  echo "MISSING: sudo apt install udisks2"
fi
echo "=== polkit (pidi USB rule) ==="
ls -la /etc/polkit-1/rules.d/*pidi* 2>/dev/null || echo "(no 50-pidi-udisks-usb.rules — see deploy/polkit/)"
echo "=== media dirs ==="
ls -la "/media/$USER_NAME" 2>/dev/null || echo "(no /media/$USER_NAME)"
ls -la "/run/media/$USER_NAME" 2>/dev/null || echo "(no /run/media/$USER_NAME)"
echo "=== probe mount (read-only) ==="
while read -r dev _; do
  [[ -z "$dev" ]] && continue
  echo "-- udisksctl mount -b $dev -o ro"
  udisksctl mount -b "$dev" -o ro --no-user-interaction 2>&1 || true
done < <(lsblk -nr -o NAME,RM,TYPE | awk '$2=="1" && $3=="part" {print "/dev/"$1}')