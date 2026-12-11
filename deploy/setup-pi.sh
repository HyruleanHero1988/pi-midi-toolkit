#!/usr/bin/env bash
# One-time Raspberry Pi OS setup for pi-midi-toolkit (armv7 or aarch64).
# Run on the Pi:  scp + sudo bash setup-pi.sh
#
# Works on 32-bit Bookworm (lab Pi 2) and 64-bit Bookworm (Pi 4B).
# On aarch64 (Pi 4), also enables HiFiBerry DAC+ADC Pro via enable-hifiberry.sh
# (override with ENABLE_HIFIBERRY=0|1). X728 is opt-in (ENABLE_X728=1) — see
# docs/X728.md. Splash / seamless boot is a separate OS-image ticket.
set -euo pipefail

USER_NAME="${SUDO_USER:-${USER:-pi}}"
HOME_DIR="$(getent passwd "$USER_NAME" | cut -d: -f6)"
HOME_DIR="${HOME_DIR:-/home/$USER_NAME}"
APP_DIR="${APP_DIR:-$HOME_DIR/pi-midi-toolkit}"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"

ARCH_NOW="$(uname -m)"
case "$ARCH_NOW" in
  aarch64|arm64) DEFAULT_HIFIBERRY=1 ;;
  *) DEFAULT_HIFIBERRY=0 ;;
esac
ENABLE_HIFIBERRY="${ENABLE_HIFIBERRY:-$DEFAULT_HIFIBERRY}"
ENABLE_X728="${ENABLE_X728:-0}"

echo "==> packages (ALSA + SDL/KMSDRM runtime + USB library mounts)"
sudo apt-get update
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
  alsa-utils \
  libasound2 \
  libsdl2-2.0-0 \
  libgles2 \
  libegl1 \
  libgbm1 \
  libdrm2 \
  libgl1-mesa-dri \
  udisks2 \
  dbus \
  exfatprogs \
  ntfs-3g

echo "==> USB stick automount (udisks2 + polkit for headless kiosk)"
sudo usermod -aG plugdev "$USER_NAME" || true
POLKIT_RULE="$SCRIPT_DIR/polkit/50-pidi-udisks-usb.rules"
if [[ -f "$POLKIT_RULE" ]]; then
  tmp="$(mktemp)"
  sed "s/subject.user == \"pi\"/subject.user == \"$USER_NAME\"/" "$POLKIT_RULE" > "$tmp"
  sudo cp "$tmp" /etc/polkit-1/rules.d/50-pidi-udisks-usb.rules
  rm -f "$tmp"
  sudo systemctl restart polkit || true
else
  echo "WARNING: $POLKIT_RULE missing" >&2
fi

echo "==> directories"
sudo mkdir -p "$APP_DIR/bin" "$APP_DIR/presets"
sudo chown -R "$USER_NAME:$USER_NAME" "$APP_DIR"

# POWER / OTA helpers live in the repo tree (or land after the first SET→UPDATE).
if [[ -f "$APP_DIR/apps/pidi/scripts/session/pi-power.sh" ]]; then
  sudo chmod +x "$APP_DIR/apps/pidi/scripts/session/pi-power.sh"
fi
if [[ -f "$APP_DIR/apps/pidi/scripts/session/pi-wifi-power.sh" ]]; then
  sudo chmod +x "$APP_DIR/apps/pidi/scripts/session/pi-wifi-power.sh"
fi

echo "==> realtime limits for $USER_NAME"
# Allow SCHED_FIFO up to 95 and unlimited mlock for the engine user.
LIMITS=/etc/security/limits.d/99-pi-midi-toolkit.conf
sudo tee "$LIMITS" >/dev/null <<EOF
$USER_NAME    -    rtprio     95
$USER_NAME    -    memlock    unlimited
EOF

echo "==> systemd units (binaries come from deploy / dist/<arch>)"
DATA_ROOT="$HOME_DIR/.local/share/pidi"
for unit in midi-engine jambox-engine pidi-native; do
  UNIT_SRC="$SCRIPT_DIR/${unit}.service"
  if [[ -f "$UNIT_SRC" ]]; then
    # Rewrite User/Group/home paths when the login user is not the stock "pi".
    # Leaving Group=pi (no such group on ray images) crash-loops units with 216/GROUP.
    tmp="$(mktemp)"
    sed \
      -e "s|^User=pi$|User=$USER_NAME|" \
      -e "s|^Group=pi$|Group=$USER_NAME|" \
      -e "s|/home/pi/pi-midi-toolkit|$APP_DIR|g" \
      -e "s|/home/pi/.local/share/pidi|$DATA_ROOT|g" \
      "$UNIT_SRC" > "$tmp"
    sudo cp "$tmp" "/etc/systemd/system/${unit}.service"
    rm -f "$tmp"
  fi
done
sudo systemctl daemon-reload
sudo systemctl enable midi-engine.service jambox-engine.service pidi-native.service || true

if [[ "$ENABLE_HIFIBERRY" == "1" ]]; then
  echo "==> HiFiBerry DAC+ADC Pro (exclusive I2S)"
  if [[ -f "$SCRIPT_DIR/enable-hifiberry.sh" ]]; then
    sudo bash "$SCRIPT_DIR/enable-hifiberry.sh"
  else
    echo "WARNING: $SCRIPT_DIR/enable-hifiberry.sh missing" >&2
  fi
else
  echo "==> HiFiBerry skipped (ENABLE_HIFIBERRY=$ENABLE_HIFIBERRY)"
fi

if [[ "$ENABLE_X728" == "1" ]]; then
  echo "==> Geekworm X728 (no buzzer / GPIO20)"
  if [[ -f "$SCRIPT_DIR/enable-x728.sh" ]]; then
    # FORCE so first image bring-up can install before the UPS is probed.
    FORCE="${FORCE:-1}" sudo -E bash "$SCRIPT_DIR/enable-x728.sh"
  else
    echo "WARNING: $SCRIPT_DIR/enable-x728.sh missing" >&2
  fi
else
  echo "==> X728 skipped (ENABLE_X728=$ENABLE_X728; see docs/X728.md)"
fi

echo "==> display note (KMSDRM kiosk)"
echo "    pidi-native needs the DRM master. After first deploy of bins:"
echo "      sudo systemctl stop lightdm || true"
echo "      sudo systemctl disable lightdm || true"
echo "      sudo systemctl mask lightdm || true"
echo "    Then: sudo systemctl restart jambox-engine pidi-native"

ARCH="$ARCH_NOW"
case "$ARCH" in
  aarch64|arm64) DIST_HINT=aarch64; TARGET_HINT=aarch64-unknown-linux-gnu ;;
  *) DIST_HINT=armv7; TARGET_HINT=armv7-unknown-linux-gnueabihf ;;
esac

echo "==> done (detected uname -m=$ARCH → dist/$DIST_HINT)"
echo "Next:"
echo "  1. From your PC (Windows): .\\deploy\\build-pi-bins.ps1 -Arch $DIST_HINT"
echo "     or Linux: ARCHES=$DIST_HINT ./deploy/build-pi-bins.sh"
echo "  2. Deploy staged bins:"
echo "       python deploy_master.py --arch $DIST_HINT"
echo "       # or: PI_DIST_ARCH=$DIST_HINT USE_STAGED=1 ./deploy/deploy.sh $USER_NAME@<pi-ip>"
echo "  3. Mask LightDM if the panel stays black under KMSDRM (see above)."
if [[ "$ENABLE_HIFIBERRY" == "1" ]]; then
  echo "  4. Reboot once so the HiFiBerry overlay owns the sound card:"
  echo "       sudo reboot"
  echo "  5. See docs/AARCH64.md for Pi 4B 64-bit bring-up."
else
  echo "  4. See docs/AARCH64.md for Pi 4B 64-bit bring-up."
fi
echo "TARGET hint for cargo: $TARGET_HINT"
