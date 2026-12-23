#!/usr/bin/env bash
# Exact-clean-commit, losslessly captured T3a5 adversarial qualification.
set -euo pipefail

(( $# == 0 )) || { printf 'usage: qualify.sh\n' >&2; exit 2; }
driver_dir=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
worktree=$(git -C "$driver_dir" rev-parse --show-toplevel)
profile_dir="$worktree/experiments/rustfacts-local-profile"
[[ $worktree == /home/dylon/Workspace/f1r3fly.io/libcpg-rustfacts-t3a5-adversarial ]] || exit 125
[[ $(hostname) == arch-workstation && $(uname -m) == x86_64 && $(uname -r) == 7.2.8-arch1-2 ]] || exit 125
[[ $(systemctl --version | head -n 1) == 'systemd 262 (262-1-arch)' ]] || exit 125
[[ -z $(git -C "$worktree" -c core.fsmonitor=false status --porcelain) ]] || exit 125
git -C "$worktree" merge-base --is-ancestor cc5a891a8501a7caedf03f12f5480a2b0f32df64 HEAD || exit 125
git -C "$worktree" merge-base --is-ancestor 6ddee82f9ed57532edf9d8a9f92f5e9bb565836a HEAD || exit 125
git -C "$worktree" merge-base --is-ancestor 996343ce554f27ff802aaab6bcc6c1375d4654a9 HEAD || exit 125
git -C "$worktree" merge-base --is-ancestor ea74a3346110ca8ccd695126e5cc964381752233 HEAD || exit 125
git -C "$worktree" diff --quiet cc5a891a8501a7caedf03f12f5480a2b0f32df64 HEAD -- experiments/rustfacts-local-profile || exit 125
"$profile_dir/profile_source_check.sh" "$profile_dir" || exit 125
compiler=/home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu/bin/rustc
[[ $(sha256sum "$compiler" | cut -d' ' -f1) == 369640757edac99bfa1358946cfc2861be80ec39785416a46c06a990840facfb ]] || exit 125
[[ $(/home/dylon/.cargo/bin/rustup run nightly-2026-09-03 rustc -vV) == *'commit-hash: 2e2b193f8ada105f27608b7be81c293e0d7292cb'* ]] || exit 125

log_root=$(mktemp -d /tmp/libcpg-rustfacts-driver-qualification.XXXXXX)
export LIBCPG_PROFILE_LOG_ROOT=$log_root
core_store=/var/lib/systemd/coredump
[[ -d $core_store && ! -L $core_store ]] || exit 125
[[ $(readlink -f /bin/sh) == /usr/bin/bash ]] || exit 125
core_pattern=$(< /proc/sys/kernel/core_pattern)
[[ $core_pattern == '|/usr/lib/systemd/systemd-coredump '* ]] || exit 125
core_inventory() {
    # Inspect every stored core, not only the shell's executable name: a
    # /bin/sh crash can be named core.sh.* despite resolving to bash. A new
    # or modified core from any process is conservatively rejected as
    # unattributed. Removal of an old core is not evidence of a new crash.
    # Bound both records and bytes before sorting or persisting the inventory.
    find "$core_store" -maxdepth 1 -type f -printf '%f %s %T@\n' \
        | awk '{ count++; bytes += length($0) + 1;
                 if (count > 4096 || bytes > 1048576) exit 125;
                 print }' \
        | LC_ALL=C sort > "$1"
}
core_inventory "$log_root/core-before.txt"
snapshot() {
    local destination=$1 path
    for path in /home/dylon/Workspace/f1r3fly.io/libcpg \
                /home/dylon/Workspace/f1r3fly.io/libcpg-rustfacts-t3a0-wire \
                /home/dylon/Workspace/f1r3fly.io/libcpg-rustfacts-t3a1-profile \
                /home/dylon/Workspace/f1r3fly.io/libcpg-rustfacts-t3a2-source \
                /home/dylon/Workspace/f1r3fly.io/libcpg-rustfacts-t3a3-structural \
                /home/dylon/Workspace/f1r3fly.io/libcpg-rustfacts-t3a4-publication \
                "$worktree"; do
        [[ -d $path ]] || exit 125
        printf '%s HEAD=%s\n' "$path" "$(git -C "$path" rev-parse HEAD)"
        (
            cd -- "$path"
            git -c core.fsmonitor=false status --porcelain=v1 --untracked-files=all
            git -c core.fsmonitor=false ls-files -z --cached --others --exclude-standard \
                | LC_ALL=C sort -z | xargs -0 -r sha256sum --
        )
    done > "$destination"
}
snapshot "$log_root/source-before.txt"
{
    printf 'PROFILE=libcpg-local-rustc-dev-onefile-v1\n'
    printf 'TASK=vinary-g5-rustfacts-t3a5-adversarial-qualification\n'
    printf 'COMMIT=%s\n' "$(git -C "$worktree" rev-parse HEAD)"
    printf 'HOST=%s\nKERNEL=%s\n' "$(hostname)" "$(uname -r)"
    printf 'SYSTEMD_VERSION=%s\n' "$(systemctl --version | head -n 1)"
    printf 'HOST_NET_NS=%s\n' "$(readlink /proc/self/ns/net)"
    printf 'CRASH_EXECUTABLE=%s\nCORE_PATTERN=%s\n' "$(readlink -f /bin/sh)" "$core_pattern"
    printf 'RUSTC_BINARY_SHA256=%s\n' "$(sha256sum "$compiler" | cut -d' ' -f1)"
    printf 'RUSTC_VV_BEGIN\n%s\nRUSTC_VV_END\n' "$("$compiler" -vV)"
    printf 'PROPTEST_RNG_SEED=9232\n'
} > "$log_root/manifest.txt"

suffix=$(basename "$log_root" | cut -d. -f2 | tr '[:upper:]' '[:lower:]')
service_fail=0
for mode in test clippy wire cli cli-clippy; do
    unit="libcpg-rustfacts-profile-t3a5-$mode-$suffix"
    set +e
    "$profile_dir/capture_profile.sh" "$mode" "$unit" wait \
        "$driver_dir/scripts/driver_service.sh" "$mode"
    capture_exit=$?
    set -e
    printf '%s_CAPTURE_WRAPPER_EXIT=%s\n' "$mode" "$capture_exit" >> "$log_root/manifest.txt"
    (( capture_exit == 0 )) || service_fail=1
    state=$(systemctl --user is-active "$unit" 2> "$log_root/$mode-cleanup.log") || true
    printf 'UNIT_STATE=%s\n' "$state" >> "$log_root/$mode-cleanup.log"
    [[ $state == inactive || $state == failed || $state == unknown ]] || service_fail=1
done

formal_dir=$(mktemp -d /tmp/libcpg-rustfacts-driver-formal.XXXXXX)
cleanup_formal() {
    [[ $formal_dir == /tmp/libcpg-rustfacts-driver-formal.* ]] || return 1
    local file
    for file in RustFactsSourceAuthority.tla RustFactsSourceAuthority.cfg \
                RustFactsSourceAuthority.v RustFactsSourceAuthority.vo \
                RustFactsSourceAuthority.vok RustFactsSourceAuthority.vos \
                RustFactsSourceAuthority.glob .RustFactsSourceAuthority.aux \
                RustFactsStructural.tla RustFactsStructural.cfg \
                RustFactsStructural.v RustFactsStructural.vo \
                RustFactsStructural.vok RustFactsStructural.vos \
                RustFactsStructural.glob .RustFactsStructural.aux \
                RustFactsPublication.tla RustFactsPublication.cfg \
                RustFactsPublication.v RustFactsPublication.vo \
                RustFactsPublication.vok RustFactsPublication.vos \
                RustFactsPublication.glob .RustFactsPublication.aux \
                RustFactsReplay.tla RustFactsReplay.cfg \
                RustFactsReplay.v RustFactsReplay.vo \
                RustFactsReplay.vok RustFactsReplay.vos \
                RustFactsReplay.glob .RustFactsReplay.aux; do
        [[ ! -e "$formal_dir/$file" ]] || rm -f -- "$formal_dir/$file"
    done
    if [[ -d "$formal_dir/states" ]]; then
        rmdir -- "$formal_dir/states" || return 1
    fi
    rmdir -- "$formal_dir"
}
trap cleanup_formal EXIT
cp -- "$worktree/formal/tla/RustFactsSourceAuthority.tla" "$formal_dir/"
cp -- "$worktree/formal/tla/RustFactsSourceAuthority.cfg" "$formal_dir/"
cp -- "$worktree/formal/rocq/RustFactsSourceAuthority.v" "$formal_dir/"
cp -- "$worktree/formal/tla/RustFactsStructural.tla" "$formal_dir/"
cp -- "$worktree/formal/tla/RustFactsStructural.cfg" "$formal_dir/"
cp -- "$worktree/formal/rocq/RustFactsStructural.v" "$formal_dir/"
cp -- "$worktree/formal/tla/RustFactsPublication.tla" "$formal_dir/"
cp -- "$worktree/formal/tla/RustFactsPublication.cfg" "$formal_dir/"
cp -- "$worktree/formal/rocq/RustFactsPublication.v" "$formal_dir/"
cp -- "$worktree/formal/tla/RustFactsReplay.tla" "$formal_dir/"
cp -- "$worktree/formal/tla/RustFactsReplay.cfg" "$formal_dir/"
cp -- "$worktree/formal/rocq/RustFactsReplay.v" "$formal_dir/"
set +e
(
    set -e
    cd -- "$formal_dir"
    tlc -config RustFactsSourceAuthority.cfg RustFactsSourceAuthority.tla
    tlc -config RustFactsStructural.cfg RustFactsStructural.tla
    tlc -config RustFactsPublication.cfg RustFactsPublication.tla
    tlc -config RustFactsReplay.cfg RustFactsReplay.tla
    coqc -Q . RustFacts RustFactsSourceAuthority.v
    coqc -Q . RustFacts RustFactsStructural.v
    coqc -Q . RustFacts RustFactsPublication.v
    coqc -Q . RustFacts RustFactsReplay.v
    coqchk -silent -Q . RustFacts RustFacts.RustFactsSourceAuthority RustFacts.RustFactsStructural RustFacts.RustFactsPublication RustFacts.RustFactsReplay
    printf 'COQCHK_SUCCESS RustFactsSourceAuthority RustFactsStructural RustFactsPublication RustFactsReplay\n'
) > "$log_root/formal.log" 2>&1
formal_exit=$?
cleanup_formal > "$log_root/formal-cleanup.log" 2>&1
formal_cleanup_exit=$?
(( formal_cleanup_exit == 0 )) && trap - EXIT
(
    set -e
    /home/dylon/.cargo/bin/rustup run nightly-2026-09-03 cargo fmt \
        --manifest-path "$driver_dir/Cargo.toml" --check
    /home/dylon/.cargo/bin/rustup run nightly-2026-09-03 cargo fmt \
        --manifest-path "$worktree/rust-facts/wire/Cargo.toml" --check
    /home/dylon/.cargo/bin/rustup run nightly-2026-09-03 cargo fmt \
        --manifest-path "$worktree/rust-facts/driver-cli/Cargo.toml" --check
    shellcheck "$driver_dir/scripts/qualify.sh" "$driver_dir/scripts/driver_service.sh"
) > "$log_root/format.log" 2>&1
format_exit=$?
git -C "$worktree" diff --check > "$log_root/diff-check.log" 2>&1
diff_exit=$?
pgmcp bug-gate --cwd "$worktree" --base cc5a891a8501a7caedf03f12f5480a2b0f32df64 \
    > "$log_root/bug-gate.log" 2>&1
bug_gate_exit=$?
set -e
printf 'FORMAL_EXIT=%s\nFORMAL_CLEANUP_EXIT=%s\nFORMAT_EXIT=%s\nDIFF_EXIT=%s\nBUG_GATE_EXIT=%s\n' \
    "$formal_exit" "$formal_cleanup_exit" "$format_exit" "$diff_exit" "$bug_gate_exit" >> "$log_root/manifest.txt"
snapshot "$log_root/source-after.txt"
sources_ok=0
cmp -s "$log_root/source-before.txt" "$log_root/source-after.txt" && sources_ok=1
printf 'SOURCES_UNCHANGED=%s\n' "$sources_ok" >> "$log_root/manifest.txt"
core_inventory "$log_root/core-after.txt"
LC_ALL=C comm -13 "$log_root/core-before.txt" "$log_root/core-after.txt" \
    > "$log_root/core-added-or-modified.txt"
core_ok=0
[[ $(< /proc/sys/kernel/core_pattern) == "$core_pattern" ]] && \
    [[ ! -s "$log_root/core-added-or-modified.txt" ]] && core_ok=1
printf 'NO_NEW_OR_MODIFIED_STORED_CORES=%s\n' "$core_ok" >> "$log_root/manifest.txt"

evidence_ok=1
for mode in test clippy wire cli cli-clippy; do
    log="$log_root/$mode.log"
    result="$log_root/$mode.result"
    unit="libcpg-rustfacts-profile-t3a5-$mode-$suffix"
    mode_ok=1
    [[ -s $log && -s $result && -s "$log_root/$mode.argv0" ]] || mode_ok=0
    cmp -s "$log_root/$mode.argv0" \
        <(printf '%s\0' "$unit" wait "$driver_dir/scripts/driver_service.sh" "$mode") || mode_ok=0
    grep -Fxq "MODE=$mode" "$log" || mode_ok=0
    grep -Fxq "SOURCE_COMMIT=$(git -C "$worktree" rev-parse HEAD)" "$log" || mode_ok=0
    for expected in \
        'PREFLIGHT_ACCEPT' 'MEMORY_MAX=17179869184' 'MEMORY_SWAP_MAX=0' \
        'CPU_MAX=200000 100000' 'PIDS_MAX=128' 'NOFILE_SOFT=256' \
        'NOFILE_HARD=256' 'FSIZE_BLOCKS=65536' 'CORE_BLOCKS=0' \
        'TMP_FS=tmpfs 2097152 4096' 'CARGO_TARGET_DIR=/tmp/cargo-target' \
        'PrivateNetwork=yes' 'MemoryMax=17179869184' 'MemorySwapMax=0' \
        'CPUQuotaPerSecUSec=2s' 'TasksMax=128' 'RuntimeMaxUSec=15min' \
        'TimeoutStopUSec=10s' 'KillMode=control-group' 'LimitNOFILE=256' \
        'LimitFSIZE=67108864' 'LimitCORE=0' \
        'TemporaryFileSystem=/tmp:rw,size=8G' \
        "Id=$unit.service" "SYSTEMD_UNIT=$unit.service" \
        "RUSTC_SHA256=$(sha256sum "$compiler" | cut -d' ' -f1)"; do
        grep -Fxq "$expected" "$log" || mode_ok=0
    done
    grep -Eq '^RESERVES_KIB memory=[0-9]+/33554432 root=[0-9]+/20971520 tmp=[0-9]+/8388608$' "$log" || mode_ok=0
    grep -Eq '^INVOCATION_ID=[0-9a-f]{32}$' "$log" || mode_ok=0
    invocation=$(sed -n 's/^INVOCATION_ID=//p' "$log" | head -n 1)
    grep -Fxq "InvocationID=$invocation" "$log" || mode_ok=0
    service_net=$(sed -n 's/^NET_NS=//p' "$log" | head -n 1)
    host_net=$(sed -n 's/^HOST_NET_NS=//p' "$log_root/manifest.txt" | head -n 1)
    [[ -n $service_net && $service_net != "$host_net" ]] || mode_ok=0
    cgroup_path=$(sed -n 's/^CGROUP=//p' "$log" | head -n 1)
    children_gone=1
    populated=absent
    live_pid=none
    if [[ $cgroup_path != /user.slice/*/libcpg-rustfacts-profile-*.service ]]; then
        children_gone=0
        mode_ok=0
    else
        cgroup_root="/sys/fs/cgroup$cgroup_path"
        if [[ -e "$cgroup_root/cgroup.events" ]]; then
            populated=$(awk '$1 == "populated" { print $2; exit }' "$cgroup_root/cgroup.events")
            [[ $populated == 0 ]] || { children_gone=0; mode_ok=0; }
            if [[ -e "$cgroup_root/cgroup.procs" ]] && IFS= read -r live_pid < "$cgroup_root/cgroup.procs"; then
                children_gone=0
                mode_ok=0
            else
                live_pid=none
            fi
        elif [[ -e "$cgroup_root" ]]; then
            children_gone=0
            mode_ok=0
        fi
    fi
    printf 'CGROUP_PATH=%s\nCGROUP_POPULATED=%s\nCGROUP_FIRST_LIVE_PID=%s\n' \
        "$cgroup_path" "$populated" "$live_pid" >> "$log_root/$mode-cleanup.log"
    grep -Fxq 'RUN_EXIT=0 CAPTURE_EXIT=0' "$result" || mode_ok=0
    grep -Fxq 'WRAPPER_EXIT=0' "$result" || mode_ok=0
    encoded=$(sed -n 's/^COMMAND_ARGV_NUL_BASE64=//p' "$log")
    digest=$(sed -n 's/^COMMAND_ARGV_NUL_SHA256=//p' "$log")
    expected_manifest="$driver_dir/Cargo.toml"
    expected_cargo_mode=$mode
    if [[ $mode == wire ]]; then
        expected_manifest="$worktree/rust-facts/wire/Cargo.toml"
        expected_cargo_mode='test'
    elif [[ $mode == cli || $mode == cli-clippy ]]; then
        expected_manifest="$worktree/rust-facts/driver-cli/Cargo.toml"
        if [[ $mode == cli ]]; then expected_cargo_mode='test'; else expected_cargo_mode='clippy'; fi
    fi
    expected_command=(/usr/bin/env -i
        HOME=/home/dylon
        PATH=/home/dylon/.cargo/bin:/usr/bin:/bin
        CARGO_HOME=/home/dylon/.cargo
        RUSTUP_HOME=/home/dylon/.rustup
        CARGO_TARGET_DIR=/tmp/cargo-target
        RUSTFLAGS=-Cprefer-dynamic
        PROPTEST_RNG_SEED=9232
        LANG=C
        LC_ALL=C
        /home/dylon/.cargo/bin/rustup run nightly-2026-09-03 cargo "$expected_cargo_mode"
        --offline -j 1 --manifest-path "$expected_manifest")
    if [[ $mode == test || $mode == wire || $mode == cli ]]; then
        expected_command+=(-- --test-threads=1)
    else
        expected_command+=(--all-targets -- -D warnings)
    fi
    expected_encoded=$(printf '%s\0' "${expected_command[@]}" | base64 -w0)
    [[ -n $encoded && $digest =~ ^[0-9a-f]{64}$ ]] || mode_ok=0
    [[ $encoded == "$expected_encoded" ]] || mode_ok=0
    [[ $(printf '%s' "$encoded" | base64 -d | sha256sum | cut -d' ' -f1) == "$digest" ]] || mode_ok=0
    grep -Fxq "ARGV_NUL_SHA256=$(sha256sum "$log_root/$mode.argv0" | cut -d' ' -f1)" "$result" || mode_ok=0
    grep -Fxq "CAPTURE_BYTES=$(stat -c %s "$log")" "$result" || mode_ok=0
    service_exit=$(sed -n 's/^RUN_EXIT=\([0-9]*\) CAPTURE_EXIT=.*/\1/p' "$result")
    sink_exit=$(sed -n 's/^RUN_EXIT=[0-9]* CAPTURE_EXIT=\([0-9]*\)/\1/p' "$result")
    [[ $service_exit =~ ^[0-9]+$ && $sink_exit =~ ^[0-9]+$ ]] || { service_exit=255; sink_exit=255; mode_ok=0; }
    set +e
    "$profile_dir/profile_gate.sh" final 1 "$sources_ok" "$service_exit" "$sink_exit" 0 0 "$children_gone" "$mode_ok"
    gate_exit=$?
    set -e
    printf '%s_PROFILE_GATE_EXIT=%s\n' "$mode" "$gate_exit" >> "$log_root/manifest.txt"
    (( gate_exit == 0 )) || evidence_ok=0
done
grep -Fq '24 passed; 0 failed' "$log_root/test.log" || evidence_ok=0
grep -Fq '11 passed; 0 failed' "$log_root/test.log" || evidence_ok=0
grep -Fq '3 passed; 0 failed' "$log_root/test.log" || evidence_ok=0
grep -Fq '7 passed; 0 failed' "$log_root/test.log" || evidence_ok=0
grep -Fq '14 passed; 0 failed' "$log_root/wire.log" || evidence_ok=0
grep -Fq '7 passed; 0 failed' "$log_root/cli.log" || evidence_ok=0
for test_name in \
    source_aba_keeps_each_owned_snapshot_and_rejects_unadmitted_build_changes \
    deep_generated_lexical_source_is_captured_and_destroyed_on_64k_stack \
    site_and_late_compiler_failure_controls_never_form_complete_candidates \
    production_callback_observes_eligible_body_before_e0382_terminal_failure \
    pinned_file_hash_uses_bounded_heap_scratch_on_64k_stack \
    directory_manifest_hashes_large_files_on_64k_stack \
    unsafe_output_directory_rejects_before_disk_probe \
    zero_eligible_full_compile_has_one_canonical_source_and_complete_body_ledgers \
    failed_compilation_after_provisional_scan_never_forms_candidate \
    partial_worker_stream_is_incomplete_and_timeout_kills_descendants \
    actual_worker_abnormal_exit_is_incomplete; do
    grep -Fq "$test_name ..." "$log_root/test.log" || evidence_ok=0
done
for test_name in \
    malformed_truncated_digest_and_noncanonical_order \
    duplicate_conflicting_dangling_and_ledger_rejected; do
    grep -Fq "$test_name ..." "$log_root/wire.log" || evidence_ok=0
done
for test_name in \
    successful_full_compile_atomically_publishes_verifiable_receipt \
    compiler_and_eligibility_failures_never_publish \
    bounded_timeout_reaps_worker_and_leaves_no_complete_file \
    sigterm_cancels_before_commit_and_restart_cleans_staging \
    real_sigkill_then_restart_does_not_promote_provisional_state \
    actual_output_entry_cap_fails_before_worker_or_complete; do
    grep -Fq "$test_name ..." "$log_root/cli.log" || evidence_ok=0
done
grep -Fq "Finished \`dev\` profile" "$log_root/clippy.log" || evidence_ok=0
grep -Fq "Finished \`dev\` profile" "$log_root/cli-clippy.log" || evidence_ok=0
grep -Fq '1296 distinct states found' "$log_root/formal.log" || evidence_ok=0
grep -Fq '240 distinct states found' "$log_root/formal.log" || evidence_ok=0
grep -Fq '56 distinct states found' "$log_root/formal.log" || evidence_ok=0
grep -Fq '9 distinct states found' "$log_root/formal.log" || evidence_ok=0
grep -Fxq 'COQCHK_SUCCESS RustFactsSourceAuthority RustFactsStructural RustFactsPublication RustFactsReplay' "$log_root/formal.log" || evidence_ok=0
grep -Fq 'no open bugs anchored' "$log_root/bug-gate.log" || evidence_ok=0
printf 'EVIDENCE_OK=%s\n' "$evidence_ok" >> "$log_root/manifest.txt"

final_ok=1
(( service_fail == 0 && formal_exit == 0 && formal_cleanup_exit == 0 &&
   format_exit == 0 && diff_exit == 0 && bug_gate_exit == 0 &&
   sources_ok == 1 && core_ok == 1 && evidence_ok == 1 )) || final_ok=0
printf 'FINAL_OK=%s\n' "$final_ok" >> "$log_root/manifest.txt"
(
    cd -- "$log_root"
    sha256sum -- *.log *.result *.argv0 *.txt > checksums.sha256
)
archive="$log_root.tar.gz"
tar -C /tmp -czf "$archive" "$(basename "$log_root")"
tar -tzf "$archive" > /dev/null
for file in "$log_root"/*; do
    tar -xOzf "$archive" "$(basename "$log_root")/$(basename "$file")" | cmp -s - "$file" || exit 125
done
sha256sum "$archive" > "$archive.sha256"
sha256sum -c "$archive.sha256" > /dev/null
printf 'LOSSLESS_ARCHIVE=%s SHA256=%s\n' "$archive" "$(sha256sum "$archive" | cut -d' ' -f1)"
printf 'QUALIFICATION_LOG_ROOT=%s\n' "$log_root"
(( final_ok == 1 )) || exit 125
