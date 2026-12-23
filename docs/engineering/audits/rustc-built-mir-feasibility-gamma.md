# Independent Gamma acceptance audit: libcpg Rust-fact feasibility

Reviewer: Gamma  
Reviewer task/session: `/root/gamma_t3_acceptance_audit`  
Date: 2026-09-28, final evidence readback at 23:20 UTC  
Task: `vinary-g5-rustfacts-t1a-supported-compiler-feasibility` (7656)  
Criterion: 4827; requirement key `criterion-2148`; verification revision 2

## Overall verdict: PASS

This is a PASS for the narrow feasibility acceptance contract of task 7656 against corrected commit `5689e2ab6d0dd61b366b2de299e7aecf9a06701d`. It is not approval of the current downstream implementation decomposition, a production provider, general compiler-fact completeness, or compiler-equivalent borrow checking.

The task asks whether one pinned compiler exposes one usable fact family, with a named existing libcpg consumer, baseline and improved expected findings, mapping strategy, resource bounds, negative fixture, and placement comparison. Those obligations are supported by the corrected immutable report and independent reproduction.

The originally supplied commit `e421e479fb4382cf96d7236ae06d944dc389f902` is not the accepted audit target: I found that its early-stop probe could exit successfully on invalid Rust. The implementer corrected the report and probe in the successor commit. I independently reproduced the corrected behavior before issuing this verdict.

No additional correction is required to accept this feasibility result. The downstream plan inconsistency described below is real and must be reconciled by its authorized owner before selecting or implementing this proposed first precision slice. This PASS does not silently amend that plan.

## Identity, scope, and independence

Accepted artifact:

- Repository: libcpg.
- Branch inspected: `codex/libcpg-rustfacts-t1a`.
- Original libcpg baseline: `6f774c18cb7cb498bfff9338f1084860113daaf2`.
- Initially submitted documentation commit: `e421e479fb4382cf96d7236ae06d944dc389f902`, whose direct parent is the baseline.
- Corrected documentation commit: `5689e2ab6d0dd61b366b2de299e7aecf9a06701d`.
- Artifact: `docs/engineering/rustc-built-mir-fact-feasibility.md`.
- Artifact SHA-256: `1476c24efb7b6a9598d0d1d6a983c96032ffba6e022d799a6566491d293b5a66`.

The cumulative baseline-to-corrected-commit diff adds only that report. Source, Cargo manifest, committed lockfile, and vendor content are unchanged. The documentation worktree was clean on final readback. The primary libcpg checkout retains its pre-existing modified Cargo.lock; its SHA-256 remained `d0c57b2a9d5ece537e5ca44e03ac70bce1a7a7c21790ca923867118ba34fdccf` across the audit observations. This is present-state and audit-period evidence, not a claim about every historical filesystem operation.

I was not the task implementer and did not author either accepted repository commit. I identified the early-stop defect, reported it, and reviewed the implementer's correction. I created only isolated audit fixtures, harnesses, logs, and this report under `/tmp`; I did not change repository source, branches, worktrees, or pgmcp state. No review was self-submitted to pgmcp.

## Evidence inspected

1. Live `work_item_get`, `work_item_verification_status`, and progress for 7656, including notes 14985, 14990, 14993, 15000, and corrected handoff 15020.
2. Parent `vinary-g5-rust-compiler-fact-provider` (7279).
3. Authority ADR 7300, schema 7301, libcpg baseline gate 7590, extraction leaves 7637/7638, reconciliation leaves 7747/7748, consumer map 7641, precision container 7642, and query leaf 7759.
4. Both immutable report versions, commit ancestry and diffs, worktree state, and the exact original baseline source.
5. `src/analysis/place_capability.rs`, particularly `place_capability_graph`, `borrow_check`, `place_copy_semantics`, and `classify_copy_semantics`; `docs/design/0071-stack-safe-place-capability-analysis.md`.
6. Installed pinned compiler/component identity, independently compiled report-embedded probe, full positive and negative runs, repeated output, generic and macro controls, and an independent libcpg baseline build/run.
7. Current official compiler documentation, used for API/semantic context rather than as a substitute for pinned-build testing.

The live tracker still reported `claimed_done`, criterion 4827 `missing_evidence`, and no accepted completion receipt. This report is the independent verdict artifact; it is not a tracker transition.

## Requirement-by-requirement verdicts

| Acceptance obligation | Verdict | Evidence and exact limit |
|---|---|---|
| Pinned compiler/channel/build, target, phase | PASS | Reproduced nightly-2026-09-03, rustc 1.100.0-nightly, commit 2e2b193f8ada105f27608b7be81c293e0d7292cb, x86_64-unknown-linux-gnu, LLVM 23.1.1, Built MIR. |
| Accessible typed APIs and acquisition | PASS | rustc-dev and llvm-tools are installed; the exact embedded rustc_private probe compiled and accessed rustc_driver/rustc_interface/rustc_middle. No textual MIR parser is used. |
| One reproducible fact relation and stable identity | PASS | Built Operand::Copy/Move rows include DefPathHash, definition path, body-local location, place, span and expansion context. Two same-input invocations are byte-identical. Stability is only within the pinned build/configuration. |
| Generic versus monomorphized semantics | PASS | Generic T: Copy parameter uses are Copy; unbounded T return use is Move. Neither report nor verdict claims an inventory of monomorphized instances. |
| Source/expansion mapping | PASS | Exact positive fixture and libcpg query have matching operation/use byte intervals. Macro root and generated non-root contexts reproduce. Unique source/build/function/operation reconciliation is required; byte equality alone is not a general join proof. |
| Compiler-private stability risk | PASS | Unstable API and phase/stealing risks are explicit; no stable cross-version contract is claimed. |
| Smallest portable row shape | PASS | The report proposes bounded, build-scoped identity/location/relation/source/completeness fields without freezing a complete schema or exposing compiler-local identities as global authority. |
| Named libcpg consumer and baseline | PASS | Existing place_capability_graph/borrow_check on baseline 6f774c18 produces the stated advisory false positive on the exact valid fixture. |
| Improved expected findings | PASS | Site-specific confirmed Copy could remove the single corresponding possible Move edge and its dependent UseAfterMove. This is a supported expected refinement, not an implemented post-provider result. |
| Negative fixture and no authority escalation | PASS | Valid Move is retained; invalid repeated Move is E0382; corrected full probe exits 101 after provisional rows. No absence-of-row or type-wide !Copy inference is accepted. |
| Successful-compilation publication boundary | PASS | Corrected callback continues compilation. Positive exits 0 and emits metadata; invalid fixture exits 101 and emits no metadata. Report explicitly prohibits publishing provisional rows from failed builds. |
| Unsupported facts and completeness | PASS | Unsupported operand/terminator families, projections, regions, trait resolution, async/drop/unwind, dependency crates, cfg/features, macros/proc macros and scale remain explicitly outside the established result. |
| Placement alternatives | PASS | Companion and out-of-tree executable compared; rustc-private core embedding and production MIR-text parsing rejected; diagnostics alone are supplemental. Final placement remains ADR work. |
| Resource bounds and stack claim | PASS | Fixed-fixture experiments ran under explicit time/memory/CPU/task limits. The probe uses loop-based traversal. No proof of rustc internals, arbitrary-depth formatting/drop, production containment, or resource sizing is claimed. |
| No second CPG or premature schema/driver | PASS | Report and source comparison preserve existing NodeIds, graph, query and evidence roles. Changes are documentation only. |
| Task-local dependencies and handoff | PASS | 7656 has no prerequisites. ADR 7300 and schema 7301 retain verified gates on feasibility; implementation remains behind independent ADR/schema/repository gates. The downstream mismatch is explicitly disclosed rather than implicitly authorized. |
| Immutable provenance | PASS | Corrected Git commit, report digest, baseline identity, independent probe inputs and result hashes are specified. Earlier diagnostic-only notes are superseded by the current typed-result handoff, not reused as typed evidence. |

## Independent reproduction

### Compiler and typed facts

The installed compiler reports:

- Toolchain: `nightly-2026-09-03`.
- Release: `1.100.0-nightly`.
- Compiler commit: `2e2b193f8ada105f27608b7be81c293e0d7292cb`.
- Compiler commit date: 2026-09-02.
- Host/target: `x86_64-unknown-linux-gnu`.
- LLVM: 23.1.1.
- rustc-dev and llvm-tools present.

I extracted the positive fixture and probe from the immutable report, using the tool-supported patch mechanism to create audit copies, then compiled the probe with the pinned compiler and `-C prefer-dynamic`. The reproduction commands use library crate type, edition 2024 and metadata emission, exactly as the report specifies.

| Control | Independent observation |
|---|---|
| Valid CopyNominal | Full compiler success; Copy(_1) at [240,246) and [265,271); metadata produced. |
| Valid MoveNominal | Move(_1) at [359,365); no claim that Move implies the entire type is !Copy. |
| Repetition | Two full-compilation outputs byte-identical, including definition hashes and body-local coordinates. |
| Generic bound | duplicate_bounded<T: Copy> emits Copy(_1) at [61,66) and [68,73); aggregate temporaries may still be Move. |
| Unbounded generic | move_unbounded<T> emits Move(_1) at [124,129). |
| Macro argument | Copy(_1) at [236,242), root context. |
| Macro-generated local | Copy(_2) at [145,150), non-root context: unsafe for a naive source-byte join. |
| Invalid repeated move | Full probe emits provisional Move rows at [377,383) and [402,408), then exits 101 with E0382; no completed metadata artifact. |
| Original early-stop control | Original probe exits 0 on the invalid fixture. This independently demonstrates the defect corrected in 5689e2ab. |

My output is 3,572 bytes, rather than the implementer's recorded 4,327 bytes, because diagnostic source identities embed different absolute audit paths and invocation spellings. I compared repetitions within my exact invocation and inspected the semantic rows; I did not mistake cross-path byte differences for instability within a build.

### libcpg baseline

I independently built a small audit-only consumer against the clean documentation worktree. Its product source is identical to baseline `6f774c18`. Cargo ran with `--locked --offline`, default libcpg features disabled, and only `lang-rust` enabled. Its audit-local lockfile is the exact recorded lockfile, SHA-256 `ed7d09ec94e2347506ce02aebfc6dc3868473ce4a7a96f93fc05debf2f1e7fad`.

Both the mixed fixture's copy_after_bind function and the exact valid compiler fixture yield:

- PcgIssue::UnknownCopySemantics for source NodeId(35), operation NodeId(42).
- A possible Move edge from source NodeId(35) to local NodeId(39).
- A qualified UseAfterMove at NodeId(47), with witness [35,42,47].
- Move operation span [240,246), later use span [265,271).

The mixed invalid MoveNominal function yields the corresponding advisory Move/UseAfterMove at [377,383) and [402,408). A separate direct rustc JSON run exits 1 with E0382 and those exact secondary-move and primary-use byte intervals.

This proves an actual existing-query precision opportunity on the valid fixture. It does not prove that a production reconciliation implementation already removes the finding. Task 7656 requires an improved expected result; the implementation belongs to later work.

### Resource and cleanup evidence

Typed-probe service limits:

- MemoryMax=2G; MemorySwapMax=0.
- CPUQuota=100%; TasksMax=64.
- 10-second per-fixture execution timeout; 60-second probe-build timeout; 120-second outer timeout.

The corrected measured positive invocation took 0.03 seconds and 87,984 KiB maximum RSS in this audit. The complete corrected probe service reported 107.7 MiB peak memory and no swap. These are local observations, not universal sizing bounds or a reproduction of an exact historical RSS number.

Independent libcpg baseline limits:

- MemoryMax=4G; MemorySwapMax=0.
- CPUQuota=150%; TasksMax=128; CARGO_BUILD_JOBS=2.
- 240-second outer timeout.
- Successful build/run; service runtime 47.427 seconds; reported peak memory 2.2 GiB; no swap.

After successful verification I removed the audit-generated Cargo target through Cargo clean: 830 files, 1.3 GiB. Only generated, reproducible build artifacts were removed; source fixtures, locks, raw logs and this report remain available in the audit directory. No repository cache or another agent's artifacts were cleaned.

The experiment does not implement general output-row caps, atomic provider publication, cancellation classification, or adversarial deep-stack coverage. The report correctly makes these future-provider obligations; it does not present a trusted production ingestion surface. Process containment is not proof of compiler stack safety.

## Material issue found and corrected

In the original report, `after_expansion` returned `Compilation::Stop`. The compiler therefore skipped later validation, including borrow checking. I independently established that the probe could emit rows and exit zero for the E0382-invalid mixed fixture.

The corrected commit returns `Compilation::Continue` and explicitly classifies callback output as provisional. The invalid full run fails after those rows. This supplies the required negative boundary for feasibility.

A future provider must still buffer or otherwise quarantine provisional rows and atomically publish them only after successful completion of the complete pinned compilation unit, bound to exact source/configuration identity. A successful callback, a parseable prefix, existing output from a previous run, or a zero status from the old early-stop probe is not adequate. The audit does not claim that such a production publisher exists.

## Downstream plan mismatch: required owner follow-up, not erased by PASS

The demonstrated first consumer is site-specific Copy/Move reconciliation, while these live contracts still prescribe a control-only first slice:

- `vinary-g5-rustfacts-t8b-first-precision-slice` (7642) assigns extraction to t4a and reconciliation to t7a.
- `vinary-g5-rustfacts-t8b1-libcpg-query-refinement` (7759) explicitly consumes t4a facts and t7a identity reconciliation.
- `vinary-g5-rustfacts-t7a-control-source-reconciliation` (7747) says the first vertical slice uses its mapping only.
- The parent 7279 staging describes an initial MIR/control fact slice before broader domains.

The actual relevant owners are:

- `vinary-g5-rustfacts-t4b-place-transfer` (7638): move/copy/place/transfer extraction.
- `vinary-g5-rustfacts-t7b-place-drop-reconciliation` (7748): corresponding source/CPG reconciliation.

The relation graph must be described accurately: these place tasks are not wholly absent from the eventual dependency closure. Consumer map `vinary-g5-rustfacts-t8a-existing-consumer-map` (7641) requires verified 7748 through relation 3887; 7748 requires verified 7638 through relation 3629. Query leaf 7759 requires verified 7641 through relation 3708 and verified 7747 through relation 3709. However, that indirect availability does not authorize contradicting its explicit control-only implementation contract.

The same consumer map also waits for control, trait, coroutine and borrow-region reconciliation through relations 3882, 3885, 3890 and 3891. Thus it is not currently a minimal Copy/Move-only frontier.

Required authorized planning action:

1. ADR 7300 and the existing owner must explicitly decide whether to adopt this measured Copy/Move slice or require a different control-only feasibility case.
2. If adopting Copy/Move, reconcile parent staging, 7642, 7759, 7747, and the selected extraction/reconciliation contracts. Name the exact verified producer/mapper boundaries and amend direct prerequisites where required. Do not hide extraction inside the query leaf.
3. Review the broad consumer-map fan-in against the selected bounded slice; do not remove unrelated gates without the owner's approved scope/dependency decision.
4. Preserve source isolation, exact libcpg baseline, unique completion boundaries, and independent qualification. Recheck scheduling and completion cycles after amendments.

The corrected feasibility report explicitly records this inconsistency and disclaims silent dependency changes. I therefore PASS the feasibility task, whose purpose is to inform the subsequent authority decision, while NOT approving downstream execution-readiness.

This is not a conditional claim that the current plan already works. It is a distinction between two different acceptance scopes. A future implementation review must fail if this discrepancy remains unresolved.

Task-local handoff remains gated:

- ADR 7300 requires 7656 verified, relation 3312.
- Schema 7301 requires 7656 verified, relation 3313, and ADR 7300 verified, relation 2476.
- The existing repository gate remains separate and pending.
- The inspected compiler-fact scheduling subtree currently has zero cycles and is_dag=true; no general workspace completion-graph certification is implied.

## Limits and explicit unknowns

The following remain UNKNOWN or unverified product capabilities, and are not promoted by this feasibility PASS:

- General coverage beyond the named tiny fixtures and the selected Use/Aggregate operand subset.
- Cross-version or cross-edit DefPathHash stability.
- Monomorphized-instance completeness, cross-crate mappings, build scripts/proc macros, cfg/features, incremental builds and large workspaces.
- General macro/source mapping and proof that a candidate join is unique for arbitrary source.
- All compiler-internal native-stack behavior and production adapter lifecycle/deep-stack guarantees.
- Production fact publication, cancellation/timeout/OOM handling, completeness-ledger enforcement and schema compatibility.
- Actual post-provider suppression in libcpg; only the baseline and supported expected refinement have been established.
- Readiness of the current downstream first-slice plan.

The exact historical after_analysis-stolen-value and synthetic-constructor ICE episodes are implementer-reported exploration history. I did not reproduce those obsolete probe variants. They are not relied upon as positive feasibility evidence; compiler instability and phase risks are independently supported by the typed API, documentation and successful/failing controls above.

## Evidence manifest

Audit directory: `/tmp/gamma-libcpg-7656.9tB1Xd`.

| Artifact | SHA-256 |
|---|---|
| Corrected repository report | `1476c24efb7b6a9598d0d1d6a983c96032ffba6e022d799a6566491d293b5a66` |
| typed_probe_full.rs | `7cbd5647a3e878114846a34c9b4377e38819c5c3fd716de9cee769749fbb3e0e` |
| comparison_positive.rs | `9baa5e9142acec1fd84e2b762f2bd8ea5839036fc52ea8b4cead8ae0ed1b92a8` |
| comparison.rs | `6775ceef7b408827f3f2656b9fb656c63aa8d9f0255c36ea553184d4cafcbcf9` |
| generic.rs | `e73a2541f02e50cea5b2d82cb1236daa72eb201fdef5f3fa05a80ac0d5992c88` |
| macro_positive.rs | `4990405677fdb3a86d4023232dccb5bd21cf9a200861dccbf8f808147cf790ce` |
| full-positive-1.log and full-positive-2.log | `b7ed399491bab5e9f4b35f067a0b141b0c605a914ea21b9e138378be5c1a1090` |
| full-invalid.log | `5ed8591af71e7937e46b2107d0a44cd6b6d3c4a7eab751473919d2fea070e898` |
| full-generic.log | `1a4425cf10326247e823c9a233b246b94b93f49307bd6dbb2f6511d8f263a374` |
| full-macro.log | `4398684c0603f49989a82d148df8f2d2c2e1b56809c286ce0c413abae397a3ca` |
| full-probes-run.log | `5aadf5754a31283540b349b1bdebc2dcc5d0cec7d7fce076a9de570984ec91a1` |
| full-measured.log | `e4d19ad1fa53e1bb98447beddf0912c0e98b589e19cd629070f02eaac5f578a1` |
| baseline-run.log | `7e6f274e2c68f053e4352ab01c4e74d224efb7a41666989cdd22a544fed83e99` |
| src/main.rs baseline consumer | `b740b571bdec3aea2a5026ca62597411272a98248cd70d417d50e5a9b9b84a95` |
| Cargo.lock baseline dependencies | `ed7d09ec94e2347506ce02aebfc6dc3868473ce4a7a96f93fc05debf2f1e7fad` |
| Cargo.toml audit-local baseline consumer | `41db1555d7c5d5fe5edb4054c6414270d327bbf956f2625c8fb5c2b396453fe0` |
| run-full-probes.sh | `33d6cb2d91c0c208448ab29d6d45b8a706153f15f64978810c6b3c9057c202a1` |
| early-stop.log, original negative control | `87b504a0777e18af70f4a86d51262d0ab0922ccf530ec736e63b3f94dc4ec30f` |

These are content-addressed audit artifacts, not a claim that /tmp is permanent archival storage. Preserve the report and evidence through the authorized evidence-retention workflow before cleaning these remaining files.

## Documentation cross-checks

The callback interface and instability qualification agree with the [Rust Compiler Development Guide](https://rustc-dev-guide.rust-lang.org/rustc-driver/intro.html). Required compiler-development components are documented by the [Rust Unstable Book](https://doc.rust-lang.org/unstable-book/language-features/rustc-private.html).

The initial Built MIR phase and later transformations/stealing are consistent with [MIR queries and passes](https://rustc-dev-guide.rust-lang.org/mir/passes.html). The prohibition on production parsing of MIR text agrees with the [MIR guide](https://rustc-dev-guide.rust-lang.org/mir/index.html).

JSON byte-span diagnostics are documented by [rustc JSON diagnostics](https://doc.rust-lang.org/rustc/json.html). The live [Operand API documentation](https://doc.rust-lang.org/nightly/nightly-rustc/rustc_middle/mir/enum.Operand.html) describes phase-dependent Copy semantics; it currently documents a newer nightly, so the pinned compiler reproduction, not that moving webpage, is the evidence for this specific build.

## Reviewer attestation

I, Gamma, task/session `/root/gamma_t3_acceptance_audit`, independently inspected the sources and tracker state described above, executed the stated isolated reproductions, and reached this verdict without submitting my own acceptance to pgmcp. The attribution is an audit attestation, not a cryptographic signature.

Final verdict for task 7656, criterion 4827, corrected artifact at commit 5689e2ab6d0dd61b366b2de299e7aecf9a06701d: **PASS**.

This verdict verifies the stated empirical feasibility result only. It does not authorize source implementation or certify the downstream plan or a production capability.
