# Pinned rustc built-MIR facts: libcpg feasibility result

Status: empirical feasibility result for pgmcp task
`vinary-g5-rustfacts-t1a-supported-compiler-feasibility` (7656), 2026-09-28.
This is not the provider architecture decision, portable schema, production
driver, or a claim of compiler-equivalent borrow checking.

## Question and result

Can a pinned compiler supply one typed fact that demonstrably improves one
existing libcpg query without creating a second parser or code-property graph?
Yes, for a narrow, build-qualified relation: a built Mid-level Intermediate
Representation (MIR) operand is `Copy(place)` or `Move(place)` at a particular
source site. The prototype obtains this through compiler APIs, not textual MIR.
For a valid `CopyNominal` example, libcpg currently emits
`UnknownCopySemantics`, a possible move edge, and a qualified
`UseAfterMove` finding. The compiler emits `Copy` operands at the exact two
source byte ranges involved. An opt-in, uniquely reconciled site fact could
remove that *particular* false-positive move edge and finding; no production
reconciliation has yet been implemented.

This result is evidence of feasibility, not of completeness. A `Move` operand
can transfer a temporary even when its underlying user type is `Copy`; it
must not be promoted into a type-wide `!Copy` judgment. Conversely, absence
of a `Copy` row is not evidence of a move.

## Existing authority and named consumer

libcpg [ADR-0071](../design/0071-stack-safe-place-capability-analysis.md)
explicitly lacks rustc MIR, trait-solver, and borrow-checker facts. Its
`place_capability_graph(cpg, function)` derives a place-capability graph (PCG)
from existing code-property graph (CPG) nodes. In
`src/analysis/place_capability.rs`, nominal `Copy` semantics are
`Unknown`; a syntax-level ownership operation then produces a possible
`Move` edge and `PcgIssue::UnknownCopySemantics`. `borrow_check` consumes
that edge and can emit a qualified `UseAfterMove` finding.

The first proposed consumer is **site-specific move/copy reconciliation** in
this existing query. For a complete, successful pinned compilation, a
uniquely matched compiler `Copy` at a represented source operation would
prevent the corresponding PCG move edge and remove its dependent advisory
finding. The CPG's `NodeId`, data-flow witness, and function scope remain
authoritative for libcpg; compiler-local identifiers are only evidence keys.
Unmatched, ambiguous, macro-generated, or incomplete evidence leaves the
current advisory result intact. It must not silently suppress warnings.

| Fixture and site | Current libcpg result | Pinned compiler result | Expected opt-in result |
| --- | --- | --- | --- |
| `copy_after_bind`, `source` in assignment, bytes `[240,246)` | `UnknownCopySemantics`; possible `Move` from parameter; qualified later `UseAfterMove` | Built MIR `Copy(_1)` at `[240,246)`; later `Copy(_1)` at `[265,271)` | Remove only the reconciled move edge and dependent finding; preserve unrelated findings |
| `move_once`, `source` in a call, bytes `[359,365)` in the positive fixture | Conservative move behavior is appropriate | Built MIR `Move(_1)` at `[359,365)` | Do not suppress |
| `move_after_bind`, invalid source in separate negative fixture | Possible `Move` and qualified `UseAfterMove` at `[377,383)` and `[402,408)` | rustc JSON diagnostic `E0382` identifies the same move and later use | Do not suppress; diagnostic corroborates invalidity but is not the general fact source |

The positive fixture is byte-identical through `copy_after_bind` to the
mixed positive/negative file used for the libcpg baseline, so the named spans
refer to the same text. libcpg reports zero-based lines while rustc displays
one-based lines; byte offsets, not displayed line numbers, are the proposed
first join coordinate. The baseline used libcpg commit
`6f774c18cb7cb498bfff9338f1084860113daaf2` and the Tree-sitter Rust
frontend. The mixed invalid file is parseable by libcpg but rejected by rustc;
no successful-compilation facts should be inferred from it.
An additional direct libcpg run on the exact valid compiler fixture reproduced
the same `UnknownCopySemantics`, possible move, qualified `UseAfterMove`, and
byte ranges, so the comparison does not depend on prefix equivalence alone.

## Compiler acquisition, phase, and observed semantics

The tested compiler is `nightly-2026-09-03`,
`rustc 1.100.0-nightly`, commit
`2e2b193f8ada105f27608b7be81c293e0d7292cb`, target
`x86_64-unknown-linux-gnu`, LLVM 23.1.1. The `rustc-dev` and
`llvm-tools` components were installed for that pinned toolchain. The probe
uses the unstable `rustc_private` crates `rustc_driver`,
`rustc_interface`, and `rustc_middle`. Its
`rustc_driver::Callbacks::after_expansion` callback iterates HIR body owners,
queries `tcx.mir_built(def_id)`, and inspects typed `Rvalue::Use` and
`Rvalue::Aggregate` operands. The observed body phase is `Built`.

Calling `mir_built(...).borrow()` from `after_analysis` panicked because
that value had already been stolen by the compiler pipeline. A first
`after_expansion` attempt over all `mir_keys` reached a synthesized tuple
constructor and triggered an internal compiler error; restricting this
minimal probe to `hir_body_owners` made its known-answer fixtures pass.
Neither failure is a production-support guarantee. The future driver must
pin the API, test broader crate families and failure modes, and report
incomplete results on compiler failure. It must not parse `--emit=mir`
output: the Rust Compiler Development Guide describes that text as
human-oriented and unstable.

Crucially, rows printed inside `after_expansion` are **provisional**: the
borrow checker and later compilation phases have not yet accepted the crate.
The callback must return `Compilation::Continue` and the outer process must
finish successfully before any row can be admitted as compiler-derived
evidence. A research version returning `Compilation::Stop` exited zero even
for the `E0382` negative fixture; using that exit as authority would be
unsound. With `Continue`, the valid fixture exits zero and the mixed invalid
fixture prints provisional rows but exits 101 with `E0382`. A production
provider must keep rows uncommitted until the complete pinned compilation
unit succeeds, then atomically publish them with its source/configuration
identity. No partial stdout stream or callback-local success flag suffices.

These are generic, pre-monomorphization body facts. In
`duplicate_bounded<T: Copy>`, both uses of the `T` parameter are `Copy`;
in `move_unbounded<T>`, its return use is `Move`. The probe does not
establish behavior for every later monomorphized instance or codegen path.
This distinction must be a row-level semantic qualifier, not an implied
property of the whole package.

## Minimal portable relation, not a frozen schema

The smallest useful experimental row is:

| Field | Meaning and constraint |
| --- | --- |
| Compilation identity | Exact rustc commit, target, crate target/configuration, and source snapshot; never inferred from a file path alone |
| Body identity | Compiler `DefPathHash` plus human-readable definition path, scoped to that compilation; neither a globally permanent symbol ID nor a replacement CPG node |
| Phase and location | `Built` MIR; basic-block, statement, and operand indexes, valid only within the identified build/body |
| Relation | Explicit `copy` or `move`; no default relation for omitted operands |
| Compiler place | Local and projection data if exposed; compiler-local indices never exported as cross-build authority |
| Source anchor | Remapped/real file identity, source snapshot hash, half-open byte range, and expansion context; macro ancestry or ambiguity must remain explicit |
| Completeness | Domain coverage and process outcome; this prototype extracts only `Use` and `Aggregate`, not all operands or terminators |

The probe observed `DefPathHash` and a stable MIR location for the same
fixture over two repeated invocations with byte-identical output. This is
**within-build repeatability**, not cross-compiler or cross-edit stability.
An independently hashed source blob and exact build/configuration must guard
any libcpg join. A candidate join requires the same source snapshot, root
expansion context, unique function/body correspondence, exact operation byte
range, and compatible operation role; no unique match means `unavailable`.

Macro source anchors need more work. A macro's source argument produced a
root-context `Copy` at `[236,242)`, while its generated local use had a
non-root context and a span in the macro definition `[145,150)`.
The latter cannot safely be joined to an ordinary source operation by bytes
alone. Even the root-context argument needs a unique CPG operation witness.

## Reproduction

This fixture gives the source ranges shown above. Save it as
`comparison_positive.rs` and compile it as a library:

```rust
#[derive(Clone, Copy)]
pub struct CopyNominal(pub u32);

pub struct MoveNominal(pub String);

fn consume_copy(_: CopyNominal) {}
fn consume_move(_: MoveNominal) {}

pub fn copy_after_bind(source: CopyNominal) {
    let moved: CopyNominal = source;
    consume_copy(source);
    consume_copy(moved);
}

pub fn move_once(source: MoveNominal) {
    consume_move(source);
}
```

The research probe below deliberately covers only one operand family. Save
it as `typed_probe.rs`:

```rust
#![feature(rustc_private)]

extern crate rustc_driver;
extern crate rustc_interface;
extern crate rustc_middle;

use rustc_driver::{Callbacks, Compilation, run_compiler};
use rustc_interface::interface::Compiler;
use rustc_middle::mir::{Operand, Rvalue, StatementKind};
use rustc_middle::ty::TyCtxt;

struct FactProbe;

impl Callbacks for FactProbe {
    fn after_expansion<'tcx>(&mut self, _compiler: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        for def_id in tcx.hir_body_owners() {
            let body = tcx.mir_built(def_id).borrow();
            let def_path = tcx.def_path_str(def_id.to_def_id());
            let def_hash = tcx.def_path_hash(def_id.to_def_id());
            eprintln!("BODY\t{def_path}\t{def_hash:?}\t{:?}", body.phase);
            for (bb, block) in body.basic_blocks.iter_enumerated() {
                for (statement_index, statement) in block.statements.iter().enumerate() {
                    if let StatementKind::Assign(assign) = &statement.kind {
                        let operands: Vec<&Operand<'_>> = match &assign.1 {
                            Rvalue::Use(operand, _) => vec![operand],
                            Rvalue::Aggregate(_, operands) => operands.iter().collect(),
                            _ => Vec::new(),
                        };
                        for (operand_index, operand) in operands.iter().enumerate() {
                            let (kind, place) = match operand {
                                Operand::Copy(place) => ("copy", place),
                                Operand::Move(place) => ("move", place),
                                _ => continue,
                            };
                            let span = statement.source_info.span;
                            let source_file = tcx.sess.source_map().lookup_source_file(span.lo());
                            let local_lo = span.lo().0 - source_file.start_pos.0;
                            let local_hi = span.hi().0 - source_file.start_pos.0;
                            eprintln!(
                                "FACT\t{def_path}\t{def_hash:?}\t{bb:?}:{statement_index}:{operand_index}\t{kind}\t{place:?}\t{:?}\t{local_lo}:{local_hi}\troot={}\t{span:?}",
                                source_file.name,
                                span.ctxt().is_root(),
                            );
                        }
                    }
                }
            }
        }
        Compilation::Continue
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    run_compiler(&args, &mut FactProbe);
}
```

With the exact toolchain and components installed, run:

```sh
rustc +nightly-2026-09-03 typed_probe.rs -o typed_probe -C prefer-dynamic
rustup run nightly-2026-09-03 ./typed_probe --crate-type lib --edition 2024 --emit metadata comparison_positive.rs -o comparison_positive.rmeta
```

The `rustup run` wrapper supplies the pinned compiler's shared-library path.
Two repeated full-compilation runs yielded identical 4,327-byte probe output. The decisive
rows had `copy_after_bind` `copy _1` at `[240,246)` and `[265,271)`,
and `move_once` `move _1` at `[359,365)`. On this tiny fixture, a
resource-scoped full-compilation run measured 0.03 s wall time and 91,520 KiB maximum resident
set; these numbers are observations, not production sizing guarantees.

The separate invalid negative control is:

```rust
pub struct MoveNominal(pub String);
fn consume_move(_: MoveNominal) {}
pub fn move_after_bind(source: MoveNominal) {
    let moved: MoveNominal = source;
    consume_move(source);
    consume_move(moved);
}
```

Its moved-again use must remain a compiler error. The mixed baseline fixture
placed the corresponding move and use at `[377,383)` and `[402,408)`;
rustc's JSON `E0382` spans matched both. A diagnostic-only provider would
miss valid `Copy` sites and therefore cannot replace the typed relation.
The same full-compilation probe emits provisional `Move` rows at those spans
and then exits nonzero; its rows must be discarded as authoritative output.

## Placement, resource, and trust consequences

| Placement | Benefit | Cost or boundary | Feasibility disposition |
| --- | --- | --- | --- |
| Optional libcpg companion crate/executable | Consumer, fixtures, and precision test stay near the affected query | Must isolate `rustc_private` from libcpg's stable public API and default build | Plausible leading option, not selected by this task |
| Separate out-of-tree executable | Toolchain churn and crashes are isolated from libcpg releases | Versioned transport, source identity, and reconciliation still required | Plausible alternative |
| Embed compiler-private types in libcpg core | Direct in-process access | Couples neutral libcpg API/build to one unstable nightly and failure domain | Reject |
| Parse textual MIR | Apparently simple transport | Human-oriented unstable formatting; loses typed/source and completeness guarantees | Reject |
| Rust JSON diagnostics alone | Supported machine-readable invalidity evidence | Silence on valid `Copy` sites; cannot prove coverage | Supplement only |

The actual owner and compatibility policy belong to the following authority
ADR task. A provider must run with explicit wall time, memory, CPU, task,
output-row, and byte limits; the experiment used a 10-second timeout, 2 GiB
memory limit, 100% CPU quota, and 64-task cap. Prototype-owned iteration is
loop-based and has no source-depth recursive walk. This does **not** certify
rustc's internal stack behavior. Timeout, crash, out-of-memory, stack
overflow, incomplete extraction, and source mismatch all yield explicit
`incomplete` or `unavailable` evidence, never a negative semantic verdict.

## Unsupported claims and follow-on gates

This task did not extract every operand form, call terminator, projection,
drop, unwind, borrow region, trait resolution, async state, or monomorphized
instance. It did not test build scripts, proc macros, feature/cfg matrices,
incremental compilation, dependency crates, or broad workspace scale. The
source-span join is evidenced for a small root-context fixture only.
Therefore this result authorizes a narrow authority/compatibility decision
and later site-fact vertical slice, not a general Rust semantic-fact schema
or an exact borrow-checker claim. The independent pgmcp auditor gate must
review this result before dependent tasks proceed.

There is a downstream planning inconsistency to resolve explicitly in pgmcp:
the demonstrated first query needs place-transfer extraction and
reconciliation, while the current first-precision-slice task text names only
MIR control-flow facts and their reconciliation. The existing broad consumer
inventory also waits for unrelated fact families. This feasibility result
does not silently amend those dependencies or authorize implementation under
the wrong consumer contract.

## Sources

- [Rust Compiler Development Guide: `rustc_driver` and callbacks](https://rustc-dev-guide.rust-lang.org/rustc-driver/intro.html).
- [Rust Compiler Development Guide: MIR and human-oriented textual output](https://rustc-dev-guide.rust-lang.org/mir/index.html).
- [Rust Compiler Development Guide: MIR passes and phases](https://rustc-dev-guide.rust-lang.org/mir/passes.html).
- [Rust Unstable Book: `rustc_private` compiler-development components](https://doc.rust-lang.org/unstable-book/language-features/rustc-private.html).
- [rustc JSON diagnostics](https://doc.rust-lang.org/rustc/json.html).
- [rustc API: typed `Operand::Copy` and `Operand::Move`](https://doc.rust-lang.org/nightly/nightly-rustc/rustc_middle/mir/enum.Operand.html).
