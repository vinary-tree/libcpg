#!/usr/bin/env bash
# Check every D0-D7 invariant's executable-property and production anchor,
# including the reverse direction, then re-run the imported v2 wire and
# control-driver formal models. No source/build files are written here.
set -euo pipefail

(( $# == 0 )) || { printf 'usage: verify_control_qualification.sh\n' >&2; exit 2; }
worktree=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
model="$worktree/formal/tla/RustFactsControlDriver.tla"
source="$worktree/rust-facts/driver/src"

mapfile -t mappings < <(rg -o 'PROPERTY D[0-7] prop_d[0-7]_[[:alnum:]_]+ ANCHOR [[:alnum:]_]+' "$model" | sort -V)
[[ ${#mappings[@]} -eq 8 ]] || { printf 'expected exactly eight D0-D7 mappings\n' >&2; exit 1; }
declare -a mapped_properties=()
for i in {0..7}; do
    read -r marker invariant property anchor_keyword anchor <<< "${mappings[i]}"
    [[ $marker == PROPERTY && $invariant == "D$i" && $property == prop_d$i* && $anchor_keyword == ANCHOR ]] || {
        printf 'missing or out-of-order D%s mapping\n' "$i" >&2
        exit 1
    }
    [[ $(rg -l "fn ${property}\\(" "$source" -g '*.rs' | wc -l) -eq 1 ]] || {
        printf 'model property has zero or multiple Rust tests: %s\n' "$property" >&2
        exit 1
    }
    rg -q "fn ${anchor}\\(" "$source" -g '*.rs' || {
        printf 'model property lacks a production anchor: %s\n' "$anchor" >&2
        exit 1
    }
    mapped_properties+=("$property")
    printf 'EXTRACTED_PROPERTY=%s ANCHOR=%s\n' "$property" "$anchor"
done
mapfile -t rust_properties < <(rg -o 'fn prop_d[0-7]_[[:alnum:]_]+\(' "$source" -g '*.rs' | sed -E 's/^.*fn (prop_d[0-7]_[[:alnum:]_]+)\($/\1/' | sort -V)
[[ ${#rust_properties[@]} -eq 8 ]] || { printf 'unmodeled or missing D0-D7 Rust property\n' >&2; exit 1; }
for i in {0..7}; do
    [[ ${rust_properties[i]} == "${mapped_properties[i]}" ]] || {
        printf 'D%s bidirectional property mismatch\n' "$i" >&2
        exit 1
    }
done

"$worktree/rust-facts/wire/scripts/verify_control_formal.sh"
"$worktree/rust-facts/driver/scripts/verify_control_driver_formal.sh"
printf 'CONTROL_QUALIFICATION_PASS=1\n'
