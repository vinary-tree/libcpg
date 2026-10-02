#!/usr/bin/env bash
set -euo pipefail

unit=libcpg-rustfacts-profile-lifecycle-20261002.service
cleanup() {
    systemctl --user stop "$unit" >/dev/null 2>&1 || true
}
trap cleanup EXIT

"$(dirname "$0")/run_profile.sh" "${unit%.service}" detach /usr/bin/bash cancellation.sh

systemctl --user show "$unit" \
    -p ActiveState -p SubState -p MainPID -p ControlGroup \
    -p MemoryMax -p MemorySwapMax -p CPUQuotaPerSecUSec -p TasksMax \
    -p RuntimeMaxUSec -p TimeoutStopUSec -p KillMode -p PrivateNetwork \
    -p LimitNOFILE -p LimitFSIZE -p LimitCORE -p TemporaryFileSystem

child_pid=
for _ in {1..50}; do
    child_pid=$(journalctl --user -u "$unit" --no-pager -o cat \
        | sed -n 's/^CHILD_PID=\([0-9][0-9]*\)$/\1/p' | tail -n 1)
    [[ -n "$child_pid" ]] && break
    sleep 0.1
done
[[ -n "$child_pid" ]] || { printf 'CHILD_NOT_OBSERVED\n' >&2; exit 1; }
printf 'OBSERVED_CHILD_PID=%s\n' "$child_pid"

systemctl --user stop "$unit"
trap - EXIT

journalctl --user -u "$unit" --no-pager -o short-iso
if kill -0 "$child_pid" 2>/dev/null; then
    printf 'LEAKED_CHILD_PID=%s\n' "$child_pid" >&2
    exit 1
fi
printf 'CHILD_CLEANED_PID=%s\n' "$child_pid"
