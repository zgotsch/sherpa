#!/usr/bin/env bash
# Tear down only PIDs recorded by this verification run.
set -euo pipefail

EVIDENCE="${SHERPA_VERIFY_EVIDENCE:-}"
if [[ -z "$EVIDENCE" ]]; then
  echo "cleanup: SHERPA_VERIFY_EVIDENCE unset — nothing recorded to kill"
  exit 0
fi

PIDFILE="$EVIDENCE/pids.txt"
if [[ ! -f "$PIDFILE" ]]; then
  echo "cleanup: no $PIDFILE — nothing to kill"
  exit 0
fi

while IFS= read -r pid; do
  [[ -z "$pid" ]] && continue
  if kill -0 "$pid" 2>/dev/null; then
    echo "cleanup: SIGTERM $pid"
    kill "$pid" 2>/dev/null || true
  fi
done <"$PIDFILE"

sleep 1
while IFS= read -r pid; do
  [[ -z "$pid" ]] && continue
  if kill -0 "$pid" 2>/dev/null; then
    echo "cleanup: SIGKILL $pid"
    kill -9 "$pid" 2>/dev/null || true
  fi
done <"$PIDFILE"

echo "cleanup: done (evidence kept at $EVIDENCE)"
