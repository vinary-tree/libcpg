#!/usr/bin/env bash
# Formal gate for the libcpg side of the Rust compiler-fact pipeline.
#
# For each model it (1) refuses unproved declarations, (2) checks that every
# invariant the model names has a same-named Rust property test and a
# production anchor, and (3) compiles the model with coqc, requires every
# printed declaration to be closed under the global context, and re-checks the
# compiled object with coqchk. The wire crate's receipt gate runs first.
set -euo pipefail

(( $# == 0 )) || { printf 'usage: verify-rust-facts-formal.sh\n' >&2; exit 2; }
repository_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repository_root"

bash rust-facts/wire/scripts/verify_receipt_formal.sh

# model | invariant letter | invariant count | closed declarations | tests | anchors
models=(
    "RustFactsIngest|I|5|8|src/rustfacts/tests.rs|src/rustfacts/mod.rs"
    "RustFactsSiteJoin|J|6|9|src/rustfacts/join_tests.rs|src/rustfacts/join.rs"
    "RustFactsPcgRefinement|P|6|9|src/rustfacts/refine_tests.rs|src/rustfacts/refine.rs"
    "RustFactsControlSummary|K|6|9|src/rustfacts/control_tests.rs|src/rustfacts/control.rs"
    "RustFactsStore|S|6|11|src/rustfacts/store_tests.rs|src/rustfacts/store.rs"
    "RustFactsUseWire|W|6|11|rust-facts/wire/tests/uses.rs|rust-facts/wire/src/uses.rs"
    "RustFactsEventWire|E|8|12|rust-facts/wire/tests/events.rs|rust-facts/wire/src/events.rs"
    "RustFactsPlaceUse|U|8|10|rust-facts/driver/tests/place_use.rs|rust-facts/driver/src/place_use.rs"
    "RustFactsChildScan|Q|3|4|rust-facts/driver/src/publication.rs|rust-facts/driver/src/publication.rs"
    "RustFactsUseJoin|T|10|14|src/rustfacts/uses_tests.rs|src/rustfacts/uses.rs"
    "RustFactsClosures|C|6|10|src/rustfacts/closures_tests.rs|src/rustfacts/closures.rs"
    "RustFactsLifetimes|L|4|7|src/rustfacts/lifetimes_tests.rs|src/rustfacts/lifetimes.rs"
    "RustFactsResolutionWire|V|8|12|rust-facts/wire/tests/resolution.rs|rust-facts/wire/src/resolution.rs"
    "RustFactsResolution|D|6|9|rust-facts/driver/tests/resolution.rs|rust-facts/driver/src/resolution.rs"
    "RustFactsCallJoin|G|6|9|src/rustfacts/resolution_tests.rs|src/rustfacts/resolution.rs"
    "RustFactsLoanWire|B|7|10|rust-facts/wire/tests/loans.rs|rust-facts/wire/src/loans.rs"
    "RustFactsLoans|N|7|9|rust-facts/driver/tests/loans.rs|rust-facts/driver/src/loans.rs"
    "RustFactsLoanJoin|H|7|8|src/rustfacts/loans_tests.rs|src/rustfacts/loans.rs"
    "RustFactsLockWire|A|7|10|rust-facts/wire/tests/locks.rs|rust-facts/wire/src/locks.rs"
    "RustFactsLocks|R|5|7|rust-facts/driver/tests/locks.rs|rust-facts/driver/src/locks.rs"
    "RustFactsLockOrder|O|7|9|src/rustfacts/locks_tests.rs|src/rustfacts/locks.rs"
    "RustFactsAuthzRefute|Z|8|8|src/rustfacts/authz_tests.rs|src/rustfacts/authz.rs"
    "RustFactsCancellation|Y|5|5|src/rustfacts/cancellation_tests.rs|src/rustfacts/cancellation.rs"
    "RustFactsReceiverRefute|X|5|5|src/rustfacts/receivers_tests.rs|src/rustfacts/receivers.rs"
    "RustFactsReconcile|M|6|6|src/rustfacts/reconcile_tests.rs|src/rustfacts/reconcile.rs"
    "RustFactsCallGraph|F|6|6|src/rustfacts/callgraph_tests.rs|src/rustfacts/callgraph.rs"
)

mkdir -p target/verification
build_dir=$(mktemp -d "$repository_root/target/verification/rust-facts-formal.XXXXXXXX")
cleanup() {
    [[ $build_dir == "$repository_root"/target/verification/rust-facts-formal.* && -d $build_dir && ! -L $build_dir ]] || return 1
    rm -rf -- "$build_dir"
}
trap cleanup EXIT

for row in "${models[@]}"; do
    IFS='|' read -r model letter count closed tests anchors <<< "$row"
    proof="formal/rocq/$model.v"
    [[ -f $proof && ! -L $proof ]] || { printf 'missing model: %s\n' "$proof" >&2; exit 1; }
    if rg -n '\b(Axiom|Admitted|Parameter|Conjecture|Hypothesis|admit)\b' "$proof"; then
        printf '%s contains an unproved declaration\n' "$proof" >&2
        exit 1
    fi
    lower=${letter,,}
    mapfile -t mappings < <(rg -o "PROPERTY $letter[0-9]+ prop_$lower[0-9]+_[[:alnum:]_]+ ANCHOR [[:alnum:]_]+" "$proof" | sort -V)
    [[ ${#mappings[@]} -eq $count ]] || {
        printf '%s: expected %s invariant mappings, found %s\n' "$model" "$count" "${#mappings[@]}" >&2
        exit 1
    }
    for (( i = 0; i < count; i++ )); do
        read -r marker invariant property anchor_keyword anchor <<< "${mappings[i]}"
        [[ $marker == PROPERTY && $invariant == "$letter$i" && $property == prop_$lower${i}_* && $anchor_keyword == ANCHOR ]] || {
            printf '%s: missing or out-of-order invariant %s%s\n' "$model" "$letter" "$i" >&2
            exit 1
        }
        rg -q "fn ${property}\\(" $tests || {
            printf '%s: invariant has no Rust property test: %s\n' "$model" "$property" >&2
            exit 1
        }
        rg -q "fn ${anchor}\\b" $anchors || {
            printf '%s: invariant has no production anchor: %s\n' "$model" "$anchor" >&2
            exit 1
        }
        printf 'EXTRACTED_PROPERTY=%s ANCHOR=%s\n' "$property" "$anchor"
    done
    mapfile -t rust_properties < <(rg -o --no-filename "fn prop_$lower[0-9]+_[[:alnum:]_]+\\(" $tests)
    [[ ${#rust_properties[@]} -eq $count ]] || {
        printf '%s: %s Rust properties but %s model invariants\n' "$model" "${#rust_properties[@]}" "$count" >&2
        exit 1
    }
    cp -- "$proof" "$build_dir/"
    (
        cd -- "$build_dir"
        coqc -Q . RustFacts "$model.v" > "$model.log"
        found=$(grep -c 'Closed under the global context' "$model.log")
        printed=$(grep -c '^Print Assumptions ' "$model.v")
        [[ $found -eq $printed && $found -eq $closed ]] || {
            printf '%s: expected %s assumption-closed declarations, found %s of %s\n' "$model" "$closed" "$found" "$printed" >&2
            exit 1
        }
        coqchk -silent -Q . RustFacts "RustFacts.$model"
    )
    printf 'MODEL=%s ROCQ_CLOSED=%s\n' "$model" "$closed"
done
printf 'RUST_FACTS_FORMAL_PASS=1\n'
