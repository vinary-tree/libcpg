#!/usr/bin/env bash
set -euo pipefail

repository_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repository_root"

proof=formal/rocq/ImportOverlayOrderInvariance.v
[[ -f "$proof" && ! -L "$proof" ]] || {
    printf 'missing or symlinked import-overlay order proof: %s\n' "$proof" >&2
    exit 1
}
expected=(
    best_is_permutation_invariant
    exact_resolution_is_permutation_invariant
    ambiguous_resolution_is_permutation_invariant
    overlay_membership_is_permutation_invariant
)
mapfile -t actual < <(rg '^(Theorem|Lemma) [A-Za-z_][A-Za-z_0-9]*' "$proof" | awk '{print $2}')
[[ "${actual[*]}" == "${expected[*]}" ]] || {
    printf 'import-overlay order proposition inventory drifted\n' >&2
    printf 'expected: %s\nactual:   %s\n' "${expected[*]}" "${actual[*]}" >&2
    exit 1
}
if rg -n '(^|[^[:alnum:]_])(Axiom|Admitted|admit)([^[:alnum:]_]|$)' "$proof"; then
    printf 'import-overlay order proof contains an unproved assumption\n' >&2
    exit 1
fi

mkdir -p target/verification
build_dir=$(mktemp -d "$repository_root/target/verification/import-overlay-order.XXXXXXXX")
cleanup() {
    find "$build_dir" -depth -delete
}
trap cleanup EXIT

source_digest=$(sha256sum "$proof" | awk '{print $1}')
cp "$proof" "$build_dir/ImportOverlayOrderInvariance.v"
cmp -s "$proof" "$build_dir/ImportOverlayOrderInvariance.v" || {
    printf 'import-overlay order proof changed during capture\n' >&2
    exit 1
}
coqc -q -Q "$build_dir" LibcpgFormal "$build_dir/ImportOverlayOrderInvariance.v"
coqchk -silent -Q "$build_dir" LibcpgFormal LibcpgFormal.ImportOverlayOrderInvariance
[[ "$(sha256sum "$proof" | awk '{print $1}')" == "$source_digest" ]] || {
    printf 'import-overlay order proof changed during verification\n' >&2
    exit 1
}

printf 'import-overlay order Rocq proof passed: 4 propositions, source sha256 %s\n' "$source_digest"
