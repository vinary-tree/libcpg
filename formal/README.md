# Formal verification

The formal tree contains executable and deductive models for semantic boundaries
whose failure could turn an advisory libcpg result into an unsound compiler or
security claim. Formal artifacts specify the design before production code is
written; implementation tests then refine each model invariant.

## Required Rust control-fact wire capability

[`RustFactsControl.v`](rocq/RustFactsControl.v) models the LCPG-RustFacts v2
control-wire admission boundary. It proves that Complete requires the required
version/domains, identity, row/roster guard, scope and SITE guards, typed
edges, closed spans, exact ledgers, and canonical uniqueness. Its independent
arithmetic lemmas establish the statement-count sum, per-terminator observed
target cardinality with a separate optional unwind-cleanup edge, finite
contiguous span depths, and insertion-order-independent canonical membership.
These are model theorems, not a claim that rustc emitted any particular row or
that Rust implements the model without error.

[`RustFactsControlPublication.tla`](tla/RustFactsControlPublication.tla)
separately models the finite wire-return protocol: preflight, row validation,
final COMMIT sealing, return, and rejection. TLC exhaustively checks all 128
initial validation-gate combinations and their reachable states for the C9
wire invariant: no partial or rejected attempt returns Complete. It does not
model compiler completion or filesystem durability.

The [wire verifier](../rust-facts/wire/scripts/verify_control_formal.sh) runs
`coqc`, `coqchk`, and TLC in self-cleaning disk-backed scratch, then extracts every
C0–C9 `PROPERTY` annotation and requires its named Rust property test and
production anchor. The [v2 interchange contract and evidence
ledger](../rust-facts/wire/docs/control-v2.md) identifies the negative mutants,
independent byte golden, resource caps, and trust boundary. C2's full
compiler-roster witness, C5's actual MIR fields, C6's actual span ancestry,
and the full-compile publication gate remain producer/driver refinement
obligations. Finite or deductive proof over this model does not automatically
verify the Rust program or its machine-resource bounds.

## Pinned Rust first-site Copy/Move facts

The narrow Rust-fact producer extends the earlier zero-eligible structural
gate with a compiler-backed, projection-free direct-local SITE relation.
[`RustFactsReceipt.v`](rocq/RustFactsReceipt.v) models the 144-byte producer
receipt that precedes a published fact artifact. It proves, for an arbitrary
digest function, that the executable check accepts exactly the valid receipts
(R0), that an encoded receipt is accepted (R1), that acceptance binds the
worker, source, wire and unit fields (R2), and that any failed field or
out-of-bound wire length is refused (R3, R4). Each invariant names its Rust
property test; `rust-facts/wire/scripts/verify_receipt_formal.sh` checks the
mapping and runs `coqc` and `coqchk`.

[`RustFactsIngest.v`](rocq/RustFactsIngest.v) models how libcpg admits a
published fact file. A carrier of facts exists exactly when the receipt was
accepted, the wire rows decoded, and every row is a Copy or Move at a
non-empty range inside the source (I0); any failed gate yields no carrier
(I1); the carrier holds exactly the decoded rows (I2), each typed and in
bounds (I3); and a carrier requires an accepted receipt, which binds it to
the caller's source bytes (I4). `scripts/verify-rust-facts-formal.sh` checks
each invariant against its same-named property test in `src/rustfacts/tests.rs`.

[`RustFactsSiteJoin.v`](rocq/RustFactsSiteJoin.v) models the join of compiler
site facts to graph operand nodes. A fact and a node are matched only when
they carry the same byte range and that range occurs exactly once on each
side. The model proves the match is a partial one-to-one map (J1, J2), does
not depend on row or node order (J3), can only lose pairs when a colliding
row or node is added (J4), pairs only members with the exact same key (J0),
and is empty when the facts describe another source text (J5).

[`RustFactsPcgRefinement.v`](rocq/RustFactsPcgRefinement.v) models how matched
compiler Copy facts refine the place-capability graph. Refinement only removes
relations and issues (P0); every removed relation is a move whose operand
carries a Copy fact (P1); without Copy facts nothing changes (P2); a surviving
move keeps its issue, so a qualified finding stays qualified (P3); borrow
relations are never removed (P4); and an issue is removed only together with
the last move it concerns (P5).

[`RustFactsControlSummary.v`](rocq/RustFactsControlSummary.v) models the
per-function summary of compiler control facts. Each count equals the number
of terminators with the property (K0); a "cannot unwind" summary implies no
terminator enters cleanup or lets an unwind leave the body (K1) and any such
terminator is reported (K2); the four call-class counts add up to the number
of terminators (K3); the summary ignores terminator order (K4); and a function
with no matched body has no summary (K5). The body join reuses the
unique-key rule proved in `RustFactsSiteJoin.v`.

[`RustFactsStore.v`](rocq/RustFactsStore.v) models the index from source text
to accepted facts. A lookup returns only entries of the queried text (S0) and
every inserted one (S1); inserting a present entry changes nothing (S2);
lookup results do not depend on insertion order (S3); a text with no entry
finds nothing (S4); and the store never holds an entry twice (S5).

[`RustFactsUseWire.v`](rocq/RustFactsUseWire.v) models place-use rows (uses
through a field path, and borrows). Reading back a written path returns it
(W0); the row check equals the stated rule (W1); an accepted file has
distinct keys and a repeated key is refused (W2); every ledger of an accepted
file closes and every body has one (W3); acceptance ignores row order (W4);
and a minor-0 file or a file with no ledgers is not a use file (W5).

[`RustFactsPlaceUse.v`](rocq/RustFactsPlaceUse.v) models the driver's
admission rule for place-use rows. A row is emitted exactly when the access
is source-level, the path is supported and at most eight steps, and the span
is written in the admitted source (U0); a Copy or Move of a whole local is
never a place-use row, which keeps this profile disjoint from the site
profile (U1); a compiler-made access (U2) and an unsupported or over-long
path (U3) are never emitted; after any scan visited = emitted + excluded
(U4) and the emitted count is the number of admitted candidates (U5). An
event is emitted only for a whole source variable whose span and binding
are in the admitted source (U6), and a capture only with a registered mode
and three source ranges (U7).

[`RustFactsUseJoin.v`](rocq/RustFactsUseJoin.v) models how place-use facts
reach an analysis. An admitted row has a registered access and lies inside
the source (T0); a fact paired with a syntactic move is a Copy or Move
through fields only whose expression names exactly that many fields (T1);
pairing is one-to-one on byte ranges that occur once on each side (T2); an
operand is marked copied only by a matched field Copy, never by a Move (T3);
a pair has one byte range on both sides (T4); and facts for other text pair
with nothing (T5). Disjoint paths share a prefix and then name two
different fields, so neither is a prefix of the other (T6); a use-after-move
finding is set aside only for one local of one body with disjoint paths,
never for the same place (T7); a receiver is followed by a method name and
a parenthesis (T8); and a call has at most one reported receiver mode (T9).
The removal of a move is covered by
`RustFactsPcgRefinement.v`, whose Copy predicate is arbitrary.

[`RustFactsEventWire.v`](rocq/RustFactsEventWire.v) models the storage and
drop event rows of a place-use file: reading a written event returns it
(E0); an event is accepted exactly when its kind, flag and both ranges are
valid (E1); two events never share a key (E2); a closing ledger accounts for
every candidate (E3); and no frame list is both a place-use file and an
event file (E4). A capture row is accepted exactly when its mode and its
three ranges are valid (E5), and capture rows round-trip with one closing
ledger per body (E6). Suspension rows are counted in the event ledger of
their body, so a ledger that counts only the events of a suspending body
does not close (E7). The driver's admission rules for events and captures
are U6 and U7 of `RustFactsPlaceUse.v`.

[`RustFactsLifetimes.v`](rocq/RustFactsLifetimes.v) models how events reach
an analysis: admission (L0); the four lists of a lifetime partition its
events (L1); a lifetime holds exactly the events of its binding, and
lifetimes of different bindings share none (L2); events for other text are
attached to nothing (L3).

[`RustFactsClosures.v`](rocq/RustFactsClosures.v) models captures and
suspension points on the libcpg side. An admitted capture has a registered
mode and three ranges inside the source (C0); an admitted suspension names
a body and a range inside the source (C1); a capture is attached exactly
when one closure node and one binding node were found, and attached and
compiler-only captures partition the captures (C2); a variable is in scope
across a suspension exactly when its declaration was complete before the
suspension and no reported end of its scope precedes the end of the
suspension (C3); the variables listed for a suspension are exactly the
matched variables with an event in the suspending body that satisfy that
rule (C4); and captures for other text are attached to nothing (C5).

[`RustFactsResolutionWire.v`](rocq/RustFactsResolutionWire.v) models the
call-resolution frames of the place-use file. Decoding returns exactly the
encoded rows (V0). A call row is accepted exactly when its kind, flags,
hashes and ranges agree (V1): an exact call names one definition and has
no candidates (V2), and an open call names none (V3). The candidates of a
call are numbered from zero without gaps and match its count (V4), and a
candidate without an open call is refused (V5). A type that is `Copy`
never needs dropping (V6). One ledger per body counts calls and variables
together (V7).

[`RustFactsResolution.v`](rocq/RustFactsResolution.v) models the driver's
classification. A call is excluded exactly when its span is not admitted
(D0). An exact kind needs a function item, or one selected `impl` (D1),
and the selection matters only for a trait method (D2). Candidates are
flagged complete only when every visible definition was emitted and no
limit was reached (D3). A type that cannot be decided at this compiler
phase is reported as undecided (D4). Every emitted call row obeys the wire
rules of its kind (D5).

[`RustFactsCallJoin.v`](rocq/RustFactsCallJoin.v) models the libcpg side.
When the candidate counts add up, each call gets exactly its own
candidates (G0). An exact call is answered with its one located definition
or with "elsewhere" (G1). A candidate list is called complete only when
the compiler flagged it and every candidate was located (G2). The answer
is "unknown" exactly for the kinds that name no definition (G3). The
located definition contains the name and every other containing definition
is strictly larger (G4). A variable is reported as not `Send` only on a
definite answer (G5).

[`RustFactsLoanWire.v`](rocq/RustFactsLoanWire.v) models the loan frames
of the place-use file. Decoding returns exactly the encoded rows (B0). A
loan row is accepted exactly when its kind and flags are registered and
its live extent contains its borrow expression inside the source (B1). A
non-empty range outside the live extent shares no byte with the borrow
expression (B2). Only a two-phase loan carries the activated flag (B3). A
stored-variable row is accepted exactly when its ranges and flags agree
(B4). One ledger per body counts both kinds of row (B5), and loan keys and
stored-variable keys are unique (B6).

[`RustFactsLockWire.v`](rocq/RustFactsLockWire.v) models the
lock-acquisition frames of the place-use file. Decoding returns exactly
the encoded rows (A0). A row is accepted exactly when its mode is one its
primitive has, its lock is either named with an optional declaration
range or untraced with neither, and its call is a range of the source
(A1). A mutex is never acquired shared (A2), and a lock is named exactly
when it is traced (A3). A closing ledger counts every candidate call (A4).
Rows without ledgers, which is how a file written before these frames
existed reads, hold no acquisition (A5). Acquisition keys are unique (A6).

[`RustFactsLocks.v`](rocq/RustFactsLocks.v) models the driver's lock
pass. A candidate call is emitted exactly when its span is user text and
the compiler resolved it to `Mutex::lock`, `RwLock::write` or
`RwLock::read` (R0). A lock is named only when fewer aliases than the cap
lead from the receiver to a `static` or a field (R1), and a longer chain,
or a cycle, names nothing (R2). The guard variable is the first variable
the guard is moved into (R3). Every emitted row obeys the wire rules (R4).

[`RustFactsLockOrder.v`](rocq/RustFactsLockOrder.v) models the consumer
that orders locks from those facts. It admits exactly the rows the wire
accepts (O0). A hold ends at the first move of the guard, or else at its
last drop (O1). In the ordered steps every acquire precedes its own
release (O2), and a lock released where another is acquired is not held
with it (O3). Only a lock that is a node of the graph is ordered (O4). A
guard is held at a suspension only when the compiler stores it there and
the suspension lies inside its hold (O5). Facts of another compilation
are refused (O6).

[`RustFactsLoans.v`](rocq/RustFactsLoans.v) models the driver's loan pass.
A loan is excluded exactly when it is a compiler-inserted borrow or its
expression is not user text (N0). Every point marked live ends a walk from
the borrow that enters no out-of-scope point (N1), every point at the end
of such a walk is marked live (N2), and no out-of-scope point is live
(N3). The live extent contains the borrow and every live range, and each
of its bounds is one of theirs (N4). A stored variable is emitted exactly
when its suspension and binding are user text and it is new (N5). Every
emitted loan row obeys the wire rules (N6).

[`RustFactsAuthzRefute.v`](rocq/RustFactsAuthzRefute.v) models the rule
that sets aside a missing-authorization finding whose site lies on the
true branch of a condition of the same shape as an expected guard, where
a shape names each resolved call by its definition and every other node
so that differing nodes differ. The findings set aside and those
that remain hold exactly the input findings (Z0). A finding is set aside
only when it expects a guard, every expected guard has a witness, and
every witness of every expected guard is covered at its site (Z1). A
guard with a node that cannot be compared, or with no resolved call, is
never covered (Z2). Without a
guard at the site nothing is covered (Z3). More guards at the site never
uncover a guard (Z4). A finding that expects no guard always remains
(Z5). A covered guard has exactly the shape of a guard at the site, so a
negated or otherwise different check is not accepted (Z6). An identifier
is a proved parameter only when the graph traces it to one parameter,
the compiler's variable list is complete and has exactly one variable of
that name, bound where the parameter starts, of a `Copy` plain scalar
type, in a body that declares only variables (Z7).

[`RustFactsCancellation.v`](rocq/RustFactsCancellation.v) models the list
of variables dropped when an async body is cancelled at an await. A lemma
states the list's exact content: a row exists exactly when the variable is
stored at the suspension and has a type fact, in the body that suspends
there, whose type needs or may need drop. From it: every row rests on
those two facts (Y0); a type that needs no drop is never listed (Y1);
without stored facts or without type facts nothing is listed (Y2); every
stored variable that may need drop is listed (Y3); one more fact never
removes a row (Y4).

[`RustFactsReceiverRefute.v`](rocq/RustFactsReceiverRefute.v) models the
rule that sets aside a use-after-move finding whose move was a method
call that only borrowed its receiver. The findings set aside and those
that remain hold exactly the input findings, each once and in input order
(X0). A finding is set aside only when it is a use-after-move finding,
the compiler recorded a borrow of the receiver, and the receiver is the
finding's place (X1). A missing fact, or a receiver taken by value or
copied, never refutes (X2). A finding of another kind always remains (X3).
Splitting the remaining findings again sets nothing more aside, and
without recorded receivers every finding remains (X4).

[`RustFactsLoanJoin.v`](rocq/RustFactsLoanJoin.v) models the libcpg side.
A loan is admitted exactly when the wire accepts it, unchanged (H0). A
conflicting-borrow finding is refuted exactly when the earlier borrow has
at least one loan and every one is over where the later borrow is taken
(H1), so no loan fact refutes nothing (H2), and a refuted later borrow
shares no byte with the live extent of any of those loans (H3). Splitting
findings loses and repeats none, keeps their order, and sets aside only
conflicting-borrow findings (H4). Every fact is attached or compiler-only,
never both (H5). Borrows of different fields name places neither of which
contains the other, in either order (H6).

[`RustFactsReconcile.v`](rocq/RustFactsReconcile.v) models the report of
how completely a fact file was joined. The attached facts and the two
lists of unattached facts add up to the family's facts (M0). An unattached
fact is listed as having no node exactly when no graph node has its byte
range, and as not joinable exactly when one does, never both (M1). The two
lists hold exactly the facts the join left compiler-only (M2). A family is
complete exactly when that set is empty (M3). The totals of a report are
the sums over its families (M4). A fact joined by two ranges, such as a
capture, has a node exactly when both ranges have one (M5).

[`RustFactsCallGraph.v`](rocq/RustFactsCallGraph.v) models the per-call
callee overrides built from compiler call resolutions. A call with no
attached resolution has no override and keeps the callee the graph gave it
(F0). An override says what the compiler said: a function only for exactly
one definition that is a function of the graph, outside for one definition
elsewhere, and no single function otherwise (F1). An edge only the graph's
own call graph has is the name-based reading of an overridden call, and an
edge only the overridden call graph has is a call the compiler resolved to
that function (F2). Every callee the solver composes is an edge of the
call graph it orders its work by (F3). With no overrides the call graph is
unchanged (F4). Overrides are built only for the compilation the graph's
source text belongs to (F5).

[`RustFactsChildScan.v`](rocq/RustFactsChildScan.v) models how the driver's
supervisor lists the child processes of its own process. One pass over the
per-thread child lists is stable, or observes that a thread exited during
it, or fails. A returned list always comes from a stable pass within the
bound, after only abandoned passes (Q0); passes that never stabilise within
the bound are refused, not trusted (Q1); and a failed pass ends the attempt
at once (Q2).

[`RustFactsFirstSite.tla`](tla/RustFactsFirstSite.tla) checks a finite
three-site scan for partition, supported-only rows, provisional-state
exclusion, exact ledger/row completion, and failure exclusion. The
[Rocq development](rocq/RustFactsFirstSite.v) proves the classifier and
terminal gate for arbitrary observations and models canonical rows as a
fixed-domain function of membership. It does not prove the compiler's own
MIR semantics or native-stack behavior. The
[formal-to-property ledger](../rust-facts/driver/docs/first-site-invariants.md#formal-to-property-ledger)
links every invariant to generated Rust tests, actual pinned-compiler
fixtures, and producer code. Its reproducible commands use capped Java
memory and separate proof output storage; a finite TLC pass must never be
reported as an unbounded theorem.

## Expression intermediate representation

T4.1 uses three complementary checks:

- The TLA+ ExpressionIr model exhaustively explores a bounded iterative lowering
  machine over tree, shared-subgraph, and cyclic facts. It varies every node's
  evidence mode, profile completeness, rewrite permission, and exact work/node
  cap. TLC checks postorder references, honest completion, fail-closed limits,
  and certificate soundness.
- The Rocq ExpressionIr development proves for arbitrary profiles that a public
  rewrite certificate implies complete lowering, a fully specified semantic
  profile, a pure subtree, and permission for the named rewrite law. It also
  proves the flat-tape append and limit-precedence lemmas without admitted
  assumptions.
- The Z3 expression_ir model independently refutes every Boolean combination
  in which eligibility coexists with one missing prerequisite.

Run all three with:

~~~bash
./scripts/verify-expression-ir-formal.sh
~~~

The bounded TLA+ state space is not a proof about arbitrary Rust heap sizes.
The universally quantified Rocq theorems cover the certificate boundary; Rust
example, property, differential, malformed-input, and small-stack tests cover
the refinement from typed CPG facts to the implementation.

## Expression equivalence

T4.2 formally refines T4.1's admission boundary before using Replete:

- The TLA+ model enumerates exact and alpha modes, namespace boundaries,
  fixed-point completion, forced stops, distinct resource caps, proof
  availability, and deterministic positive prefixes.
- The Rocq development proves the admitted equality laws, alpha qualification,
  replay soundness, monotone knowledge, AC permutation/multiplicity
  preservation, and nested closed-term evaluation without admitted axioms.
- The Z3 model refutes 22 forbidden states, including unreplayable positives,
  unsaturated negative conclusions, illegal AC evidence, and mismatched or
  unevaluable closed folds.

Run all three with:

~~~bash
./scripts/verify-expression-equivalence-formal.sh
~~~

The bounded TLC exploration complements rather than replaces the universal
Rocq results. Rust example, property, parser-backed, corruption, cap,
serialization, and 100,000-level small-stack tests validate the implementation
refinement.

## Semantic expression flow

T4.3 composes exact expression evidence with available and very-busy
dataflow without confusing equality with a control-flow fact:

- The TLA+ model checks 391,168 reachable combinations of proof, completion,
  availability, dominance, kill, anticipability, evaluator, and reporting
  states.
- The Rocq development proves path-transfer laws, must-fact soundness,
  PRE/CSE prerequisites, four-way semantic-diff classification, evidence
  consistency, and CPG immutability.
- The Z3 model refutes twenty-four forbidden states, including availability
  without dominance, intervening kills, decisive evidence hidden by limits,
  proof/evaluator contradictions, and noncanonical public pairs.

Run all three with:

~~~bash
./scripts/verify-semantic-expression-flow-formal.sh
~~~

The implementation refinement uses deterministic heap work queues and flat
expression/proof tapes. It reports advisory candidates and additive semantic
diff evidence; it never mutates the CPG or changes the legacy structural-diff
taxonomy.

## Datalog, e-graph, and CPG responsibility boundary

T4.4 formally fixes the one-way evidence and dependency boundary before
semantic equality becomes a caller-owned Datalog EDB relation:

- The TLA+ model exhaustively varies proof replay, equality/Datalog completion,
  stable/canonical identity, and attempted shared-state, reverse-dependency,
  embedded-runtime, tuple-authority, and internal-ID violations.
- The Rocq development proves that exported positives require proofs, negatives
  require both fixed points, completion is honest, every architecture shortcut
  is rejected, public pairs are canonical, and owned export preserves its CPG
  and semantic-report inputs.
- The Z3 model refutes twenty forbidden publication, absence, completion,
  dependency, authority, identity-leak, and mutation states.

Run all three with:

~~~bash
./scripts/verify-responsibility-boundary-formal.sh
~~~

The intended implementation copies stable source identities and explicit
completion into owned canonical fact rows. It shares no mutable Replete or
Datalog engine state, exposes no engine-local IDs, and gives no Datalog tuple
the authority of an independently replayed equality proof.
