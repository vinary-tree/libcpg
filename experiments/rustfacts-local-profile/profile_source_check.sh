#!/usr/bin/env bash
# Fixed fixture identity check. An arbitrary directory is test input, not
# authority: only qualify_profile.sh selects the protected worktree directory.
set -euo pipefail

(( $# == 1 )) || exit 2
[[ -d $1 && ! -L $1 ]] || exit 125
for entry in \
    typed_probe.rs:fc98cf890f61c210fff3a898ca847033edc437af88e0d3866d44863f51a84d7c \
    positive.rs:f7bde93e68d5ec6faa682bd79792341bbae966a95fa959539ff0e37de485132c \
    negative.rs:f02b7df65f2cdaa50f1bab7360db386c56564bf2bf7e5e93b08815af7e127185; do
    name=${entry%%:*}
    expected=${entry#*:}
    file=$1/$name
    [[ -f $file && ! -L $file ]] || exit 125
    actual=$(sha256sum "$file")
    [[ ${actual%% *} == "$expected" ]] || exit 125
done
