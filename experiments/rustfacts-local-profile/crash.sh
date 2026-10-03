#!/usr/bin/env bash
set -euo pipefail

printf 'CRASH_PID=%s\n' "$BASHPID"
kill -s SEGV "$BASHPID"
