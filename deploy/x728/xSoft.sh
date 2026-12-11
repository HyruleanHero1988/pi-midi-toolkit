#!/bin/bash
# PiDI-adapted Geekworm X728 software-off pulse (gpiod).
# Upstream: geekworm-com/x728-script xSoft.sh (MIT).
#
# Usage: xSoft.sh <gpio_chip> <button_pin>
# X728 V2.5 soft-off pin is GPIO26. Hold HIGH ≤2s then restore LOW so AUTO ON works.
#
# Never touches GPIO20 (buzzer / HiFiBerry ADC).
set -u

if [ "$#" -ne 2 ]; then
  echo "Usage: $0 <gpio_chip> <button_pin>" >&2
  exit 1
fi

GPIOCHIP=$1
BUTTON=$2
SLEEP=2

re='^[0-9]+$'
if ! [[ $GPIOCHIP =~ $re && $BUTTON =~ $re ]]; then
  echo "error: gpio_chip / button_pin must be integers" >&2
  exit 1
fi

echo "X728: software-off pulse on GPIO${BUTTON} (${SLEEP}s)…"

# Prefer timed request when available (Bookworm gpiod); fall back to set/sleep/clear.
if gpioset --help 2>&1 | grep -q -- '-t'; then
  gpioset -c "$GPIOCHIP" -t "${SLEEP}s,0" "$BUTTON"=1
else
  gpioset "$GPIOCHIP" "$BUTTON"=1
  sleep "$SLEEP"
  gpioset "$GPIOCHIP" "$BUTTON"=0
fi
