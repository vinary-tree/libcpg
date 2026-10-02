#!/usr/bin/env bash
set -euo pipefail

minimum_memory_kib=$((32 * 1024 * 1024))
minimum_root_kib=$((20 * 1024 * 1024))
minimum_tmp_kib=$((8 * 1024 * 1024))

memory_kib=$(awk '$1 == "MemAvailable:" { print $2; exit }' /proc/meminfo)
root_kib=$(df -Pk / | awk 'NR == 2 { print $4 }')
tmp_kib=$(df -Pk /tmp | awk 'NR == 2 { print $4 }')

case "${1:-live}" in
    live) ;;
    synthetic-low-memory) memory_kib=$((minimum_memory_kib - 1)) ;;
    synthetic-low-root) root_kib=$((minimum_root_kib - 1)) ;;
    synthetic-low-tmp) tmp_kib=$((minimum_tmp_kib - 1)) ;;
    *) printf 'unknown preflight mode: %s\n' "$1" >&2; exit 2 ;;
esac

for value in "$memory_kib" "$root_kib" "$tmp_kib"; do
    [[ "$value" =~ ^[0-9]+$ ]] || { printf 'invalid reserve measurement\n' >&2; exit 2; }
done

printf 'RESERVES_KIB memory=%s/%s root=%s/%s tmp=%s/%s\n' \
    "$memory_kib" "$minimum_memory_kib" \
    "$root_kib" "$minimum_root_kib" \
    "$tmp_kib" "$minimum_tmp_kib"

if (( memory_kib < minimum_memory_kib || root_kib < minimum_root_kib || tmp_kib < minimum_tmp_kib )); then
    printf 'PREFLIGHT_REJECT\n' >&2
    exit 125
fi

printf 'PREFLIGHT_ACCEPT\n'
