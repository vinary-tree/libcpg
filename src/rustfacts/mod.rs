//! Compiler-derived Rust facts, ingested from a published fact file.
//!
//! libcpg normally reasons from the tree-sitter parse of a source file. For
//! Rust, some questions cannot be answered from syntax alone: whether a use of
//! a local copies or moves it depends on trait resolution. The pinned compiler
//! driver under `rust-facts/driver` answers such questions from the compiler's
//! own mid-level representation and publishes them as a fact file.
//!
//! This module reads such a file. It never runs the compiler and links no
//! compiler library: the caller runs the driver and passes in the file bytes,
//! the exact source bytes, and the SHA-256 of the driver executable it ran.
//!
//! [`ingest_published`] is the only way to obtain a [`RustFacts`] value. It
//! succeeds only when three independent checks pass:
//!
//! 1. the producer receipt binds the file to the caller's source bytes and
//!    expected driver executable (`libcpg_rust_fact_wire::receipt`);
//! 2. the wire rows decode canonically against the same source bytes;
//! 3. every row is a Copy or a Move at a non-empty byte range inside the
//!    source text.
//!
//! Any failure returns a typed [`RustFactError`] and no facts. The rule is
//! modelled in `formal/rocq/RustFactsIngest.v` (invariants I0 to I4).
//!
//! The facts describe one compilation of one exact source text. They say
//! nothing about any other text, so every consumer must first confirm
//! [`RustFacts::describes_source`] for the source it is analysing.

use std::sync::Arc;

use libcpg_rust_fact_wire::receipt::{self, ReceiptError};
use libcpg_rust_fact_wire::{decode, Site, TrustedSource};

pub use libcpg_rust_fact_wire::Limits as WireLimits;

mod authz;
mod callgraph;
mod cancellation;
mod closures;
mod control;
mod join;
mod lifetimes;
mod loans;
mod locks;
mod receivers;
mod reconcile;
mod refine;
mod resolution;
mod store;
mod uses;

pub use callgraph::{
    analyze_effects_with_facts, call_overrides, callee_override, edge_changes, CallEdge,
    CallGraphOverrides, CalleeOverride, RefinedEffects,
};
pub use join::{join_sites, match_by_unique_key, JoinRefusal, SiteJoin, SiteMatch, UnmatchedSite};

pub use authz::{
    every_expected_guard_is_covered, guard_shape, guard_shape_is_covered, parameter_is_proved,
    refine_authz_with_resolutions, split_authz_findings, split_by_resolved_guards, GuardToken,
    ParameterEvidence, RefinedAuthzAnalysis,
};
pub use cancellation::{
    cancellation_drops, cancellation_rows, drop_at_cancellation, DropAtCancellation,
    DroppedAtCancellation, StoredType,
};
pub use closures::{
    admit_capture, admit_suspension, declaring_statement_end, join_captures, join_suspensions,
    place_capture, scope_spans_suspension, variables_in_scope_across_suspensions, CaptureFact,
    CaptureJoin, CaptureMatch, CaptureMode, ScopeAcrossSuspension, SuspensionFact, SuspensionJoin,
    SuspensionMatch,
};
pub use control::{
    control_summary, ingest_published_control, join_bodies, join_calls, summarize_terminators,
    BodyControl, BodyJoin, CallClass, CallFact, CallJoin, ControlIngestPolicy, ControlWireLimits,
    FunctionControlSummary, RustControlFacts, TerminatorFact, TerminatorSummary, UnwindAction,
};
pub use lifetimes::{
    admit_place_event, group_event, join_variable_lifetimes, LifetimeJoin, PlaceEventFact,
    PlaceEventKind, VariableLifetime,
};
pub use loans::{
    admit_loan, admit_stored, borrow_check_with_loan_facts, different_fields_refute,
    ended_loans_refute, join_loans, join_stored_variables, loan_is_attached,
    not_send_stored_across_suspensions, place_stored, split_by_different_fields,
    split_by_ended_loans, split_conflicts, LoanFact, LoanJoin, LoanKind, StoredAcrossSuspension,
    StoredJoin, StoredVariableFact,
};
pub use locks::{
    admit_lock, guard_is_held_at, guards_stored_across_suspensions, hold_end, hold_of,
    join_lock_acquisitions, lock_evidence_from_facts, lock_order_with_facts, ordered_steps,
    place_lock, GuardAcrossSuspension, LockAcquisitionFact, LockCall, LockHold, LockJoin,
    LockNotOrdered, LockOrderReport, LockPrimitive, LockResourceFact, LockResourceKind, LockSite,
};
pub use receivers::{borrowed_receiver_refutes, split_by_borrowed_receivers, split_moves};
pub use reconcile::{
    classify_unattached, classify_unattached_pair, reconcile, reconcile_family,
    reconcile_family_by, total_attached, total_facts, FactFamily, FamilyReconciliation,
    Reconciliation, Unattached,
};
pub use refine::{
    borrow_check_with_facts, place_capability_graph_with_facts, refine_with_copy_facts,
    AppliedCopyFact, RefinedBorrowReport, RefinedPcg,
};
pub use resolution::{
    admit_call, admit_candidate, admit_local_type, call_targets, candidate_offsets,
    enclosing_definition, join_call_resolutions, join_local_types, not_send_across_suspensions,
    withholds_send, without_parentheses, CallCandidateFact, CallKind, CallResolutionFact,
    CallTargets, LocalTypeFact, LocalTypeJoin, NotSendAcrossSuspension, ResolutionJoin,
    ResolvedCall, TypeProperty,
};
pub use store::{FactStore, UnitIndex, UnitTagged};
pub use uses::{
    admit_place_use, borrow_check_with_all_facts, disjoint_field_refutes, field_path_segments,
    ingest_published_uses, is_method_call_on, join_place_uses, paths_are_disjoint,
    place_capability_graph_with_all_facts, transfer_matches_expression, ImplicitBorrow, PathStep,
    PlaceAccess, PlaceUseFact, PlaceUseMatch, RustUseFacts, UseIngestPolicy, UseJoin,
    UseWireLimits,
};

#[cfg(test)]
mod authz_tests;
#[cfg(test)]
mod callgraph_tests;
#[cfg(test)]
mod cancellation_tests;
#[cfg(test)]
mod closures_tests;
#[cfg(test)]
mod consumers_tests;
#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod controls_tests;
#[cfg(test)]
mod join_tests;
#[cfg(test)]
mod lifetimes_tests;
#[cfg(test)]
mod loans_tests;
#[cfg(test)]
mod locks_tests;
#[cfg(test)]
mod receivers_tests;
#[cfg(test)]
mod reconcile_tests;
#[cfg(test)]
mod refine_tests;
#[cfg(test)]
mod resolution_tests;
#[cfg(test)]
mod scale_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod tamper_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod uses_tests;

/// Whether the compiler copied or moved the local at a use site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum SiteRelation {
    /// The operand's type is `Copy`; the source place stays usable.
    Copy,
    /// The operand is moved out of its place.
    Move,
}

/// One compiler-observed use of a local, at a byte range of the source text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SiteFact {
    /// Index into [`RustFacts::bodies`] of the function body containing the use.
    pub body: u32,
    /// Basic block of the use in the compiler's control-flow graph.
    pub basic_block: u32,
    /// Statement index inside that block.
    pub statement_index: u32,
    /// Compiler-local identifier of the used local, unique within the body.
    pub local: u32,
    /// First byte of the operand in the source text.
    pub start_byte: usize,
    /// One past the last byte of the operand in the source text.
    pub end_byte: usize,
    /// Copy or Move.
    pub relation: SiteRelation,
}

/// One function body the compiler analysed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct BodyFact {
    /// Per-unit opaque hash of the body's definition path. It is not stable
    /// across compiler versions and is not a symbol name.
    pub definition_hash: [u8; 16],
    /// Bounded human-readable name, for diagnostics only.
    pub diagnostic_name: Arc<str>,
}

/// Identity of the compilation a set of facts describes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FactUnit {
    /// Identity of the compilation unit: compiler build, target, arguments
    /// and source manifest.
    pub unit_identity: [u8; 32],
    /// SHA-256 of the exact source bytes that were compiled.
    pub source_sha256: [u8; 32],
    /// Length in bytes of that source text.
    pub source_bytes: usize,
    /// SHA-256 of the driver executable, as the caller expected it.
    pub worker_sha256: [u8; 32],
    /// SHA-256 of the canonical wire bytes.
    pub wire_sha256: [u8; 32],
    /// Label under which the driver recorded the source file.
    pub path_label: Arc<str>,
    /// Minor version of the wire schema the file used.
    pub schema_minor: u16,
}

/// What the caller requires of a fact file before its facts are used.
#[derive(Debug, Clone, Copy)]
pub struct IngestPolicy {
    /// SHA-256 of the driver executable the caller ran. The receipt is not a
    /// signature: take this value from a trusted place, normally by hashing
    /// the executable.
    pub expected_worker_sha256: [u8; 32],
    /// Admission bounds for the wire bytes, the source text and every row
    /// table. There is no unbounded default.
    pub limits: WireLimits,
}

/// Why one site row was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SiteRefusal {
    /// The relation code is neither Copy (1) nor Move (2).
    #[error("relation code {0} is neither Copy nor Move")]
    Relation(u8),
    /// The byte range is empty or reversed.
    #[error("byte range {start}..{end} is empty or reversed")]
    EmptyRange {
        /// First byte.
        start: u64,
        /// One past the last byte.
        end: u64,
    },
    /// The byte range ends after the end of the source text.
    #[error("byte range ends at {end}, past the {source_bytes}-byte source")]
    OutsideSource {
        /// One past the last byte.
        end: u64,
        /// Length of the source text.
        source_bytes: usize,
    },
    /// The row names a body that the file does not declare.
    #[error("body index {0} is not declared")]
    Body(u32),
}

/// Why a fact file was refused. No facts are returned with any of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RustFactError {
    /// The source text or its label exceeds the caller's bounds.
    #[error("the source text or its label exceeds the admission bounds")]
    SourceLimit,
    /// The producer receipt does not bind the file to the caller's inputs.
    #[error("receipt refused: {0}")]
    Receipt(ReceiptError),
    /// The wire rows are not one canonical complete artifact for this source.
    #[error("wire bytes refused: {0}")]
    Decode(libcpg_rust_fact_wire::Error),
    /// A row is not usable; `index` is its position in the decoded order.
    #[error("site row {index} refused: {refusal}")]
    Site {
        /// Position of the row in the decoded order.
        index: usize,
        /// The reason.
        refusal: SiteRefusal,
    },
    /// A control row carries a code outside the pinned registry or names an
    /// undeclared body.
    #[error("a control row is outside the pinned registry")]
    ControlRow,
    /// A place-use row carries a code outside the pinned registry or a
    /// range outside the source text.
    #[error("a place-use row is outside the pinned registry")]
    PlaceUseRow,
    /// A buffer for the facts could not be allocated.
    #[error("allocation failed while ingesting facts")]
    Allocation,
}

/// Verified compiler facts for one exact source text.
///
/// The fields are private and [`ingest_published`] is the only constructor,
/// so holding a value proves that the three ingestion checks passed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RustFacts {
    unit: FactUnit,
    bodies: Vec<BodyFact>,
    sites: Vec<SiteFact>,
}

impl RustFacts {
    /// Identity of the compilation these facts describe.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// The analysed function bodies; [`SiteFact::body`] indexes this slice.
    #[must_use]
    pub fn bodies(&self) -> &[BodyFact] {
        &self.bodies
    }

    /// Every Copy or Move use the compiler observed, in canonical wire order.
    #[must_use]
    pub fn sites(&self) -> &[SiteFact] {
        &self.sites
    }

    /// Whether these facts describe exactly `source`. A consumer must check
    /// this for the text it analyses before using any fact.
    #[must_use]
    pub fn describes_source(&self, source: &[u8]) -> bool {
        self.unit.describes_source(source)
    }
}

impl FactUnit {
    /// Whether this compilation compiled exactly `source`.
    #[must_use]
    pub fn describes_source(&self, source: &[u8]) -> bool {
        source.len() == self.source_bytes && receipt::sha256(source) == self.source_sha256
    }
}

/// Converts one decoded row into a typed fact, or says why it is unusable.
///
/// `source_bytes` is the length of the source text and `bodies` the number of
/// declared bodies.
pub fn admit_site(
    site: &Site,
    source_bytes: usize,
    bodies: usize,
) -> Result<SiteFact, SiteRefusal> {
    let relation = match site.relation {
        1 => SiteRelation::Copy,
        2 => SiteRelation::Move,
        other => return Err(SiteRefusal::Relation(other)),
    };
    if site.start_byte >= site.end_byte {
        return Err(SiteRefusal::EmptyRange {
            start: site.start_byte,
            end: site.end_byte,
        });
    }
    let end_byte = match usize::try_from(site.end_byte) {
        Ok(end) if end <= source_bytes => end,
        _ => {
            return Err(SiteRefusal::OutsideSource {
                end: site.end_byte,
                source_bytes,
            });
        }
    };
    match usize::try_from(site.body_id) {
        Ok(body) if body < bodies => {}
        _ => return Err(SiteRefusal::Body(site.body_id)),
    }
    Ok(SiteFact {
        body: site.body_id,
        basic_block: site.basic_block,
        statement_index: site.statement_index,
        local: site.local_id,
        // `start < end <= source_bytes`, so the start also fits.
        start_byte: site.start_byte as usize,
        end_byte,
        relation,
    })
}

/// Reads a published fact file for `source`.
///
/// `file` is the whole published file. `source` is the exact text the caller
/// is analysing, and `path_label` the label the driver recorded for it: the
/// canonical absolute path of the file it compiled. Returns the facts when the receipt, the canonical
/// decoding and every row are accepted, and the first refusal otherwise.
pub fn ingest_published(
    file: &[u8],
    source: &[u8],
    path_label: &str,
    policy: &IngestPolicy,
) -> Result<RustFacts, RustFactError> {
    let limits = &policy.limits;
    if source.len() > limits.total_source_bytes || path_label.len() > limits.label_bytes {
        return Err(RustFactError::SourceLimit);
    }
    let checked = receipt::check_receipt(
        file,
        source,
        policy.expected_worker_sha256,
        limits.artifact_bytes,
    )
    .map_err(RustFactError::Receipt)?;

    let mut source_copy = Vec::new();
    source_copy
        .try_reserve_exact(source.len())
        .map_err(|_| RustFactError::Allocation)?;
    source_copy.extend_from_slice(source);
    let trusted = TrustedSource {
        path_label: path_label.to_owned(),
        bytes: source_copy,
    };
    let artifact = decode(checked.wire, core::slice::from_ref(&trusted), limits)
        .map_err(RustFactError::Decode)?;

    let mut sites = Vec::new();
    sites
        .try_reserve_exact(artifact.sites.len())
        .map_err(|_| RustFactError::Allocation)?;
    for (index, site) in artifact.sites.iter().enumerate() {
        let fact = admit_site(site, source.len(), artifact.bodies.len())
            .map_err(|refusal| RustFactError::Site { index, refusal })?;
        sites.push(fact);
    }
    let mut bodies = Vec::new();
    bodies
        .try_reserve_exact(artifact.bodies.len())
        .map_err(|_| RustFactError::Allocation)?;
    for body in &artifact.bodies {
        bodies.push(BodyFact {
            definition_hash: body.opaque_def_path_hash,
            diagnostic_name: Arc::from(body.diagnostic_name.as_str()),
        });
    }
    Ok(RustFacts {
        unit: FactUnit {
            unit_identity: checked.unit_identity,
            source_sha256: checked.source_sha256,
            source_bytes: source.len(),
            worker_sha256: checked.worker_sha256,
            wire_sha256: checked.wire_sha256,
            path_label: Arc::from(path_label),
            schema_minor: artifact.minor,
        },
        bodies,
        sites,
    })
}
