#!/usr/bin/env bash
# CI-friendly guard: PiDI X728 helpers must never drive GPIO20 / a buzzer.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
fail=0
# Patterns that would reclaim HiFiBerry ADC data (pin 38 / GPIO20).
if grep -RInE \
  'BUZZER_PIN\s*=\s*20|GPIO\.setup\(\s*20|gpioset[^[:space:]]*[[:space:]]+20=|gpio.?20.*buzz|buzz.*gpio.?20' \
  "$ROOT" \
  --exclude='test_no_buzzer.sh' \
  --exclude='LICENSE.geekworm' \
  --exclude='*.md' \
  | grep -viE 'never|must not|NO[T ]|strip|removed|HiFiBerry ADC|pin 38'; then
  echo "FAIL: buzzer/GPIO20 drive reference found" >&2
  fail=1
else
  echo "OK: no GPIO20 buzzer drive in deploy/x728 helpers"
fi

# Positive: soft-off pin must stay 26 in the shipped unit + wrapper.
grep -q '26' "$ROOT/x728off" || { echo "FAIL: x728off missing soft pin 26" >&2; fail=1; }
grep -q 'ExecStart=/usr/local/bin/xPWR.sh 0 5 12' "$ROOT/x728-pwr.service" \
  || { echo "FAIL: x728-pwr.service pin map drifted" >&2; fail=1; }

exit "$fail"
