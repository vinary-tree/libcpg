# Pinned Rust source authority and first-site Copy/Move facts for libcpg

These nested crates provide the first libcpg Rust-fact producer. T3a2 prepares **one** direct Rust compilation unit using the exact `nightly-2026-09-03` compiler build and immutable source bytes. T3a3 inventories compiler-derived Built-MIR body structure; its original zero-eligible candidate remains the historical structural baseline. T3a4 adds a fixed executable in `../driver-cli`, supervises one worker process, and publishes a producer-receipted Complete artifact only after full compilation and terminal validation. T3a5 independently qualified that isolated zero-eligible driver. T4b0a extends the same driver and wire codec to nonempty, projection-free direct-local Copy/Move SITE rows; its [formal semantics and invariant ledger](docs/first-site-invariants.md) define the new support boundary. These crates do not alter libcpg's root Cargo workspace.

T4a2 adds an isolated, additive [Built-MIR control v2 producer](docs/control-driver.md) over the same pinned compiler invocation. It retains v1 behavior and uses separate `prepare_control`, `--publish-control`, `.control.complete`, and `verify_control_published` entrypoints. The control document defines the exact row, source-span, publication, formal, test, and unsupported-profile boundaries; it must not be read as a claim that the v2 source leaf has already passed an independent review or been merged into the protected branch.

T4a3's [adversarial control-qualification ledger](docs/control-qualification.md) maps D0–D7 and the closed-profile P0–P1 Rocq lemmas to generated properties and production anchors. Its independent pinned-rustc oracle checks typed control edges and exact source/expansion coordinates. The source profile additionally admits a *local* `extern "C" fn` and a typed explicit-abort compiler mode while continuing to reject foreign declarations and arbitrary flags. Its isolated evidence does not by itself satisfy the separate independent-review or integration gates.

For an admitted one-file abort-mode analysis, select the typed profile before snapshot capture. The result is still a provisional control candidate or a typed Incomplete outcome, not a published receipt:

```rust
use libcpg_rust_fact_driver::{
    BuildSpec, DriverError, PanicProfile, PinnedCompiler, SourceSnapshot,
    StructuralOutcome, prepare_control,
};
use std::path::PathBuf;

fn analyze_abort_mode(path: PathBuf) -> Result<StructuralOutcome, DriverError> {
    let spec = BuildSpec::one_file_with_panic(
        path,
        PinnedCompiler::CURRENT,
        PanicProfile::ExplicitAbort,
    );
    prepare_control(SourceSnapshot::capture(&spec)?)
}
```

The development profile is host-specific and analysis-only. It is not a product runtime dependency. T3a1 independently verified the **bounded host-service controls and a fixed probe**, not arbitrary Cargo workloads. This task qualifies its own fixed driver, CLI, Clippy, and wire workloads in `scripts/qualify.sh`; it reuses the unchanged T3a1 controls without claiming that T3a1 admitted these new commands.

![Source authority and preparation flow](docs/source-authority.svg)

## Terms and trust boundary

A **live path** is a mutable filesystem name. An **owned snapshot** is the bounded immutable `SourceSnapshot` captured once from that path. A **compiler read** is a `FileLoader::read_file` call served from the snapshot, never from the live path. A **local SourceFile** is a rustc `SourceMap` entry with the local crate number. Imported standard-library `SourceFile` metadata is not another direct source unit. A **prepared compilation** is a typed result issued only after full compilation succeeds and every admission check passes; it is not a fact table or publication receipt.

The narrow first capability accepts a real `.rs` file of at most 4 MiB whose bytes are UTF-8, contain no byte-order mark, and use LF rather than CRLF. The `BuildSpec` fixes edition 2024, library crate type, the host target, an empty explicit-cfg vector, a pinned sysroot, and one metadata output in a private temporary directory. Callers cannot supply `--extern`, remap flags, arbitrary rustc flag strings, a build script, or an extra source path. Conservative lexical rejection covers modules, `include*`, environment-reading macros, foreign `extern` blocks and crates, macro definitions, derive/proc-macro forms, and their raw-identifier spellings; comments and string literals are tokenized rather than substring-searched. T4a3's closed extension recognizes only `extern "C" fn` for a local definition or function-pointer type and offers exactly two typed panic profiles: default unwind and `PanicProfile::ExplicitAbort`, whose sole extra arguments are `-C panic=abort`. The selected argv is retained in the existing unit identity. The custom loader independently refuses every non-root text or binary read. The in-process compiler can still observe its host process environment; this stage makes no Complete-artifact claim from that environment. A later producer receipt must record or sanitize all environment relevant to its full unit identity. This intentionally excludes some otherwise legal one-file programs; a wider capability requires a new reviewed contract, not an accidental pass.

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

An **eligible site** is a Built-MIR HIR-body-owner assignment whose right-hand side is `Rvalue::Use` of `Operand::Copy` or `Operand::Move` of a projection-free local, with a root-context span inside the one verified source blob. An **excluded scanned use** is an observed `Rvalue::Use` Copy/Move outside that precise predicate. A **body inventory** retains the pinned compiler's 16-byte DefPathHash components, a bounded diagnostic label, every observed use's block/statement/source span and compiler Copy/Move relation, statement count, and per-body eligible/excluded counters. These flat records do not contain rustc-private types. `emitted_rows` is incremented only when the corresponding SITE row is actually assembled after successful full compilation.

![Bounded structural-inventory and candidate flow](docs/structural-flow.svg)

The in-memory candidate condition is:

```math
\mathrm{Candidate} \iff \mathrm{FullCompileSuccess} \land \mathrm{IdentityChecked}
\land \mathrm{WithinCaps} \land \mathrm{SourceChecked} \land \mathrm{CanonicalWire}
\land \mathrm{VisitedBodies}=\mathrm{BodyCount}
\land \mathrm{LedgerCount}=\mathrm{BodyCount}
\land \mathrm{EmittedRows}=\mathrm{EligibleSites}.
```

In words, every supported direct Copy/Move use must have exactly one corresponding SITE row and ledger count; even one missing or duplicate row forbids a candidate. A compiler error after provisional callback rows also forbids it. Completeness is only for this *specific* predicate; it says nothing about other MIR forms, generic instances, or borrow-checker safety. The candidate has a COMMIT-shaped canonical byte encoding but is held in memory at this stage. The separate supervisor checks terminal publication, resource and process lifecycle, and a producer receipt before a consumer may treat it as authoritative.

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
  after full compiler success, assemble exactly one SITE row per eligible use
  hash the bounded pinned sysroot-library manifest and mapped compiler digests
  derive INPUT-12 through the wire codec's shared SOURCE-frame serializer
  encode and validate the canonical first-site artifact and every body ledger
```

The verified [wire codec](../wire/README.md) remains the sole serializer and validator. T3a3 added `source_manifest_for_one` to that codec so the driver need not duplicate SOURCE-frame byte layout merely to populate required INPUT kind 12. The code captures exact argv (including a per-run temporary output path), compiler build and executable digest, target, source path and SHA-256, a conservative digest of all files in the pinned target-library directory, and a mapped-compiler digest manifest. Thus two different temporary output paths are *different* declared input identities; determinism promises byte equality only for the same exact input row multiset, source, and schema, not for superficially equivalent independent invocations.

The fixed test service starts Cargo through `env -i` with explicit nonsecret values. The candidate records only exact allow-listed environment names and values observed before and after compilation; an unknown name, more than 32 entries, a value above 4,096 bytes, or a change during compilation yields typed `UnsupportedIdentity` rather than an inferred empty result. Environment values are not printed in logs. This is a trusted-host development boundary, not a cryptographic claim against a hostile kernel or concurrently replaced toolchain. The current target-library manifest is a flat, sorted, bounded file inventory (at most 4,096 files, 512 MiB each, 2 GiB total); it is recomputed rather than silently relying on a stale process cache.

The historical T3a3 zero-eligible gate remains a separate pure predicate, not the current candidate rule. [`RustFactsStructural.tla`](../../formal/tla/RustFactsStructural.tla) checks that earlier gate over 240 distinct states for three abstract bodies; [`RustFactsStructural.v`](../../formal/rocq/RustFactsStructural.v) proves its arbitrary-count soundness, completeness, and exclusion of eligible sites. The current first-site producer is specified by [`RustFactsFirstSite.tla`](../../formal/tla/RustFactsFirstSite.tla) and [`RustFactsFirstSite.v`](../../formal/rocq/RustFactsFirstSite.v); the [first-site ledger](docs/first-site-invariants.md#formal-to-property-ledger) maps every current invariant and proof family to executable properties and production anchors. [`tests/structural_gate.rs`](tests/structural_gate.rs) retains the historical pure-gate checks and zero fixture while exercising pinned-MIR Copy, Move, and E0382 cases against the new first-site implementation. The zero fixture independently assembles every INPUT/SOURCE/BODY/LEDGER/COMMIT frame, recomputes source-manifest and unit-identity digests, and compares the entire envelope byte-for-byte with the compiler-produced candidate. The wire suite covers malformed frames, duplicate/dangling identities, limits, independent golden bytes, and generated canonical row permutations. The structural unit suite drops a maximal flat 4,096-body inventory on a 64 KiB worker stack. No such test is a proof of rustc's internal native-stack behavior.

The MIR scanner calls one checked-counter function for body, block, statement, and observed-use admission. Its exact-cap, one-over, overflow, and 512 generated checks exercise the same boundary implementation as the compiler scan; the independent fixture oracle also caps its own sysroot and environment traversals before hashing.

## Supervised terminal publication

A **provisional frame** is a bounded byte message from the worker. It is neither a Complete artifact nor proof that compilation finished. A **receipt** is the fixed 144-byte producer header followed by exactly one canonical wire artifact. A **Complete name** is a file ending in `.complete` in a pre-existing, owner-only output directory. The **visibility point** is Linux `renameat2` with `RENAME_NOREPLACE`, which changes the staged file's name atomically without overwriting an existing one. The separate **cancellation cutoff** is an atomic compare-and-exchange immediately before that rename: cancellation accepted before reservation prohibits the rename; cancellation requested after reservation is not accepted, even if the rename subsequently fails. A receipt is producer-authoritative only for the narrow admitted host/profile and direct-local first-site predicate; the codec alone does not authenticate a compiler run.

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
  decode against the original source; canonical re-encode and validate SITE ledgers
  construct one fixed receipt; write and fsync an owner-private temporary file
  recheck the seven publication gates; reserve commit by atomic CAS
  atomically rename without replacement; fsync the output directory
  report Complete, typed Incomplete, or post-rename DurabilityUnknown
```

The receipt header has an eight-byte magic, little-endian version, header length, and wire length, then four 32-byte fields: exact worker executable SHA-256, owned source SHA-256, canonical wire SHA-256, and the wire unit identity. `verify_published` checks caller-supplied source-byte and label caps before file access or hashing, then file type and bounded length, all header fields, the Complete filename, source and worker digests, full codec decode/re-encode, one source, and the first-site SITE/ledger schema. It is an integrity and identity check over supplied trusted bytes, not a cryptographic attestation of a hostile kernel. An exact existing receipt is an idempotent identity replay, but `Complete` still requires a fresh successful directory sync; a failed replay sync remains `DurabilityUnknown`. The same unit name with different bytes is a typed collision. Because `tempfile::persist_noclobber` may fall back to link-then-unlink on unsupported Linux filesystems, this profile calls `renameat2(RENAME_NOREPLACE)` directly and fails closed if atomic no-replace is unavailable. The [Linux rename specification](https://man7.org/linux/man-pages/man2/rename.2.html) defines the required operation.

`Complete` is returned only after the directory sync succeeds. If the rename succeeded but opening or syncing the directory fails, the file can already be visible, so the outcome is `DurabilityUnknown`, never a misleading `Incomplete`. Signal delivery that loses the supervisor after the atomic rename may likewise leave a valid receipt with no reported outcome; a later reader must run `verify_published`, and a restart accepts only an exact-byte collision. This protocol does not claim crash durability beyond the filesystem's successful sync contract. A resource-exhausted or native-stack-failed worker is classified from its observable abnormal exit; without kernel evidence the supervisor does not claim to know which of those caused a signal. The supervisor is intended for a dedicated one-shot, single-thread process with no pre-existing child; the public API rejects other process scopes. Worker stderr is deliberately discarded to avoid an unbounded diagnostic channel; the typed outcome, not stderr text, is the contract.

The private output directory must exist with owner-only permissions and at least 16 MiB free. The lock refuses symlinks, and the bounded directory scan admits at most 127 retained names so an interrupted 128th staged name can be cleaned on restart. One wire message is capped at 4 MiB; a receipt adds 144 bytes. The executable hash is capped at 512 MiB. The production nonblocking worker reader uses an 8 KiB buffer and is exercised on an explicitly tested 64 KiB native stack; all crate-owned scans and publication bookkeeping are flat or iterative. Rustc's own native stack is outside that guarantee. The T3a1 service supplies the outer 15-minute, 16 GiB, two-CPU, 128-task, zero-swap, private-temporary-filesystem, and no-network limits. The supervisor rechecks effective in-process limits and visible memory/root reserves. The launcher preflight checks the host `/tmp` reserve before its private mount exists; procfs permissions prevent the confined service from rechecking that host mount or host network namespace. The fixed qualifier checks the exact outer lifecycle properties, including `PrivateNetwork=yes`, differing namespace IDs, and preflight. The configurable timeout bounds the worker phase, while the outer service bounds all preflight and cleanup phases.

[`RustFactsPublication.tla`](../../formal/tla/RustFactsPublication.tla) checks 56 reachable states of the fresh-attempt stage, commit-reservation, rename, and directory-sync protocol, including accepted cancellation before reservation and failure on either side of the visibility point. [`RustFactsPublication.v`](../../formal/rocq/RustFactsPublication.v) proves soundness and completeness of the arbitrary-observation seven-part gate. A separate [replay model](../../formal/tla/RustFactsReplay.tla) checks nine states starting from a visible but durability-unknown exact receipt; its invariant forbids `Complete` without byte equality and a successful directory sync. The corresponding [Rocq replay gate](../../formal/rocq/RustFactsReplay.v) proves the same pure conjunction. None of these models proves rustc or filesystem implementation correctness: executable tests refine them by exercising the fixed binary, real full compilation, delayed E0382 failure, supported Copy/Move publication, timeout, SIGTERM cancellation, SIGKILL/restart, malformed/truncated frames, output/disk caps, exact replay, injected failed and successful replay sync, collision, descendant process-group kill, tampered receipts, and a 64 KiB production-reader stack. The model treats `renameat2` as an atomic primitive; the implementation invokes precisely that primitive and has no nonatomic fallback.

**Listing the supervisor's children.** Before it starts a worker and
after it stops one, the supervisor lists the child processes of its own
process by reading, for each of its threads, the kernel's file
`/proc/self/task/<thread>/children`. The lists are read one thread at a
time. They form a consistent snapshot only if no thread exits during the
pass: the kernel re-parents the children of an exiting thread to another
thread of the same process, possibly one whose list was already read, and
the exiting thread's own file disappears.

```text
DIRECT-CHILDREN():
  repeat at most 16 times:
    pass := read every thread's child list
    if a thread's entry vanished during the pass:  discard the pass
    else if the pass failed for another reason:    return CleanupUncertain
    else:                                          return the pass
  return CleanupUncertain
```

A returned list always comes from one stable pass; passes that never
stabilise are refused, not trusted; any other failure ends the attempt at
once. [`RustFactsChildScan.v`](../../formal/rocq/RustFactsChildScan.v)
proves these three statements (Q0 to Q2) and
`src/publication.rs` tests them under the same names. The published
worker runs in a process with exactly one thread, where every pass is
stable and the loop runs once.

**Unit tests share one process.** The supervisor treats every child of its
process as its own: it refuses to start while any exists, and its cleanup
kills and reaps all of them. The test harness runs tests on parallel
threads of one process, so two rules keep the tests faithful to the
single-thread production setting:

- every section that owns child processes (a supervised worker, the
  `rustc -vV` identity probe) holds one test-only lock,
  `own_child_processes`, for as long as its children exist;
- the bounded retry above absorbs threads of other tests exiting during a
  scan.

Without the first rule one test's cleanup kills another test's worker;
without the second, a scan fails whenever a thread exits at the wrong
moment. Both failures depended on timing and appeared only under load.
Each rule has a regression test that fails when the rule is removed.

The external CLI grammar is deliberately narrow:

```bash
libcpg-rust-fact-cli --publish SOURCE.rs PRIVATE_OUTPUT_DIR [--timeout-ms 1..300000]
```

The `--worker SOURCE.rs` form is an internal provisional-frame transport, not a publication route. Neither form accepts arbitrary rustc flags, another worker binary, a new resource profile, or an output-directory creation request. Outside the verified local service, `--publish` returns typed `UnsupportedProfile` and creates no Complete file.

## Failure semantics and security

`SourceSnapshot::capture` returns a typed error before invoking rustc for unsupported compiler expectations, target/cfg, direct or canonicalized build-script filename, source representation, source size, or unsupported source constructs. `prepare` fails closed for linked/executable/mapped-library identity mismatch, an attempted external read, nonzero compiler exit, absent root read, mismatched local SourceMap bytes, unsupported effective target/cfg, or incomplete cleanup. It never converts such a failure into an empty complete table. The `/proc/self/maps` path-and-file-hash check attests loaded-library selection and current on-disk bytes in this trusted Linux development profile; it does **not** claim to prove immutable in-memory DSO bytes against a hostile kernel or concurrent toolchain replacement.

Resource caps are explicit: 4 MiB source bytes, at most 4,096 `SourceMap` entries, and at most 512 effective cfg entries. This crate's scans, output cleanup, and owned-value destruction are iterative or flat. The profile additionally requires at least 32 GiB available memory, 20 GiB free root storage, and 8 GiB free temporary storage before launch, and confines each rustc workload to 16 GiB memory, zero swap, two CPUs, 128 tasks, a 15-minute runtime, a private 8 GiB `/tmp`, and no network. The profile checks host, kernel, compiler executable hash, effective service limits, and clean-worktree identity. A fixed one-file invocation prevents arbitrary caller flags from silently widening the authority boundary.

## Qualification and use

The earlier `scripts/qualify.sh` is intentionally locked to the exact T3a5
zero-eligible worktree and commit lineage; it is historical evidence, not a
qualifier for this nonempty first-site implementation. For the current source
task, first run the TLC and Rocq commands in the
[first-site invariant ledger](docs/first-site-invariants.md#formal-to-property-ledger).
After a clean task commit, run all five fixed workloads through the unchanged
T3a1 bounded profile, capturing the full output and exit status of each
unique service. For example, the driver test mode is:

```bash
experiments/rustfacts-local-profile/run_profile.sh \
  libcpg-rustfacts-profile-first-site-test wait \
  rust-facts/driver/scripts/driver_service.sh test
```

Repeat with `clippy`, `wire`, `cli`, and `cli-clippy` modes, each with a fresh
unit name and a complete log. Check the effective cgroup limits, host reserve
admission, no-network namespace, no leaked descendants, exact commit and
toolchain identity, clean primary/other-owner worktrees, formatting,
`git diff --check`, and `pgmcp bug-gate`. The first-site property suite and
independent pinned-MIR SITE oracle are part of the driver test mode. The
wire mode contains generated canonical-permutation cases; the CLI mode tests
actual positive Copy/Move receipts and negative post-callback failure,
cancellation, timeout, crash, and malformed streams. A failed preflight or
partial log is not passing evidence. The
[historical T3a5 qualification ledger](docs/adversarial-qualification.md)
must not be used to assert the new SITE behavior.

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

`prepare_structural` is the bounded, in-memory Built-MIR first-site extension; `prepare` remains the source-authority-only API. `supervise_publication` adds the producer receipt and terminal visibility gate, and `verify_published` validates a published receipt against independently supplied trusted source bytes and the expected worker hash. The wire codec consumes trusted bytes but does not authenticate their origin by itself. A consumer must still negotiate the exact supported profile and must not infer borrow-checker, projection, macro-context, or cross-version authority from these SITE rows.

## Place-use profile

`--publish-use SOURCE.rs PRIVATE_OUTPUT_DIR` publishes `<unit>.use.complete`:
the site rows plus one row for every use of a place through a path (fields,
enum variants, indexing, slice patterns, dereferences) and for every
source-level borrow (shared, mutable, two-phase mutable). The row layout is in
[`../wire/docs/use-v1.md`](../wire/docs/use-v1.md).

The scanner looks at each Built-MIR assignment whose right side is a Copy or
Move of a projected place, a borrow, or a raw pointer creation. Each such
candidate is counted as visited and then as emitted or excluded, per body.
Excluded and still counted: opaque-type and binder casts, paths longer than
eight steps, raw pointers, compiler-made borrows, closure
captures, and anything whose span is not written in the admitted source
file. A Copy or Move of a whole local is not a candidate here; the site
profile owns it.

The admission rule is `classify_place_use` in `src/place_use.rs`, modelled in
`formal/rocq/RustFactsPlaceUse.v` (U0 to U7) and tested in
`tests/place_use.rs`, which also pins what the compiler reports for
`tests/fixtures/place_use.rs` (42 rows, including the two-phase borrow of a
`push` receiver and the reborrow behind `view.len()`).

The same file carries **place events** for variables written in the source:
every `StorageLive` and `StorageDead` statement and every `Drop` terminator
is a candidate, counted in a second per-body ledger. A candidate is emitted
when the local is a source variable, the event concerns the whole local,
and both the event span and the variable's binding are non-empty ranges of
the admitted source file. Drops are those of Built MIR, before drop
elaboration.

The parameters of an `async fn` are dropped in the body the compiler
generates for it, at a span it marks as its own `async` desugaring. Such a
span is not a macro expansion: its bytes are the function body the user
wrote. The scanner accepts it for events when the desugaring sits directly
over user code, so those drops are reported at the closing brace of the
function.

### Captures and suspension points

The same file carries two more kinds of row, laid out in
[`../wire/docs/use-v1.md`](../wire/docs/use-v1.md).

**Captures.** For every body that is a closure or an `async` block, the
scanner reads the compiler's capture list (`closure_captures`). Each entry
is a candidate, counted in a third per-body ledger. An entry is emitted
when its mode is by value or one of the three reference kinds, and its
use, the captured variable's binding and the closure expression are all
non-empty ranges of the admitted source file (`classify_capture`,
invariant U7). The generated body of an `async fn` captures the function's
parameters at desugared spans; those entries are counted as excluded.

**Suspension points.** Every `yield` terminator is a candidate, counted in
the event ledger of its body. The compiler places the suspension of
`expr.await` at the `await` keyword and marks that span as its `await`
desugaring; the scanner accepts it on the same condition as above. A
generator written with the unstable `yield` syntax is reported at the
yield expression.

```text
SCAN-BODY(body):
  for each block b of body, in order:
    for each statement: record place uses and storage events   (as before)
    if b ends in Yield:  count one event candidate; emit a suspension row
                         when its span is user text
    if b ends in Drop:   count and emit a drop event            (as before)
  if body is a closure or async block:
    for each entry of the compiler's capture list:
      count one capture candidate; emit a capture row when admitted
```

`tests/place_use.rs` pins, for the fixture: four captures (a shared
reference, a mutable reference, a field taken by value by a `move`
closure, and a variable taken by value by an `async move` block), three
captures excluded as `async fn` parameters, three suspension points at
`leaf(1).await`, `inner.await` and `leaf(2).await`, and the two `yield`
expressions of a source-level generator.

### Call resolution and variable types

The scan also says which definition each call reaches, and four type
properties of each variable. Row layouts are in
[`../wire/docs/use-v1.md`](../wire/docs/use-v1.md).

**Calls.** Every `Call` terminator is a candidate, counted in a fourth
per-body ledger. A call whose span is not user text is counted as
excluded. For the others the scanner looks at the callee:

```text
CLASSIFY-CALL(callee, calling body):
  callee is not a function item          -> indirect
  callee is an intrinsic                 -> builtin
  callee is not a trait's method         -> static
  s := the compiler's selection for (trait, receiver type) in the caller
  s is one impl that defines the method  -> trait-impl
  s is one impl that keeps the default   -> trait-provided
  s is the dyn object implementation     -> virtual
  s is a bound of the calling body       -> generic
  s is another compiler-provided impl    -> builtin
  no selection                           -> unresolved
```

The selection is asked with `codegen_select_candidate` in the calling
body's own environment, without revealing opaque types. Asking the higher
level `Instance::try_resolve` is not possible at this phase: it refuses a
provided trait method before code generation.

For a virtual or generic call the scanner lists the trait's `impl`s
(`all_impls`) and emits one candidate for each whose method is written in
the admitted file. The complete flag is set when every `impl` the compiler
can see was emitted and neither limit was reached: at most 4,096 `impl`s
are examined per call and at most 256 candidates emitted
(`candidates_complete`, invariant D3).

**Variable types.** For each user variable of a body the scanner asks
whether its type is `Copy`, `Send` and `Sync`, and whether a value needs
dropping. A type that contains an opaque type or coroutine state is
reported as undecided for all four: answering would run the borrow
checker, which consumes the representation the scanner reads
(`classify_local_type`, invariant D4).

`tests/resolution.rs` pins, for the fixture, the kind, flags, reached
definition and candidates of all 38 calls, and the four properties of
variables of each kind of type. Formal model: `formal/rocq/RustFactsResolution.v` (D0 to D5).

**Loans.** After every body has been scanned, the driver runs the
compiler's borrow checker (`rustc_borrowck::consumers`) on each item
together with the closures and async bodies inside it. This must come
last: borrow checking consumes the Built MIR the scanner reads. A file the
borrow checker rejects produces no candidate.

For each loan the pass asks the borrow checker for the points at which the
loan goes out of scope, and computes the points at which it is live as
those reachable from the borrow without entering one of them
(`live_points`, invariants N1 to N3). The live extent is the smallest byte
range containing the borrow expression and the range of every live point
that is user text (`live_extent`, N4). Unwind blocks are skipped, because
their spans name whole items; a point inside a macro or desugaring is
replaced by the place in the user's text that caused it.

```text
loan shape          span is user text     reported as
&place              yes                   shared
&mut place          yes                   mutable
receiver/argument   yes                   two-phase (activated when the call happens)
closure capture     yes                   unique
match guard check   any                   excluded
any                 no                    excluded
```

The pass visits at most 16,000,000 program points per file and emits at
most 8,192 loan rows and 8,192 stored-variable rows; exceeding a limit is
a resource-limit error, not a partial file.

**Stored variables.** For each coroutine body the pass reads the layout
the compiler computed (`mir_coroutine_witnesses`) and emits, for each
suspension, one row per saved slot whose binding is a user identifier.
Compiler temporaries such as the future being awaited are counted as
excluded (`classify_stored`, N5).

`tests/loans.rs` pins, for the fixture, the kind, flags and live extent of
every loan, the variables each await keeps, the per-body counts, and that
a file with a borrow error yields no facts. Formal model:
`formal/rocq/RustFactsLoans.v` (N0 to N6).

**Locks.** After the variable types of a body are recorded, the scanner
looks at every call terminator (`record_locks` in `src/locks.rs`). A call
is a candidate when its callee is an inherent method of the standard
library's `Mutex` or `RwLock`, found through the compiler's diagnostic
items and `tcx.inherent_impls`, never by the text of a path.

```text
callee                               call is user text   reported as
Mutex::lock, RwLock::write           yes                 exclusive
RwLock::read                         yes                 shared
any other inherent method            any                 excluded
lock, read, write                    no                  excluded
anything else                        any                 not a candidate
```

For an emitted call, `trace_resource` walks back from the receiver
through at most `TRACE_CAP = 8` locals that are assigned exactly once,
to a `static` or to the last struct-field projection, and otherwise
reports the lock as untraced. `trace_guard` walks forward from the
call's result through at most 8 single moves to a variable written in
the source, and otherwise reports a temporary. The pass emits at most
4,096 lock rows per file; exceeding the limit is a resource-limit error.

`tests/locks.rs` pins, for `tests/fixtures/locks.rs`, the mode,
primitive, lock and guard of all 21 acquisitions, that `try_lock` is
counted as excluded, and that a user method named `lock` is not a
candidate. Formal model: `formal/rocq/RustFactsLocks.v` (R0 to R4).
