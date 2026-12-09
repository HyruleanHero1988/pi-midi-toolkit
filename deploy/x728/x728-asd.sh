#!/bin/bash
# Auto soft-off when X728 pack voltage drops below threshold.
# Uses x728-bat.py + x728off. No GPIO20 / buzzer.
set -u

BAT="${X728_BAT:-/usr/local/bin/x728-bat.py}"
X728OFF="${X728OFF:-/usr/local/bin/x728off}"
LOW_V="${X728_LOW_VOLT:-3.00}"
GRACE="${X728_ASD_GRACE_SEC:-10}"
INTERVAL="${X728_ASD_INTERVAL:-2}"

if [[ ! -x "$BAT" && ! -f "$BAT" ]]; then
  echo "x728-asd: missing $BAT" >&2
  exit 1
fi

echo "X728 ASD: low-voltage threshold ${LOW_V} V (grace ${GRACE}s)"

while true; do
  json=$(python3 "$BAT" --json 2>/dev/null || true)
  if [[ -z "$json" ]]; then
    sleep "$INTERVAL"
    continue
  fi
  volts=$(python3 -c "import json,sys; print(json.load(sys.stdin)['voltage'])" <<<"$json" 2>/dev/null || echo "")
  pct=$(python3 -c "import json,sys; print(json.load(sys.stdin)['percent'])" <<<"$json" 2>/dev/null || echo "")
  if [[ -z "$volts" ]]; then
    sleep "$INTERVAL"
    continue
  fi
  echo "X728 ASD: ${volts} V / ${pct} %"
  # awk comparison for float
  low=$(awk -v v="$volts" -v t="$LOW_V" 'BEGIN { print (v < t) ? 1 : 0 }')
  if [[ "$low" -eq 1 ]]; then
    echo "X728 ASD: battery LOW (${volts} < ${LOW_V}) — soft-off in ${GRACE}s"
    sleep "$GRACE"
    json2=$(python3 "$BAT" --json 2>/dev/null || true)
    volts2=$(python3 -c "import json,sys; print(json.load(sys.stdin)['voltage'])" <<<"$json2" 2>/dev/null || echo "$volts")
    still=$(awk -v v="$volts2" -v t="$LOW_V" 'BEGIN { print (v < t) ? 1 : 0 }')
    if [[ "$still" -eq 1 ]]; then
      if [[ -x "$X728OFF" ]]; then
        exec "$X728OFF"
      fi
      systemctl poweroff --no-block || poweroff || true
      exit 0
    fi
  fi
  sleep "$INTERVAL"
done
