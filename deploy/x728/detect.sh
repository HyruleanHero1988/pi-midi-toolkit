#!/bin/bash
# Exit 0 if the X728 fuel gauge answers on I2C 1 @ 0x36.
set -euo pipefail

BUS="${X728_I2C_BUS:-1}"
ADDR="${X728_I2C_ADDR:-0x36}"

if ! command -v i2cget >/dev/null 2>&1; then
  echo "detect: i2cget missing (apt install i2c-tools)" >&2
  exit 2
fi

if i2cget -y "$BUS" "$ADDR" 0x02 w >/dev/null 2>&1; then
  echo "X728 fuel gauge present at i2c-${BUS} ${ADDR}"
  exit 0
fi

echo "X728 fuel gauge not found at i2c-${BUS} ${ADDR}" >&2
exit 1
