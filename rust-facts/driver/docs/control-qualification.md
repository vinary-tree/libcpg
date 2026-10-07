# Built-MIR control v2: independent adversarial qualification

This document is the verification ledger for the isolated T4a3 libcpg source task. The [producer contract](control-driver.md), [colored end-to-end flow](control-driver-flow.svg), [versioned wire contract](../../wire/docs/control-v2.md), and [driver source-authority contract](../README.md) define the implementation being qualified. The intended decision is narrow: whether the pinned one-file `--publish-control` producer faithfully observes the admitted Built-MIR controls and whether its publication gates fail closed. This is not a qualification of arbitrary Rust programs, a new automata or graph system, or post-merge G5 integration.

## Vocabulary and trust boundary

*Built MIR* is the pinned compiler's pre-optimization middle representation. An *owner* is a compiler HIR body owner with an available Built-MIR body. A *control candidate* is an in-memory v2 artifact, whereas a *Complete receipt* is the supervisor's separately validated, durable publication. An *oracle* is an observation computed without calling the production scanner or encoder. A *model invariant* is a property of the abstract TLA+ or Rocq model, not automatically a theorem about the Rust binary. A *mutation* is a deliberate perturbation used to demonstrate that a negative test catches a specific fault.

The [independent pinned-rustc callback](../tests/control_oracle.rs) runs on the same trusted compiler version but has its own callback and comparison logic. For every admitted source fixture it enumerates every body owner, stable def-path hash, source-scope parent and span state, basic-block statement count and cleanup flag, call class, unwind action, and exact successor multiset. It then decodes the producer's v2 candidate and compares those observations by stable owner key. This prevents a producer error from being hidden by comparing the producer to itself. It does **not** independently certify the compiler's own MIR semantics or duplicate the wire encoder. The wire crate's [independently assembled v2 golden and mutant corpus](../../wire/tests/wire.rs) supplies the byte-level control.

The admitted source profile is intentionally limited to one owned file with fixed compiler options. `extern`, user `macro_rules!`, and explicit panic-abort flags are not admitted. Therefore default-panic and `panic!` observations are runtime witnesses; C-ABI or panic-abort terminate encodings are supported by exhaustive enum matching and wire-level synthetic controls, **not** claimed as an executed end-to-end compiler fixture. An unobserved compiler variant remains a qualification gap, not a passing runtime test.

## Oracle and failure method

The oracle is a flat, bounded comparison over compiler-owned iterators and decoded row slices. It does not use a recursive graph traversal, and its successor check sorts two finite target vectors so multiplicity is preserved. The direct compiler invocation and the producer invocation intentionally have distinct metadata output paths; their build identities are not compared for equality. The comparison uses each body's pinned stable def-path hash within the same source and compiler profile.

```text
for each admitted one-file source:
  run separate pinned compiler callback and record Built-MIR owner observations
  require successful terminal compiler exit
  run production prepare_control on a separately captured owned snapshot
  require Candidate; decode its canonical v2 wire against that snapshot
  match every oracle owner to exactly one emitted BODY by stable owner key
  compare scope parent and source-state observations per scope
  compare statement counts, cleanup flags, call classes, unwind actions
  compare sorted successor multisets, including cleanup and false edges
  reject any missing, extra, or mismatched observation
```

The source corpus includes a Boolean branch, direct and function-pointer calls, a loop with bounds assertion, a closure owner, and built-in `panic!`. The existing T4a2 tests cover compiler failure after provisional observation, profile rejection, owner/ledger closure, v1/v2 separation, lifecycle, and a 64 KiB adapter-owned stack test. The wire corpus covers all fifteen registered terminator families, optional cleanup, ordering, dangling keys, truncated frames, cap breaches, and recomputed-digest mutations. These are complementary controls; a decoded-row comparison alone cannot catch a mutually consistent encoder/decoder mistake.

| Requirement or adversarial condition | Expected observation | Executable witness |
| --- | --- | --- |
| Exact compiler owner roster, scopes, call form, unwind and successor multiplicity | Every independent pinned callback observation matches one decoded v2 row set; no extra owner | `control_oracle::independent_pinned_oracle_matches_control_roster_successors_and_source_scopes` |
| Branch, loop, assertion, direct/indirect call, closure and default panic | Typed terminator/edge rows preserve the pinned Built-MIR semantics | `control_profile::pinned_control_fixtures_cover_branch_loop_calls_closures_and_unwind`; `control_profile::pinned_panic_macro_source_is_explicit_observation`; independent oracle |
| Unsupported C ABI or source-generating macro | Reject at source-profile boundary; do not mislabel as observed abort/ABI behavior | `control_profile::source_profile_rejects_external_abi_and_source_generating_macros` |
| Provisional callback observations followed by compiler error | No candidate or Complete artifact | `control_profile::failed_full_compile_never_yields_control_candidate`; D2 property |
| One body/ledger per owner, exact edge target counts | Any missing roster/ledger/target prevents candidate closure | D1/D4/D5 properties; existing `d1_d4_d5_closed_scan_requires_exact_body_ledger_and_target_coverage` and 64 KiB successor test |
| V1 direct-local facts and v2 control facts remain distinct | V1 golden unchanged; wrong-version receipt rejected | `control_profile::v1_and_v2_producers_remain_separate`; `wire::v2_control_round_trip_preserves_v1_golden`; `wire::v2_independently_assembled_exact_golden` |
| All registered terminator families, including forms excluded by source profile | Canonical v2 wire round-trips, but does not assert an executable rustc witness for excluded source modes | `wire::v2_all_terminator_families_and_optional_edges_round_trip` |
| Scope, edge, ledger, domain, dangling, duplicate, cap, partial and obsolete mutations | Decoder fails closed, including after recomputed digest | `wire::v2_required_domain_join_count_span_and_ledger_mutants_fail_closed`; `wire::v2_duplicate_dangling_conflicting_and_oversized_rows_reject`; `wire::v2_obsolete_terminator_length_partial_commit_and_caps_fail_closed` |
| Cancel before reservation, malformed worker, missing terminal gate | Never Complete; after reservation cancellation loses and cannot relabel committed state | D0/D3/D6/D7 properties; publication lifecycle suite |
| Large flat inventories, maximum-depth spans, error teardown | Adapter-owned work remains bounded on a 64 KiB stack; no claim about rustc's private stack | `control::formal_properties::bounded_successor_multiset_and_owned_rows_run_on_64k_stack`; wire v2 `*_on_64k_stack` tests |
| Same logical wire rows replayed in another order | Canonical bytes unchanged; identity-bearing source changes remain distinct | `wire::prop_c8_permutation_bytes`; `wire::v2_independently_assembled_exact_golden`; inherited source-identity tests |

## Formal-to-executable coverage

The [finite control-driver model](../../../formal/tla/RustFactsControlDriver.tla) specifies D0–D7. The [Rocq gate proof](../../../formal/rocq/RustFactsControlDriver.v) proves the pure closure/authority relationship under its explicit assumptions. The [v2 wire model](../../../formal/tla/RustFactsControlPublication.tla) and [wire Rocq model](../../../formal/rocq/RustFactsControl.v) supply C0–C9. The qualification script checks a one-to-one model marker, generated-property test, and production-function anchor for each D invariant in **both** directions, then reruns the pre-existing C and D model-checking/kernel scripts. A matching function name establishes traceability; the independently observed compiler corpus and adversarial cases supply the implementation evidence.

| Invariant | Meaning | Generated Rust property | Production anchor |
| --- | --- | --- | --- |
| D0 | A provisional worker frame is not a receipt. | `prop_d0_provisional_worker_frame_is_not_a_receipt` | `worker_frame` |
| D1 | Complete requires exact owner/body roster. | `prop_d1_complete_needs_exact_owner_roster` | `ControlClosure::is_closed` |
| D2 | Failed full compilation cannot yield a candidate. | `prop_d2_failed_full_compiler_cannot_form_first_site_candidate` | `prepare_facts`, plus its inherited `complete_first_site` gate |
| D3 | Every independent publication gate must hold. | `prop_d3_complete_needs_all_independent_gates` | `may_publish` |
| D4 | A dropped successor forbids closure. | `prop_d4_dropped_target_forbids_candidate` | `check_successors`, `ControlClosure::is_closed` |
| D5 | A missing owner ledger forbids closure. | `prop_d5_dropped_ledger_forbids_candidate` | `ControlClosure::is_closed` |
| D6 | Accepted pre-reservation cancellation forbids commit. | `prop_d6_cancelled_reservation_forbids_commit` | `CancellationToken::reserve_commit` |
| D7 | An Incomplete worker status cannot be parsed as wire. | `prop_d7_incomplete_worker_status_never_parses_as_wire` | `parse_worker` |

The existing compound `d1_d4_d5_closed_scan_requires_exact_body_ledger_and_target_coverage` property checks the conjunction over random counts; the separate D1/D4/D5 properties isolate each loss mode. The exact 128-mask publication test and generated D3 property check the full gate conjunction. D6 additionally exercises the actual atomic reservation state, not only a Boolean abstraction. C0–C9 are checked by the pre-existing wire mapping script and wire tests; this task does not reimplement them.

## Mutation evidence and retained counterexample

The mutation selection is deliberately small and semantic. `cargo-mutants` tests copies of the worktree, not the production source. Its initial wire run caught the ledger mutant but **missed** the scope-parent bounds mutant. Inspection showed that the independent v2 golden has only a root scope: mutating its parent was already rejected by the root/non-root rule, so that fixture could not exercise the non-root parent bound. The new `v2_nonroot_scope_parent_outside_body_fails_closed` test commits a valid two-scope wire fixture, changes the child parent to an out-of-range index, recomputes the payload digest, and requires a typed `scope tree` rejection. Each of the four selected mutants was then rerun with its **own** `CARGO_TARGET_DIR` and was caught. This concrete source mutant and its minimized two-scope counterexample are retained, not merely a random seed.

| Fault family | Exact selected source mutation | Detection witness |
| --- | --- | --- |
| Producer edge reconciliation | `ControlRows::check_successors` replaced by unconditional `Ok(())` | 64 KiB successor mismatch test and D4 generated property group |
| Wire scope tree | Non-root parent bound comparison `>=` changed to `<` at `control/validate.rs:422` | New two-scope out-of-range parent regression; initial survivor became caught |
| Wire per-body ledger | Ledger mismatch disjunction changed to conjunction at `control/validate.rs:538` | Existing recomputed-digest ledger mutation corpus and C7 property |
| Terminal publication | `may_publish` replaced by unconditional `true` | Exact 128-mask gate cross-product and D3 generated property |

The retained counterexample is checked into the wire test source, so replay does not depend on a transient mutation-output directory. The [saved property seed](../../wire/tests/wire.proptest-regressions) also replays a fail-closed input observed when an early mutant-built artifact was inadvertently reused from a shared Cargo target; that input passes in a fresh unmutated target. The bounded qualification profile pins `PROPTEST_RNG_SEED=9232` for generated properties; a failing generated case must also be minimized and committed as a deterministic regression before acceptance. **Never share `CARGO_TARGET_DIR` between a source-mutant run and an unmutated qualification run**: the early shared-target experiment caused two false normal-suite failures, while a fresh isolated rebuild passed all 34 normal wire tests. These four isolated kills demonstrate sensitivity only to the selected faults. They do not imply a complete mutation score for the entire producer or codec.

## Running the qualification

Run from this isolated worktree with the pinned `nightly-2026-09-03` toolchain. Scratch must be disk-backed under `/var/tmp`, never the RAM-backed `/tmp`. The formal scripts allocate and clean their own `/var/tmp` directories. Use a task-specific `CARGO_TARGET_DIR` on disk, one cargo job, the admitted environment, and the existing bounded service profile for CLI lifecycle tests. Do not treat an unchecked unbounded local test as equivalent to the service-profile result.

The fixed service uses `-Cprefer-dynamic -Cdebuginfo=0` for every workload. An initial exact-commit library test build under the historical debug-symbol setting was killed by the unchanged 64 MiB `LimitFSIZE` before any test executed; the measured peak was only 561 MiB under the 16 GiB memory cap. The consistent build-only flag reduces object size without weakening the file-size limit or changing source/wire behavior. A successful rerun, not that failed attempt, is required evidence.

```sh
rust-facts/driver/scripts/verify_control_qualification.sh
rustup run nightly-2026-09-03 cargo test --offline -j 1 \
  --manifest-path rust-facts/driver/Cargo.toml
rustup run nightly-2026-09-03 cargo test --offline -j 1 \
  --manifest-path rust-facts/wire/Cargo.toml
rustup run nightly-2026-09-03 cargo clippy --offline -j 1 \
  --manifest-path rust-facts/driver/Cargo.toml --all-targets -- -D warnings
```

The test commands above are examples of the executable checks, not a claim that every host is in profile. Record the exact commit, command, bounded-service manifest, complete output digest, toolchain, host limits, and exit result before asserting a pass. Independently review source/fixture coverage, inspect any survivor from mutation testing, and rerun at the exact clean commit. A reviewer must not infer source-branch merge or release authorization from a green local leaf.

## Security, limitations, and extension rule

The trusted-host threat model, source ownership, fixed environment, resource caps, canonical wire, no-replace publication, and terminal-success requirement remain those of the producer and wire contracts. This qualification does not add a parser, broaden source admission, change the compiler pin, or grant an LLM or test oracle publication authority. A future compiler update must re-check the callback enum coverage, source states, independent oracle expectations, wire registry, formal mappings, low-stack behavior, and service limits before the profile widens. A test survivor is a concrete missing detection obligation unless the mutant is proven semantically equivalent; it must be recorded, not quietly ignored.
