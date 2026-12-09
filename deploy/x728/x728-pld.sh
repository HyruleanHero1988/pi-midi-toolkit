#!/bin/bash
# X728 AC power-loss detect → safe software-off.
# Upstream sample used GPIO20 as a buzzer; PiDI must NEVER drive GPIO20
# (HiFiBerry DAC2 ADC Pro I2S data on pin 38).
#
# Usage: x728-pld.sh [gpio_chip] [pld_pin]
# Defaults: chip 0, PLD GPIO6. On loss, wait PLD_GRACE_SEC then x728off.
set -u

GPIOCHIP="${1:-${X728_GPIOCHIP:-0}}"
PLD_PIN="${2:-${X728_PLD_PIN:-6}}"
GRACE="${PLD_GRACE_SEC:-5}"
X728OFF="${X728OFF:-/usr/local/bin/x728off}"

re='^[0-9]+$'
if ! [[ $GPIOCHIP =~ $re && $PLD_PIN =~ $re ]]; then
  echo "error: gpio_chip / pld_pin must be integers" >&2
  exit 1
fi

echo "X728 PLD: watching GPIO${PLD_PIN} on chip ${GPIOCHIP} (no buzzer; grace ${GRACE}s)"

prev=-1
while true; do
  val=$(gpioget "$GPIOCHIP" "$PLD_PIN" 2>/dev/null || echo "")
  if [[ -z "$val" ]]; then
    sleep 1
    continue
  fi
  if [[ "$val" != "$prev" ]]; then
    if [[ "$val" -eq 0 ]]; then
      echo "X728 PLD: AC power OK"
    else
      echo "X728 PLD: AC power lost — shutting down in ${GRACE}s"
      sleep "$GRACE"
      # Re-check: if power returned, abort.
      now=$(gpioget "$GPIOCHIP" "$PLD_PIN" 2>/dev/null || echo 0)
      if [[ "$now" -eq 1 ]]; then
        echo "X728 PLD: still on battery — invoking x728off"
        if [[ -x "$X728OFF" ]]; then
          "$X728OFF" || true
        else
          systemctl poweroff --no-block || poweroff || true
        fi
        exit 0
      else
        echo "X728 PLD: AC restored during grace — abort shutdown"
      fi
    fi
    prev=$val
  fi
  sleep 1
done
