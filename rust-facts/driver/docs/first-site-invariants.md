# First Built-MIR Copy/Move site: semantics and verification ledger

This document specifies the narrow, compiler-backed SITE relation emitted by
the libcpg Rust-fact companion. It is a source-producer contract, not a new
code-property graph, parser, borrow checker, or Vinary provider. The
[driver API](../README.md) and [wire contract](../../wire/README.md) provide
the surrounding source and transport boundaries.

![First-site evidence and publication path](first-site-flow.svg)

## Vocabulary and authority

*Built MIR* is the pinned rustc representation queried through
`TyCtxt::mir_built` in the existing `after_expansion` callback. A *site* is one
assignment statement whose right-hand side is `Rvalue::Use` of
`Operand::Copy` or `Operand::Move` of a projection-free local. A *root-context
span* is a non-dummy compiler span with the root syntax context, located
inside the exact one-file owned source snapshot. A *provisional row* is
observed during the callback; it is not a Complete artifact. A *body ledger*
counts supported sites, emitted SITE rows, and excluded scanned uses for one
compiler body. A *Complete receipt* is visible only after the existing
supervisor verifies a successful full compilation, canonical wire bytes,
source identity, child lifecycle, cancellation cutoff, and atomic publication.

The pinned compiler is `nightly-2026-09-03`, with the exact binary, loaded
driver/LLVM libraries, source bytes, invocation, environment, target library
manifest, and source map checked by the pre-existing
[source-authority stage](../README.md#terms-and-trust-boundary). Compiler
internals remain an external trust assumption: the formal models prove the
owned classifier and admission protocol, while independent compiler fixtures
test their refinement to this rustc build. Neither model claims that arbitrary
rustc internals are stack-safe.

## Supported relation

For a scanned statement, define `kind` as compiler `Copy`, compiler `Move`, or
`Other`; define `projected`, `direct`, `root`, and `bounded` from its MIR place
and source span. The relation is:

```math
\operatorname{relation}(s)=
\begin{cases}
1 & \text{if }\operatorname{kind}(s)=\mathrm{Copy}\text{ and all site guards hold},\\
2 & \text{if }\operatorname{kind}(s)=\mathrm{Move}\text{ and all site guards hold},\\
\bot & \text{otherwise}.
\end{cases}
```

Here `1` and `2` are the wire schema's Copy and Move tags, and $`\bot`$ means
no SITE row. The site guards are an empty projection, a direct local, a
non-dummy root-context span, and a half-open byte range inside the verified
source. A row carries the existing compilation-unit identity plus a body ID,
basic-block ID, statement index, operand index `0`, local ID, source ID,
half-open span, and relation tag. A body may have zero, one, or many rows.
The wire codec sorts the complete structured key and refuses duplicates,
dangling IDs, invalid spans, unsupported relation tags, or a ledger whose
`visited_eligible` or `emitted_rows` differs from its SITE count.

The exact terminal condition is:

```math
\mathrm{Complete} \iff
\mathrm{FullCompileSuccess}\land\mathrm{IdentityChecked}\land
\mathrm{WithinCaps}\land\mathrm{SourceChecked}\land\mathrm{CanonicalWire}
\land\mathrm{VisitedBodies}=\mathrm{BodyCount}
\land\mathrm{LedgerCount}=\mathrm{BodyCount}
\land\mathrm{EmittedRows}=\mathrm{EligibleSites}.
```

The gate is evaluated only after the existing compiler runner returns success.
The callback can fill an in-memory inventory, but cannot publish it. `encode`
constructs and validates canonical bytes through the single T3a0 codec, and
the separate T3a4 supervisor publishes only after its seven terminal gates.
The gate alone is not a credential: callers cannot fabricate a prepared
compilation or a producer receipt by passing Boolean values to the pure
`complete_first_site` function.

The compiler's temporary metadata output is created under disk-backed
`/var/tmp` and removed after the invocation; it does not use the host's
memory-backed `/tmp` mount. An interrupted process may leave a private
`libcpg-rustfacts-driver-` directory for explicit cleanup, but such a
provisional directory cannot become a Complete artifact.

## Algorithm and failure behavior

The implementation follows this bounded, iterative procedure:

```text
CAPTURE_AND_SCAN(snapshot):
  require the existing one-file source/build/compiler profile
  in after_expansion, verify the owned SourceMap and effective target
  enumerate at most 4,096 HIR body owners, 32,768 blocks,
    1,000,000 statements, and 16,384 scanned Copy/Move uses
  for each Rvalue::Use Copy/Move of a place:
    compute the root-context local-source range and place projection
    classify through the formally specified first-site predicate
    record a bounded provisional use; update its body's ledger
  continue the same rustc invocation through full compilation
  on any compiler or identity failure: emit no Complete artifact
  check the bounded environment and exact compilation identity
  materialize exactly one SITE row per eligible use
  canonical-encode using the existing wire codec; check ledger equality
  apply the terminal first-site gate; hand a candidate to the supervisor
  supervisor validates, reaps, stages, renames without overwrite, and syncs
```

Unsupported projections, macro-context or invalid spans, non-Copy/Move
operands, and other MIR forms do not gain SITE authority. The producer does
not claim borrow-checker facts, generic-instance completeness, stable
cross-compiler body IDs, aggregate place semantics, or a semantic link to a
libcpg `NodeId`; those require separate tasks and explicit capability
negotiation. A compiler error after a successful callback, failed source or
compiler identity, cap violation, malformed/partial stream, timeout, crash,
or accepted cancellation cannot yield Complete. A post-rename directory-sync
failure remains `DurabilityUnknown`, as specified by the existing publication
protocol; it is never mislabeled `Incomplete` after a file may be visible.

All owned scans, row assembly, codec operations, and destruction use bounded
flat data or iterative loops. The wire decoder releases its parse frame before
canonical re-encoding, avoiding nested fixed stack frames. The 64 KiB
worker-stack claim applies to this
owned work, not to rustc's MIR construction or full compilation. A synthetic
maximum 16,384-row fixture exercises candidate assembly, canonical wire
round-trip, and owned teardown on that shallow stack; rustc compilation is
completed beforehand on its ordinary stack. The
[T3a1 local profile](../../../experiments/rustfacts-local-profile/run_profile.sh)
limits memory to 16 GiB, CPU to two cores, tasks to 128, wall time to 15
minutes, swap to zero, and the service's temporary filesystem to 8 GiB; it
checks host reserves before admission. Product deployment has a separate
G10 host-coexistence gate and is not established by an isolated source run.

## Formal-to-property ledger

The [TLA+ model](../../../formal/tla/RustFactsFirstSite.tla) checks all 52
reachable states for a finite configuration with one Copy, one Move, and one
excluded site. Its result is bounded verification, not a theorem about
arbitrary site counts. The configuration disables deadlock reporting because
`Done` is an intentional terminal state; no liveness claim is inferred from
that choice. The [Rocq model](../../../formal/rocq/RustFactsFirstSite.v)
proves classification and terminal-gate laws for arbitrary observations and
S7 visitation-permutation invariance over a fixed ordered key domain,
without assuming a successful rustc run. The generated S7 property checks
the actual codec's composite SITE-key sorting; the abstract proof does not
establish rustc correctness. Every invariant and theorem family
below has an executable property-based refinement; the compiler corpus and
publication tests independently check that the real callback and worker use
those same functions.

| ID | Formal obligation | Executable property | Production anchor |
| --- | --- | --- | --- |
| S0 | TLA `TypeOK` | `s0_type_domain_is_closed` | `SiteOperand`, `classify_first_site`, typed terminal outcome |
| S1 | TLA partition; Rocq `site_relation_sound` | `s1_s2_s3_classification_partition_and_exact_relation` | `classify_first_site`, `structural::scan` |
| S2 | TLA supported-only; Rocq `supported_copy_move_complete` | `s1_s2_s3_classification_partition_and_exact_relation` | `classify_first_site`, SITE assembly |
| S3 | TLA no provisional Complete; Rocq `unsupported_site_excluded` | `s1_s2_s3_classification_partition_and_exact_relation`, `s3_s4_s5_s6_complete_is_exact_terminal_conjunction` | callback inventory, `prepare_structural`, supervisor |
| S4 | TLA Complete requires terminal success; Rocq `complete_first_site_sound` | `s3_s4_s5_s6_complete_is_exact_terminal_conjunction` | `complete_first_site`, supervisor |
| S5 | TLA Complete requires exhaustive exact rows; Rocq `complete_first_site_complete` | `s3_s4_s5_s6_complete_is_exact_terminal_conjunction` | body ledger, wire `encode` |
| S6 | TLA failure forbids Complete; Rocq `failed_compiler_forbids_complete` and `lost_or_duplicated_row_forbids_complete` | `s6_failed_compile_and_row_mismatch_never_complete` | `prepare_internal`, `complete_first_site`, worker |
| S7 | Rocq `canonical_rows_order_independent` | `s7_site_row_permutation_does_not_change_canonical_bytes` | wire canonical SITE sort and encoding |

The S0–S6 generated properties live in
[`tests/first_site_properties.rs`](../tests/first_site_properties.rs); S7
lives in the [wire property suite](../../wire/tests/wire.rs). The latter
uses 512 generated row sets and permutations against the real canonical
codec. The classifier and terminal-gate suite uses 1,024 generated cases per
property and a fixed seed under the qualified profile. The existing
structural, adversarial, and CLI suites provide executable compiler and
publication refinements, including the delayed E0382 negative control.

Reproduce TLC, Rocq compilation, and independent Rocq kernel checking with
512 MiB maximum Java heap and private `/var/tmp` scratch, then, from the
repository root, run the bounded test service on the exact clean commit:

```bash
rust-facts/driver/scripts/verify_first_site_formal.sh
experiments/rustfacts-local-profile/run_profile.sh \
  libcpg-rustfacts-profile-first-site wait \
  "$PWD/rust-facts/driver/scripts/driver_service.sh" test
```

The formal script removes only its validated private scratch; capture its
complete output before it exits. The driver service creates and removes a
private, disk-backed `/var/tmp` directory for each build and test run; the
profile's private `/tmp` mount remains an enforced service control but is not
its build cache. The service's preflight can legitimately
refuse a run when another process consumes the
required host reserve. Evidence must record the exact source commit, tool
versions, service limits, complete capped logs and hashes. A refused run is
not a passing test. The separate wire and fixed-CLI service modes must also
pass, and the exact merged commit must be reverified by the T4b0 integration
task after the post-merge baseline gate admits it.
