# Isolated Rust-fact driver: adversarial qualification

> Historical evidence boundary: this ledger records the T3a5 zero-eligible
> implementation at commit `e4002260450158926213295083c9e66300e1d0ab`.
> Some named tests have been revised in this T4b0a worktree to accept the
> first supported nonempty SITE rows. Reconstruct this historical ledger with
> `git show` at that exact T3a5 commit; do not treat its Copy/Move-negative
> expectations as the current producer contract. The current contract and
> invariant-to-property coverage are in
> [first-site-invariants.md](first-site-invariants.md).

This document is the requirement-to-test ledger for the **T3a5 isolated
one-file driver**. It qualifies the exact pinned structural/zero-eligible
profile, not general MIR fact extraction or integration into the primary
`libcpg` branch. The preceding [driver contract](../README.md) defines the
source, compiler, wire, and publication authority boundaries. The existing
[source/structural flow](structural-flow.svg) and
[publication flow](publication-flow.svg) show where the tests observe those
boundaries.

## Terms and decision rule

An *owned snapshot* is the copied source byte sequence served by the driver's
file loader; a later filesystem path rewrite is not authoritative. An *exact
build identity* includes the pinned compiler and libraries, target,
environment, all actual arguments—including the per-invocation temporary
metadata path—and the owned source. Thus independent compilations of
apparently identical source are **not** claimed to have the same unit identity.
*Deterministic replay* means decode and re-encode of the same admitted input
multiset and trusted source produces identical canonical wire bytes.

A *provisional observation* is a body or possible Copy/Move site seen before
the compiler's terminal success. A *Complete artifact* is a verified receipt
published under the unit-identity name only after full compilation, all
structural gates, canonical wire validation, atomic no-replace rename, and a
successful directory sync. An *incomplete* outcome cannot be promoted by
restoring a path, replaying a partial stream, or restarting the supervisor.
The pure predicates are checked in
[`RustFactsSourceAuthority.tla`](../../../formal/tla/RustFactsSourceAuthority.tla),
[`RustFactsStructural.tla`](../../../formal/tla/RustFactsStructural.tla),
[`RustFactsPublication.tla`](../../../formal/tla/RustFactsPublication.tla), and
[`RustFactsReplay.tla`](../../../formal/tla/RustFactsReplay.tla), with matching
Rocq files in `formal/rocq/`. These models abstract the compiler and
filesystem operations; the executable tests below check their implementation
anchors. A passing bounded model is not a proof of arbitrary native rustc
stack depth.

The independent oracle follows this order:

```text
copy source A into an immutable snapshot
derive the expected source digest from A, without reading driver digest fields
run the pinned compiler and retain its actual invocation identity
derive canonical SOURCE, INPUT, BODY, LEDGER, and COMMIT bytes independently
compare the entire encoded envelope, not only decoded row counts
only then permit the supervisor to publish a terminal receipt
for each negative control, assert the typed incomplete result and no Complete name
```

The full byte-by-byte construction is in
[`structural_gate.rs`](../tests/structural_gate.rs), rather than a second wire
serializer in the driver. A separate test-only rustc callback independently
observes the fixture's body DefPathHash and diagnostic path; the expected
BODY frame is assembled from that callback, never from the driver's candidate.
The independent
[`wire.rs`](../../wire/tests/wire.rs) golden and negative corpus checks the
codec's own semantics.

## Requirement-to-test matrix

Every row gives the expected observation and the directly executable anchor.
The new T3a5 cases live in
[`adversarial_corpus.rs`](../tests/adversarial_corpus.rs); pre-existing tests
remain part of the qualification command and are listed by exact test name so
that a reviewer can reconstruct coverage independently.

| Requirement or counterexample | Expected terminal observation | Executable anchor |
| --- | --- | --- |
| Zero-eligible, full compiler success; one source and complete body ledgers | Canonical envelope matches an independently assembled whole-byte golden; one published `Complete` receipt validates against trusted source and worker digest | `structural_gate::zero_eligible_full_compile_has_one_canonical_source_and_complete_body_ledgers`; `publication_lifecycle::successful_full_compile_atomically_publishes_verifiable_receipt` |
| Body/input row permutation | Equal canonical bytes for the same logical artifact | `structural_gate::reordering_actual_compiler_body_and_input_rows_preserves_canonical_bytes`; `wire::row_permutation_and_id_reassignment` |
| Source A→B→A, including path restoration | Each owned snapshot retains its captured bytes and independently derived SHA-256; source authority is not the mutable path; each invocation round-trips its own exact canonical bytes | `adversarial_corpus::source_aba_keeps_each_owned_snapshot_and_rejects_unadmitted_build_changes`; `authority::owned_snapshot_is_stable_through_path_rewrites` |
| Compiler commit, target, cfg, actual argv, edition, source bytes, or manifest changed | A changed or unsupported build never masquerades as the original admitted identity; unsupported modes reject before compiler work | `adversarial_corpus::source_aba_keeps_each_owned_snapshot_and_rejects_unadmitted_build_changes`; `authority::exact_identity_target_and_cfg_policy_reject_mismatches`; `structural_gate::zero_eligible_full_compile_has_one_canonical_source_and_complete_body_ledgers`; `wire::source_identity_inputs_caps_and_forgery` |
| CopyNominal and MoveNominal with no SITE producer yet | `EligibleSites`, not an empty-SITE `Complete` candidate or published file | `adversarial_corpus::site_and_late_compiler_failure_controls_never_form_complete_candidates`; `structural_gate::copy_and_move_sites_remain_incomplete_until_site_producer_exists`; `publication_lifecycle::compiler_and_eligibility_failures_never_publish` |
| E0382 after provisional body/site observation | Independent rustc callback and the production callback both witness a body before terminal failure; public result is `CompilerFailed` with redacted provisional rows, not a candidate or published file | `adversarial_corpus::site_and_late_compiler_failure_controls_never_form_complete_candidates`; `structural_gate::failed_compilation_after_provisional_scan_never_forms_candidate`; `tests::production_callback_observes_eligible_body_before_e0382_terminal_failure`; `publication_lifecycle::compiler_and_eligibility_failures_never_publish` |
| Missing terminal gate, callback-before-failure, cancellation before reservation | `Complete` is false for every failed conjunction, including observations made before terminal success | `structural_gate::finite_gate_cross_product_matches_formal_predicate`; `structural_gate::complete_iff_all_terminal_zero_coverage_gates_hold`; `publication::failed_or_cancelled_never_publishes`; `publication_lifecycle::sigterm_cancels_before_commit_and_restart_cleans_staging` |
| Malformed, truncated, oversized, or noncanonical worker/wire frame | Typed malformed/output-limit rejection; no `Complete` name | `publication::malformed_and_oversize_worker_frames_are_incomplete`; `publication::partial_worker_stream_is_incomplete_and_timeout_kills_descendants`; `wire::malformed_truncated_digest_and_noncanonical_order`; `wire::malformed_lengths_flags_enums_labels_and_registry_fail_closed` |
| Duplicate or dangling wire rows and invalid terminal ledger | Decode/encode rejects even if payload hashes are recomputed | `wire::duplicate_conflicting_dangling_and_ledger_rejected`; `wire::terminal_commit_and_ledger_mutations_fail_closed`; `wire::duplicate_keys_and_optional_extension_order_are_rejected` |
| Timeout, SIGTERM, SIGKILL, abnormal worker exit, descendant escaping process group | Typed incomplete outcome or recoverable restart; no survivor, provisional promotion, or leaked stage | `publication_lifecycle::bounded_timeout_reaps_worker_and_leaves_no_complete_file`; `publication_lifecycle::sigterm_cancels_before_commit_and_restart_cleans_staging`; `publication_lifecycle::real_sigkill_then_restart_does_not_promote_provisional_state`; `publication::actual_worker_abnormal_exit_is_incomplete`; `publication::partial_worker_stream_is_incomplete_and_timeout_kills_descendants` |
| Disk reserve, output-entry cap, worker-output cap | Inclusive admitted boundary; one below/over cap is typed rejection before `Complete` | `publication::disk_free_preflight_is_inclusive_at_the_declared_boundary`; `publication::output_entry_cap_reserves_room_for_restart_cleanup`; `publication::malformed_and_oversize_worker_frames_are_incomplete`; `publication_lifecycle::actual_output_entry_cap_fails_before_worker_or_complete` |
| Unsafe output permissions despite changing host reserve | The pure path gate returns `InvalidOutput` before probing disk; the profiled CLI test must independently observe `InvalidOutput` and may not count `UnsupportedProfile` as proof of path validation | `publication::unsafe_output_directory_rejects_before_disk_probe`; `publication_lifecycle::unsafe_output_directory_and_unadmitted_timeout_fail_closed` |
| Exact receipt replay, collision, failed post-rename sync | Existing equal bytes require a fresh successful directory sync; different bytes collide; failed sync is `DurabilityUnknown`, never falsely `Complete` | `publication::atomic_publication_is_idempotent_and_rejects_content_collisions`; `publication::post_rename_sync_error_is_unknown_not_incomplete`; `publication::all_four_formal_replay_gate_combinations_match_conjunction` |
| Deep generated lexical nesting, large flat body inventory, and bounded hash scratch | Owned capture, teardown, pinned-file digest, and directory-manifest digest terminate on a 64 KiB worker stack; no inference about rustc's internal stack | `adversarial_corpus::deep_generated_lexical_source_is_captured_and_destroyed_on_64k_stack`; `structural::maximal_flat_body_inventory_tears_down_on_64k_stack`; `structural::directory_manifest_hashes_large_files_on_64k_stack`; `tests::pinned_file_hash_uses_bounded_heap_scratch_on_64k_stack`; `publication::bounded_reader_runs_on_a_64k_stack`; `authority::deep_path_and_owned_teardown_are_stack_safe` |
| Exact run provenance, reserve and process containment, core-artifact observation, protected-worktree integrity | Every capped service has complete logs and hashed argv; host reserve/limit readings pass; cgroup is absent or has `populated=0` and no PID read from `cgroup.procs`; crash executable and host core policy are pinned, and the bounded inventory of all stored cores admits no new or modified entry (old-core removal is permitted); tracked/untracked file inventory and formal scratch cleanup are checked | [`qualify.sh`](../scripts/qualify.sh), using the verified T3a1 `capture_profile.sh` and `profile_gate.sh` |

## Execution and evidence interpretation

Run `rust-facts/driver/scripts/qualify.sh` from this exact clean T3a5
worktree. The script requires the pinned host/kernel/systemd/rustc identity,
the unchanged accepted T3a1 profile, and the T3a4 ancestor. It launches
offline one-job driver tests, driver Clippy, wire tests, CLI tests, and CLI
Clippy in five separate T3a1-bounded services. Each service has a 16 GiB
memory cap, no swap, a two-core quota, at most 128 processes, private
network, limited files/core dumps, and private temporary storage. It checks
the effective cgroup limits and host reserves, not merely requested options.
It also rechecks all four TLC models and Rocq modules, formatting, diff, and
the pgmcp bug gate.

For each service, the captured argv is NUL-delimited and SHA-256 hashed;
the complete capped log, exit status, cgroup state, source inventory before
and after, and manifest are placed in a lossless tar archive. The script
re-extracts every archived file to compare it with the original and verifies
the final archive SHA-256. A passing `FINAL_OK=1` requires all service, formal,
format, diff, bug-gate, provenance, source-integrity, new/modified-core-inventory,
and formal-scratch-cleanup checks to pass.
The core-store check reads only bounded filename, size, and modification-time
metadata. It rejects any new or changed stored record, permits deletion of an
old record, and makes no claim that a transient core could never have existed
between the two observations.
The exact archive digest and clean commit, not a console tail, identify the
evidence. A reviewer must independently reconstruct this matrix, rerun the
suite on the exact commit, and record any unsupported or untested path as
unknown rather than claiming a pass.

This is historical isolated development evidence. Non-empty Copy/Move SITE
rows are implemented by the separate T4b0a source task; post-merge
qualification remains with its T4b0 parent. Earlier driver post-merge
compatibility and release evidence belong to #7757;
G10 owns product policy. The local 64 KiB tests cover crate-owned arbitrary
depth and destruction only; they cannot establish a stack bound for rustc's
private native implementation.
