# Pinned Built-MIR control producer: T4a2 source contract

This document specifies the additive `--publish-control` producer in the existing libcpg Rust-fact driver. It should be read with the [source-authority contract](../README.md), the [first-site invariant ledger](first-site-invariants.md), and the [v2 wire contract](../../wire/docs/control-v2.md). The v1 `--publish` path and its golden bytes are unchanged. This is a trusted-host, one-file, pinned-nightly analysis capability, not a general Rust compiler front end or a libcpg CPG query API.

![One compiler observation path and two separately typed publications](control-driver-flow.svg)

## Vocabulary and authority

A *Built-MIR owner* is one HIR body owner for which the pinned rustc exposes `mir_built`. A *control row* is a typed v2 SCOPE, BLOCK, STATEMENT, TERMINATOR, EDGE, SPAN, or CONTROL_LEDGER record. A *candidate* is an in-memory canonical wire value after full compilation; it is not a published fact. A *Complete receipt* is a supervisor-validated, atomically named file. An *observed target* is a non-unwind target from the pinned `TerminatorKind`; a cleanup edge is emitted separately. A *source-state frame* distinguishes exact local source coordinates from dummy, foreign, and expansion-origin spans. An *independent oracle* in tests means an expected compiler behavior or a separate rustc observation, not a second copy of the production encoder.

The only compiler authority is the existing pinned `nightly-2026-09-03` callback. The same owned source snapshot, compiler identity, fixed argv, allow-listed environment, SourceMap equality, full terminal compiler exit, service controls, and one worker-inode digest apply to both versions. The v2 producer is a bounded second observation pass over the **same borrowed Built-MIR body** inside that callback; it does not invoke a second compiler, alter first-site eligibility, or infer post-optimization facts from source syntax. The control wire uses the existing codec's versioned v2 module, not a new serialization implementation.

The two public entrypoints are deliberately disjoint:

| Capability | In-memory API | Supervisor command | Receipt suffix | Verifier |
| --- | --- | --- | --- | --- |
| Existing direct-local Copy/Move v1 | `prepare_structural` | `--publish` | `.complete` | `verify_published` |
| Additive Built-MIR control v2 | `prepare_control` | `--publish-control` | `.control.complete` | `verify_control_published` |

`--worker` and `--worker-control` are internal provisional-frame commands. Neither worker can make a Complete receipt. The two verifiers reject the other wire version even if the source and receipt header are otherwise plausible. The exact source/build unit identity remains inside the canonical wire; suffix separation prevents a same-unit v1/v2 filename collision.

## Extraction algorithm

The scanner is a finite, flat walk. All row vectors and semantic label bytes have explicit caps; conversions and counts are checked. There is no recursive graph traversal or recursive span-callsite walk in adapter-owned code.

```text
PREPARE_CONTROL(owned_snapshot):
  capture bounded allow-listed environment identity
  run the existing pinned compiler and owned FileLoader
  verify the exact local SourceMap source before MIR queries
  for every admitted HIR body owner in compiler order:
    borrow its Built MIR; reject a missing or non-Built body
    enumerate every source scope and its optional inlining callsite
    enumerate every basic block, statement, and terminator
    classify each terminator by exhaustive pinned enum matching
    emit typed successor edges in canonical semantic order
    compare emitted successor target multiset with rustc successors()
    walk every span to a root context with a bounded iterative parent chain
    record source-state and expansion-kind frames without inventing offsets
    close exactly one per-body visit/emission ledger
  continue that same compiler run through its full terminal exit
  reconstruct the existing v1 base rows and exact build identity
  require body roster, ledgers, and target-list closure
  encode exactly one canonical v2 artifact through the shared wire codec
  return Candidate only after all gates; otherwise typed Incomplete/error

SUPERVISE_CONTROL(source, private_output, cancellation, deadline):
  capture independent owned source and exact worker executable digest
  spawn only that inode as --worker-control in the existing service profile
  bound and reap the worker; require a successful terminal exit
  decode v2 against the supervisor's earlier source bytes and re-encode
  build the existing fixed receipt and fsync its private staging file
  atomically reserve the cancellation cutoff and rename without replacement
  fsync the directory; return Complete or honest DurabilityUnknown
```

The v2 limit is intentionally tighter than the wire codec's 128 MiB qualification ceiling: `CONTROL_WIRE_CAP` is 4 MiB, matching the inherited supervisor frame limit. A larger profile would require an independently reviewed supervisor/resource contract. A cap breach, unsupported compiler form, malformed source state, missing owner/terminator, incomplete ledger, or failed canonical encoding cannot become Complete. The base first-site SITE rows are retained in v2, not silently discarded.

The shared candidate builder is specialized at compile time for v1 and v2. This matters for stack safety: a runtime branch caused the v2 encoder's frame to enlarge the v1 assembly path enough to fail the inherited maximal 64 KiB test. Const-profile specialization keeps the v1 frame shallow while sharing the identity and base-row algorithm; the maximal v1 test is a required regression gate. It is not evidence that rustc internals fit on 64 KiB.

The terminator registry and edge roles are [specified by the v2 wire schema](../../wire/docs/control-v2.md). The adapter exhaustively matches the pinned `TerminatorKind` and `StatementKind` enums. It distinguishes direct `FnDef` calls by stable def-path hash from indirect function-pointer calls; no dynamic callee target is guessed. Switch values are encoded as checked 128-bit little-endian fields and sorted by value, with an explicit otherwise edge. Assertions record the expected Boolean and cleanup behavior. False/imaginary edges are marked non-operational by the wire role. Every cleanup target remains a typed separate edge; it is not counted as a non-unwind observed target. For each terminator the independently computed multiset of rustc successors must equal the emitted edge targets, including cleanup and imaginary successors.

## Source and expansion semantics

An exact coordinate is emitted only for a root-context span in the owned local SourceMap file whose byte offsets fit the snapshot. Other spans have no invented source ID or byte interval. The scanner emits explicit dummy, foreign/root, expansion, or expansion-dummy states and walks `parent_callsite()` iteratively to a root; it caps both depth and total span/label rows. Expansion labels are diagnostic only, never identity. A missing parent, a cycle, an unknown expansion kind, or a cap breach fails closed. This is a record of **observed** Built-MIR location data, not a proof that every original source token survives MIR lowering or optimization.

The source-authority lexer admits the exact nontrivia token sequence `extern "C" fn` for a local function definition or function-pointer type. Its small finite-state recognizer still rejects `extern crate`, foreign `extern "C" { ... }` blocks, other ABIs, `macro_rules!`, modules, includes, proc-macro forms, and other constructs that can cross the owned-source boundary. The compiler invocation has exactly two typed panic profiles: the inherited default unwind and `PanicProfile::ExplicitAbort`, which inserts only the fixed `-C panic=abort` pair. Its exact argv enters the existing unit-identity input frames; no caller-supplied compiler flag string is accepted. The [qualification oracle](control-qualification.md) compares local C-ABI Built-MIR observations under both modes. The Rocq mode/lexer lemmas and their generated Rust properties state only the pure profile contract; the pinned compiler fixtures provide separate execution evidence. This is not permission to import foreign declarations or link external code.

## Formal obligations and executable ledger

[`RustFactsControlDriver.tla`](../../../formal/tla/RustFactsControlDriver.tla) models scan, candidate, compiler exit, supervisor decision, cancellation, dropped edges and ledgers. [`RustFactsControlDriver.v`](../../../formal/rocq/RustFactsControlDriver.v) proves the strengthened gate against the imported first-site predicate. Both are delta models: they rely on the existing [source-authority](../../../formal/tla/RustFactsSourceAuthority.tla), [first-site](../../../formal/tla/RustFactsFirstSite.tla), and [publication](../../../formal/tla/RustFactsPublication.tla) specifications for their respective boundaries. The bounded TLC model establishes its invariants over its finite configuration, while Rocq proves the stated pure-gate theorems for arbitrary natural-number counts. Neither proves rustc, Linux syscalls, or this Rust implementation without the tests below.

| ID | Invariant and production anchor | Executable extraction |
| --- | --- | --- |
| D0 | Provisional scan/candidate cannot itself publish; `prepare_control`, `worker_main_control`, and private `StructuralCandidate` bytes have no rename capability. | `control_profile::v1_and_v2_producers_remain_separate`; publication worker-frame and atomic-publication tests. |
| D1 | Complete requires the exact body roster and one control ledger per owner; `ControlClosure::is_closed` in `control.rs`, called by `structural::candidate_control`. | `control::formal_properties::d1_d4_d5_closed_scan_requires_exact_body_ledger_and_target_coverage` and the pinned corpus ledger assertions. |
| D2 | Full compiler failure forbids candidate and Complete; `prepare_internal` terminal gate and `prepare_facts` error conversion. | `control_profile::failed_full_compile_never_yields_control_candidate` and existing post-callback failure tests. |
| D3 | Complete needs independent source, wire, cap, receipt, child, cancellation and sync gates; `supervise_for_profile`, `check_canonical_control_wire`, `may_publish`. | `publication::tests::all_128_formal_gate_combinations_match_conjunction`, generated failed/cancelled cases, v2/v1 codec-rejection fixtures. |
| D4 | A dropped or extra target forbids candidate; `ControlRows::emit_terminator`, `check_successors`, and `ControlClosure`. | Both `control::formal_properties` tests and pinned branch/loop/call/assert edge-role fixtures. |
| D5 | A dropped control ledger forbids candidate; `ControlRows::scan_body` and `ControlClosure`. | Both `control::formal_properties` tests and every pinned corpus body-ledger equality check. |
| D6 | Accepted cancellation before commit reservation forbids Complete; `CancellationToken::reserve_commit` and `publish_record_with_sync_for_profile`. | `publication::tests::failed_or_cancelled_never_publishes` and existing cancellation/replay tests. |
| D7 | Incomplete/error is never relabeled Complete; `parse_worker`, `worker_for_profile`, `supervise_for_profile`. | `control_profile::failed_full_compile_never_yields_control_candidate` and malformed-frame/worker-exit tests. |

Run `scripts/verify_control_driver_formal.sh` to regenerate the finite TLC exploration and Rocq kernel check in disk-backed `/var/tmp`, with automatic cleanup. The script also fails if a model ID lacks this ledger or if the T4a2 proof contains `Admitted`. The property tests are part of the normal pinned driver test suite. An invariant-to-test mapping is traceability, not a formal refinement proof; actual compiler fixtures, negative cases, wire round-trips, strict lint, and low-stack execution remain required.

## Qualification boundary and extension rules

The test matrix includes a zero-branch body, Boolean branch/switch, loop/back edge, direct and indirect calls, closure body, bounds assertion, compiler error after provisional scan, built-in `panic!` expansion, local C-ABI default-unwind/explicit-abort runs, foreign-input rejection, v1/v2 wire separation, canonical v2 round-trip, and the inherited v1 tests. A future pinned compiler revision requires a new schema/adapter qualification; it must not silently reuse these numeric enum meanings. Deep-graph and 64 KiB adapter-owned stack tests must exercise the scanner and publication bookkeeping, not merely the v2 codec. Rustc's own stack is explicitly excluded from that claim.

The separately owned fixed service's test, lint, wire, and CLI modes use `-Cprefer-dynamic -Cdebuginfo=0` while retaining its 64 MiB `LimitFSIZE`, 16 GiB memory limit, no-network namespace, source identity, and runtime checks. The enlarged v2 driver's debug `.rlib` exceeds that file limit in the library test mode as well as the historical CLI mode; reducing *build-only debug symbols* is a narrower qualification adjustment than relaxing the safety limit. This is the fixed service's contract, **not** a claim that the T4a3 source-qualification Cargo scopes enforced its file-size or network limits. The T4a3 exact-commit [qualification ledger](control-qualification.md) distinguishes its bounded disk-backed checks from the excluded CLI publication lifecycle. The exact compiler flags are recorded as part of the candidate's input identity and must be included in the test transcript. This change does not alter published wire semantics.

The v2 producer does **not** claim borrow-checker facts, traits, resolved indirect call targets, generic instantiations, optimized MIR behavior, CPG edges, another rustc build, or authoritative semantic causality. Unsupported observations are represented explicitly or fail closed; they never become a reassuring empty table. Any further source construct, panic mode, row cap, or compiler version requires a separately reviewed contract and independent known-answer qualification.
