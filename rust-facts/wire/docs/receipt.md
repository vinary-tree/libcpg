# Producer receipt for a published fact artifact

This document specifies the receipt that precedes every published Rust-fact
artifact, and the check a consumer runs on it. The code is
[`src/receipt.rs`](../src/receipt.rs) in `libcpg-rust-fact-wire`; the formal
model is [`formal/rocq/RustFactsReceipt.v`](../../../formal/rocq/RustFactsReceipt.v).

![Receipt check, from published file bytes to decodable wire bytes](receipt-flow.svg)

## Why the receipt exists and where it lives

The pinned compiler driver writes one file per compiled unit. The canonical
wire bytes inside that file say what the compiler observed, but on their own
they do not say *which program* produced them or *which source text* they
describe. The receipt adds those two bindings.

The driver links compiler-internal libraries and builds only on one pinned
nightly toolchain. A consumer such as libcpg must not need that toolchain to
read a fact file. The receipt code therefore lives in the wire crate, which is
ordinary stable Rust with one dependency, and the driver calls the same code
when it writes and re-reads a file. There is one implementation of the byte
layout.

## Terms

- **Wire bytes**: one canonical LCPGRF1 artifact, as specified in the
  [wire README](../README.md) (v1 site facts) or [control-v2.md](control-v2.md)
  (v2 control facts). Its first 96 bytes are the **wire header**.
- **Unit identity**: the 32 bytes at wire-header offsets 64 to 95. It names the
  compilation unit: compiler build, target, arguments and source manifest.
- **Worker digest**: the SHA-256 digest of the driver executable that produced
  the wire bytes.
- **Source digest**: the SHA-256 digest of the exact source bytes compiled.
- **Wire digest**: the SHA-256 digest of the wire bytes.
- **Receipt**: the fixed 144-byte header defined below.
- **Published file**: a receipt followed immediately by the wire bytes.
- **SHA-256**: the 256-bit Secure Hash Algorithm of
  [FIPS 180-4](https://doi.org/10.6028/NIST.FIPS.180-4).

## Byte layout

All integers are little-endian.

| Offset | Length | Field | Required value |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `LCPGRP1` then one zero byte |
| 8 | 2 | version | 1 |
| 10 | 2 | header length | 144 |
| 12 | 4 | wire length | number of bytes after offset 144 |
| 16 | 32 | worker digest | supplied by the caller as the expected value |
| 48 | 32 | source digest | SHA-256 of the caller's source bytes |
| 80 | 32 | wire digest | SHA-256 of the wire bytes |
| 112 | 32 | unit identity | wire bytes 64 to 95 |
| 144 | wire length | wire bytes | one canonical artifact |

The file name is the 64 lower-case hexadecimal digits of the unit identity
followed by `.complete` for v1 site facts or `.control.complete` for v2 control
facts (`published_file_name`).

## Acceptance rule

Write `$`n`$` for the number of bytes after offset 144, `$`m`$` for the caller's
bound on the wire length, and `$`H`$` for SHA-256. With `$`b`$` the file bytes,
`$`w`$` the wire bytes, `$`s`$` the caller's source bytes and `$`k`$` the
expected worker digest, a file is **valid** exactly when all of the following
hold:

```math
\begin{aligned}
& 96 \le n \le m, \\
& b[0..8] = \texttt{LCPGRP1}\,\texttt{0x00}, \quad b[8..10] = 1, \quad b[10..12] = 144, \quad b[12..16] = n, \\
& b[16..48] = k, \quad b[48..80] = H(s), \quad b[80..112] = H(w), \quad b[112..144] = w[64..96].
\end{aligned}
```

`check_receipt` returns the receipt fields and a borrow of `$`w`$` when the
file is valid, and the first failed conjunct otherwise. It allocates nothing
and never panics on any input.

## Algorithm

The check is a straight line of comparisons, ordered so that the cheap
structural tests come before the two hashes.

```text
check_receipt(bytes, source, expected_worker, max_wire):
  ⟨refuse files too short to hold a receipt and a wire header⟩
  ⟨split into header and wire; refuse wire longer than max_wire⟩
  ⟨compare the four fixed fields⟩
  ⟨compare the worker digest⟩
  ⟨hash the source and compare⟩
  ⟨hash the wire and compare⟩
  ⟨compare the unit identity with wire[64..96]⟩
  return Receipt { four digests, wire }

⟨compare the four fixed fields⟩ ≡
  magic  ≠ "LCPGRP1\0"      → Magic
  version ≠ 1               → Version
  header length ≠ 144       → HeaderLength
  declared length ≠ |wire|  → DeclaredWireLength
```

`encode_receipt` is the inverse: it refuses wire bytes outside
`$`96 \le n \le m`$`, reserves exactly `$`144 + n`$` bytes, and writes the
fields in table order.

## What a successful check means, and what it does not

A successful check establishes **integrity relative to the caller's inputs**:
the file was written for these exact source bytes, by a program whose digest
equals the one the caller expected, and the wire bytes were not altered
afterwards.

It does not establish any of the following:

- **Producer authenticity.** The receipt is not a signature. Anyone can build a
  valid receipt for any worker digest. The caller must take the expected
  worker digest from something it trusts, normally by hashing the driver
  executable it just ran.
- **Canonical wire content.** The rows are not decoded here. The caller must
  decode the returned wire bytes with `decode` or `control::decode` against the
  same source bytes; that step checks the grammar, the ledger and canonical
  re-encoding.
- **Collision resistance.** Two different inputs with the same SHA-256 digest
  would be indistinguishable. The model treats the digest as an arbitrary
  function and proves the rule for any digest; the security of the bindings is
  that of SHA-256.

## Use

```rust
use libcpg_rust_fact_wire::receipt::{check_receipt, encode_receipt};

fn round_trip() -> Result<(), Box<dyn std::error::Error>> {
    let wire = vec![7_u8; 96]; // stands in for one canonical artifact
    let source = b"fn main() {}\n";
    let worker_sha256 = [1_u8; 32]; // SHA-256 of the driver executable
    let file = encode_receipt(&wire, source, worker_sha256, 4 << 20)?;
    let receipt = check_receipt(&file, source, worker_sha256, 4 << 20)?;
    assert_eq!(receipt.wire, wire.as_slice());
    assert!(check_receipt(&file, b"fn main() { }\n", worker_sha256, 4 << 20).is_err());
    Ok(())
}
```

The same example is compiled and run as the documentation test of
`check_receipt`.

## Verification

| Invariant | Statement | Rocq theorem | Property test (`tests/receipt.rs`) |
|---|---|---|---|
| R0 | the check accepts exactly the valid files | `check_iff_valid` | `prop_r0_check_matches_independent_predicate` |
| R1 | a receipt built for in-bound wire bytes is accepted | `encoded_receipt_is_accepted` | `prop_r1_encoded_receipt_is_accepted` |
| R2 | acceptance binds worker, source, wire and unit | `accepted_receipt_binds_every_field` | `prop_r2_accepted_receipt_binds_every_field` |
| R3 | any failed conjunct is refused | `invalid_receipt_is_refused` and three corollaries | `prop_r3_any_single_field_change_is_refused` |
| R4 | wire length outside the bounds is refused | `wire_length_outside_bounds_is_refused` | `prop_r4_wire_length_outside_bounds_is_refused` |

The R0 test mutates and truncates encoded files at random and compares the
production check with a predicate written independently from the table above.

```sh
rust-facts/wire/scripts/verify_receipt_formal.sh   # coqc, coqchk, R0-R4 mapping
cargo test --locked --manifest-path rust-facts/wire/Cargo.toml --test receipt
```

The script fails if any of the nine Rocq declarations depends on an
assumption, or if an R invariant has no same-named property test.
