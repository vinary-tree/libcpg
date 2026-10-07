#!/usr/bin/env bash
# Verify v2 Rocq/TLC models and property correspondence on disk-backed scratch.
set -euo pipefail

(( $# == 0 )) || { printf 'usage: verify_control_formal.sh\n' >&2; exit 2; }
worktree=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
scratch=$(mktemp -d /var/tmp/libcpg-rustfacts-control-formal.XXXXXX)
[[ $scratch == /var/tmp/libcpg-rustfacts-control-formal.* && -d $scratch && ! -L $scratch ]] || exit 125
cleanup() {
    [[ $scratch == /var/tmp/libcpg-rustfacts-control-formal.* && -d $scratch && ! -L $scratch ]] || return 1
    rm -rf -- "$scratch"
}
trap cleanup EXIT

cp -- "$worktree/formal/rocq/RustFactsControl.v" "$scratch/"
cp -- "$worktree/formal/tla/RustFactsControlPublication.tla" "$scratch/"
cp -- "$worktree/formal/tla/RustFactsControlPublication.cfg" "$scratch/"
rocq_model="$worktree/formal/rocq/RustFactsControl.v"
tla_model="$worktree/formal/tla/RustFactsControlPublication.tla"
properties="$worktree/rust-facts/wire/tests/wire.rs"
codec="$worktree/rust-facts/wire/src/control/codec.rs"
validator="$worktree/rust-facts/wire/src/control/validate.rs"
mapfile -t mappings < <(rg -o 'PROPERTY C[0-9] prop_c[0-9]_[[:alnum:]_]+ ANCHOR [[:alnum:]_]+' "$rocq_model" "$tla_model" | sed 's/^[^:]*://' | sort -V)
[[ ${#mappings[@]} -eq 10 ]] || { printf 'expected exactly ten C0-C9 property mappings\n' >&2; exit 1; }
for i in {0..9}; do
    read -r marker invariant property anchor_keyword anchor <<< "${mappings[i]}"
    [[ $marker == PROPERTY && $invariant == "C$i" && $property == prop_c$i* && $anchor_keyword == ANCHOR ]] || {
        printf 'missing or out-of-order C%s property mapping\n' "$i" >&2
        exit 1
    }
    rg -q "fn ${property}\\(" "$properties" || {
        printf 'model property has no Rust property test: %s\n' "$property" >&2
        exit 1
    }
    rg -q "fn ${anchor}\\(" "$codec" "$validator" || {
        printf 'model property has no production anchor: %s\n' "$anchor" >&2
        exit 1
    }
    printf 'EXTRACTED_PROPERTY=%s ANCHOR=%s\n' "$property" "$anchor"
done
mapfile -t rust_properties < <(rg -o 'fn prop_c[0-9]_[[:alnum:]_]+\(' "$properties")
[[ ${#rust_properties[@]} -eq 10 ]] || { printf 'unmodeled or missing C0-C9 Rust property\n' >&2; exit 1; }
export TMPDIR="$scratch"
printf 'SOURCE_COMMIT=%s\n' "$(git -C "$worktree" rev-parse HEAD)"
printf 'ROCQ_VERSION=%s\n' "$(coqc -v | head -n 1)"
(
    cd -- "$scratch"
    coqc -Q . RustFacts RustFactsControl.v
    coqchk -silent -Q . RustFacts RustFacts.RustFactsControl
    TLC_JAVA_OPTS="-Djava.io.tmpdir=$scratch -Xmx512m -XX:+UseParallelGC" \
        tlc -workers 1 -config RustFactsControlPublication.cfg RustFactsControlPublication.tla
)
printf 'CONTROL_FORMAL_PASS=1\n'
