#!/usr/bin/env bash
# One command that checks the whole compiler-fact component.
#
#   scripts/verify-rust-facts.sh            wire crate, formal models, libcpg feature
#   scripts/verify-rust-facts.sh --driver   also the compiler driver (needs the pinned nightly)
#
# Steps, in order. Each prints `STEP <name> PASS` or stops with a failure:
#   wire-test      the compiler-free wire crate's tests (stable Rust)
#   wire-clippy    the wire crate with warnings denied
#   formal         every Rocq model of the component, with its property-test mapping
#   feature-test   libcpg's `rust-facts` tests, including real driver output fixtures
#   example        the worked example end to end
#   driver-test    (--driver) the driver suite on its pinned compiler
#   driver-clippy  (--driver) the driver with warnings denied
#
# Build output goes to RUST_FACTS_TARGET (default: target/verification/rust-facts),
# so the root target directory is not rebuilt.
set -euo pipefail

with_driver=0
case ${1:-} in
    "") ;;
    --driver) with_driver=1 ;;
    *) echo "usage: $0 [--driver]" >&2; exit 2 ;;
esac

root=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$root"
out=${RUST_FACTS_TARGET:-$root/target/verification/rust-facts}
mkdir -p "$out"
pinned=nightly-2026-09-03
export CARGO_NET_OFFLINE=true

step() {
    local name=$1
    shift
    if "$@" > "$out/$name.log" 2>&1; then
        echo "STEP $name PASS"
    else
        echo "STEP $name FAIL (see $out/$name.log)" >&2
        tail -n 20 "$out/$name.log" >&2
        exit 1
    fi
}

step wire-test env CARGO_TARGET_DIR="$out/wire" \
    cargo test --offline --locked --manifest-path rust-facts/wire/Cargo.toml
step wire-clippy env CARGO_TARGET_DIR="$out/wire" \
    cargo clippy --offline --locked --all-targets --manifest-path rust-facts/wire/Cargo.toml -- -D warnings
step formal bash scripts/verify-rust-facts-formal.sh
step feature-test env CARGO_TARGET_DIR="$out/libcpg" \
    cargo test --offline --locked --features rust-facts,lang-rust --lib rustfacts
step example env CARGO_TARGET_DIR="$out/libcpg" \
    cargo run --offline --locked --features rust-facts,lang-rust --example rust_facts_refine
step example-pipeline env CARGO_TARGET_DIR="$out/libcpg" \
    cargo run --offline --locked --features rust-facts,lang-rust --example rust_facts_pipeline
step example-lock-order env CARGO_TARGET_DIR="$out/libcpg" \
    cargo run --offline --locked --features rust-facts,lang-rust --example rust_facts_lock_order

if (( with_driver )); then
    # The driver refuses to run with any environment variable outside its
    # allowlist, because the environment is part of the compilation identity.
    # Its suite therefore runs in an emptied environment.
    clean_env=(env -i "HOME=$HOME" "PATH=$PATH" "LANG=C" "LC_ALL=C"
        "RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}" "CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}"
        "CARGO_TARGET_DIR=$out/driver")
    step driver-test "${clean_env[@]}" \
        rustup run "$pinned" cargo test --offline --locked \
        --manifest-path rust-facts/driver/Cargo.toml -- --test-threads=1
    step driver-clippy "${clean_env[@]}" \
        rustup run "$pinned" cargo clippy --offline --locked --all-targets \
        --manifest-path rust-facts/driver/Cargo.toml -- -D warnings
fi

echo "RUST_FACTS_VERIFY_PASS=1"
