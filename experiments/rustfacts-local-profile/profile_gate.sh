#!/usr/bin/env bash
# Executable refinement of RustFactsLocalProfile.tla and RustFactsLocalProfile.v.
# Exit 0 admits; 125 rejects a well-formed profile; 2 rejects malformed input.
set -euo pipefail
export LC_ALL=C

valid_number() {
    [[ $1 =~ ^(0|[1-9][0-9]*)$ ]] || return 1
    (( ${#1} < 19 )) && return 0
    # Equal-length decimal strings are compared lexically to avoid overflow.
    # shellcheck disable=SC2071
    (( ${#1} == 19 )) && [[ $1 < 9223372036854775808 ]]
}

number() {
    valid_number "$1" || { printf 'malformed unsigned number: %q\n' "$1" >&2; exit 2; }
}

flag() {
    [[ $1 == 0 || $1 == 1 ]] || { printf 'malformed Boolean flag: %q\n' "$1" >&2; exit 2; }
}

case "${1:-}" in
    reserve)
        (( $# == 7 )) || { printf 'reserve expects six numbers\n' >&2; exit 2; }
        for value in "${@:2}"; do number "$value"; done
        if (( $2 >= $3 && $4 >= $5 && $6 >= $7 )); then exit 0; fi
        exit 125
        ;;
    final)
        (( $# == 9 )) || { printf 'final expects eight values\n' >&2; exit 2; }
        for value in "$2" "$3" "$6" "$7" "$8" "$9"; do flag "$value"; done
        number "$4"
        number "$5"
        (( $4 <= 255 && $5 <= 255 )) || { printf 'malformed exit status\n' >&2; exit 2; }
        if (( $2 == 1 && $3 == 1 && $4 == 0 && $5 == 0 &&
              $6 == 0 && $7 == 0 && $8 == 1 && $9 == 1 )); then exit 0; fi
        exit 125
        ;;
    *) printf 'usage: profile_gate.sh reserve ... | final ...\n' >&2; exit 2 ;;
esac
