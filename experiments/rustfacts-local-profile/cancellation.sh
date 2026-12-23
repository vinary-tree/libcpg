#!/usr/bin/env bash
set -euo pipefail

sleep 120 &
child_pid=$!
printf 'CHILD_PID=%s\n' "$child_pid"
wait "$child_pid"
