#!/usr/bin/env bash
# Kernel-check the receipt model and prove that each model invariant (R0-R4)
# has a Rust property test and a production anchor. Scratch is disk-backed.
set -euo pipefail

(( $# == 0 )) || { printf 'usage: verify_receipt_formal.sh\n' >&2; exit 2; }
worktree=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
scratch=$(mktemp -d /var/tmp/libcpg-rustfacts-receipt-formal.XXXXXX)
[[ $scratch == /var/tmp/libcpg-rustfacts-receipt-formal.* && -d $scratch && ! -L $scratch ]] || exit 125
cleanup() {
    [[ $scratch == /var/tmp/libcpg-rustfacts-receipt-formal.* && -d $scratch && ! -L $scratch ]] || return 1
    rm -rf -- "$scratch"
}
trap cleanup EXIT

rocq_model="$worktree/formal/rocq/RustFactsReceipt.v"
properties="$worktree/rust-facts/wire/tests/receipt.rs"
production="$worktree/rust-facts/wire/src/receipt.rs"
cp -- "$rocq_model" "$scratch/"

if rg -n '\b(Axiom|Admitted|Parameter|Conjecture|admit)\b' "$rocq_model"; then
    printf 'receipt model contains an unproved declaration\n' >&2
    exit 1
fi
mapfile -t mappings < <(rg -o 'PROPERTY R[0-9] prop_r[0-9]_[[:alnum:]_]+ ANCHOR [[:alnum:]_]+' "$rocq_model" | sort -V)
[[ ${#mappings[@]} -eq 5 ]] || { printf 'expected exactly five R0-R4 property mappings\n' >&2; exit 1; }
for i in {0..4}; do
    read -r marker invariant property anchor_keyword anchor <<< "${mappings[i]}"
    [[ $marker == PROPERTY && $invariant == "R$i" && $property == prop_r$i* && $anchor_keyword == ANCHOR ]] || {
        printf 'missing or out-of-order R%s property mapping\n' "$i" >&2
        exit 1
    }
    rg -q "fn ${property}\\(" "$properties" || {
        printf 'model property has no Rust property test: %s\n' "$property" >&2
        exit 1
    }
    rg -q "pub fn ${anchor}" "$production" || {
        printf 'model property has no production anchor: %s\n' "$anchor" >&2
        exit 1
    }
    printf 'EXTRACTED_PROPERTY=%s ANCHOR=%s\n' "$property" "$anchor"
done
mapfile -t rust_properties < <(rg -o 'fn prop_r[0-9]_[[:alnum:]_]+\(' "$properties")
[[ ${#rust_properties[@]} -eq 5 ]] || { printf 'unmodelled or missing R0-R4 Rust property\n' >&2; exit 1; }

export TMPDIR="$scratch"
printf 'SOURCE_COMMIT=%s\n' "$(git -C "$worktree" rev-parse HEAD)"
printf 'ROCQ_VERSION=%s\n' "$(coqc -v | head -n 1)"
(
    cd -- "$scratch"
    coqc -Q . RustFacts RustFactsReceipt.v > receipt.log
    closed=$(grep -c 'Closed under the global context' receipt.log)
    printed=$(grep -c '^Print Assumptions ' RustFactsReceipt.v)
    [[ $closed -eq $printed && $closed -eq 9 ]] || {
        printf 'expected nine assumption-closed declarations, found %s of %s\n' "$closed" "$printed" >&2
        exit 1
    }
    coqchk -silent -Q . RustFacts RustFacts.RustFactsReceipt
    printf 'ROCQ_CLOSED=%s\n' "$closed"
)
printf 'RECEIPT_FORMAL_PASS=1\n'
