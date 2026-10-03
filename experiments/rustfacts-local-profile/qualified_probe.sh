#!/usr/bin/env bash
# Fixed one-file compiler workload; invoked only by qualify_profile.sh.
set -euo pipefail

(( $# == 1 )) || exit 2
case $1 in
    positive) fixture=positive.rs; fixture_hash=f7bde93e68d5ec6faa682bd79792341bbae966a95fa959539ff0e37de485132c ;;
    invalid) fixture=negative.rs; fixture_hash=f02b7df65f2cdaa50f1bab7360db386c56564bf2bf7e5e93b08815af7e127185 ;;
    *) exit 2 ;;
esac

script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
probe_hash=fc98cf890f61c210fff3a898ca847033edc437af88e0d3866d44863f51a84d7c
rustc_path=/home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu/bin/rustc
[[ $(sha256sum "$rustc_path" | cut -d' ' -f1) == 369640757edac99bfa1358946cfc2861be80ec39785416a46c06a990840facfb ]] || exit 125
[[ $(/home/dylon/.cargo/bin/rustup run nightly-2026-09-03 rustc -vV) == *'commit-hash: 2e2b193f8ada105f27608b7be81c293e0d7292cb'* ]] || exit 125
scratch=$(mktemp -d /tmp/libcpg-profile-probe.XXXXXX)
cp -- "$script_dir/typed_probe.rs" "$scratch/typed_probe.rs"
cp -- "$script_dir/positive.rs" "$scratch/positive.rs"
cp -- "$script_dir/negative.rs" "$scratch/negative.rs"
"$script_dir/profile_source_check.sh" "$scratch" || exit 125
chmod a-w "$scratch/typed_probe.rs" "$scratch/positive.rs" "$scratch/negative.rs"

unit=$(awk -F/ '$0 ~ /libcpg-rustfacts-profile-.*\.service$/ { print $NF; exit }' /proc/self/cgroup)
[[ $unit =~ ^libcpg-rustfacts-profile-[a-z0-9-]+\.service$ ]] || exit 125
printf 'INVOCATION_ID=%s\n' "${INVOCATION_ID:-missing}"
printf 'SYSTEMD_UNIT=%s\n' "$unit"
printf 'SNAPSHOT_PROBE_SHA256=%s\n' "$probe_hash"
printf 'SNAPSHOT_FIXTURE_SHA256=%s\n' "$fixture_hash"
printf 'EXECUTED_RUSTC_SHA256=%s\n' "$(sha256sum "$rustc_path" | cut -d' ' -f1)"
"$script_dir/inspect_limits.sh"
systemctl --user show "$unit" \
    -p Id -p InvocationID -p PrivateNetwork -p MemoryMax -p MemorySwapMax \
    -p CPUQuotaPerSecUSec -p TasksMax -p RuntimeMaxUSec -p TimeoutStopUSec \
    -p KillMode -p LimitNOFILE -p LimitFSIZE -p LimitCORE \
    -p TemporaryFileSystem

build_argv=(/home/dylon/.cargo/bin/rustup run nightly-2026-09-03 rustc
    "$scratch/typed_probe.rs" -o "$scratch/typed_probe" -C prefer-dynamic)
printf 'BUILD_ARGV_NUL_BASE64=%s\n' "$(printf '%s\0' "${build_argv[@]}" | base64 -w0)"
printf 'BUILD_ARGV_NUL_SHA256=%s\n' "$(printf '%s\0' "${build_argv[@]}" | sha256sum | cut -d' ' -f1)"
"${build_argv[@]}"
printf 'PROBE_BINARY_SHA256=%s\n' "$(sha256sum "$scratch/typed_probe" | cut -d' ' -f1)"
sysroot=$(/home/dylon/.cargo/bin/rustup run nightly-2026-09-03 rustc --print sysroot)
[[ $sysroot == /home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu ]] || exit 125
export LD_LIBRARY_PATH="$sysroot/lib:$sysroot/lib/rustlib/x86_64-unknown-linux-gnu/lib"
printf 'LD_LIBRARY_PATH=%s\n' "$LD_LIBRARY_PATH"
query_argv=("$scratch/typed_probe" --crate-type lib --edition 2024
    --emit metadata "$scratch/$fixture" -o "$scratch/result.rmeta")
printf 'COMPILER_ARGV_NUL_BASE64=%s\n' "$(printf '%s\0' "${query_argv[@]}" | base64 -w0)"
printf 'COMPILER_ARGV_NUL_SHA256=%s\n' "$(printf '%s\0' "${query_argv[@]}" | sha256sum | cut -d' ' -f1)"
"${query_argv[@]}"
printf 'OUTPUT_SHA256=%s\n' "$(sha256sum "$scratch/result.rmeta" | cut -d' ' -f1)"
