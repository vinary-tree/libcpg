# Built-MIR control-fact wire profile (LCPG-RustFacts v2)

This document specifies the portable, required v2 control-fact capability in
`libcpg-rust-fact-wire`. It is intentionally about interchange, not about the
correctness of Rust compilation, graph reconciliation, or a product runtime.
The accepted planning contract is pgmcp `libcpg-rustfacts-t4a0-control-schema-contract`,
revision 7. The producer, independent oracle qualification, and post-merge
integration have separate pgmcp leaves; a valid v2 decode alone grants none of
their authority.

![Control-wire validation and authority boundary](control-flow.svg)

## Vocabulary and claim boundary

A **compilation unit** is one compiler invocation with pinned compiler and
standard-library identities, target, arguments, sanitized environment, and
immutable source bytes. A **body** is one admitted HIR-body owner in that unit;
its opaque compiler key is not a cross-version symbol. A **basic block** is a
numbered Built-MIR block, including an unreachable block. A **statement** is
one numbered instruction inside a block. A **terminator** ends a block and
records its observed kind and typed target count. An **edge** is one in-body
BasicBlock relation with an explicit role; an unwind that exits a body is a
typed terminator outcome, not a fictitious block. A **source scope** is a
numbered MIR scope with a parent relation. A **span chain** begins with the
span attached to a scope, statement, or terminator and follows expansion
parents to a root. A **ledger** counts visited and emitted entities for each
body. **Complete** means the explicitly declared v2 SITE, CFG, and SCOPE_TRACE
domains are structurally closed under this grammar; it does not assert that
rustc actually produced the rows.

The existing v1 SITE capability recognizes only exact-root, projection-free
direct-local Copy/Move use sites. V2 reuses its INPUT, SOURCE, BODY, SITE and
SITE_LEDGER frames byte-for-byte and checks that each SITE joins a v2 Assign
statement and its depth-zero exact root span. No optional v1 frame can confer
v2 authority. The distinct `LCPGRF2\0` major version is deliberately
incompatible with the v1 decoder.

The driver must independently witness the ordered `tcx.hir_body_owners()`
roster, `is_mir_available` for every owner, `mir_built` with `MirPhase::Built`,
every visited row/counter, exact source snapshot and full compiler exit. This
profile excludes non-HIR-owner/compiler-generated bodies, promoted MIR, and
analysis/runtime MIR. An unavailable owner, later phase, unknown pinned enum
variant, exhausted cap, cancellation, or compiler failure prevents COMMIT.
The wire codec cannot authenticate that witness; an accepted producer receipt
and full-compile supervisor remain mandatory. In particular, a declared
`FnDef` hash names a declaration only, not a resolved runtime callee or
generic instantiation.

## Exact byte grammar

Every multi-byte integer is unsigned little-endian unless a field is a raw
16-byte hash or value. `u32::MAX` is the only absent-ID sentinel. All present
cross-reference IDs must join an existing row in the same canonical unit;
observed local IDs in SITE are not cross-reference keys in this profile.
The 96-byte envelope
contains magic `LCPGRF2\0`, major `u16=2`, minor `u16=0`, header length
`u32=96`, payload length `u64`, frame count `u32`, zero reserved `u32`, the
SHA-256 payload digest, and the 32-byte unit-identity digest. A frame contains
`tag:u16`, `flags:u16=1`, `payload_len:u32`, then exactly that many payload
bytes. The v1 source-manifest and unit-identity digest domains are retained
for identical INPUT/SOURCE frames; the v2 payload hash covers *all* frames,
including the terminal COMMIT. A digest detects byte corruption, not a
malicious producer.

The complete-v2 profile requires the following frame order. Repeated rows
within a tag use the canonical keys below. Unknown required tags, flags,
domains, revisions, lengths, reserved bits, or an out-of-order COMMIT reject.
Minor zero allows no optional extensions.

| Tag | Frame | Payload bytes | Key and required meaning |
|---:|---|---:|---|
| 1 | INPUT | variable, unchanged v1 | Kind and ordinal; all required unit inputs. |
| 2 | SOURCE | variable, unchanged v1 | Exactly one trusted source in the first profile. |
| 3 | BODY | variable, unchanged v1 | Canonically remapped opaque body identity. |
| 4 | SITE | 44, unchanged v1 | `(body,block,statement,operand)`; exact-root Copy/Move. |
| 5 | SITE_LEDGER | 32, unchanged v1 | One complete SITE count per BODY. |
| 7 | DOMAIN | 16 | Exactly three sorted rows: `(1,SITE)`, `(2,CFG)`, `(3,SCOPE_TRACE)`; each revision/status 1, reserved 0, and exact entity count. |
| 8 | SCOPE | 16 | `body:u32,scope:u32,parent:u32,flags:u16,reserved:u16`; flag bit 0 is `inlined`. |
| 9 | BLOCK | 16 | `body:u32,block:u32,statement_count:u32,is_cleanup:u8,reserved:[u8;3]`. |
| 10 | STATEMENT | 20 | `body:u32,block:u32,index:u32,kind:u16,reserved:u16,source_scope:u32`. |
| 11 | TERMINATOR | 44 | `body:u32,block:u32,kind:u16,term_flags:u16,source_scope:u32,call_class:u8,unwind_action:u8,assert_expected:u8,switch_type:u8,switch_bits:u8,reserved:[u8;3],declared_hash:[u8;16],observed_target_count:u32`. |
| 12 | EDGE | 36 | `body:u32,from:u32,ordinal:u32,target:u32,role:u16,flags:u16,switch_value:[u8;16]`. |
| 13 | SPAN_CHAIN | 40 plus label | `body:u32,owner_kind:u8,span_state:u8,depth:u16,primary:u32,secondary:u32,source_id:u32,start:u64,end:u64,expansion_kind:u16,label_len:u16,label`. |
| 14 | CONTROL_LEDGER | 104 | `body:u32,profile_id:u16=1,status:u16=1`, then six visited/emitted `u64` pairs. |
| 6 | COMMIT | 176 | Unit and source digests, exit `u32=0`, Complete `u16=1`, zero reserved `u16`, then thirteen `u64` frame counts. Strictly final. |

The thirteen COMMIT counts are INPUT, SOURCE, BODY, SITE, SITE_LEDGER, DOMAIN,
SCOPE, BLOCK, STATEMENT, TERMINATOR, EDGE, SPAN_CHAIN, CONTROL_LEDGER. The
DOMAIN entity counts are SITE rows, all four CFG row kinds, and the two
SCOPE_TRACE row kinds respectively. Absence of any required v2 domain rejects;
the phrase “absence means no claim” applies to v1 or a future explicitly
different partial profile, never to Complete v2.

The canonical order after v1 source/body remapping is scope `(body,scope)`,
block `(body,block)`, statement `(body,block,index)`, terminator
`(body,block)`, edge `(body,from,ordinal)`, span
`(body,owner_kind,primary,secondary,depth)`, and control ledger `(body)`.
Duplicate keys, gaps, dangling references and differing bytes for equivalent
row sets reject. Inline assembly's ordered target list is semantic input:
each label operand's `target_index` identifies its list position; the
fallthrough position has no label operand. Canonicalization can permute
physical frame insertion order but must preserve those semantic positions.

## Typed control semantics

The statement IDs 1–12 are Assign, FakeRead, SetDiscriminant, StorageLive,
StorageDead, PlaceMention, AscribeUserType, Coverage, Intrinsic,
ConstEvalCounter, Nop, and BackwardIncompatibleDropHint. They identify kind,
not arbitrary statement payload semantics. Terminator IDs 1–15 are Goto,
SwitchInt, UnwindResume, UnwindTerminate, Return, Unreachable, Drop, Call,
TailCall, Assert, Yield, CoroutineDrop, FalseEdge, FalseUnwind, and InlineAsm.
Unknown variants on another compiler pin cannot be silently mapped to one of
these IDs.

`TERM_FLAGS` bits 0–3 record inline-assembly fallthrough, NakedAsm, NORETURN,
and MAY_UNWIND; bit 4 records Drop `replace` for diagnostics. Other bits
reject. An ordinary asm without NakedAsm/NORETURN has target-zero fallthrough;
a naked or noreturn asm has label targets only. When MAY_UNWIND is absent, the
observed action is Unreachable and no cleanup edge is allowed. The
`unwind_action` registry is 0 NotApplicable, 1 Continue, 2 Unreachable, 3
TerminateAbi, 4 TerminateInCleanup, and 5 Cleanup. Only Cleanup has an in-body
unwind edge. FalseUnwind's cleanup edge is explicitly imaginary. Call class
0 is not a call, 1 declared FnDef, 2 indirect, and 3 unknown operand; only
class 1 carries the observed 16-byte declaration hash. Assert expected is 0
or 1 only for Assert, otherwise 2.

Switch type 0 is NotSwitch; 1 Bool (width 1), 2 Char (width 32), 3 signed
integer, and 4 unsigned integer. Integer widths are observed 8, 16, 32, 64
or 128 bits. A SwitchValue stores its raw low-width `u128` bit pattern in
little-endian bytes with *zero* high bits; for example, `-1i8` is `ff`
followed by fifteen zero bytes, not a sign-extended `u128`. Bool permits only
0 or 1, and Char only Unicode scalar values. Values are unique and sorted
by raw numeric value; the single otherwise edge follows all cases. All
non-SwitchValue edges have zero value bytes.

The encoder validates canonical EDGE ordinals against the following role order,
except that inline-assembly target ordinal is the observed semantic list
position. A target may be shared by several distinct roles/cases.

| Terminator | Required or conditional ordered roles | Observed non-unwind target count |
|---|---|---|
| Goto | Goto | 1 |
| SwitchInt | zero or more SwitchValue, then SwitchOtherwise | case count + 1 |
| Drop | DropNormal, optional DropCleanup, optional DropAsyncDrop | 1 + async-drop presence |
| Call | optional CallReturn, optional CallCleanup | return-target presence |
| Assert | AssertSuccess, optional AssertCleanup | 1 |
| Yield | YieldResume, optional YieldDrop | 1 + drop-target presence |
| FalseEdge | FalseReal, FalseImaginary | 2 |
| FalseUnwind | FalseReal, optional FalseUnwindImaginary | 1 |
| InlineAsm | ordered InlineAsmFallthrough/InlineAsmLabelTarget, optional InlineAsmCleanup | target-list length |
| Return, UnwindResume, UnwindTerminate, Unreachable, TailCall, CoroutineDrop | none | 0 |

The count in TERMINATOR is independently observed from MIR fields and cannot
be reconstructed from emitted edges. That distinction catches a missing
optional Call return, Drop async-drop, Yield drop or asm label even when the
artifact's own ledger would otherwise be self-consistent. A 40-byte v2
TERMINATOR is obsolete and rejected. Cleanup here means the unwind-cleanup
roles (including FalseUnwindImaginary), not DropAsyncDrop or YieldDrop. The
codec validates the structural count and roles; the pinned producer must
independently compare its rows to the variant-specific MIR fields and target
multiset. No EDGE asserts path feasibility.

Each admitted BODY has block zero and scope zero. Scope zero is the unique
parentless root; all scope references resolve, and the parent relation is
acyclic. Every scope has one Scope span chain, and an inlined scope exactly
one InlinedCallsite chain. Every statement and terminator has one owner span
chain. `inlined_parent_scope` is omitted because pinned MIR defines it as a
derived optimization over ancestor walking, not additional evidence. Span
states 1–5 are ExactRootLocal, DummyRoot, ForeignRoot,
GeneratedNonRoot, DummyGenerated. Dummy classification takes precedence over
coordinate lookup. Only an exact local root has a source ID and checked
half-open byte interval. Nonroot frames have nonzero expansion kind and a
successive parent; only the final frame is root. Macro diagnostic labels are
not stable identity. The wire codec checks chain shape; only the producer can
witness that its iterative `parent_callsite()` traversal matches rustc.

Every v1 SITE joins an existing Assign STATEMENT at identical body/block/
statement coordinates and an exact-local depth-zero span with identical
source ID and interval. No source-text search or approximate coordinate
join substitutes for this relation. The control ledger's six visited/emitted
pairs are scopes, blocks, statements, terminators, edges, and span frames.
For each body, both values equal actual row cardinality. Statements equal
the sum of its BLOCK.statement_count values, and terminators equal block
count. The v1 SITE ledger and DOMAIN(1) account for SITE separately. A
zero-body artifact is possible only when the producer witnesses an empty
HIR-owner roster; a present BODY cannot have zero blocks or scopes.

## Bounds, failure behavior, and implementation strategy

The first qualified caller profile caps artifact bytes at 128 MiB, trusted
source bytes at 4 MiB, bodies at 4,096, blocks/terminators at 32,768 each,
statements/edges at 262,144 each, scopes at 65,536, span frames at 524,288,
SITE rows at 16,384, all frames at 1,300,000, span depth at 256, a label at
256 bytes and all span labels at 16 MiB. It admits no minor-zero extension.
Callers may set tighter caps; there is no unbounded default. Every length,
counter, frame offset and allocation is checked; a cap failure returns a
typed error and no Complete artifact. These caps do not promise that every
Rust project fits.

The conservative admitted peak-memory calculation includes input, parsed
owned rows, canonical copies, sorting/remapping vectors, output, the v1
compatibility bridge, and trusted source bytes. Let `A` be the artifact cap,
`R` the sum of admitted actual owned-vector capacities multiplied by element
sizes plus variable-value capacities, `F` the frame cap for the artifact,
and `S` the trusted-source cap. The admitted calculation is:

```math
M = 3A + 4R + 32F + S + 64\,\mathrm{MiB} \leq 1\,\mathrm{GiB}.
```

The additive v2 implementation uses the existing v1 encoder to obtain the
exact canonical INPUT/SOURCE/BODY/SITE/SITE_LEDGER prefix. It appends required
v2 rows and a new COMMIT; it never forks the v1 layout code. V2 decoding
preflights frame offsets, reconstructs a bounded synthetic v1 envelope from
the unchanged prefix, invokes the existing v1 decoder for all v1 rules,
checks v2 row relations, then requires byte-for-byte re-encoding equality.
The synthetic v1 envelope is an internal validation device, not a claim that
a v1 artifact was published. Sorting uses the crate's iterative heapsort;
validation and teardown do not recurse over row or span depth. The 64 KiB
worker test covers a 256-frame ancestry and rejection teardown, not rustc's
internal stack or any later graph join.

## Formal-to-executable evidence ledger

The [Rocq control model](../../../formal/rocq/RustFactsControl.v) proves the
admission implications, exact finite statement/target/cleanup counts, finite
span-depth sequence and permutation-invariant canonical membership. The
[TLA+ wire-publication model](../../../formal/tla/RustFactsControlPublication.tla)
exhaustively checks its finite Boolean-gate state space for fail-closed
return safety. The [bounded verifier](../scripts/verify_control_formal.sh)
runs `coqc`, `coqchk`, and TLC; extracts every `PROPERTY` annotation; and
requires both a Rust property test and a production function anchor. It
rejects missing or extra C0–C9 Rust property names. This is a mechanical
coverage ledger, not a proof that Rust code refines either model. Negative
mutants and independent bytes provide additional, distinct evidence.

| ID | Model claim | Generated/property test | Production anchor | Negative witness |
|---|---|---|---|---|
| C0 | v2 header and three domains required | `prop_c0_version_domains` | `control::decode` | wrong major/domain revision or absent domain |
| C1 | admitted identity bound | `prop_c1_identity` | v1 bridge and `synthetic_v1` | changed trusted source bytes |
| C2 | canonical IDs unique; remapping stable | `prop_c2_roster_remap` | `canonicalize` | duplicate/dangling BODY or SOURCE ID |
| C3 | scope tree guard required | `prop_c3_scopes` | `validate` | root parent/cycle or missing scope zero |
| C4 | statement partition sum and SITE join | `prop_c4_partition_site` | `validate_site_join` | SITE at non-Assign or wrong span |
| C5 | typed target count plus separate cleanup | `prop_c5_edges` | `check_edges` | omitted/mutated target count or role |
| C6 | finite contiguous span depths | `prop_c6_span_chains` | `validate_spans` | gap/missing root/wrong state |
| C7 | visited = emitted = rows | `prop_c7_ledgers` | `validate` | changed count |
| C8 | canonical membership independent of row insertion order | `prop_c8_permutation_bytes` | `canonicalize` | duplicate key or semantic ordinal reorder |
| C9 | partial validation cannot return Complete | `prop_c9_fail_closed_partial` | `encode`/`decode` | failed gate or truncated COMMIT |

The model's C2 roster Boolean is a *producer obligation*: the wire validates
only the bijection among rows it receives. Full compiler-roster coverage must
be witnessed by T4a2. Likewise C6's actual rustc expansion ancestry and C5's
actual MIR target fields require pinned producer fixtures. C9 here checks
*wire return* safety only. Full-compile publication safety belongs to the
driver task and is not falsely marked proved by this wire module. The
independent v2 byte golden has digest
`dce2f5bc7c26f6d66b368ca8d58b57367a7f1009d8a78493786c4f5c27dadf47`;
the v1 whole-file golden remains
`a1d939d88f06cbcc90935a410969c15b4c2837d480be42f7814fba89fbd2721c`.

Run the formal checker and offline Rust tests from the libcpg worktree:

```bash
rust-facts/wire/scripts/verify_control_formal.sh
cargo test --offline --manifest-path rust-facts/wire/Cargo.toml
cargo clippy --offline --manifest-path rust-facts/wire/Cargo.toml --all-targets -- -D warnings
```

The formal script creates and removes disk-backed `/var/tmp` scratch. Build
commands should use a task-specific disk-backed `CARGO_TARGET_DIR` and remove
it after qualification. When another development process is active, resource
limits and nonparallel execution must be selected before a maximum-cap run.
Separate 64 KiB worker qualification runs at the statement, edge, and span
caps passed under a 1 GiB cgroup with measured maximum RSS of approximately
236 MiB, 200 MiB, and 228 MiB respectively. Those are per-domain runs, not
a claim that all independent maxima fit simultaneously.
