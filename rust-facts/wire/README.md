# LCPG-RustFacts v1/v2 wire codec

This standalone Rust crate encodes and decodes the first, deliberately narrow compiler-fact interchange for libcpg. It is a **portable byte-format component**, not a compiler driver, graph builder, authentication mechanism, or proof that compilation succeeded. It is intentionally a nested Cargo workspace so developing it does not change libcpg's root manifest, lockfile, or public API while other worktrees are active. The original `encode`/`decode` API remains the byte-for-byte v1 codec. The additive `control::encode`/`control::decode` API implements the required v2 Built-MIR control profile; see the [standalone v2 contract and evidence ledger](docs/control-v2.md). The v1 grammar below is deliberately unchanged.

The normative schema contract is pgmcp work item `vinary-g5-rustfacts-t2-flat-schema`, progress notes 15032–15042; the codec originated in source task `vinary-g5-rustfacts-t3a0-wire-codec`. The adjacent [pinned driver](../driver/README.md) and its [first-site semantics](../driver/docs/first-site-invariants.md) now supply a narrowly scoped compiler producer and terminal receipt. Graph reconciliation and query strengthening remain separate downstream tasks. Accepting bytes through `decode` never upgrades a source-only advisory result to an exact compiler result.

![Wire validation and authority boundary](docs/wire-flow.svg)

## Terms and first capability

A **compilation unit** is one invocation with an exact compiler, standard-library manifest, target, argument vector, sanitized environment, and source snapshot. A **source blob** is an exact byte sequence, not a path. A **body** is identified only within that unit by a pinned compiler-scoped opaque key; its name is diagnostic. A **site** identifies one Built-MIR statement's direct-local `Rvalue::Use` operand, whose relation is Copy or Move. A **ledger** counts all eligible sites in one body for this single declared predicate. A **complete artifact** has one complete ledger per body and exactly the ledger-counted SITE rows; it makes no claim about unsupported constructs or about absent sites.

The first capability admits exactly one real, UTF-8, no-BOM, LF-only source file. The source bytes are supplied to this codec separately as a `TrustedSource`; the codec never opens the path label. The driver must independently establish that these are the actual immutable bytes consumed by its pinned compiler, enumerate every HIR body owner and eligible Built-MIR site, and wait for full compiler exit success before publication. None of those external obligations can be inferred from this crate's successful serialization.

## Exact byte grammar

Every integer is unsigned little-endian. All lengths are byte counts. The envelope is exactly 96 bytes: magic `4c43504752463100` (`LCPGRF1` and NUL), major `u16` = 1, minor `u16`, header length `u32` = 96, payload length `u64`, frame count `u32`, zero reserved `u32`, SHA-256 of all payload frames, and a 32-byte unit-identity digest. A frame has `tag:u16`, `flags:u16`, `payload_len:u32`, then exactly that many payload bytes. Known tags have flags `1`; optional extension tags `0x8000..=0xffff` have flags `0`, require a positive minor, and carry no v1 semantic authority. Unknown required fields, altered known-frame layouts, noncanonical ordering, and incompatible major versions fail closed.

| Order | Tag | Payload | Invariant |
|---|---:|---|---|
| Input | 1 | `kind:u16, ordinal:u32, value_len:u32, value` | Required kinds 1–14, except repeated argv kind 10 and environment kind 11; argv ordinals preserve argument order, environment names and ordinals are canonical. |
| Source | 2 | `source_id:u32, sha256:[32], byte_length:u64, source_kind:u8=1, path_len:u32, UTF-8 path` | Exactly one first-profile source; ID zero after sorting; source digest and length match the supplied snapshot. |
| Body | 3 | `body_id:u32, opaque_key:[16], phase:u8=1, name_len:u32, UTF-8 name` | IDs are assigned after sorting opaque key then name; duplicate keys fail. |
| Site | 4 | Six `u32` fields (body, block, statement, operand, local, source), two `u64` span bounds, four `u8` domain fields | Exactly 44 payload bytes; operand zero, direct-use construct one, relation Copy one or Move two, root expansion one, reserved zero. |
| Ledger | 5 | `body_id:u32, domain:u16=1, status:u16=1`, three `u64` counters | Exactly 32 bytes; one per body, visited = emitted = matching SITE count. |
| Extension | `0x8000..=0xffff` | Opaque bounded bytes | Only with minor > 0; sorted by numeric tag then payload bytes; duplicate frames fail. |
| Commit | 6 | Two digests, exit `u32=0`, status/domain `u16=1`, seven `u64` counts | Exactly 128 bytes and final. A valid shape is not proof that rustc actually exited successfully. |

The six Site `u32` fields are followed by the half-open source interval `[start_byte,end_byte)`. The core site key `(body_id,basic_block,statement_index,operand_index)` is unique even when two candidate rows disagree in another field. Site sorting compares decoded **numeric** fields, never little-endian byte lexicographic order. Source and body caller IDs may be arbitrary during encoding; they are reassigned after canonical sorting and all references are remapped. The decoder accepts only the resulting canonical byte sequence.

The SourceManifest input (kind 12) and COMMIT source digest equal SHA-256 of the literal ASCII bytes `LCPGRF1/source-manifest` plus one NUL byte, followed immediately by all complete canonical SOURCE frames. The envelope and COMMIT unit digest equal SHA-256 of `LCPGRF1/unit-identity` plus one NUL byte, followed by all canonical INPUT and SOURCE frames. The envelope payload digest is ordinary SHA-256 of all frames from the first INPUT through COMMIT. No implicit separators, padding, or newline are inserted. The publication system must additionally hash the **entire** file and bind it to an accepted producer receipt; a bare digest is integrity, not authentication.

`source_manifest_for_one` exposes only the first-profile SOURCE-manifest calculation needed to fill required INPUT kind 12. It verifies the supplied trusted source bytes and uses the exact same private SOURCE-frame serializer as `encode`; the driver does not hand-roll a second frame layout. It confers neither compilation success nor producer authority. The independent golden test checks its digest against a separately assembled SOURCE frame and verifies that changed trusted bytes fail.

## Encoder and decoder algorithms

Both paths use flat owned rows and bounded iterative scans. Pseudocode states the important order of checks; each operation in the implementation uses checked offsets and explicit caller-provided `Limits`.

```text
ENCODE(rows, trusted source, limits):
  check row/byte caps and the one-source first capability
  sort source/body row indices with iterative heapsort; assign numeric IDs
  hash supplied source bytes; verify source digest, length, and representation
  serialize SOURCE frames; compute source-manifest digest
  validate and serialize all required INPUT kinds and ordinals
  compute unit identity from INPUT and SOURCE frame bytes
  remap site/ledger references; reject duplicate core site keys
  sort SITE by numeric tuple and LEDGER by numeric body ID
  require every body ledger Complete and its counts equal SITE rows
  serialize bounded optional extensions and terminal COMMIT
  emit envelope only after all counts, digests, lengths, and caps succeed

DECODE(bytes, trusted source, limits):
  check artifact cap and envelope before allocation
  verify full payload length/digest; scan all frame offsets iteratively
  parse bounded flat rows; reject unknown required shapes/flags/order
  validate terminal COMMIT fields and counts
  re-encode with the trusted source and require byte-for-byte equality
  return integrity-checked rows, without conferring producer authority
```

Sorting and teardown have no recursion over rows: the encoder's heapsort is iterative, and the decoder scans frames with checked offsets. Parsing returns its owned row table before canonical re-encoding begins; an explicit non-inlined parse boundary prevents the parser and encoder's fixed stack frames from nesting. Native call depth is independent of row count; accepted sizes are bounded by explicit caps. The codec suite runs a 1,000-site encode/decode/error teardown on an ordinary 64 KiB worker stack, and the first-site driver suite tests 16,384 rows through candidate assembly, canonical decode, and teardown on the same stack size. This claim does **not** cover rustc-internal recursion or any future graph join.

`Limits::local_test()` is an intentionally small **test** profile, not an automatically accepted production budget. Callers must choose limits deliberately; no unbounded default or silent enlargement exists. Oversize, malformed, incomplete, unsupported, noncanonical, source-mismatched, and integrity-failed artifacts return typed errors, never an empty complete table. The tested offline Cargo commands use the separately admitted `libcpg-wire-small-v1` resource profile; passing them does not qualify pinned rustc or product/provider execution.

## Use and trust boundary

```rust
use libcpg_rust_fact_wire::{decode, Limits, TrustedSource};

fn inspect(bytes: &[u8], source_bytes: Vec<u8>) -> Result<usize, Box<dyn std::error::Error>> {
    let source = TrustedSource {
        path_label: "positive.rs".into(),
        bytes: source_bytes,
    };
    let artifact = decode(bytes, &[source], &Limits::local_test())?;
    // This is validated interchange data, not an authenticated compiler verdict.
    Ok(artifact.sites.len())
}
```

The independent test builder constructs a complete synthetic artifact field by field, without calling `encode`, and pins its whole-file SHA-256 to `a1d939d88f06cbcc90935a410969c15b4c2837d480be42f7814fba89fbd2721c`. The independently specified 52-byte SITE frame from pgmcp T2 note 15038 hashes to `bb1c151bc23f6e7a6c857698781ea0d3b60ded30319ab0e5b98c97d42c97ab3b`. Tests additionally cover canonical permutation, numeric sorting, optional-minor compatibility, unknown required extensions, duplicate/conflicting sites, dangling references, forged source, invalid spans, ledger failure, malformed/truncated frames, changed compilation inputs, explicit caps, and shallow-stack teardown.

## Producer receipt

A published file is a fixed 144-byte producer receipt followed by the wire bytes. The receipt binds the wire bytes to the driver executable that produced them, to the exact source bytes, and to the unit identity in the wire header. `receipt::check_receipt` checks it at the byte level without any compiler dependency, so a consumer can read a published file with this crate alone. The layout, acceptance rule, trust boundary and verification are specified in [docs/receipt.md](docs/receipt.md).

## Relationship to the compiler

The first producer uses the exact pinned nightly documented in the libcpg feasibility report and pgmcp T1a, not arbitrary current rustc internals. The [Rust Compiler Guide on MIR passes](https://rustc-dev-guide.rust-lang.org/mir/passes.html) explains why MIR phase matters; this codec encodes Built phase only. A later source-compatible change must carry new capability and regression evidence. Incompatible required additions or a changed meaning of an existing field require a new major version, not an optimistic minor-version parse.

## Place-use rows

[`docs/use-v1.md`](docs/use-v1.md) defines the minor-1 extension that carries
uses through a field path and borrows (`uses::{encode, decode}`), with its
byte layout, acceptance rule and invariants W0 to W5.
