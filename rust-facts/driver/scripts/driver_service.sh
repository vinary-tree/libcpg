#!/usr/bin/env bash
# Fixed task workload, invoked only through the independently verified T3a1 profile.
set -euo pipefail

(( $# == 1 )) || exit 2
case $1 in test|clippy) mode=$1 ;; *) exit 2 ;; esac

driver_dir=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
worktree=$(git -C "$driver_dir" rev-parse --show-toplevel)
profile_dir="$worktree/experiments/rustfacts-local-profile"
unit=$(awk -F/ '$0 ~ /libcpg-rustfacts-profile-.*\.service$/ { print $NF; exit }' /proc/self/cgroup)
[[ $unit =~ ^libcpg-rustfacts-profile-[a-z0-9-]+\.service$ ]] || exit 125
printf 'INVOCATION_ID=%s\nSYSTEMD_UNIT=%s\n' "${INVOCATION_ID:-missing}" "$unit"
printf 'MODE=%s\nSOURCE_COMMIT=%s\n' "$mode" "$(git -C "$worktree" rev-parse HEAD)"
printf 'RUSTC_SHA256=%s\n' "$(sha256sum /home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu/bin/rustc | cut -d' ' -f1)"
"$profile_dir/inspect_limits.sh"
systemctl --user show "$unit" \
    -p Id -p InvocationID -p PrivateNetwork -p MemoryMax -p MemorySwapMax \
    -p CPUQuotaPerSecUSec -p TasksMax -p RuntimeMaxUSec -p TimeoutStopUSec \
    -p KillMode -p LimitNOFILE -p LimitFSIZE -p LimitCORE \
    -p TemporaryFileSystem

export RUSTFLAGS=-Cprefer-dynamic
export PROPTEST_RNG_SEED=9232
manifest="$driver_dir/Cargo.toml"
case $mode in
    test)
        argv=(/home/dylon/.cargo/bin/rustup run nightly-2026-09-03 cargo test
            --offline -j 1 --manifest-path "$manifest" -- --test-threads=1)
        ;;
    clippy)
        argv=(/home/dylon/.cargo/bin/rustup run nightly-2026-09-03 cargo clippy
            --offline -j 1 --manifest-path "$manifest" --all-targets -- -D warnings)
        ;;
esac
printf 'COMMAND_ARGV_NUL_BASE64=%s\n' "$(printf '%s\0' "${argv[@]}" | base64 -w0)"
printf 'COMMAND_ARGV_NUL_SHA256=%s\n' "$(printf '%s\0' "${argv[@]}" | sha256sum | cut -d' ' -f1)"
"${argv[@]}"
