#!/usr/bin/env bash
set -euo pipefail

cgroup_path=$(awk -F: '$1 == "0" { print $3; exit }' /proc/self/cgroup)
cgroup_root="/sys/fs/cgroup$cgroup_path"

printf 'NET_NS=%s\n' "$(readlink /proc/self/ns/net)"
printf 'TMP_FS=%s\n' "$(stat -f -c '%T %b %S' /tmp)"
printf 'CGROUP=%s\n' "$cgroup_path"
printf 'MEMORY_MAX=%s\n' "$(<"$cgroup_root/memory.max")"
printf 'MEMORY_SWAP_MAX=%s\n' "$(<"$cgroup_root/memory.swap.max")"
printf 'CPU_MAX=%s\n' "$(<"$cgroup_root/cpu.max")"
printf 'PIDS_MAX=%s\n' "$(<"$cgroup_root/pids.max")"
printf 'NOFILE_SOFT=%s\n' "$(ulimit -Sn)"
printf 'NOFILE_HARD=%s\n' "$(ulimit -Hn)"
printf 'FSIZE_BLOCKS=%s\n' "$(ulimit -f)"
printf 'CORE_BLOCKS=%s\n' "$(ulimit -c)"
printf 'CARGO_TARGET_DIR=%s\n' "$CARGO_TARGET_DIR"
