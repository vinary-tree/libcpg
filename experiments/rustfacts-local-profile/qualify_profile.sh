#!/usr/bin/env bash
# Admission wrapper for the fixed, host-specific compiler-fact development profile.
# Unlike run_profile.sh, this script accepts no command, source path, or compiler flag.
set -euo pipefail

(( $# == 1 )) || { printf 'usage: qualify_profile.sh positive|invalid\n' >&2; exit 2; }
case $1 in positive|invalid) mode=$1 ;; *) exit 2 ;; esac

script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
worktree=$(git -C "$script_dir" rev-parse --show-toplevel)
[[ $worktree == /home/dylon/Workspace/f1r3fly.io/libcpg-rustfacts-t3a1-profile ]] || exit 125
[[ $(hostname) == arch-workstation ]] || exit 125
[[ $(uname -m) == x86_64 ]] || exit 125
[[ $(uname -r) == 7.2.8-arch1-2 ]] || exit 125
[[ -z $(git -C "$worktree" -c core.fsmonitor=false status --porcelain) ]] || exit 125
git -C "$worktree" merge-base --is-ancestor 858127a88d7b2187176a3060e6c07e87709417f8 HEAD || exit 125

compiler_identity=$(/home/dylon/.cargo/bin/rustup run nightly-2026-09-03 rustc -vV)
[[ $compiler_identity == *'commit-hash: 2e2b193f8ada105f27608b7be81c293e0d7292cb'* ]] || exit 125
[[ $compiler_identity == *'host: x86_64-unknown-linux-gnu'* ]] || exit 125
rustc_path=/home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu/bin/rustc
rustc_hash=369640757edac99bfa1358946cfc2861be80ec39785416a46c06a990840facfb
rustup_hash=dda7234360b7f578ca8b0ddcb80145646fa61a67c1720a5abc7051b35c9fcb71
[[ $(sha256sum "$rustc_path" | cut -d' ' -f1) == "$rustc_hash" ]] || exit 125
[[ $(sha256sum /home/dylon/.cargo/bin/rustup | cut -d' ' -f1) == "$rustup_hash" ]] || exit 125
probe_hash=fc98cf890f61c210fff3a898ca847033edc437af88e0d3866d44863f51a84d7c
positive_hash=f7bde93e68d5ec6faa682bd79792341bbae966a95fa959539ff0e37de485132c
negative_hash=f02b7df65f2cdaa50f1bab7360db386c56564bf2bf7e5e93b08815af7e127185
"$script_dir/profile_source_check.sh" "$script_dir" || exit 125

log_root=$(mktemp -d /tmp/libcpg-rustfacts-qualification.XXXXXX)
export LIBCPG_PROFILE_LOG_ROOT=$log_root
before="$log_root/worktrees-before.txt"
after="$log_root/worktrees-after.txt"
snapshot_worktrees() {
    local destination=$1 path
    for path in /home/dylon/Workspace/f1r3fly.io/libcpg \
                /home/dylon/Workspace/f1r3fly.io/libcpg-rustfacts-t3a0-wire \
                "$worktree"; do
        printf '%s HEAD=%s\n' "$path" "$(git -C "$path" rev-parse HEAD)"
        (
            cd -- "$path"
            git -c core.fsmonitor=false status --porcelain=v1 --untracked-files=all
            git -c core.fsmonitor=false ls-files -z --cached --others --exclude-standard \
                | LC_ALL=C sort -z | xargs -0 -r sha256sum --
        )
    done > "$destination"
}
snapshot_worktrees "$before"

{
    printf 'PROFILE=libcpg-local-rustc-dev-onefile-v1\n'
    printf 'MODE=%s\nHOST=%s\nKERNEL=%s\n' "$mode" "$(hostname)" "$(uname -r)"
    printf 'SYSTEMD=%s\n' "$(systemctl --version | head -n 1)"
    printf 'HOST_NET_NS=%s\n' "$(readlink /proc/self/ns/net)"
    printf 'BASE_COMMIT=858127a88d7b2187176a3060e6c07e87709417f8\n'
    printf 'TASK_COMMIT=%s\n' "$(git -C "$worktree" rev-parse HEAD)"
    printf 'PROBE_SHA256=%s\nPOSITIVE_SHA256=%s\nNEGATIVE_SHA256=%s\n' "$probe_hash" "$positive_hash" "$negative_hash"
    printf 'RUSTUP_SHA256=%s\n' "$rustup_hash"
    printf 'RUSTC_PATH=%s\n' "$rustc_path"
    printf 'RUSTC_SHA256=%s\n' "$rustc_hash"
    printf 'RUSTC_VV_BEGIN\n%s\nRUSTC_VV_END\n' "$compiler_identity"
} > "$log_root/manifest.txt"

unit="libcpg-rustfacts-profile-$mode-$(basename "$log_root" | cut -d. -f2 | tr '[:upper:]' '[:lower:]')"
set +e
"$script_dir/capture_profile.sh" "$mode" "$unit" wait "$script_dir/qualified_probe.sh" "$mode"
capture_exit=$?
set -e
snapshot_worktrees "$after"
same_worktrees=0
if cmp -s "$before" "$after"; then same_worktrees=1; fi
same_sources=0
if "$script_dir/profile_source_check.sh" "$script_dir"; then same_sources=1; fi
same_compiler=0
if [[ $(sha256sum "$rustc_path" | cut -d' ' -f1) == "$rustc_hash" &&
      $(sha256sum /home/dylon/.cargo/bin/rustup | cut -d' ' -f1) == "$rustup_hash" &&
      $(/home/dylon/.cargo/bin/rustup run nightly-2026-09-03 rustc -vV) == "$compiler_identity" ]]; then same_compiler=1; fi
evidence_ok=0
if [[ -s "$log_root/$mode.log" && -s "$log_root/$mode.result" && -s "$log_root/$mode.argv0" &&
      -s "$log_root/manifest.txt" && -s "$before" && -s "$after" ]]; then evidence_ok=1; fi
log="$log_root/$mode.log"
result="$log_root/$mode.result"
for expected in \
    'MEMORY_MAX=17179869184' 'MEMORY_SWAP_MAX=0' 'CPU_MAX=200000 100000' \
    'PIDS_MAX=128' 'NOFILE_SOFT=256' 'NOFILE_HARD=256' \
    'FSIZE_BLOCKS=65536' 'CORE_BLOCKS=0' 'TMP_FS=tmpfs 2097152 4096' \
    'MemoryMax=17179869184' 'MemorySwapMax=0' 'TasksMax=128' \
    'LimitFSIZE=67108864' 'LimitCORE=0' 'LimitNOFILE=256' \
    'PrivateNetwork=yes' 'TemporaryFileSystem=/tmp:rw,size=8G' \
    'KillMode=control-group' 'RuntimeMaxUSec=15min' 'TimeoutStopUSec=10s' \
    'CPUQuotaPerSecUSec=2s' \
    "SNAPSHOT_PROBE_SHA256=$probe_hash" "EXECUTED_RUSTC_SHA256=$rustc_hash" \
    "Id=$unit.service" "SYSTEMD_UNIT=$unit.service" 'PREFLIGHT_ACCEPT'; do
    grep -Fxq "$expected" "$log" || evidence_ok=0
done
grep -Eq '^INVOCATION_ID=[0-9a-f]{32}$' "$log" || evidence_ok=0
invocation=$(sed -n 's/^INVOCATION_ID=//p' "$log" | head -n 1)
grep -Fxq "InvocationID=$invocation" "$log" || evidence_ok=0
grep -Eq '^RESERVES_KIB memory=[0-9]+/33554432 root=[0-9]+/20971520 tmp=[0-9]+/8388608$' "$log" || evidence_ok=0
grep -Eq '^PROBE_BINARY_SHA256=[0-9a-f]{64}$' "$log" || evidence_ok=0
for prefix in BUILD COMPILER; do
    encoded=$(sed -n "s/^${prefix}_ARGV_NUL_BASE64=//p" "$log")
    digest=$(sed -n "s/^${prefix}_ARGV_NUL_SHA256=//p" "$log")
    [[ $digest =~ ^[0-9a-f]{64}$ && -n $encoded ]] || evidence_ok=0
    decoded_sha=$(printf '%s' "$encoded" | base64 -d | sha256sum | cut -d' ' -f1) || evidence_ok=0
    [[ $decoded_sha == "$digest" ]] || evidence_ok=0
done
grep -Fxq "CARGO_TARGET_DIR=/tmp/cargo-target" "$log" || evidence_ok=0
grep -Fxq "ARGV_NUL_SHA256=$(sha256sum "$log_root/$mode.argv0" | cut -d' ' -f1)" "$result" || evidence_ok=0
grep -Fxq "CAPTURE_BYTES=$(stat -c %s "$log")" "$result" || evidence_ok=0
service_net=$(sed -n 's/^NET_NS=//p' "$log")
host_net=$(sed -n 's/^HOST_NET_NS=//p' "$log_root/manifest.txt")
[[ -n $service_net && $service_net != "$host_net" ]] || evidence_ok=0
if [[ $mode == positive ]]; then
    grep -Fxq $'BODY\tidentity\tBuilt' "$log" || evidence_ok=0
    grep -Fxq $'BODY_COUNT\t1' "$log" || evidence_ok=0
    grep -Eq '^OUTPUT_SHA256=[0-9a-f]{64}$' "$log" || evidence_ok=0
else
    grep -Fxq $'BODY\tinvalid\tBuilt' "$log" || evidence_ok=0
    grep -Fq 'error[E0425]' "$log" || evidence_ok=0
fi
service_exit=$(sed -n 's/^RUN_EXIT=\([0-9]*\) CAPTURE_EXIT=.*/\1/p' "$log_root/$mode.result")
sink_exit=$(sed -n 's/^RUN_EXIT=[0-9]* CAPTURE_EXIT=\([0-9]*\)/\1/p' "$log_root/$mode.result")
[[ $service_exit =~ ^[0-9]+$ && $sink_exit =~ ^[0-9]+$ ]] || { printf 'missing result status\n' >&2; exit 125; }
overflowed=0
(( sink_exit == 0 )) || overflowed=1
identity_ok=$((same_worktrees && same_sources && same_compiler))
children_gone=1
set +e
unit_state=$(systemctl --user is-active "$unit" 2> "$log_root/cleanup-status.log")
unit_state_exit=$?
set -e
printf 'UNIT_STATE=%s UNIT_STATE_EXIT=%s\n' "$unit_state" "$unit_state_exit" >> "$log_root/cleanup-status.log"
case $unit_state_exit in
    0) children_gone=0 ;;
    3|4)
        [[ $unit_state == inactive || $unit_state == unknown || $unit_state == failed ]] || evidence_ok=0
        ;;
    *) children_gone=0; evidence_ok=0 ;;
esac
cgroup_path=$(sed -n 's/^CGROUP=//p' "$log")
[[ $cgroup_path == /user.slice/*/libcpg-rustfacts-profile-*.service ]] || evidence_ok=0
if [[ -e "/sys/fs/cgroup$cgroup_path/cgroup.procs" && -s "/sys/fs/cgroup$cgroup_path/cgroup.procs" ]]; then children_gone=0; fi
set +e
"$script_dir/profile_gate.sh" final "$identity_ok" "$same_sources" \
    "$service_exit" "$sink_exit" "$overflowed" 0 "$children_gone" "$evidence_ok"
gate_exit=$?
set -e
printf 'CAPTURE_WRAPPER_EXIT=%s GATE_EXIT=%s\n' "$capture_exit" "$gate_exit" >> "$log_root/manifest.txt"
archive="$log_root.tar.gz"
if tar -C /tmp -czf "$archive" "$(basename "$log_root")" &&
   tar -tzf "$archive" >/dev/null; then
    for file in "$log_root"/*; do
        tar -xOzf "$archive" "$(basename "$log_root")/$(basename "$file")" | cmp -s - "$file" || exit 125
    done
else
    printf 'archive creation or verification failed\n' >&2
    exit 125
fi
sha256sum "$archive" > "$archive.sha256"
sha256sum -c "$archive.sha256" >/dev/null || exit 125
printf 'LOSSLESS_ARCHIVE=%s SHA256=%s\n' "$archive" "$(sha256sum "$archive" | cut -d' ' -f1)"
printf 'QUALIFICATION_LOG_ROOT=%s\n' "$log_root"
exit "$gate_exit"
