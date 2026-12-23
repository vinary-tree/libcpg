#!/usr/bin/env bash
set -euo pipefail

if (( $# < 4 )); then
    printf 'usage: capture_profile.sh LOG_NAME UNIT wait|detach COMMAND [ARG...]\n' >&2
    exit 2
fi

log_name=$1
shift
[[ "$log_name" =~ ^[a-z0-9-]+$ ]] || { printf 'invalid log name\n' >&2; exit 2; }
log_root=${LIBCPG_PROFILE_LOG_ROOT:-/tmp/libcpg-rustfacts-local-profile-20261002}
[[ -d $log_root && ! -L $log_root ]] || { printf 'invalid log directory\n' >&2; exit 2; }
log_path="$log_root/$log_name.log"
result_path="$log_root/$log_name.result"
argv_path="$log_root/$log_name.argv0"
[[ ! -e "$log_path" ]] || { printf 'log already exists: %s\n' "$log_path" >&2; exit 2; }
[[ ! -e "$result_path" ]] || { printf 'result already exists: %s\n' "$result_path" >&2; exit 2; }
[[ ! -e "$argv_path" ]] || { printf 'argv already exists: %s\n' "$argv_path" >&2; exit 2; }

# Bash's file-size limit is measured in 1024-byte blocks. The subprocess
# service retains its independent 64 MiB file limit; this lower cap applies
# to the local, losslessly captured console log and fails closed on overflow.
ulimit -f 1024
ulimit -c 0
umask 077
printf '%s\0' "$@" > "$argv_path"
argv_sha=$(sha256sum "$argv_path")
argv_sha=${argv_sha%% *}

set +e
"$(dirname "$0")/run_profile.sh" "$@" 2>&1 | tee "$log_path" >/dev/null
statuses=("${PIPESTATUS[@]}")
set -e
wrapper_exit=${statuses[0]}
if (( statuses[1] != 0 )); then wrapper_exit=126; fi

{
    printf 'CAPTURE_LOG=%s\n' "$log_path"
    printf 'CAPTURE_BYTES=%s\n' "$(stat -c %s "$log_path")"
    printf 'RUN_EXIT=%s CAPTURE_EXIT=%s\n' "${statuses[0]}" "${statuses[1]}"
    printf 'WRAPPER_EXIT=%s\n' "$wrapper_exit"
    printf 'ARGV_NUL_SHA256=%s\n' "$argv_sha"
} | tee "$result_path"

if (( statuses[1] != 0 )); then
    printf 'LOG_CAP_EXCEEDED_OR_CAPTURE_FAILED\n' >&2
    exit 126
fi

tail -n 20 "$log_path"
exit "$wrapper_exit"
