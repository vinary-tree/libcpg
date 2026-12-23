#!/usr/bin/env bash
# Repeatable host-negative suite. The only admitted workload remains the
# fixed positive case in qualify_profile.sh; these controls must reject.
set -euo pipefail

script_dir=$(cd -- "$(dirname -- "$0")" && pwd -P)
control_dir=$(mktemp -d /tmp/libcpg-rustfacts-controls.XXXXXX)
export LIBCPG_PROFILE_LOG_ROOT=$control_dir
suffix=$(basename "$control_dir" | cut -d. -f2 | tr '[:upper:]' '[:lower:]')
printf 'CONTROL_LOG_ROOT=%s\n' "$control_dir"

run_expected() {
    local label=$1 expected=$2 actual
    shift 2
    set +e
    "$@" > "$control_dir/$label.wrapper.log" 2>&1
    actual=$?
    set -e
    printf '%s EXIT=%s EXPECTED=%s\n' "$label" "$actual" "$expected" | tee -a "$control_dir/summary.txt"
    [[ $actual == "$expected" ]] || { printf 'unexpected %s exit\n' "$label" >&2; exit 1; }
}

run_rejected() {
    local label=$1 actual
    shift
    set +e
    "$@" > "$control_dir/$label.wrapper.log" 2>&1
    actual=$?
    set -e
    printf '%s EXIT=%s EXPECTED=nonzero\n' "$label" "$actual" | tee -a "$control_dir/summary.txt"
    (( actual != 0 )) || { printf 'unexpected %s admission\n' "$label" >&2; exit 1; }
}

run_expected positive 0 "$script_dir/qualify_profile.sh" positive
run_expected invalid 125 "$script_dir/qualify_profile.sh" invalid
run_expected wrong-mode 2 "$script_dir/qualify_profile.sh" unsupported
run_expected wrong-argv 2 "$script_dir/qualify_profile.sh" positive extra
# Evaluated by the new, stack-limited Bash process, not by this suite.
# shellcheck disable=SC2016
small_stack_program='ulimit -s 64; printf "STACK_KIB=%s\n" "$(ulimit -s)"; exec /usr/bin/bash "$@"'
small_stack_argv=(/usr/bin/bash -c "$small_stack_program" profile-small-stack
    "$script_dir/profile_gate.sh" reserve 33554432 33554432
    20971520 20971520 8388608 8388608)
printf '%s\0' "${small_stack_argv[@]}" > "$control_dir/small-stack.argv0"
run_expected small-stack 0 "${small_stack_argv[@]}"
grep -Fxq 'STACK_KIB=64' "$control_dir/small-stack.wrapper.log"
mkdir "$control_dir/empty-rustup"
run_rejected wrong-toolchain /usr/bin/env "RUSTUP_HOME=$control_dir/empty-rustup" \
    "$script_dir/qualify_profile.sh" positive
for axis in memory root tmp; do
    run_expected "low-$axis" 125 "$script_dir/preflight.sh" "synthetic-low-$axis"
done

run_rejected fsize "$script_dir/capture_profile.sh" fsize \
    "libcpg-rustfacts-profile-fsize-$suffix" wait \
    /usr/bin/dd if=/dev/zero of=/tmp/libcpg-oversized.bin bs=1048576 count=65 status=none
grep -Eq '^RUN_EXIT=([1-9][0-9]*) CAPTURE_EXIT=0$' "$control_dir/fsize.result"
grep -Eq '^WRAPPER_EXIT=[1-9][0-9]*$' "$control_dir/fsize.result"

run_expected stdout-overflow 126 "$script_dir/capture_profile.sh" stdout-overflow \
    "libcpg-rustfacts-profile-stdout-$suffix" wait \
    /usr/bin/head -c 1050000 /dev/zero
grep -Fxq 'CAPTURE_BYTES=1048576' "$control_dir/stdout-overflow.result"
grep -Eq '^RUN_EXIT=[0-9]+ CAPTURE_EXIT=[1-9][0-9]*$' "$control_dir/stdout-overflow.result"
grep -Fxq 'WRAPPER_EXIT=126' "$control_dir/stdout-overflow.result"

run_rejected crash "$script_dir/capture_profile.sh" crash \
    "libcpg-rustfacts-profile-crash-$suffix" wait \
    /usr/bin/bash "$script_dir/crash.sh"
grep -Eq '^RUN_EXIT=([1-9][0-9]*) CAPTURE_EXIT=0$' "$control_dir/crash.result"
crash_pid=$(sed -n 's/^CRASH_PID=\([0-9][0-9]*\)$/\1/p' "$control_dir/crash.log")
[[ $crash_pid =~ ^[0-9]+$ ]] || { printf 'missing crash PID\n' >&2; exit 1; }
core_status=1
for _ in {1..20}; do
    set +e
    coredumpctl --no-pager --no-legend list "$crash_pid" > "$control_dir/coredump-status.log" 2>&1
    core_status=$?
    set -e
    (( core_status == 0 )) && break
    sleep 0.2
done
(( core_status == 0 )) || { printf 'coredump status unavailable\n' >&2; exit 1; }
grep -Eq 'SIGSEGV[[:space:]]+none[[:space:]]' "$control_dir/coredump-status.log"
printf 'CRASH_PID=%s COREFILE=none\n' "$crash_pid" | tee -a "$control_dir/summary.txt"

run_expected cancellation 0 "$script_dir/inspect_lifecycle.sh"
grep -Eq '^CHILD_CLEANED_PID=[0-9]+$' "$control_dir/cancellation.wrapper.log"

for label in positive invalid; do
    qualification_root=$(sed -n 's/^QUALIFICATION_LOG_ROOT=//p' "$control_dir/$label.wrapper.log")
    [[ -d $qualification_root && -s $qualification_root.tar.gz && -s $qualification_root.tar.gz.sha256 ]] || exit 1
    sha256sum -c "$qualification_root.tar.gz.sha256" >/dev/null
    printf '%s_ARCHIVE=%s SHA256=%s\n' "$label" "$qualification_root.tar.gz" \
        "$(sha256sum "$qualification_root.tar.gz" | cut -d' ' -f1)" | tee -a "$control_dir/summary.txt"
done

archive="$control_dir.tar.gz"
tar -C /tmp -czf "$archive" "$(basename "$control_dir")"
tar -tzf "$archive" >/dev/null
for file in "$control_dir"/*; do
    [[ -f $file ]] || continue
    tar -xOzf "$archive" "$(basename "$control_dir")/$(basename "$file")" | cmp -s - "$file"
done
sha256sum "$archive" > "$archive.sha256"
sha256sum -c "$archive.sha256" >/dev/null
printf 'CONTROLS_ARCHIVE=%s SHA256=%s\n' "$archive" "$(sha256sum "$archive" | cut -d' ' -f1)"
