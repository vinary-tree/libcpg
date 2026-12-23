#!/usr/bin/env bash
# Verify the first-site model in private scratch without leaving build files.
set -euo pipefail

(( $# == 0 )) || { printf 'usage: verify_first_site_formal.sh\n' >&2; exit 2; }
worktree=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
scratch=$(mktemp -d /var/tmp/libcpg-rustfacts-first-site-formal.XXXXXX)
[[ $scratch == /var/tmp/libcpg-rustfacts-first-site-formal.* && -d $scratch && ! -L $scratch ]] || exit 125
cleanup() {
    [[ $scratch == /var/tmp/libcpg-rustfacts-first-site-formal.* && -d $scratch && ! -L $scratch ]] || return 1
    rm -rf -- "$scratch"
}
trap cleanup EXIT

cp -- "$worktree/formal/tla/RustFactsFirstSite.tla" "$scratch/"
cp -- "$worktree/formal/tla/RustFactsFirstSite.cfg" "$scratch/"
cp -- "$worktree/formal/rocq/RustFactsFirstSite.v" "$scratch/"
mkdir -- "$scratch/states"
export TMPDIR="$scratch"
printf 'SOURCE_COMMIT=%s\n' "$(git -C "$worktree" rev-parse HEAD)"
printf 'ROCQ_VERSION=%s\n' "$(coqc -v | head -n 1)"
(
    cd -- "$scratch"
    JAVA_TOOL_OPTIONS="-Xmx512m -XX:+UseParallelGC -Djava.awt.headless=true -Djava.io.tmpdir=$scratch" \
        tlc -metadir "$scratch/states" -config RustFactsFirstSite.cfg RustFactsFirstSite.tla
    coqc -Q . RustFacts RustFactsFirstSite.v
    coqchk -silent -Q . RustFacts RustFacts.RustFactsFirstSite
)
printf 'FIRST_SITE_FORMAL_PASS=1\n'
