#!/usr/bin/env bash
set -euo pipefail

if (( $# < 3 )); then
    printf 'usage: run_profile.sh UNIT wait|detach COMMAND [ARG...]\n' >&2
    exit 2
fi

unit=$1
mode=$2
shift 2

[[ "$unit" =~ ^libcpg-rustfacts-profile-[a-z0-9-]+$ ]] || {
    printf 'invalid unit name\n' >&2
    exit 2
}

"$(dirname "$0")/preflight.sh" live

mode_options=(--collect)
case "$mode" in
    wait) mode_options+=(--wait --pipe) ;;
    detach) ;;
    *) printf 'invalid service mode\n' >&2; exit 2 ;;
esac

exec systemd-run --user "${mode_options[@]}" \
    "--unit=$unit" \
    --service-type=exec \
    "--working-directory=$(dirname "$0")" \
    --setenv=CARGO_TARGET_DIR=/tmp/cargo-target \
    --property=PrivateNetwork=yes \
    --property=MemoryMax=16G \
    --property=MemorySwapMax=0 \
    --property=CPUQuota=200% \
    --property=TasksMax=128 \
    --property=RuntimeMaxSec=900s \
    --property=TimeoutStopSec=10s \
    --property=KillMode=control-group \
    --property=LimitNOFILE=256 \
    --property=LimitFSIZE=67108864 \
    --property=LimitCORE=0 \
    --property=TemporaryFileSystem=/tmp:rw,size=8G \
    "$@"
