# Pinned Rust source authority for libcpg

This standalone crate is the invocation and source-authority stage of the first libcpg Rust-fact provider. It prepares **one** direct Rust compilation unit using the exact `nightly-2026-09-03` compiler build. It does not extract Copy/Move sites, encode the wire format, publish a Complete artifact, or alter libcpg's root Cargo workspace. Those are distinct downstream responsibilities in pgmcp epic `vinary-g5-rust-compiler-fact-provider` (T3a3, T3a4, and T4b0).

The development profile is host-specific and analysis-only. It is not a product runtime dependency. T3a1 independently verified the **bounded host-service controls and a fixed probe**, not arbitrary Cargo workloads. This task adds a separate, fixed test/Clippy workload and its own complete admission gate in `scripts/qualify.sh`; it reuses the unchanged T3a1 control scripts without claiming that T3a1 admitted this new workload.

![Source authority and preparation flow](docs/source-authority.svg)

## Terms and trust boundary

A **live path** is a mutable filesystem name. An **owned snapshot** is the bounded immutable `SourceSnapshot` captured once from that path. A **compiler read** is a `FileLoader::read_file` call served from the snapshot, never from the live path. A **local SourceFile** is a rustc `SourceMap` entry with the local crate number. Imported standard-library `SourceFile` metadata is not another direct source unit. A **prepared compilation** is a typed result issued only after full compilation succeeds and every admission check passes; it is not a fact table or publication receipt.

The narrow first capability accepts a real `.rs` file of at most 4 MiB whose bytes are UTF-8, contain no byte-order mark, and use LF rather than CRLF. The `BuildSpec` fixes edition 2024, library crate type, the host target, an empty explicit-cfg vector, a pinned sysroot, and one metadata output in a private temporary directory. Callers cannot supply `--extern`, remap flags, arbitrary rustc flags, a build script, or an extra source path. Conservative lexical rejection covers modules, `include*`, environment-reading macros, `extern`, macro definitions, derive/proc-macro forms, and their raw-identifier spellings; comments and string literals are tokenized rather than substring-searched. The custom loader independently refuses every non-root text or binary read. The in-process compiler can still observe its host process environment; this stage makes no Complete-artifact claim from that environment. A later producer receipt must record or sanitize all environment relevant to its full unit identity. This intentionally excludes some otherwise legal one-file programs; a wider capability requires a new reviewed contract, not an accidental pass.

The mathematical admission condition is:

```math
\mathrm{Prepared} \iff \mathrm{OwnedLoader} \land \mathrm{PinnedCompiler}
\land \mathrm{SupportedMode} \land \mathrm{CompileSucceeded}
\land \mathrm{CompilerReadEqualsSnapshot}
\land \mathrm{SourceMapEqualsSnapshot}.
```

The local source byte coordinate interval is the half-open interval:

```math
[0,n), \qquad n = |\mathrm{snapshot\ bytes}|.
```

The digest is SHA-256 of those exact bytes. `PreparedCompilation` retains the exact argv vector (including its temporary output path), the pinned executable and loaded driver/LLVM library digests and build, target, explicit cfg, sorted effective rustc-session cfg pairs, source coordinate, and owned snapshot. Its fields and the coordinate's fields are private: downstream callers may inspect them through read-only getters but cannot fabricate a Prepared result. Rustc-private types never cross the crate's public boundary.

## Algorithm and why the snapshot matters

The implementation follows this bounded sequence:

```text
CAPTURE(spec):
  validate the fixed one-file invocation grammar and compiler expectation
  canonicalize one real source path; read at most cap + 1 bytes once
  reject unsupported representation and source constructs by token scan
  own the bytes as immutable text; compute the exact source digest

PREPARE(snapshot):
  verify linked rustc build, pinned executable SHA-256 and full -vV identity
  verify mapped driver/LLVM paths and their pinned on-disk SHA-256 digests
  construct fixed argv and a private, one-output temporary directory
  install a FileLoader that serves the root only from the owned snapshot
  run rustc_driver through expansion and full compilation
  compare every local SourceFile name, length and text with the snapshot
  capture sorted effective cfg and verify target, caps and complete exit
  remove the known one output and its empty directory without tree recursion
  classify every observation through the formally specified admission gate
  return typed prepared context, or a typed failure without fact rows
```

A path can change from A to B and back to A between two path hashes. Therefore a before/after hash cannot establish what rustc consumed. The loader instead returns only the captured bytes; the `after_expansion` callback independently compares the local compiler `SourceFile.src` byte-for-byte. The test suite both restores a changed path before compilation and leaves an invalid live path in place *during* compilation; the owned original still compiles. Imported standard-library SourceFiles may appear in rustc's map with no local source text, so the comparison counts exactly one **local** entry rather than incorrectly requiring the whole map to have length one. The [rustc FileLoader API](https://doc.rust-lang.org/beta/nightly-rustc/rustc_span/source_map/trait.FileLoader.html) and [driver callback API](https://doc.rust-lang.org/beta/nightly-rustc/rustc_driver_impl/trait.Callbacks.html) explain those extension points; the source in the pinned local toolchain, not the moving online API, is the compilation authority for this build.

## Formal obligations and executable refinement

[`RustFactsSourceAuthority.tla`](../../formal/tla/RustFactsSourceAuthority.tla) models a path that can mutate twice around snapshot and compiler-read steps. TLC explored 1,296 distinct reachable states, including the A→B→A shape, and checked that Prepared requires an owned read, identical compiler and SourceMap bytes, and all independent gates. [`RustFactsSourceAuthority.v`](../../formal/rocq/RustFactsSourceAuthority.v) proves arbitrary-observation admission soundness and completeness, rejects a missing owned loader even after path restoration, and proves that an owned read ignores changes to the live path. These models specify the *gate*; they do not axiomatize rustc's internal correctness.

[`tests/authority.rs`](tests/authority.rs) translates those invariants into 64 exhaustive Boolean gate cases and two 512-case seeded property families. Compiler-level known-answer tests exercise byte identity, live-path corruption, a type-check failure after parsing, compiler/target/cfg mismatch, UTF-8/BOM/CRLF rejection, external-source and proc-macro forms, direct and symlinked build-script paths, an inclusive 4 MiB source cap, a 96-component deep path, and owned-result destruction on a 64 KiB stack. An internal unit test checks the loader's independent non-root text/binary denial and counters. A compile-fail doctest checks the public Prepared-result seal. The test run uses one job and one test thread, so resource use remains bounded. The implementation invokes the same `admit_observations` predicate tested by those properties.

The models and tests are deliberately independent in role. A model-checked gate can still be connected incorrectly to compiler observations, so the known-answer and mutation tests inspect the actual pinned callback path. Conversely, a few passing examples cannot prove the admission conjunction over all Boolean observations. Neither result is a proof that arbitrary rustc internals are stack-safe; the explicit 64 KiB claim concerns this crate's flat owned result and teardown, not rustc's compiler stack.

## Failure semantics and security

`SourceSnapshot::capture` returns a typed error before invoking rustc for unsupported compiler expectations, target/cfg, direct or canonicalized build-script filename, source representation, source size, or unsupported source constructs. `prepare` fails closed for linked/executable/mapped-library identity mismatch, an attempted external read, nonzero compiler exit, absent root read, mismatched local SourceMap bytes, unsupported effective target/cfg, or incomplete cleanup. It never converts such a failure into an empty complete table. The `/proc/self/maps` path-and-file-hash check attests loaded-library selection and current on-disk bytes in this trusted Linux development profile; it does **not** claim to prove immutable in-memory DSO bytes against a hostile kernel or concurrent toolchain replacement.

Resource caps are explicit: 4 MiB source bytes, at most 4,096 `SourceMap` entries, and at most 512 effective cfg entries. This crate's scans, output cleanup, and owned-value destruction are iterative or flat. The profile additionally requires at least 32 GiB available memory, 20 GiB free root storage, and 8 GiB free temporary storage before launch, and confines each rustc workload to 16 GiB memory, zero swap, two CPUs, 128 tasks, a 15-minute runtime, a private 8 GiB `/tmp`, and no network. The profile checks host, kernel, compiler executable hash, effective service limits, and clean-worktree identity. A fixed one-file invocation prevents arbitrary caller flags from silently widening the authority boundary.

## Qualification and use

In this task-addressable worktree, after committing a clean source boundary:

```bash
rust-facts/driver/scripts/qualify.sh
```

The script checks the exact commit and unchanged verified T3a1 control scripts, compares both NUL-delimited service argv and inner Cargo argv to fixed expected commands, runs offline one-job tests and Clippy in separate bounded services, replays TLC and Rocq from a private copy, checks formatting, the diff, and pgmcp's bug gate, compares the primary libcpg, verified wire, verified profile, and task worktree hashes before/after, checks the entire T3a1 effective limit set plus network namespace, service/capture/cleanup status, and produces a lossless SHA-256-verified archive under `/tmp`. Its archive path and digest are review evidence for the exact commit. Compiler and test outputs are never inferred from an uncaptured terminal tail.

An application embedding this analysis crate uses its typed API rather than passing ad hoc rustc flags:

```rust
use libcpg_rust_fact_driver::{BuildSpec, PinnedCompiler, SourceSnapshot, prepare};
use std::path::PathBuf;

fn prepare_one(path: PathBuf) -> Result<[u8; 32], Box<dyn std::error::Error>> {
    let spec = BuildSpec::one_file(path, PinnedCompiler::CURRENT);
    let snapshot = SourceSnapshot::capture(&spec)?;
    let prepared = prepare(snapshot)?;
    Ok(prepared.source().sha256())
}
```

The verified [wire codec](../wire/README.md) consumes trusted source bytes but never authenticates their origin. T3a3 may extend this driver's internal callback to enumerate structural compiler facts without exporting rustc-private types. T3a4 must separately wait for successful terminal compilation and bind a producer receipt before any Complete artifact is published. This separation prevents a valid byte encoding from being mistaken for a compiler-authoritative result.
