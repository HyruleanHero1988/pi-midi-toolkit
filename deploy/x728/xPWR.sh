#!/bin/bash
# PiDI-adapted Geekworm X728 hardware power management (gpiod).
# Upstream: geekworm-com/x728-script xPWR.sh (MIT).
#
# Usage: xPWR.sh <gpio_chip> <shutdown_pin> <boot_pin>
# Pi 4B / Bookworm defaults: 0 5 12
#
# No buzzer / GPIO20 — that pin is HiFiBerry ADC data on the PiDI ribbon.
set -u

if [ "$#" -ne 3 ]; then
  echo "Usage: $0 <gpio_chip> <shutdown_pin> <boot_pin>" >&2
  exit 1
fi

GPIOCHIP=$1
SHUTDOWN=$2
BOOT=$3

re='^[0-9]+$'
if ! [[ $GPIOCHIP =~ $re && $SHUTDOWN =~ $re && $BOOT =~ $re ]]; then
  echo "error: gpio_chip / pins must be integers" >&2
  exit 1
fi

REBOOTPULSEMINIMUM=200
REBOOTPULSEMAXIMUM=600

# Signal BOOT OK to the X728 so it knows the Pi is running.
gpioset "$GPIOCHIP" "$BOOT"=1

while true; do
  shutdownSignal=$(gpioget "$GPIOCHIP" "$SHUTDOWN")
  if [ "$shutdownSignal" -eq 0 ]; then
    sleep 0.2
  else
    pulseStart=$(date +%s%N | cut -b1-13)
    while [ "$shutdownSignal" -eq 1 ]; do
      sleep 0.02
      if [ $(($(date +%s%N | cut -b1-13) - pulseStart)) -gt $REBOOTPULSEMAXIMUM ]; then
        echo "X728: long button pulse on GPIO${SHUTDOWN} — poweroff"
        systemctl poweroff --no-block || poweroff || true
        exit 0
      fi
      shutdownSignal=$(gpioget "$GPIOCHIP" "$SHUTDOWN")
    done
    if [ $(($(date +%s%N | cut -b1-13) - pulseStart)) -gt $REBOOTPULSEMINIMUM ]; then
      echo "X728: short button pulse on GPIO${SHUTDOWN} — reboot"
      systemctl reboot --no-block || reboot || true
      exit 0
    fi
  fi
done
