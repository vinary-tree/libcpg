#!/usr/bin/env bash
# Recheck the T4a2 control-driver delta, its imported first-site proof, and
# the explicit executable-property mapping in private disk-backed scratch.
set -euo pipefail

(( $# == 0 )) || { printf 'usage: verify_control_driver_formal.sh\n' >&2; exit 2; }
worktree=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
scratch=$(mktemp -d /var/tmp/libcpg-rustfacts-control-driver-formal.XXXXXX)
[[ $scratch == /var/tmp/libcpg-rustfacts-control-driver-formal.* && -d $scratch && ! -L $scratch && -O $scratch ]] || exit 125
cleanup() {
    [[ $scratch == /var/tmp/libcpg-rustfacts-control-driver-formal.* && -d $scratch && ! -L $scratch && -O $scratch ]] || return 1
    rm -rf -- "$scratch"
}
trap cleanup EXIT

cp -- "$worktree/formal/tla/RustFactsControlDriver.tla" "$scratch/"
cp -- "$worktree/formal/tla/RustFactsControlDriver.cfg" "$scratch/"
cp -- "$worktree/formal/rocq/RustFactsFirstSite.v" "$scratch/"
cp -- "$worktree/formal/rocq/RustFactsControlDriver.v" "$scratch/"
mkdir -- "$scratch/states"
export TMPDIR="$scratch"
printf 'SOURCE_COMMIT=%s\n' "$(git -C "$worktree" rev-parse HEAD)"
printf 'ROCQ_VERSION=%s\n' "$(coqc -v | head -n 1)"

for id in D0 D1 D2 D3 D4 D5 D6 D7; do
    rg -q "^$id[_ ]" "$worktree/formal/tla/RustFactsControlDriver.tla"
    rg -q "\| $id \|" "$worktree/rust-facts/driver/docs/control-driver.md"
done
if rg -n '^\s*(Admitted|admit)\b' "$worktree/formal/rocq/RustFactsControlDriver.v"; then
    printf 'unproved control-driver obligation\n' >&2
    exit 1
fi
(
    cd -- "$scratch"
    JAVA_TOOL_OPTIONS="-Xmx512m -XX:+UseParallelGC -Djava.awt.headless=true -Djava.io.tmpdir=$scratch" \
        tlc -metadir "$scratch/states" -config RustFactsControlDriver.cfg RustFactsControlDriver.tla
    coqc -Q . RustFacts RustFactsFirstSite.v
    coqc -Q . RustFacts RustFactsControlDriver.v
    coqchk -silent -Q . RustFacts RustFacts.RustFactsFirstSite RustFacts.RustFactsControlDriver
)
printf 'CONTROL_DRIVER_FORMAL_PASS=1\n'
