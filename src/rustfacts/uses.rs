//! Compiler place-use facts: uses through a field path, and borrows.
//!
//! The site profile says what the compiler did with a whole local. It says
//! nothing about `pair.left` (one field of `pair` is copied; `pair` is not
//! moved) or about borrows. Syntax cannot tell a field copy from a field
//! move, so the syntactic ownership graph treats `let n = pair.left;` as a
//! move of `pair`, and a later use of `pair` as a use after move.
//!
//! [`ingest_published_uses`] reads a place-use fact file; [`join_place_uses`]
//! pairs its rows with graph nodes by exact byte range; and
//! [`borrow_check_with_all_facts`] removes a syntactic move when the
//! compiler copied the field, and drops a use-after-move finding when the
//! move and the later use touch different fields of one local. The join
//! also reports how each method call takes its receiver. Modelled in
//! `formal/rocq/RustFactsUseJoin.v` (invariants T0 to T9).

use std::sync::Arc;

use libcpg_rust_fact_wire::events;
use libcpg_rust_fact_wire::receipt;
use libcpg_rust_fact_wire::uses::{
    PlaceUse, ACCESS_COPY, ACCESS_MOVE, ACCESS_MUT_BORROW, ACCESS_SHARED_BORROW,
    ACCESS_TWO_PHASE_MUT_BORROW, MAX_PATH, PATH_CONSTANT_INDEX, PATH_DEREF, PATH_DOWNCAST_BASE,
    PATH_DOWNCAST_LIMIT, PATH_FIELD_LIMIT, PATH_INDEX, PATH_SUBSLICE, PATH_UNUSED,
};
use libcpg_rust_fact_wire::TrustedSource;

use crate::analysis::{
    borrow_check_from_pcg, place_capability_graph, BorrowViolation, BorrowViolationKind,
};
use crate::graph::{CodePropertyGraph, CpgNodeKind, NodeId, PlaceCapabilityEdgeKind};

use super::{
    admit_call, admit_candidate, admit_capture, admit_loan, admit_local_type, admit_lock,
    admit_place_event, admit_site, admit_stored, admit_suspension, candidate_offsets,
    match_by_unique_key, refine_with_copy_facts, CallCandidateFact, CallResolutionFact,
    CaptureFact, FactUnit, JoinRefusal, LoanFact, LocalTypeFact, LockAcquisitionFact,
    PlaceEventFact, RefinedBorrowReport, RefinedPcg, RustFactError, SiteFact, SiteJoin,
    SiteRelation, StoredVariableFact, SuspensionFact,
};

pub use libcpg_rust_fact_wire::events::EventLimits as UseWireLimits;

/// What a statement does with a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum PlaceAccess {
    /// The place is copied; its owner keeps it.
    Copy,
    /// The place is moved out of.
    Move,
    /// `&place`.
    SharedBorrow,
    /// `&mut place`.
    MutBorrow,
    /// The implicit `&mut` of a method receiver.
    TwoPhaseMutBorrow,
}

impl PlaceAccess {
    /// Whether the access is a borrow.
    #[must_use]
    pub const fn is_borrow(self) -> bool {
        matches!(
            self,
            Self::SharedBorrow | Self::MutBorrow | Self::TwoPhaseMutBorrow
        )
    }
}

/// One step from a local to the place a statement uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum PathStep {
    /// A field, by declaration index.
    Field(u32),
    /// A dereference.
    Deref,
    /// An enum variant, by index (`Some` in `Some(x)`).
    Variant(u32),
    /// An element at a run-time index (`values[i]`). The index is not
    /// recorded, so two such steps may name the same element.
    Index,
    /// An element at a constant offset (`[first, ..]`); offset not recorded.
    ConstantIndex,
    /// A subslice (`[_, rest @ ..]`); bounds not recorded.
    Subslice,
}

/// One compiler-observed use of a place through a path, or borrow of a place.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct PlaceUseFact {
    /// Index of the function body in the fact file.
    pub body: u32,
    /// Basic block of the statement.
    pub basic_block: u32,
    /// Index of the statement in its block.
    pub statement_index: u32,
    /// Compiler local the path starts from.
    pub base_local: u32,
    /// First byte of the expression in the source text.
    pub start_byte: usize,
    /// One past the last byte of the expression.
    pub end_byte: usize,
    /// What the statement does with the place.
    pub access: PlaceAccess,
    /// Steps from the local to the place; empty for the local itself.
    pub path: Vec<PathStep>,
}

/// What the caller requires of a place-use fact file.
#[derive(Debug, Clone, Copy)]
pub struct UseIngestPolicy {
    /// SHA-256 of the driver executable the caller ran.
    pub expected_worker_sha256: [u8; 32],
    /// Admission bounds for the wire bytes, source text and rows.
    pub limits: UseWireLimits,
}

/// Verified compiler place-use facts for one exact source text.
///
/// The fields are private and [`ingest_published_uses`] is the only
/// constructor.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RustUseFacts {
    unit: FactUnit,
    uses: Vec<PlaceUseFact>,
    events: Vec<PlaceEventFact>,
    captures: Vec<CaptureFact>,
    suspensions: Vec<SuspensionFact>,
    calls: Vec<CallResolutionFact>,
    call_candidates: Vec<CallCandidateFact>,
    local_types: Vec<LocalTypeFact>,
    loans: Vec<LoanFact>,
    stored_variables: Vec<StoredVariableFact>,
    lock_acquisitions: Vec<LockAcquisitionFact>,
    locks_reported: bool,
    variable_transfers: Vec<SiteFact>,
    body_definitions: Vec<[u8; 16]>,
    resolution_excluded: u64,
}

impl RustUseFacts {
    /// Identity of the compilation these facts describe.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// The place uses, ordered by body, block and statement.
    #[must_use]
    pub fn uses(&self) -> &[PlaceUseFact] {
        &self.uses
    }

    /// The storage and drop events, ordered by body, block and position.
    #[must_use]
    pub fn events(&self) -> &[PlaceEventFact] {
        &self.events
    }

    /// What closures and async bodies capture, ordered by body and position
    /// in the capture list.
    #[must_use]
    pub fn captures(&self) -> &[CaptureFact] {
        &self.captures
    }

    /// Where async bodies may suspend, ordered by body and block.
    #[must_use]
    pub fn suspensions(&self) -> &[SuspensionFact] {
        &self.suspensions
    }

    /// How the compiler resolved each call written in the source, ordered
    /// by body and block.
    #[must_use]
    pub fn calls(&self) -> &[CallResolutionFact] {
        &self.calls
    }

    /// The candidates of every open call, grouped by call in the order of
    /// [`Self::calls`].
    #[must_use]
    pub fn call_candidates(&self) -> &[CallCandidateFact] {
        &self.call_candidates
    }

    /// The candidates of `call`, which must be one of [`Self::calls`].
    #[must_use]
    pub fn candidates_of(&self, call: &CallResolutionFact) -> &[CallCandidateFact] {
        self.call_candidates
            .get(call.first_candidate..call.first_candidate + call.candidate_count)
            .unwrap_or(&[])
    }

    /// The type facts of the variables written in the source, ordered by
    /// body and the compiler's variable number.
    #[must_use]
    pub fn local_types(&self) -> &[LocalTypeFact] {
        &self.local_types
    }

    /// How many calls and variables, over all bodies, the driver saw but
    /// could not record, for example because one is written inside a
    /// macro call and has no place in the source text. When this is not
    /// zero, [`Self::calls`] and [`Self::local_types`] may be missing
    /// rows, and a consumer that reasons from the absence of a row
    /// ("no other variable has this name") must not.
    #[must_use]
    pub fn resolution_excluded(&self) -> u64 {
        self.resolution_excluded
    }

    /// Every borrow the borrow checker saw whose expression is text the
    /// user wrote, in the order the driver reported them.
    #[must_use]
    pub fn loans(&self) -> &[LoanFact] {
        &self.loans
    }

    /// The variables each suspension keeps in the state of its async
    /// body, in the order the driver reported them.
    #[must_use]
    pub fn stored_variables(&self) -> &[StoredVariableFact] {
        &self.stored_variables
    }

    /// Every copy and move of a whole variable: the rows of the site
    /// profile, which a place-use file carries too. [`uses`](Self::uses)
    /// holds only transfers through a path, so a statement such as
    /// `drop(guard)` is found here.
    #[must_use]
    pub fn variable_transfers(&self) -> &[SiteFact] {
        &self.variable_transfers
    }

    /// Every call the compiler resolved to an acquiring method of a
    /// standard-library lock, ordered by body and basic block. Empty when
    /// [`locks_reported`](Self::locks_reported) is `false`.
    #[must_use]
    pub fn lock_acquisitions(&self) -> &[LockAcquisitionFact] {
        &self.lock_acquisitions
    }

    /// Whether the fact file reports locks. A file published before lock
    /// facts existed does not; its empty list of acquisitions then says
    /// nothing about the source.
    #[must_use]
    pub fn locks_reported(&self) -> bool {
        self.locks_reported
    }

    /// The definition path hash of each body, indexed by body.
    #[must_use]
    pub fn body_definitions(&self) -> &[[u8; 16]] {
        &self.body_definitions
    }

    /// The body `call` reaches, when the compiler resolved it to one
    /// definition whose body is in this file: a function, a method or a
    /// closure of the same source text.
    #[must_use]
    pub fn callee_body(&self, call: &CallResolutionFact) -> Option<u32> {
        let resolved = call.resolved?;
        self.body_definitions
            .iter()
            .position(|definition| *definition == resolved)
            .and_then(|body| u32::try_from(body).ok())
    }

    /// The same facts presented as a different compilation, for tests of
    /// the checks that refuse to combine two compilations.
    #[cfg(test)]
    pub(crate) fn as_another_compilation(&self) -> Self {
        let mut other = self.clone();
        other.unit.wire_sha256[0] ^= 1;
        other
    }
}

/// Converts one decoded row into a typed fact, or `None` when a field is
/// outside the registry or the range is not inside the source text.
#[must_use]
pub fn admit_place_use(row: &PlaceUse, source_bytes: usize, bodies: usize) -> Option<PlaceUseFact> {
    let access = match row.access {
        ACCESS_COPY => PlaceAccess::Copy,
        ACCESS_MOVE => PlaceAccess::Move,
        ACCESS_SHARED_BORROW => PlaceAccess::SharedBorrow,
        ACCESS_MUT_BORROW => PlaceAccess::MutBorrow,
        ACCESS_TWO_PHASE_MUT_BORROW => PlaceAccess::TwoPhaseMutBorrow,
        _ => return None,
    };
    let path_len = usize::from(row.path_len);
    let start_byte = usize::try_from(row.start_byte).ok()?;
    let end_byte = usize::try_from(row.end_byte).ok()?;
    if (row.body as usize) >= bodies
        || path_len > MAX_PATH
        || start_byte >= end_byte
        || end_byte > source_bytes
        || (path_len == 0 && !access.is_borrow())
        || row.path[path_len..].iter().any(|&slot| slot != PATH_UNUSED)
    {
        return None;
    }
    let mut path = Vec::with_capacity(path_len);
    for &step in &row.path[..path_len] {
        path.push(match step {
            PATH_DEREF => PathStep::Deref,
            PATH_INDEX => PathStep::Index,
            PATH_CONSTANT_INDEX => PathStep::ConstantIndex,
            PATH_SUBSLICE => PathStep::Subslice,
            field if field < PATH_FIELD_LIMIT => PathStep::Field(field),
            variant if variant < PATH_DOWNCAST_LIMIT => {
                PathStep::Variant(variant - PATH_DOWNCAST_BASE)
            }
            _ => return None,
        });
    }
    Some(PlaceUseFact {
        body: row.body,
        basic_block: row.basic_block,
        statement_index: row.statement_index,
        base_local: row.base_local,
        start_byte,
        end_byte,
        access,
        path,
    })
}

/// Reads a published place-use fact file for `source`: place uses, and
/// storage and drop events.
///
/// `path_label` is the label the driver recorded: the canonical absolute
/// path of the file it compiled. Returns the facts when the receipt, the
/// canonical decoding and every row are accepted, and the first refusal
/// otherwise.
pub fn ingest_published_uses(
    file: &[u8],
    source: &[u8],
    path_label: &str,
    policy: &UseIngestPolicy,
) -> Result<RustUseFacts, RustFactError> {
    let limits = &policy.limits;
    let base_limits = &limits.uses.base;
    if source.len() > base_limits.total_source_bytes || path_label.len() > base_limits.label_bytes {
        return Err(RustFactError::SourceLimit);
    }
    let checked = receipt::check_receipt(
        file,
        source,
        policy.expected_worker_sha256,
        base_limits.artifact_bytes,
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
    let events::EventArtifact {
        uses: artifact,
        events: event_rows,
        captures: capture_rows,
        suspensions: suspension_rows,
        resolution: resolution_rows,
        loans: loan_rows,
        locks: lock_rows,
        ..
    } = events::decode(checked.wire, core::slice::from_ref(&trusted), limits)
        .map_err(RustFactError::Decode)?;
    let mut uses = Vec::new();
    uses.try_reserve_exact(artifact.uses.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &artifact.uses {
        uses.push(
            admit_place_use(row, source.len(), artifact.base.bodies.len())
                .ok_or(RustFactError::PlaceUseRow)?,
        );
    }
    let mut events = Vec::new();
    events
        .try_reserve_exact(event_rows.len())
        .map_err(|_| RustFactError::Allocation)?;
    for event in &event_rows {
        events.push(
            admit_place_event(event, source.len(), artifact.base.bodies.len())
                .ok_or(RustFactError::PlaceUseRow)?,
        );
    }
    let bodies = artifact.base.bodies.len();
    let mut captures = Vec::new();
    captures
        .try_reserve_exact(capture_rows.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &capture_rows {
        captures.push(admit_capture(row, source.len(), bodies).ok_or(RustFactError::PlaceUseRow)?);
    }
    let mut suspensions = Vec::new();
    suspensions
        .try_reserve_exact(suspension_rows.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &suspension_rows {
        suspensions
            .push(admit_suspension(row, source.len(), bodies).ok_or(RustFactError::PlaceUseRow)?);
    }
    // Calls and candidates are both ordered by (body, block), so each
    // call's candidates are the next `candidates` rows.
    let mut calls = Vec::new();
    calls
        .try_reserve_exact(resolution_rows.calls.len())
        .map_err(|_| RustFactError::Allocation)?;
    let counts: Vec<usize> = resolution_rows
        .calls
        .iter()
        .map(|row| usize::from(row.candidates))
        .collect();
    let offsets = candidate_offsets(&counts, resolution_rows.candidates.len())
        .ok_or(RustFactError::PlaceUseRow)?;
    for (row, first_candidate) in resolution_rows.calls.iter().zip(offsets) {
        calls.push(
            admit_call(row, source.len(), bodies, first_candidate)
                .ok_or(RustFactError::PlaceUseRow)?,
        );
    }
    let mut call_candidates = Vec::new();
    call_candidates
        .try_reserve_exact(resolution_rows.candidates.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &resolution_rows.candidates {
        call_candidates
            .push(admit_candidate(row, source.len(), bodies).ok_or(RustFactError::PlaceUseRow)?);
    }
    let mut local_types = Vec::new();
    local_types
        .try_reserve_exact(resolution_rows.local_types.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &resolution_rows.local_types {
        local_types
            .push(admit_local_type(row, source.len(), bodies).ok_or(RustFactError::PlaceUseRow)?);
    }
    let mut loans = Vec::new();
    loans
        .try_reserve_exact(loan_rows.loans.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &loan_rows.loans {
        loans.push(admit_loan(row, source.len(), bodies).ok_or(RustFactError::PlaceUseRow)?);
    }
    let mut stored_variables = Vec::new();
    stored_variables
        .try_reserve_exact(loan_rows.stored.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &loan_rows.stored {
        stored_variables
            .push(admit_stored(row, source.len(), bodies).ok_or(RustFactError::PlaceUseRow)?);
    }
    let mut variable_transfers = Vec::new();
    variable_transfers
        .try_reserve_exact(artifact.base.sites.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &artifact.base.sites {
        variable_transfers
            .push(admit_site(row, source.len(), bodies).map_err(|_| RustFactError::PlaceUseRow)?);
    }
    let locks_reported = lock_rows.reported();
    let mut lock_acquisitions = Vec::new();
    lock_acquisitions
        .try_reserve_exact(lock_rows.acquisitions.len())
        .map_err(|_| RustFactError::Allocation)?;
    for row in &lock_rows.acquisitions {
        lock_acquisitions
            .push(admit_lock(row, source.len(), bodies).ok_or(RustFactError::PlaceUseRow)?);
    }
    let resolution_excluded = resolution_rows
        .ledgers
        .iter()
        .fold(0_u64, |total, ledger| total.saturating_add(ledger.excluded));
    let mut body_definitions = Vec::new();
    body_definitions
        .try_reserve_exact(bodies)
        .map_err(|_| RustFactError::Allocation)?;
    body_definitions.extend(
        artifact
            .base
            .bodies
            .iter()
            .map(|body| body.opaque_def_path_hash),
    );
    Ok(RustUseFacts {
        unit: FactUnit {
            unit_identity: checked.unit_identity,
            source_sha256: checked.source_sha256,
            source_bytes: source.len(),
            worker_sha256: checked.worker_sha256,
            wire_sha256: checked.wire_sha256,
            path_label: Arc::from(path_label),
            schema_minor: artifact.base.minor,
        },
        uses,
        events,
        captures,
        suspensions,
        calls,
        call_candidates,
        local_types,
        loans,
        stored_variables,
        lock_acquisitions,
        locks_reported,
        variable_transfers,
        body_definitions,
        resolution_excluded,
    })
}

/// A compiler row paired with the graph relation it describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct PlaceUseMatch {
    /// Index of the fact in [`RustUseFacts::uses`].
    pub fact: usize,
    /// Expression node of the transfer or borrow (`pair.left`, `&text`).
    pub operation: NodeId,
    /// Node of the local the relation starts from (`pair`, `text`).
    pub operand: NodeId,
    /// What the compiler did.
    pub access: PlaceAccess,
}

/// A borrow the compiler inserted for a method receiver, which has no
/// expression of its own in the source (`text.len()`, `items.push(1)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ImplicitBorrow {
    /// Index of the fact in [`RustUseFacts::uses`].
    pub fact: usize,
    /// Byte range of the receiver expression.
    pub start_byte: usize,
    /// One past the last byte of the receiver expression.
    pub end_byte: usize,
    /// Shared, or two-phase mutable.
    pub access: PlaceAccess,
}

/// The result of pairing place-use facts with graph relations.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct UseJoin {
    unit: FactUnit,
    matched: Vec<PlaceUseMatch>,
    copied_operands: Vec<NodeId>,
    implicit_borrows: Vec<ImplicitBorrow>,
    receivers: Vec<(NodeId, PlaceAccess)>,
    /// Byte range of the receiver expression of each call in `receivers`,
    /// in the same order.
    receiver_ranges: Vec<(usize, usize)>,
    compiler_only: Vec<usize>,
    facts: Arc<[PlaceUseFact]>,
}

impl UseJoin {
    /// Identity of the compilation whose facts were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Paired facts, ordered by fact index.
    #[must_use]
    pub fn matched(&self) -> &[PlaceUseMatch] {
        &self.matched
    }

    /// Whether the compiler copied a field out of the local at `operand`:
    /// a matched Copy fact for a field path that starts at that node.
    #[must_use]
    pub fn copy_at(&self, operand: NodeId) -> bool {
        self.copied_operands.binary_search(&operand).is_ok()
    }

    /// What the compiler did at the expression node `operation`, if paired.
    #[must_use]
    pub fn access_at(&self, operation: NodeId) -> Option<PlaceAccess> {
        self.matched
            .iter()
            .find(|pair| pair.operation == operation)
            .map(|pair| pair.access)
    }

    /// The fact paired with the relation that has `node` as its expression
    /// or as the local it starts from.
    #[must_use]
    pub fn fact_at(&self, node: NodeId) -> Option<&PlaceUseFact> {
        self.matched
            .iter()
            .find(|pair| pair.operation == node || pair.operand == node)
            .and_then(|pair| self.facts.get(pair.fact))
    }

    /// How the method call at the graph node `call` borrows its receiver:
    /// [`PlaceAccess::SharedBorrow`] or [`PlaceAccess::TwoPhaseMutBorrow`].
    /// `None` when the compiler recorded no receiver borrow for it, for
    /// example when the receiver is taken by value.
    #[must_use]
    pub fn receiver_mode_at(&self, call: NodeId) -> Option<PlaceAccess> {
        self.receivers
            .binary_search_by_key(&call, |&(node, _)| node)
            .ok()
            .map(|index| self.receivers[index].1)
    }

    /// The byte range of the receiver expression the compiler borrowed for
    /// the method call at `call`, with how it borrowed it.
    #[must_use]
    pub fn borrowed_receiver_at(&self, call: NodeId) -> Option<((usize, usize), PlaceAccess)> {
        self.receivers
            .binary_search_by_key(&call, |&(node, _)| node)
            .ok()
            .map(|index| (self.receiver_ranges[index], self.receivers[index].1))
    }

    /// Method calls whose receiver borrow the compiler recorded, by node.
    #[must_use]
    pub fn receiver_modes(&self) -> &[(NodeId, PlaceAccess)] {
        &self.receivers
    }

    /// Receiver borrows the compiler inserted, in fact order.
    #[must_use]
    pub fn implicit_borrows(&self) -> &[ImplicitBorrow] {
        &self.implicit_borrows
    }

    /// Indices of facts that were neither paired nor reported as implicit
    /// borrows: compiler temporaries, reborrows, repeated or unmatched ranges.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_plain_identifier(text: &[u8]) -> bool {
    match text.split_first() {
        Some((first, rest)) => {
            (first.is_ascii_alphabetic() || *first == b'_')
                && rest.iter().copied().all(is_identifier_byte)
        }
        None => false,
    }
}

/// The number of `.name` segments when `text` is exactly an identifier
/// followed by one or more of them (`pair.left`, `pair.inner.0`), else `None`.
#[must_use]
pub fn field_path_segments(text: &[u8]) -> Option<usize> {
    let mut parts = text.split(|&byte| byte == b'.');
    if !is_plain_identifier(parts.next()?) {
        return None;
    }
    let mut segments = 0;
    for part in parts {
        if part.is_empty() || !part.iter().copied().all(is_identifier_byte) {
            return None;
        }
        segments += 1;
    }
    (segments > 0).then_some(segments)
}

/// Whether a fact may be paired with a syntactic transfer whose expression
/// text is `operation_text`: the fact is a Copy or Move through fields only,
/// and the text is the local followed by exactly that many field names.
#[must_use]
pub fn transfer_matches_expression(fact: &PlaceUseFact, operation_text: &[u8]) -> bool {
    !fact.access.is_borrow()
        && fact
            .path
            .iter()
            .all(|step| matches!(step, PathStep::Field(_)))
        && field_path_segments(operation_text) == Some(fact.path.len())
}

/// Whether two paths from one local name places that cannot overlap: at
/// the first position where they differ, both steps are fields.
///
/// A path and any extension of it overlap (`pair` and `pair.left`), so they
/// are not disjoint. Paths that differ at a dereference, an enum variant,
/// an index or a subslice are not treated as disjoint: their offsets are
/// not recorded, so they may name the same element.
#[must_use]
pub fn paths_are_disjoint(first: &[PathStep], second: &[PathStep]) -> bool {
    first
        .iter()
        .zip(second)
        .find(|(left, right)| left != right)
        .is_some_and(|pair| matches!(pair, (PathStep::Field(_), PathStep::Field(_))))
}

/// Whether the facts for a move and for a later use show that the use does
/// not touch what was moved: both are in one body, start from one compiler
/// local, and their paths are disjoint.
#[must_use]
pub fn disjoint_field_refutes(moved: &PlaceUseFact, used: &PlaceUseFact) -> bool {
    moved.body == used.body
        && moved.base_local == used.base_local
        && paths_are_disjoint(&moved.path, &used.path)
}

/// Whether `rest`, the source text right after a receiver expression, makes
/// that expression the receiver of a method call: `.name(`.
#[must_use]
pub fn is_method_call_on(rest: &[u8]) -> bool {
    let Some((b'.', name)) = rest.split_first() else {
        return false;
    };
    let length = name
        .iter()
        .take_while(|&&byte| is_identifier_byte(byte))
        .count();
    length > 0 && !name[0].is_ascii_digit() && name.get(length) == Some(&b'(')
}

fn range_of(cpg: &CodePropertyGraph, node: NodeId) -> (usize, usize) {
    cpg.node(node).map_or((usize::MAX, usize::MAX), |node| {
        (node.range.start as usize, node.range.end as usize)
    })
}

/// Pairs each place-use fact with the graph relation whose expression has
/// exactly the same byte range, when that range occurs once on each side.
///
/// * A Copy or Move through fields pairs with a syntactic move whose
///   expression is the local followed by the same number of field names.
/// * A borrow pairs with a syntactic borrow expression (`&x`, `&mut x`) of
///   the same mutability.
/// * A borrow of a whole local whose text is a plain identifier is reported
///   as an implicit receiver borrow.
///
/// Everything else stays compiler-only. Refused when the graph does not
/// carry the source text the facts describe.
pub fn join_place_uses(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<UseJoin, JoinRefusal> {
    let source = cpg
        .source_code()
        .ok_or(JoinRefusal::SourceUnavailable)?
        .as_bytes();
    if !facts.unit().describes_source(source) {
        return Err(JoinRefusal::SourceMismatch);
    }
    // Candidate relations: (operation, operand, kind), one per operation.
    let mut relations = Vec::new();
    for function in cpg.functions() {
        let pcg = place_capability_graph(cpg, function.id)?;
        relations.extend(
            pcg.capability_edges
                .iter()
                .filter(|edge| edge.operation != edge.evidence.operand)
                .map(|edge| (edge.operation, edge.evidence.operand, edge.kind)),
        );
    }
    relations.sort_unstable_by_key(|&(operation, operand, _)| (operation, operand));
    relations.dedup_by_key(|relation| relation.0);
    let relation_keys: Vec<(usize, usize)> = relations
        .iter()
        .map(|&(operation, _, _)| range_of(cpg, operation))
        .collect();
    let uses = facts.uses();
    let fact_keys: Vec<(usize, usize)> = uses
        .iter()
        .map(|fact| (fact.start_byte, fact.end_byte))
        .collect();

    let mut matched = Vec::with_capacity(uses.len().min(relations.len()));
    let mut paired = vec![false; uses.len()];
    for (fact_position, relation_position) in match_by_unique_key(&fact_keys, &relation_keys) {
        let fact = &uses[fact_position];
        let (operation, operand, kind) = relations[relation_position];
        let text = &source[fact.start_byte..fact.end_byte];
        let agrees = match kind {
            PlaceCapabilityEdgeKind::Move => transfer_matches_expression(fact, text),
            PlaceCapabilityEdgeKind::SharedBorrow => fact.access == PlaceAccess::SharedBorrow,
            PlaceCapabilityEdgeKind::MutableBorrow => fact.access == PlaceAccess::MutBorrow,
            _ => false,
        };
        if agrees {
            paired[fact_position] = true;
            matched.push(PlaceUseMatch {
                fact: fact_position,
                operation,
                operand,
                access: fact.access,
            });
        }
    }
    let mut implicit_borrows = Vec::new();
    let mut compiler_only = Vec::new();
    for (position, fact) in uses.iter().enumerate() {
        if paired[position] {
            continue;
        }
        let receiver = fact.path.is_empty()
            && matches!(
                fact.access,
                PlaceAccess::SharedBorrow | PlaceAccess::TwoPhaseMutBorrow
            )
            && is_plain_identifier(&source[fact.start_byte..fact.end_byte]);
        if receiver {
            implicit_borrows.push(ImplicitBorrow {
                fact: position,
                start_byte: fact.start_byte,
                end_byte: fact.end_byte,
                access: fact.access,
            });
        } else {
            compiler_only.push(position);
        }
    }
    // Receiver mode: an implicit borrow whose expression starts a method
    // call. Of the calls that start there, the innermost is the one that
    // takes this receiver.
    let mut receivers = Vec::with_capacity(implicit_borrows.len());
    for borrow in &implicit_borrows {
        if !is_method_call_on(&source[borrow.end_byte..]) {
            continue;
        }
        let innermost = cpg
            .nodes()
            .filter(|node| matches!(node.kind, CpgNodeKind::Call { .. }))
            .filter(|node| {
                node.range.start as usize == borrow.start_byte
                    && node.range.end as usize > borrow.end_byte
            })
            .min_by_key(|node| (node.range.end, node.id));
        if let Some(call) = innermost {
            receivers.push((call.id, borrow.access, (borrow.start_byte, borrow.end_byte)));
        }
    }
    receivers.sort_unstable();
    // Two borrows cannot name one call; if the graph says otherwise the
    // call's mode is ambiguous and is not reported.
    let ambiguous: Vec<NodeId> = receivers
        .windows(2)
        .filter(|pair| pair[0].0 == pair[1].0)
        .map(|pair| pair[0].0)
        .collect();
    receivers.retain(|(call, _, _)| !ambiguous.contains(call));
    let receiver_ranges: Vec<(usize, usize)> =
        receivers.iter().map(|&(_, _, range)| range).collect();
    let receivers: Vec<(NodeId, PlaceAccess)> = receivers
        .into_iter()
        .map(|(call, access, _)| (call, access))
        .collect();
    let mut copied_operands: Vec<NodeId> = matched
        .iter()
        .filter(|pair| pair.access == PlaceAccess::Copy)
        .map(|pair| pair.operand)
        .collect();
    copied_operands.sort_unstable();
    copied_operands.dedup();
    Ok(UseJoin {
        unit: facts.unit().clone(),
        matched,
        copied_operands,
        implicit_borrows,
        receivers,
        receiver_ranges,
        compiler_only,
        facts: Arc::from(uses),
    })
}

fn confirm_source(cpg: &CodePropertyGraph, unit: &FactUnit) -> Result<(), JoinRefusal> {
    let source = cpg.source_code().ok_or(JoinRefusal::SourceUnavailable)?;
    if unit.describes_source(source.as_bytes()) {
        Ok(())
    } else {
        Err(JoinRefusal::SourceMismatch)
    }
}

/// `place_capability_graph` refined by both kinds of compiler Copy fact: a
/// copied whole local (`sites`) and a copied field (`uses`).
///
/// A syntactic move is removed when a matched fact says the compiler copied
/// at that operand. Both joins must describe the graph's source text.
pub fn place_capability_graph_with_all_facts(
    cpg: &CodePropertyGraph,
    function: NodeId,
    sites: &SiteJoin,
    uses: &UseJoin,
) -> Result<RefinedPcg, JoinRefusal> {
    confirm_source(cpg, sites.unit())?;
    confirm_source(cpg, uses.unit())?;
    let source_only = place_capability_graph(cpg, function)?;
    let (pcg, applied) = refine_with_copy_facts(source_only, |operand| {
        sites.relation_at(operand) == Some(SiteRelation::Copy) || uses.copy_at(operand)
    });
    Ok(RefinedPcg::from_parts(uses.unit().clone(), pcg, applied))
}

/// `borrow_check` over the graph refined by whole-local and field Copy facts.
///
/// In addition, a use-after-move finding is set aside, and listed by
/// [`RefinedBorrowReport::refuted_by_disjoint_fields`], when the move and
/// the later use both have matched facts on one compiler local with
/// disjoint field paths (`names.first` moved, then `names.last` used).
pub fn borrow_check_with_all_facts(
    cpg: &CodePropertyGraph,
    function: NodeId,
    sites: &SiteJoin,
    uses: &UseJoin,
) -> Result<RefinedBorrowReport, JoinRefusal> {
    let refined = place_capability_graph_with_all_facts(cpg, function, sites, uses)?;
    let (refuted, violations): (Vec<BorrowViolation>, Vec<BorrowViolation>) =
        borrow_check_from_pcg(cpg, function, refined.pcg())
            .into_iter()
            .partition(|violation| {
                violation.kind == BorrowViolationKind::UseAfterMove
                    && match (
                        uses.fact_at(violation.conflicting_operation),
                        uses.fact_at(violation.operation),
                    ) {
                        (Some(moved), Some(used)) => disjoint_field_refutes(moved, used),
                        _ => false,
                    }
            });
    Ok(
        RefinedBorrowReport::from_parts(refined, violations, refuted).set_aside_borrowed_receivers(
            |findings| super::receivers::split_by_borrowed_receivers(cpg, uses, findings),
        ),
    )
}
