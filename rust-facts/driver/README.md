# Pinned Rust source authority and structural inventory for libcpg

These nested crates provide four stages of the first libcpg Rust-fact provider. T3a2 prepares **one** direct Rust compilation unit using the exact `nightly-2026-09-03` compiler build and immutable source bytes. T3a3 inventories compiler-derived Built-MIR body structure and constructs a canonical, in-memory **zero-eligible candidate** through the single existing wire codec. T3a4 adds a fixed executable in `../driver-cli`, supervises one worker process, and publishes that candidate as a producer-receipted Complete artifact only after full compilation and terminal validation. T3a5 independently qualifies the isolated driver against adversarial source, wire, lifecycle, and resource controls. Nonempty Copy/Move SITE rows remain T4b0's responsibility in pgmcp epic `vinary-g5-rust-compiler-fact-provider`; these crates do not alter libcpg's root Cargo workspace.

The development profile is host-specific and analysis-only. It is not a product runtime dependency. T3a1 independently verified the **bounded host-service controls and a fixed probe**, not arbitrary Cargo workloads. This task qualifies its own fixed driver, CLI, Clippy, and wire workloads in `scripts/qualify.sh`; it reuses the unchanged T3a1 controls without claiming that T3a1 admitted these new commands.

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

## Built-MIR structural candidate

An **eligible site** is a Built-MIR HIR-body-owner assignment whose right-hand side is `Rvalue::Use` of `Operand::Copy` or `Operand::Move` of a projection-free local, with a root-context span inside the one verified source blob. An **excluded scanned use** is an observed `Rvalue::Use` Copy/Move outside that precise predicate. A **body inventory** retains the pinned compiler's 16-byte DefPathHash components, a bounded diagnostic label, every observed use's block/statement/source span, statement count, and per-body eligible/excluded counters. These flat records do not contain rustc-private types. `emitted_rows` remains zero here: the nonempty SITE relation belongs to T4b0.

![Bounded structural-inventory and candidate flow](docs/structural-flow.svg)

The in-memory candidate condition is:

```math
\mathrm{Candidate} \iff \mathrm{FullCompileSuccess} \land \mathrm{IdentityChecked}
\land \mathrm{WithinCaps} \land \mathrm{VisitedBodies}=\mathrm{BodyCount}
\land \mathrm{LedgerCount}=\mathrm{BodyCount} \land \mathrm{EligibleSites}=0.
```

In words, even one eligible direct Copy/Move use makes an empty-SITE candidate invalid. A compiler error after provisional callback rows also forbids it. Zero eligible means complete only for this *specific* predicate; it says nothing about other MIR forms, generic instances, or borrow-checker safety. The candidate has a COMMIT-shaped canonical byte encoding but is held in memory at this stage. T3a4 separately checks terminal publication, resource and process lifecycle, and a producer receipt before a consumer may treat it as authoritative.

The structural algorithm extends the source-authority callback without a second compiler invocation:

```text
PREPARE_STRUCTURAL(snapshot):
  capture an allow-listed, bounded environment vector before compilation
  run the pinned one-file compiler with the owned FileLoader
  verify SourceMap bytes, then release its read guard before MIR queries
  enumerate at most 4,096 HIR body owners
  for each owner, obtain pinned Built MIR and its stable-crate/local hash parts
  scan at most 32,768 blocks and 1,000,000 statements in total
  inventory at most 16,384 Copy/Move uses and check local byte spans
  retain one ledger per body; count eligible and excluded uses
  continue the same rustc invocation through full compilation
  reject nonzero exit, missing coverage, cap, or changed environment
  if any eligible use exists, return typed Incomplete with the inventory
  hash the bounded pinned sysroot-library manifest and mapped compiler digests
  derive INPUT-12 through the wire codec's shared SOURCE-frame serializer
  encode and validate only a zero-SITE structural candidate in memory
```

The verified [wire codec](../wire/README.md) remains the sole serializer and validator. T3a3 added `source_manifest_for_one` to that codec so the driver need not duplicate SOURCE-frame byte layout merely to populate required INPUT kind 12. The code captures exact argv (including a per-run temporary output path), compiler build and executable digest, target, source path and SHA-256, a conservative digest of all files in the pinned target-library directory, and a mapped-compiler digest manifest. Thus two different temporary output paths are *different* declared input identities; determinism promises byte equality only for the same exact input row multiset, source, and schema, not for superficially equivalent independent invocations.

The fixed test service starts Cargo through `env -i` with explicit nonsecret values. The candidate records only exact allow-listed environment names and values observed before and after compilation; an unknown name, more than 32 entries, a value above 4,096 bytes, or a change during compilation yields typed `UnsupportedIdentity` rather than an inferred empty result. Environment values are not printed in logs. This is a trusted-host development boundary, not a cryptographic claim against a hostile kernel or concurrently replaced toolchain. The current target-library manifest is a flat, sorted, bounded file inventory (at most 4,096 files, 512 MiB each, 2 GiB total); it is recomputed rather than silently relying on a stale process cache.

[`RustFactsStructural.tla`](../../formal/tla/RustFactsStructural.tla) checks the terminal/zero-eligible gate over 240 distinct states for three abstract bodies; [`RustFactsStructural.v`](../../formal/rocq/RustFactsStructural.v) proves arbitrary-count soundness, completeness, and that a failed compile or nonzero eligible count forbids the candidate. [`tests/structural_gate.rs`](tests/structural_gate.rs) maps those invariants to 4,320 exhaustive finite cases and two 512-case generated families, then exercises actual pinned-MIR zero, Copy, Move, and E0382 fixtures. The zero fixture independently assembles every INPUT/SOURCE/BODY/LEDGER/COMMIT frame, recomputes the source-manifest and unit-identity digests, and compares the entire envelope byte-for-byte with the compiler-produced candidate. Its INPUT oracle checks the fixed invocation grammar, pinned build and library digests, edition/config, target, actual argv, bounded environment, and an independently traversed target-library manifest. It also checks source-byte mismatch, changed compiler/target/edition/argv identity, and canonical equality after real two-body row reordering. The existing wire suite covers malformed frames, duplicate/dangling identities, limits, and independent golden bytes; the structural unit suite drops a maximal flat 4,096-body inventory on a 64 KiB worker stack. No such test is presented as a proof of rustc's internal native-stack behavior.

The MIR scanner calls one checked-counter function for body, block, statement, and observed-use admission. Its exact-cap, one-over, overflow, and 512 generated checks exercise the same boundary implementation as the compiler scan; the independent fixture oracle also caps its own sysroot and environment traversals before hashing.

## Supervised terminal publication

A **provisional frame** is a bounded byte message from the worker. It is neither a Complete artifact nor proof that compilation finished. A **receipt** is the fixed 144-byte producer header followed by exactly one canonical wire artifact. A **Complete name** is a file ending in `.complete` in a pre-existing, owner-only output directory. The **visibility point** is Linux `renameat2` with `RENAME_NOREPLACE`, which changes the staged file's name atomically without overwriting an existing one. The separate **cancellation cutoff** is an atomic compare-and-exchange immediately before that rename: cancellation accepted before reservation prohibits the rename; cancellation requested after reservation is not accepted, even if the rename subsequently fails. A receipt is producer-authoritative only for the narrow admitted host/profile and zero-eligible predicate; the codec alone does not authenticate a compiler run.

![Fixed worker, validation, staging, and atomic publication](docs/publication-flow.svg)

The publication decision has seven necessary observations:

```math
\mathrm{MayPublish} \iff
\mathrm{FullCompile} \land \mathrm{CanonicalWire} \land
\mathrm{SourceEqual} \land \mathrm{WithinCaps} \land
\mathrm{ChildReaped} \land \mathrm{NotCancelled} \land
\mathrm{StageSynced}.
```

The public supervisor constructs these observations; a caller cannot pass a forged `PublicationObservation` to make `supervise_publication` publish. The pure `may_publish` predicate exists so the formal and property tests can check all 128 Boolean combinations. The worker cannot publish: it writes only one length-delimited provisional frame to its standard output. The supervisor requires its successful terminal exit, reaps it, decodes the frame against the supervisor's *earlier owned source bytes*, and re-encodes through the single wire codec. A changed source between supervisor and worker captures therefore cannot be promoted into Complete. This source check is shared with `verify_published`, whose negative test constructs a receipt with a deliberately recomputed but wrong source digest to ensure the wire/source check is not bypassed by header hashes.

The fixed protocol is:

```text
PUBLISH(source, existing_private_output, timeout):
  require the fixed service identity, effective cgroup/rlimit/tmpfs
    limits, visible memory/root reserves, and 1..300000 ms timeout
  require an owned 0700 directory, minimum free space, and a bounded entry set
  acquire a non-following exclusive lock; remove only recognized stale stages
  capture one bounded source snapshot; hash /proc/self/exe
  spawn that pinned executable inode as --worker in a new process group
  nonblocking-read no more than 4 MiB plus the 5-byte worker header
  on cancellation, timeout, read error, or abnormal exit: kill group;
    boundedly reap leader and adopted descendants, else CleanupUncertain
  require a successful worker exit and a complete, well-formed success frame
  decode against the original source; canonical re-encode; require zero SITE rows
  construct one fixed receipt; write and fsync an owner-private temporary file
  recheck the seven publication gates; reserve commit by atomic CAS
  atomically rename without replacement; fsync the output directory
  report Complete, typed Incomplete, or post-rename DurabilityUnknown
```

The receipt header has an eight-byte magic, little-endian version, header length, and wire length, then four 32-byte fields: exact worker executable SHA-256, owned source SHA-256, canonical wire SHA-256, and the wire unit identity. `verify_published` checks caller-supplied source-byte and label caps before file access or hashing, then file type and bounded length, all header fields, the Complete filename, source and worker digests, full codec decode/re-encode, one source, and zero SITE rows. It is an integrity and identity check over supplied trusted bytes, not a cryptographic attestation of a hostile kernel. An exact existing receipt is an idempotent identity replay, but `Complete` still requires a fresh successful directory sync; a failed replay sync remains `DurabilityUnknown`. The same unit name with different bytes is a typed collision. Because `tempfile::persist_noclobber` may fall back to link-then-unlink on unsupported Linux filesystems, this profile calls `renameat2(RENAME_NOREPLACE)` directly and fails closed if atomic no-replace is unavailable. The [Linux rename specification](https://man7.org/linux/man-pages/man2/rename.2.html) defines the required operation.

`Complete` is returned only after the directory sync succeeds. If the rename succeeded but opening or syncing the directory fails, the file can already be visible, so the outcome is `DurabilityUnknown`, never a misleading `Incomplete`. Signal delivery that loses the supervisor after the atomic rename may likewise leave a valid receipt with no reported outcome; a later reader must run `verify_published`, and a restart accepts only an exact-byte collision. This protocol does not claim crash durability beyond the filesystem's successful sync contract. A resource-exhausted or native-stack-failed worker is classified from its observable abnormal exit; without kernel evidence the supervisor does not claim to know which of those caused a signal. The supervisor is intended for a dedicated one-shot, single-thread process with no pre-existing child; the public API rejects other process scopes. Worker stderr is deliberately discarded to avoid an unbounded diagnostic channel; the typed outcome, not stderr text, is the contract.

The private output directory must exist with owner-only permissions and at least 16 MiB free. The lock refuses symlinks, and the bounded directory scan admits at most 127 retained names so an interrupted 128th staged name can be cleaned on restart. One wire message is capped at 4 MiB; a receipt adds 144 bytes. The executable hash is capped at 512 MiB. The production nonblocking worker reader uses an 8 KiB buffer and is exercised on an explicitly tested 64 KiB native stack; all crate-owned scans and publication bookkeeping are flat or iterative. Rustc's own native stack is outside that guarantee. The T3a1 service supplies the outer 15-minute, 16 GiB, two-CPU, 128-task, zero-swap, private-temporary-filesystem, and no-network limits. The supervisor rechecks effective in-process limits and visible memory/root reserves. The launcher preflight checks the host `/tmp` reserve before its private mount exists; procfs permissions prevent the confined service from rechecking that host mount or host network namespace. The fixed qualifier checks the exact outer lifecycle properties, including `PrivateNetwork=yes`, differing namespace IDs, and preflight. The configurable timeout bounds the worker phase, while the outer service bounds all preflight and cleanup phases.

[`RustFactsPublication.tla`](../../formal/tla/RustFactsPublication.tla) checks 56 reachable states of the fresh-attempt stage, commit-reservation, rename, and directory-sync protocol, including accepted cancellation before reservation and failure on either side of the visibility point. [`RustFactsPublication.v`](../../formal/rocq/RustFactsPublication.v) proves soundness and completeness of the arbitrary-observation seven-part gate. A separate [replay model](../../formal/tla/RustFactsReplay.tla) checks nine states starting from a visible but durability-unknown exact receipt; its invariant forbids `Complete` without byte equality and a successful directory sync. The corresponding [Rocq replay gate](../../formal/rocq/RustFactsReplay.v) proves the same pure conjunction. None of these models proves rustc or filesystem implementation correctness: executable tests refine them by exercising the fixed binary, real full compilation, delayed E0382 failure, Copy/Move exclusion, timeout, SIGTERM cancellation, SIGKILL/restart, malformed/truncated frames, output/disk caps, exact replay, injected failed and successful replay sync, collision, descendant process-group kill, tampered receipts, and a 64 KiB production-reader stack. The model treats `renameat2` as an atomic primitive; the implementation invokes precisely that primitive and has no nonatomic fallback.

The external CLI grammar is deliberately narrow:

```bash
libcpg-rust-fact-cli --publish SOURCE.rs PRIVATE_OUTPUT_DIR [--timeout-ms 1..300000]
```

The `--worker SOURCE.rs` form is an internal provisional-frame transport, not a publication route. Neither form accepts arbitrary rustc flags, another worker binary, a new resource profile, or an output-directory creation request. Outside the verified local service, `--publish` returns typed `UnsupportedProfile` and creates no Complete file.

## Failure semantics and security

`SourceSnapshot::capture` returns a typed error before invoking rustc for unsupported compiler expectations, target/cfg, direct or canonicalized build-script filename, source representation, source size, or unsupported source constructs. `prepare` fails closed for linked/executable/mapped-library identity mismatch, an attempted external read, nonzero compiler exit, absent root read, mismatched local SourceMap bytes, unsupported effective target/cfg, or incomplete cleanup. It never converts such a failure into an empty complete table. The `/proc/self/maps` path-and-file-hash check attests loaded-library selection and current on-disk bytes in this trusted Linux development profile; it does **not** claim to prove immutable in-memory DSO bytes against a hostile kernel or concurrent toolchain replacement.

Resource caps are explicit: 4 MiB source bytes, at most 4,096 `SourceMap` entries, and at most 512 effective cfg entries. This crate's scans, output cleanup, and owned-value destruction are iterative or flat. The profile additionally requires at least 32 GiB available memory, 20 GiB free root storage, and 8 GiB free temporary storage before launch, and confines each rustc workload to 16 GiB memory, zero swap, two CPUs, 128 tasks, a 15-minute runtime, a private 8 GiB `/tmp`, and no network. The profile checks host, kernel, compiler executable hash, effective service limits, and clean-worktree identity. A fixed one-file invocation prevents arbitrary caller flags from silently widening the authority boundary.

## Qualification and use

In this task-addressable worktree, after committing a clean source boundary:

```bash
rust-facts/driver/scripts/qualify.sh
```

The script checks the exact commit and unchanged verified T3a1 control scripts and T3a4 predecessor, compares both NUL-delimited service argv and inner Cargo argv to fixed expected commands, runs offline one-job library tests, library Clippy, wire tests, CLI tests, and CLI Clippy in five separate bounded services, replays all four TLC/Rocq models from a private copy, checks formal scratch removal, formatting, the diff, and pgmcp's bug gate, compares the primary libcpg and verified wire/profile/source/structural/publication worktrees with this task's worktree hashes before/after, checks the entire T3a1 effective limit set plus network namespace, actual cgroup population/PID reads, and a bounded all-stored-core inventory that rejects new or modified entries while allowing removal of old ones, and produces a lossless SHA-256-verified archive under `/tmp`. Its archive path and digest are review evidence for the exact commit. Compiler and test outputs are never inferred from an uncaptured terminal tail. The [T3a5 adversarial qualification ledger](docs/adversarial-qualification.md) maps every positive, negative, stack, and resource requirement to an executable test and states the exact scope of the evidence.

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

`prepare_structural` is the bounded, in-memory extension; `prepare` remains the source-authority-only API. `supervise_publication` adds the producer receipt and terminal visibility gate, and `verify_published` validates a published receipt against independently supplied trusted source bytes and the expected worker hash. The wire codec consumes trusted bytes but does not authenticate their origin by itself. Nonempty Copy/Move SITE rows are deliberately excluded until T4b0.
