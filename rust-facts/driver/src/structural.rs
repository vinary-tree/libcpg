//! Bounded Built-MIR inventory and one-codec structural candidate construction.
//! Direct-local Copy/Move SITE rows are emitted only after full compilation.
//! A candidate remains an in-memory value; terminal publication and producer
//! attestation remain a separate boundary.

use super::control::{ControlClosure, ControlRows};
use super::loans::record_loans;
use super::locks::record_locks;
use super::place_use::{
    CapturePredicate, PathStep, PlaceEventPredicate, PlaceUsePredicate, UseAccess, UseRows,
    classify_capture, classify_place_event, classify_place_use, count_candidate, wire_path,
};
use super::resolution::{record_call, record_local_types};
use super::{
    DriverError, FirstSiteObservations, PINNED_DRIVER_SHA256, PINNED_LLVM_SHA256,
    PINNED_RUSTC_SHA256, PINNED_SYSROOT, PINNED_VERSION, PreparedCompilation, SOURCE_CAP,
    SiteOperand, SitePredicate, SourceSnapshot, classify_first_site, complete_first_site,
};
use libcpg_rust_fact_wire::events::{
    CAPTURE_BY_VALUE, CAPTURE_MUT_REF, CAPTURE_SHARED_REF, CAPTURE_UNIQUE_REF, Capture, EVENT_DROP,
    EVENT_STORAGE_DEAD, EVENT_STORAGE_LIVE, EventArtifact, EventLimits, PlaceEvent, Suspension,
};
use libcpg_rust_fact_wire::uses::{PlaceUse, UseArtifact, UseLedger};
use libcpg_rust_fact_wire::{
    Artifact, Body, Input, Ledger, Limits, Site, Source, TrustedSource, encode,
    source_manifest_for_one,
};
use rustc_middle::mir::{
    BorrowKind, MutBorrowKind, Operand, Place, ProjectionElem, Rvalue, StatementKind,
};
use rustc_middle::ty::TyCtxt;
use rustc_span::FileName;
use sha2::{Digest, Sha256};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const BODY_CAP: usize = 4096;
const BLOCK_CAP: usize = 32_768;
const STATEMENT_CAP: usize = 1_000_000;
const OBSERVED_USE_CAP: usize = 16_384;
const MANIFEST_FILE_CAP: usize = 4096;
const MANIFEST_TOTAL_CAP: u64 = 2 * 1024 * 1024 * 1024;
const MANIFEST_FILE_CAP_BYTES: u64 = 512 * 1024 * 1024;
const ENV_ENTRY_CAP: usize = 32;
const ENV_VALUE_CAP: usize = 4096;

fn checked_next(count: usize, cap: usize) -> Result<usize, DriverError> {
    let next = count.checked_add(1).ok_or(DriverError::ResourceLimit)?;
    (next <= cap)
        .then_some(next)
        .ok_or(DriverError::ResourceLimit)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UseObservation {
    pub basic_block: u32,
    pub statement_index: u32,
    pub source_range: Option<(u64, u64)>,
    pub eligible: bool,
    pub relation: Option<u8>,
    pub local_id: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyInventory {
    pub body: Body,
    pub ledger: Ledger,
    pub visited_statements: u64,
    pub uses: Vec<UseObservation>,
}

#[derive(Clone, Debug)]
pub(crate) struct Inventory {
    pub bodies: Vec<BodyInventory>,
    pub visited_bodies: usize,
    pub eligible_sites: u64,
    pub observed_uses: usize,
    pub control: Option<ControlRows>,
    /// Boxed so that this struct, which the site and control paths move on
    /// a 64 KiB stack, does not grow with the place-use tables.
    pub uses: Option<Box<UseRows>>,
}

/// A canonical, fully compiled direct-local Copy/Move *candidate*, not a published or
/// authenticated fact artifact. Its fields cannot be fabricated by callers.
#[derive(Clone, Debug)]
pub struct StructuralCandidate {
    prepared: PreparedCompilation,
    bodies: Vec<BodyInventory>,
    bytes: Vec<u8>,
}

impl StructuralCandidate {
    #[must_use]
    pub fn prepared(&self) -> &PreparedCompilation {
        &self.prepared
    }
    #[must_use]
    pub fn bodies(&self) -> &[BodyInventory] {
        &self.bodies
    }
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IncompleteReason {
    CompilerFailed,
    SiteCoverageMismatch,
    ControlCoverageMismatch,
    UnsupportedIdentity,
}

#[derive(Clone, Debug)]
pub enum StructuralOutcome {
    Candidate(Box<StructuralCandidate>),
    Incomplete {
        reason: IncompleteReason,
        bodies: Vec<BodyInventory>,
    },
}

pub(crate) fn local_source_range(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    span: rustc_span::Span,
) -> Option<(u64, u64)> {
    if span.is_dummy() || !span.ctxt().is_root() {
        return None;
    }
    file_range(tcx, snapshot, span)
}

/// Like [`local_source_range`], and additionally accepts a span the
/// compiler marks as its own desugaring of kind `accepted` directly over
/// user code. Such a span is not a macro expansion: its bytes are text the
/// user wrote (the `await` keyword, or the body of an `async fn`).
pub(crate) fn desugared_source_range(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    span: rustc_span::Span,
    accepted: rustc_span::DesugaringKind,
) -> Option<(u64, u64)> {
    let expansion = span.ctxt().outer_expn_data();
    if span.is_desugaring(accepted) && expansion.call_site.ctxt().is_root() && !span.is_dummy() {
        file_range(tcx, snapshot, span)
    } else {
        local_source_range(tcx, snapshot, span)
    }
}

/// The byte range of `span` in the admitted source file, whatever its
/// expansion context. Callers decide which contexts they accept.
fn file_range(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    span: rustc_span::Span,
) -> Option<(u64, u64)> {
    let file = tcx.sess.source_map().lookup_source_file(span.lo());
    if !matches!(&file.name, FileName::Real(name) if name.local_path() == Some(snapshot.path.as_path()))
    {
        return None;
    }
    let start = u64::from(span.lo().0.checked_sub(file.start_pos.0)?);
    let end = u64::from(span.hi().0.checked_sub(file.start_pos.0)?);
    (start <= end && end <= snapshot.bytes().len() as u64).then_some((start, end))
}

/// All loops are bounded before traversal. Rustc's own MIR construction is
/// outside this crate-owned stack claim.
pub(crate) fn scan(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    with_control: bool,
    with_uses: bool,
) -> Result<Inventory, DriverError> {
    let mut owners = Vec::new();
    for owner in tcx.hir_body_owners() {
        checked_next(owners.len(), BODY_CAP)?;
        owners.push(owner);
    }
    let mut bodies = Vec::new();
    bodies
        .try_reserve_exact(owners.len())
        .map_err(|_| DriverError::ResourceLimit)?;
    let mut total_blocks = 0usize;
    let mut total_statements = 0usize;
    let mut total_uses = 0usize;
    let mut total_eligible = 0u64;
    let mut control = with_control.then(ControlRows::default);
    let mut uses = with_uses.then(Box::<UseRows>::default);
    let mut total_place_uses = 0usize;
    for &owner in &owners {
        if !tcx.is_mir_available(owner.to_def_id()) {
            return Err(DriverError::UnsupportedMode);
        }
        let hash = tcx.def_path_hash(owner.to_def_id());
        let stable = hash.stable_crate_id().as_u64();
        let local = hash.local_hash().as_u64();
        let mut key = [0u8; 16];
        key[..8].copy_from_slice(&stable.to_le_bytes());
        key[8..].copy_from_slice(&local.to_le_bytes());
        let body_id = u32::try_from(bodies.len()).map_err(|_| DriverError::ResourceLimit)?;
        let mut row = BodyInventory {
            body: Body {
                id: body_id,
                opaque_def_path_hash: key,
                diagnostic_name: format!("body-{stable:016x}{local:016x}"),
            },
            ledger: Ledger {
                body_id,
                visited_eligible: 0,
                emitted_rows: 0,
                excluded_scanned_use_sites: 0,
            },
            visited_statements: 0,
            uses: Vec::new(),
        };
        if let Some(rows) = &mut uses {
            rows.ledgers
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            rows.event_ledgers
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            rows.capture_ledgers
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            rows.resolution
                .ledgers
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            rows.loans
                .ledgers
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            rows.locks
                .ledgers
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            for ledgers in [
                &mut rows.ledgers,
                &mut rows.event_ledgers,
                &mut rows.capture_ledgers,
                &mut rows.resolution.ledgers,
                &mut rows.loans.ledgers,
                &mut rows.locks.ledgers,
            ] {
                ledgers.push(UseLedger {
                    body: body_id,
                    visited: 0,
                    emitted: 0,
                    excluded: 0,
                });
            }
            if tcx.is_closure_like(owner.to_def_id()) {
                total_place_uses = record_captures(tcx, snapshot, rows, owner, total_place_uses)?;
            }
        }
        let mir = tcx.mir_built(owner).borrow();
        for (block_id, block) in mir.basic_blocks.iter_enumerated() {
            total_blocks = checked_next(total_blocks, BLOCK_CAP)?;
            let basic_block =
                u32::try_from(block_id.index()).map_err(|_| DriverError::ResourceLimit)?;
            for (statement_index, statement) in block.statements.iter().enumerate() {
                total_statements = checked_next(total_statements, STATEMENT_CAP)?;
                row.visited_statements = row
                    .visited_statements
                    .checked_add(1)
                    .ok_or(DriverError::ResourceLimit)?;
                if let Some(rows) = &mut uses {
                    let marker = match &statement.kind {
                        StatementKind::StorageLive(local) => Some((EVENT_STORAGE_LIVE, *local)),
                        StatementKind::StorageDead(local) => Some((EVENT_STORAGE_DEAD, *local)),
                        _ => None,
                    };
                    if let Some((kind, local)) = marker {
                        total_place_uses = checked_next(total_place_uses, OBSERVED_USE_CAP)?;
                        record_place_event(
                            tcx,
                            snapshot,
                            &mir,
                            rows,
                            (kind, local, true, block.is_cleanup),
                            statement.source_info.span,
                            (body_id, basic_block, statement_index),
                        )?;
                    }
                }
                let StatementKind::Assign(assignment) = &statement.kind else {
                    continue;
                };
                if let Some(rows) = &mut uses {
                    // A use through a path, or a borrow, is a place-use
                    // candidate. A transfer of a whole local is not: the
                    // site scan below owns it.
                    let candidate = match &assignment.1 {
                        Rvalue::Use(Operand::Copy(place), _) if !place.projection.is_empty() => {
                            Some((UseAccess::Copy, place))
                        }
                        Rvalue::Use(Operand::Move(place), _) if !place.projection.is_empty() => {
                            Some((UseAccess::Move, place))
                        }
                        Rvalue::Ref(_, kind, place) => Some((borrow_access(*kind), place)),
                        Rvalue::RawPtr(_, place) => Some((UseAccess::Unsupported, place)),
                        _ => None,
                    };
                    if let Some((access, place)) = candidate {
                        total_place_uses = checked_next(total_place_uses, OBSERVED_USE_CAP)?;
                        let row = place_use_row(
                            tcx,
                            snapshot,
                            statement.source_info.span,
                            access,
                            place,
                            (body_id, basic_block, statement_index),
                        )?;
                        let ledger = rows
                            .ledgers
                            .last_mut()
                            .ok_or(DriverError::StructuralEncoding)?;
                        *ledger = count_candidate(*ledger, row.is_some())
                            .ok_or(DriverError::ResourceLimit)?;
                        if let Some(row) = row {
                            rows.rows
                                .try_reserve(1)
                                .map_err(|_| DriverError::ResourceLimit)?;
                            rows.rows.push(row);
                        }
                    }
                }
                let (_, Rvalue::Use(operand, _)) = &**assignment else {
                    continue;
                };
                let (place, kind) = match operand {
                    Operand::Copy(place) => (place, SiteOperand::Copy),
                    Operand::Move(place) => (place, SiteOperand::Move),
                    _ => continue,
                };
                total_uses = checked_next(total_uses, OBSERVED_USE_CAP)?;
                let source_range = local_source_range(tcx, snapshot, statement.source_info.span);
                let relation = classify_first_site(SitePredicate {
                    operand: kind,
                    projection_empty: place.projection.is_empty(),
                    direct_local: true,
                    root_span: !statement.source_info.span.is_dummy()
                        && statement.source_info.span.ctxt().is_root(),
                    span_bounded: source_range.is_some(),
                });
                let eligible = relation.is_some();
                if eligible {
                    total_eligible = total_eligible
                        .checked_add(1)
                        .ok_or(DriverError::ResourceLimit)?;
                    row.ledger.visited_eligible = row
                        .ledger
                        .visited_eligible
                        .checked_add(1)
                        .ok_or(DriverError::ResourceLimit)?;
                } else {
                    row.ledger.excluded_scanned_use_sites = row
                        .ledger
                        .excluded_scanned_use_sites
                        .checked_add(1)
                        .ok_or(DriverError::ResourceLimit)?;
                }
                row.uses
                    .try_reserve(1)
                    .map_err(|_| DriverError::ResourceLimit)?;
                row.uses.push(UseObservation {
                    basic_block,
                    statement_index: u32::try_from(statement_index)
                        .map_err(|_| DriverError::ResourceLimit)?,
                    source_range,
                    eligible,
                    relation,
                    local_id: eligible.then(|| place.local.as_u32()),
                });
            }
            if let (Some(rows), Some(terminator)) = (&mut uses, &block.terminator)
                && let rustc_middle::mir::TerminatorKind::Yield { .. } = &terminator.kind
            {
                total_place_uses = checked_next(total_place_uses, OBSERVED_USE_CAP)?;
                record_suspension(
                    tcx,
                    snapshot,
                    rows,
                    terminator.source_info.span,
                    (body_id, basic_block),
                )?;
            }
            if let (Some(rows), Some(terminator)) = (&mut uses, &block.terminator)
                && let rustc_middle::mir::TerminatorKind::Call { .. } = &terminator.kind
            {
                total_place_uses = checked_next(total_place_uses, OBSERVED_USE_CAP)?;
                record_call(
                    tcx,
                    snapshot,
                    owner,
                    rows,
                    terminator,
                    (body_id, basic_block),
                )?;
            }
            if let (Some(rows), Some(terminator)) = (&mut uses, &block.terminator)
                && let rustc_middle::mir::TerminatorKind::Drop { place, .. } = &terminator.kind
            {
                total_place_uses = checked_next(total_place_uses, OBSERVED_USE_CAP)?;
                record_place_event(
                    tcx,
                    snapshot,
                    &mir,
                    rows,
                    (
                        EVENT_DROP,
                        place.local,
                        place.projection.is_empty(),
                        block.is_cleanup,
                    ),
                    terminator.source_info.span,
                    (body_id, basic_block, block.statements.len()),
                )?;
            }
        }
        if let Some(rows) = &mut uses {
            record_local_types(tcx, snapshot, owner, &mir, rows, body_id, || {
                total_place_uses = checked_next(total_place_uses, OBSERVED_USE_CAP)?;
                Ok(())
            })?;
            record_locks(tcx, snapshot, &mir, rows, body_id, || {
                total_place_uses = checked_next(total_place_uses, OBSERVED_USE_CAP)?;
                Ok(())
            })?;
        }
        if let Some(rows) = &mut control {
            rows.scan_body(tcx, snapshot, body_id, &mir)?;
        }
        bodies.push(row);
    }
    // Every read of Built MIR is complete. Borrow checking, which consumes
    // it, may run now.
    if let Some(rows) = &mut uses {
        record_loans(tcx, snapshot, rows, &owners)?;
    }
    Ok(Inventory {
        visited_bodies: bodies.len(),
        bodies,
        eligible_sites: total_eligible,
        observed_uses: total_uses,
        control,
        uses,
    })
}

/// Counts one suspension point (a `yield` terminator) in the current
/// body's event ledger and appends its row when it has a source range.
///
/// The compiler places the suspension of `expr.await` at the `await`
/// keyword and marks that span as desugared; its bytes are still text the
/// user wrote, so that one context is accepted. Anything inside a macro
/// expansion is excluded.
#[inline(never)]
fn record_suspension(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    rows: &mut UseRows,
    span: rustc_span::Span,
    (body, basic_block): (u32, u32),
) -> Result<(), DriverError> {
    let range = desugared_source_range(tcx, snapshot, span, rustc_span::DesugaringKind::Await)
        .filter(|(start, end)| start < end);
    let ledger = rows
        .event_ledgers
        .last_mut()
        .ok_or(DriverError::StructuralEncoding)?;
    *ledger = count_candidate(*ledger, range.is_some()).ok_or(DriverError::ResourceLimit)?;
    if let Some((start_byte, end_byte)) = range {
        rows.suspensions
            .try_reserve(1)
            .map_err(|_| DriverError::ResourceLimit)?;
        rows.suspensions.push(Suspension {
            body,
            basic_block,
            start_byte,
            end_byte,
        });
    }
    Ok(())
}

/// Counts every variable the closure or async body `owner` captures in the
/// current body's capture ledger and appends a row for each admitted one.
/// Returns the updated candidate count.
///
/// Kept out of line for the same stack reason as [`record_place_event`].
#[inline(never)]
fn record_captures(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    rows: &mut UseRows,
    owner: rustc_span::def_id::LocalDefId,
    mut candidates: usize,
) -> Result<usize, DriverError> {
    let non_empty = |span: rustc_span::Span| {
        local_source_range(tcx, snapshot, span).filter(|(start, end)| start < end)
    };
    // The node's own span is only the `|args|` header; extend it over the body.
    let header = tcx.hir_span(tcx.local_def_id_to_hir_id(owner));
    let closure_range = non_empty(header.to(tcx.hir_body_owned_by(owner).value.span));
    let body = rows
        .capture_ledgers
        .last()
        .ok_or(DriverError::StructuralEncoding)?
        .body;
    for (index, captured) in tcx.closure_captures(owner).iter().enumerate() {
        candidates = checked_next(candidates, OBSERVED_USE_CAP)?;
        let mode = match captured.info.capture_kind {
            rustc_middle::ty::UpvarCapture::ByValue => Some(CAPTURE_BY_VALUE),
            rustc_middle::ty::UpvarCapture::ByRef(kind) => Some(match kind {
                rustc_middle::ty::BorrowKind::Immutable => CAPTURE_SHARED_REF,
                rustc_middle::ty::BorrowKind::UniqueImmutable => CAPTURE_UNIQUE_REF,
                rustc_middle::ty::BorrowKind::Mutable => CAPTURE_MUT_REF,
            }),
            rustc_middle::ty::UpvarCapture::ByUse => None,
        };
        let use_range = non_empty(captured.get_path_span(tcx));
        let binding_range = non_empty(captured.var_ident.span);
        let admitted = classify_capture(CapturePredicate {
            mode_supported: mode.is_some(),
            use_bounded: use_range.is_some(),
            binding_bounded: binding_range.is_some(),
            closure_bounded: closure_range.is_some(),
        });
        let ledger = rows
            .capture_ledgers
            .last_mut()
            .ok_or(DriverError::StructuralEncoding)?;
        *ledger = count_candidate(*ledger, admitted).ok_or(DriverError::ResourceLimit)?;
        let (
            true,
            Some(mode),
            Some((use_start, use_end)),
            Some((declaration_start, declaration_end)),
            Some((closure_start, closure_end)),
        ) = (admitted, mode, use_range, binding_range, closure_range)
        else {
            continue;
        };
        rows.captures
            .try_reserve(1)
            .map_err(|_| DriverError::ResourceLimit)?;
        rows.captures.push(Capture {
            body,
            index: u32::try_from(index).map_err(|_| DriverError::ResourceLimit)?,
            source_id: 0,
            mode,
            path_len: u8::try_from(captured.place.projections.len()).unwrap_or(u8::MAX),
            use_start,
            use_end,
            declaration_start,
            declaration_end,
            closure_start,
            closure_end,
        });
    }
    Ok(candidates)
}

/// The range of the name in a binding pattern: the identifier the pattern
/// ends with (`bump` in `mut bump`). `None` when the pattern does not end
/// with an identifier (`whole @ Some(_)`).
pub(crate) fn binding_identifier(source: &[u8], (start, end): (u64, u64)) -> Option<(u64, u64)> {
    let pattern = source.get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)?;
    let name = pattern
        .iter()
        .rev()
        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
        .count();
    (name > 0).then(|| (end - name as u64, end))
}

/// Counts one storage marker or drop in the current body's event ledger
/// and, when the admission rule accepts it, appends its row.
///
/// Kept out of line so the scan loop's frame stays inside the 64 KiB stack
/// the site profile is qualified for.
#[inline(never)]
fn record_place_event<'tcx>(
    tcx: TyCtxt<'tcx>,
    snapshot: &SourceSnapshot,
    mir: &rustc_middle::mir::Body<'tcx>,
    rows: &mut UseRows,
    (kind, local, whole_local, cleanup): (u8, rustc_middle::mir::Local, bool, bool),
    span: rustc_span::Span,
    (body, basic_block, position): (u32, u32, usize),
) -> Result<(), DriverError> {
    let declaration = &mir.local_decls[local];
    let non_empty = |range: Option<(u64, u64)>| range.filter(|(start, end)| start < end);
    // The parameters of an `async fn` are dropped, in its generated body,
    // at a span the compiler marks as the `async` desugaring of that body.
    let event_range = non_empty(desugared_source_range(
        tcx,
        snapshot,
        span,
        rustc_span::DesugaringKind::Async,
    ));
    let declaration_range = non_empty(local_source_range(
        tcx,
        snapshot,
        declaration.source_info.span,
    ))
    .and_then(|range| binding_identifier(snapshot.bytes(), range));
    let admitted = classify_place_event(PlaceEventPredicate {
        user_variable: declaration.is_user_variable(),
        whole_local,
        span_bounded: event_range.is_some(),
        declaration_bounded: declaration_range.is_some(),
    });
    let ledger = rows
        .event_ledgers
        .last_mut()
        .ok_or(DriverError::StructuralEncoding)?;
    *ledger = count_candidate(*ledger, admitted).ok_or(DriverError::ResourceLimit)?;
    let (true, Some((start_byte, end_byte)), Some((declaration_start, declaration_end))) =
        (admitted, event_range, declaration_range)
    else {
        return Ok(());
    };
    rows.events
        .try_reserve(1)
        .map_err(|_| DriverError::ResourceLimit)?;
    rows.events.push(PlaceEvent {
        body,
        basic_block,
        position: u32::try_from(position).map_err(|_| DriverError::ResourceLimit)?,
        local: local.as_u32(),
        source_id: 0,
        kind,
        cleanup: u8::from(cleanup),
        start_byte,
        end_byte,
        declaration_start,
        declaration_end,
    });
    Ok(())
}

/// The source-level access of a borrow, or `Unsupported` for a borrow the
/// compiler creates for its own purposes.
fn borrow_access(kind: BorrowKind) -> UseAccess {
    match kind {
        BorrowKind::Shared => UseAccess::SharedBorrow,
        BorrowKind::Mut {
            kind: MutBorrowKind::Default,
        } => UseAccess::MutBorrow,
        BorrowKind::Mut {
            kind: MutBorrowKind::TwoPhaseBorrow,
        } => UseAccess::TwoPhaseMutBorrow,
        BorrowKind::Fake(_)
        | BorrowKind::Mut {
            kind: MutBorrowKind::ClosureCapture,
        } => UseAccess::Unsupported,
    }
}

/// Builds the wire row for one place-use candidate, or `None` when the
/// admission rule excludes it.
fn place_use_row<'tcx>(
    tcx: TyCtxt<'tcx>,
    snapshot: &SourceSnapshot,
    span: rustc_span::Span,
    access: UseAccess,
    place: &Place<'tcx>,
    (body, basic_block, statement_index): (u32, u32, usize),
) -> Result<Option<PlaceUse>, DriverError> {
    let mut steps = Vec::new();
    steps
        .try_reserve_exact(place.projection.len())
        .map_err(|_| DriverError::ResourceLimit)?;
    for element in place.projection {
        steps.push(match element {
            ProjectionElem::Field(field, _) => PathStep::Field(field.as_u32()),
            ProjectionElem::Deref => PathStep::Deref,
            ProjectionElem::Downcast(_, variant) => PathStep::Downcast(variant.as_u32()),
            ProjectionElem::Index(_) => PathStep::Index,
            ProjectionElem::ConstantIndex { .. } => PathStep::ConstantIndex,
            ProjectionElem::Subslice { .. } => PathStep::Subslice,
            _ => PathStep::Other,
        });
    }
    let (path_supported, path) = wire_path(&steps);
    let source_range = local_source_range(tcx, snapshot, span);
    let code = classify_place_use(PlaceUsePredicate {
        access,
        path_supported,
        path_len: steps.len(),
        root_span: !span.is_dummy() && span.ctxt().is_root(),
        span_bounded: source_range.is_some_and(|(start, end)| start < end),
    });
    let (Some(access), Some(path), Some((start_byte, end_byte))) = (code, path, source_range)
    else {
        return Ok(None);
    };
    Ok(Some(PlaceUse {
        body,
        basic_block,
        statement_index: u32::try_from(statement_index).map_err(|_| DriverError::ResourceLimit)?,
        operand_index: 0,
        base_local: place.local.as_u32(),
        source_id: 0,
        start_byte,
        end_byte,
        access,
        path_len: u8::try_from(steps.len()).map_err(|_| DriverError::ResourceLimit)?,
        path,
    }))
}

fn digest_from_hex(hex: &str) -> Result<Vec<u8>, DriverError> {
    if !hex.len().is_multiple_of(2) {
        return Err(DriverError::CompilerMismatch);
    }
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|part| {
            let text = std::str::from_utf8(part).map_err(|_| DriverError::CompilerMismatch)?;
            u8::from_str_radix(text, 16).map_err(|_| DriverError::CompilerMismatch)
        })
        .collect()
}

/// Hash the complete bounded pinned sysroot target-library directory. The
/// manifest is intentionally conservative: any changed file changes the
/// compilation-unit identity. No directory recursion or path following.
fn stdlib_manifest() -> Result<[u8; 32], DriverError> {
    let directory = Path::new(PINNED_SYSROOT).join("lib/rustlib/x86_64-unknown-linux-gnu/lib");
    directory_manifest(
        &directory,
        b"LCPGRF1/stdlib-files\0",
        MANIFEST_FILE_CAP,
        MANIFEST_FILE_CAP_BYTES,
        MANIFEST_TOTAL_CAP,
    )
}

fn directory_manifest(
    directory: &Path,
    domain: &[u8],
    file_count_cap: usize,
    file_bytes_cap: u64,
    total_bytes_cap: u64,
) -> Result<[u8; 32], DriverError> {
    let mut entries = Vec::<(Vec<u8>, PathBuf)>::new();
    for entry in fs::read_dir(directory).map_err(|_| DriverError::CompilerMismatch)? {
        if entries.len() == file_count_cap {
            return Err(DriverError::ResourceLimit);
        }
        let entry = entry.map_err(|_| DriverError::CompilerMismatch)?;
        let name = entry.file_name().as_bytes().to_vec();
        let kind = entry
            .file_type()
            .map_err(|_| DriverError::CompilerMismatch)?;
        if !kind.is_file() {
            return Err(DriverError::CompilerMismatch);
        }
        entries.push((name, entry.path()));
    }
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut manifest = Sha256::new();
    manifest.update(domain);
    let mut total = 0u64;
    let mut buf = Vec::new();
    buf.try_reserve_exact(64 * 1024)
        .map_err(|_| DriverError::ResourceLimit)?;
    buf.resize(64 * 1024, 0);
    for (name, path) in entries {
        let name_len = u32::try_from(name.len()).map_err(|_| DriverError::ResourceLimit)?;
        let mut file = File::open(path).map_err(|_| DriverError::CompilerMismatch)?;
        let length = file
            .metadata()
            .map_err(|_| DriverError::CompilerMismatch)?
            .len();
        total = total
            .checked_add(length)
            .ok_or(DriverError::ResourceLimit)?;
        if length > file_bytes_cap || total > total_bytes_cap {
            return Err(DriverError::ResourceLimit);
        }
        let mut file_hash = Sha256::new();
        let mut actual = 0u64;
        loop {
            let n = file
                .read(&mut buf)
                .map_err(|_| DriverError::CompilerMismatch)?;
            if n == 0 {
                break;
            }
            actual = actual
                .checked_add(n as u64)
                .ok_or(DriverError::ResourceLimit)?;
            if actual > file_bytes_cap {
                return Err(DriverError::ResourceLimit);
            }
            file_hash.update(&buf[..n]);
        }
        if actual != length {
            return Err(DriverError::CompilerMismatch);
        }
        manifest.update(name_len.to_le_bytes());
        manifest.update(name);
        manifest.update(length.to_le_bytes());
        manifest.update(file_hash.finalize());
    }
    Ok(manifest.finalize().into())
}

fn rustc_dev_manifest() -> Result<[u8; 32], DriverError> {
    let mut digest = Sha256::new();
    digest.update(b"LCPGRF1/rustc-dev-mapped\0");
    for value in [
        PINNED_RUSTC_SHA256,
        PINNED_DRIVER_SHA256,
        PINNED_LLVM_SHA256,
    ] {
        digest.update(digest_from_hex(value)?);
    }
    Ok(digest.finalize().into())
}

const ALLOWED_ENV: &[&str] = &[
    "CARGO",
    "CARGO_HOME",
    "CARGO_MANIFEST_DIR",
    "CARGO_MANIFEST_PATH",
    "CARGO_PKG_AUTHORS",
    "CARGO_PKG_DESCRIPTION",
    "CARGO_PKG_HOMEPAGE",
    "CARGO_PKG_LICENSE",
    "CARGO_PKG_LICENSE_FILE",
    "CARGO_PKG_NAME",
    "CARGO_PKG_README",
    "CARGO_PKG_REPOSITORY",
    "CARGO_PKG_RUST_VERSION",
    "CARGO_PKG_VERSION",
    "CARGO_PKG_VERSION_MAJOR",
    "CARGO_PKG_VERSION_MINOR",
    "CARGO_PKG_VERSION_PATCH",
    "CARGO_PKG_VERSION_PRE",
    "CARGO_TARGET_DIR",
    "HOME",
    "LANG",
    "LC_ALL",
    "LD_LIBRARY_PATH",
    "PATH",
    "PROPTEST_RNG_SEED",
    "RUSTFLAGS",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "RUST_BACKTRACE",
    "RUST_MIN_STACK",
    "RUST_RECURSION_COUNT",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "TMPDIR",
];

pub(crate) fn sanitized_environment() -> Result<Vec<(String, Vec<u8>)>, DriverError> {
    validate_environment(std::env::vars_os())
}

fn validate_environment(
    entries: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<Vec<(String, Vec<u8>)>, DriverError> {
    let mut rows = Vec::new();
    for (name, value) in entries {
        if rows.len() == ENV_ENTRY_CAP {
            return Err(DriverError::UnsupportedMode);
        }
        let name = name.to_str().ok_or(DriverError::UnsupportedMode)?;
        if !ALLOWED_ENV.contains(&name) || value.as_bytes().len() > ENV_VALUE_CAP {
            return Err(DriverError::UnsupportedMode);
        }
        rows.push((name.to_owned(), value.as_bytes().to_vec()));
    }
    rows.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    if rows.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(DriverError::UnsupportedMode);
    }
    Ok(rows)
}

fn input(kind: u16, ordinal: u32, value: impl Into<Vec<u8>>) -> Input {
    Input {
        kind,
        ordinal,
        value: value.into(),
    }
}

fn encode_environment(name: &str, value: &[u8]) -> Result<Vec<u8>, DriverError> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(
        &u16::try_from(name.len())
            .map_err(|_| DriverError::ResourceLimit)?
            .to_le_bytes(),
    );
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(
        &u32::try_from(value.len())
            .map_err(|_| DriverError::ResourceLimit)?
            .to_le_bytes(),
    );
    bytes.extend_from_slice(value);
    Ok(bytes)
}

pub(crate) fn candidate(
    prepared: PreparedCompilation,
    inventory: Inventory,
    expected_environment: &[(String, Vec<u8>)],
) -> Result<StructuralOutcome, DriverError> {
    candidate_for_profile::<false>(prepared, inventory, expected_environment)
}

pub(crate) fn candidate_control(
    prepared: PreparedCompilation,
    inventory: Inventory,
    expected_environment: &[(String, Vec<u8>)],
) -> Result<StructuralOutcome, DriverError> {
    candidate_for_profile::<true>(prepared, inventory, expected_environment)
}

/// Encodes a place-use candidate. Kept out of line so that its locals do not
/// enlarge the frame of the site and control paths, which are qualified on a
/// 64 KiB stack.
#[inline(never)]
fn encode_place_uses(
    base: Artifact,
    rows: &mut UseRows,
    trusted: TrustedSource,
) -> Result<Vec<u8>, libcpg_rust_fact_wire::Error> {
    // The tables stay behind the caller's box; only their contents move.
    let rows = core::mem::take(rows);
    libcpg_rust_fact_wire::events::encode(
        &EventArtifact {
            uses: UseArtifact {
                base,
                uses: rows.rows,
                ledgers: rows.ledgers,
            },
            events: rows.events,
            ledgers: rows.event_ledgers,
            suspensions: rows.suspensions,
            captures: rows.captures,
            capture_ledgers: rows.capture_ledgers,
            resolution: rows.resolution,
            loans: rows.loans,
            locks: rows.locks,
        },
        &[trusted],
        &EventLimits::local_test(),
    )
}

fn candidate_for_profile<const CONTROL: bool>(
    prepared: PreparedCompilation,
    mut inventory: Inventory,
    expected_environment: &[(String, Vec<u8>)],
) -> Result<StructuralOutcome, DriverError> {
    let environment = match sanitized_environment() {
        Ok(rows) if rows == expected_environment => rows,
        Err(_) => {
            return Ok(StructuralOutcome::Incomplete {
                reason: IncompleteReason::UnsupportedIdentity,
                bodies: inventory.bodies,
            });
        }
        Ok(_) => {
            return Ok(StructuralOutcome::Incomplete {
                reason: IncompleteReason::UnsupportedIdentity,
                bodies: inventory.bodies,
            });
        }
    };
    let path_label = prepared
        .source()
        .canonical_path()
        .to_str()
        .ok_or(DriverError::UnsupportedMode)?
        .to_owned();
    let source = Source {
        id: 0,
        sha256: prepared.source().sha256(),
        byte_length: prepared.source().byte_length(),
        path_label: path_label.clone(),
    };
    let trusted = TrustedSource {
        path_label,
        bytes: prepared.snapshot().bytes().to_vec(),
    };
    if trusted.bytes.len() > SOURCE_CAP {
        return Err(DriverError::ResourceLimit);
    }
    let mut inputs = vec![
        input(1, 0, [1]),
        input(2, 0, digest_from_hex(prepared.compiler().commit)?),
        input(
            3,
            0,
            PINNED_VERSION
                .lines()
                .next()
                .ok_or(DriverError::CompilerMismatch)?
                .as_bytes(),
        ),
        input(4, 0, digest_from_hex(PINNED_RUSTC_SHA256)?),
        input(5, 0, stdlib_manifest()?),
        input(6, 0, prepared.target().as_bytes()),
        input(7, 0, 2024_u16.to_le_bytes()),
        input(8, 0, b"libcpg_probe"),
        input(9, 0, [1]),
    ];
    for (ordinal, arg) in prepared.argv().iter().enumerate() {
        inputs.push(input(
            10,
            u32::try_from(ordinal).map_err(|_| DriverError::ResourceLimit)?,
            OsStr::new(arg).as_bytes(),
        ));
    }
    for (ordinal, (name, value)) in environment.iter().enumerate() {
        inputs.push(input(
            11,
            u32::try_from(ordinal).map_err(|_| DriverError::ResourceLimit)?,
            encode_environment(name, value)?,
        ));
    }
    inputs.push(input(
        12,
        0,
        source_manifest_for_one(&source, &trusted, &Limits::local_test())
            .map_err(|_| DriverError::StructuralEncoding)?,
    ));
    inputs.push(input(13, 0, b"23.1.1"));
    inputs.push(input(14, 0, rustc_dev_manifest()?));
    let mut sites = Vec::new();
    sites
        .try_reserve_exact(
            usize::try_from(inventory.eligible_sites).map_err(|_| DriverError::ResourceLimit)?,
        )
        .map_err(|_| DriverError::ResourceLimit)?;
    for body in &mut inventory.bodies {
        for use_site in &body.uses {
            if !use_site.eligible {
                continue;
            }
            let (Some(relation), Some(local_id), Some((start_byte, end_byte))) =
                (use_site.relation, use_site.local_id, use_site.source_range)
            else {
                return Err(DriverError::StructuralEncoding);
            };
            sites.push(Site {
                body_id: body.body.id,
                basic_block: use_site.basic_block,
                statement_index: use_site.statement_index,
                operand_index: 0,
                local_id,
                source_id: 0,
                start_byte,
                end_byte,
                relation,
            });
            body.ledger.emitted_rows = body
                .ledger
                .emitted_rows
                .checked_add(1)
                .ok_or(DriverError::ResourceLimit)?;
        }
    }
    let emitted_rows = u64::try_from(sites.len()).map_err(|_| DriverError::ResourceLimit)?;
    let artifact = Artifact {
        minor: 0,
        inputs,
        sources: vec![source],
        bodies: inventory
            .bodies
            .iter()
            .map(|row| row.body.clone())
            .collect(),
        sites,
        ledgers: inventory
            .bodies
            .iter()
            .map(|row| row.ledger.clone())
            .collect(),
        extensions: Vec::new(),
    };
    let ledger_count = artifact.ledgers.len();
    let control = if CONTROL {
        let rows = inventory
            .control
            .take()
            .ok_or(DriverError::StructuralEncoding)?;
        if !(ControlClosure {
            bodies: inventory.bodies.len(),
            visited: inventory.visited_bodies,
            body_rows: artifact.bodies.len(),
            ledger_rows: rows.ledgers.len(),
            observed_targets: rows.observed_targets,
            emitted_targets: rows.emitted_targets,
        })
        .is_closed()
        {
            return Ok(StructuralOutcome::Incomplete {
                reason: IncompleteReason::ControlCoverageMismatch,
                bodies: inventory.bodies,
            });
        }
        Some(rows)
    } else {
        None
    };
    let bytes = if let Some(rows) = control {
        libcpg_rust_fact_wire::control::encode(
            &rows.into_artifact(artifact),
            &[trusted],
            &super::control::limits(),
        )
    } else if let Some(mut rows) = inventory.uses.take() {
        encode_place_uses(artifact, &mut rows, trusted)
    } else {
        encode(&artifact, &[trusted], &Limits::local_test())
    }
    .map_err(|_| DriverError::StructuralEncoding)?;
    let observations = FirstSiteObservations {
        full_compilation_success: true,
        identity_checked: true,
        within_caps: inventory.observed_uses <= OBSERVED_USE_CAP,
        source_checked: true,
        canonical_wire: true,
        body_count: inventory.bodies.len(),
        visited_bodies: inventory.visited_bodies,
        ledger_count,
        eligible_sites: inventory.eligible_sites,
        emitted_rows,
    };
    if !complete_first_site(observations) {
        return Ok(StructuralOutcome::Incomplete {
            reason: IncompleteReason::SiteCoverageMismatch,
            bodies: inventory.bodies,
        });
    }
    Ok(StructuralOutcome::Candidate(Box::new(
        StructuralCandidate {
            prepared,
            bodies: inventory.bodies,
            bytes,
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BuildSpec, PinnedCompiler, prepare};
    use libcpg_rust_fact_wire::decode;
    use proptest::prelude::*;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::symlink;

    #[test]
    fn every_mir_scan_counter_accepts_the_cap_and_rejects_one_over() {
        for cap in [BODY_CAP, BLOCK_CAP, STATEMENT_CAP, OBSERVED_USE_CAP] {
            assert_eq!(checked_next(cap - 1, cap).unwrap(), cap);
            assert!(matches!(
                checked_next(cap, cap),
                Err(DriverError::ResourceLimit)
            ));
            assert!(matches!(
                checked_next(usize::MAX, cap),
                Err(DriverError::ResourceLimit)
            ));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn prop_d2_failed_full_compiler_cannot_form_first_site_candidate(
            body_count in 0_usize..4096,
            visited_bodies in 0_usize..4096,
            ledger_count in 0_usize..4096,
            eligible_sites in 0_u64..16384,
            emitted_rows in 0_u64..16384,
        ) {
            let observations = FirstSiteObservations {
                full_compilation_success: false,
                identity_checked: true,
                within_caps: true,
                source_checked: true,
                canonical_wire: true,
                body_count,
                visited_bodies,
                ledger_count,
                eligible_sites,
                emitted_rows,
            };
            prop_assert!(!complete_first_site(observations));
        }

        #[test]
        fn bounded_counter_matches_integer_oracle(count in any::<usize>()) {
            for cap in [BODY_CAP, BLOCK_CAP, STATEMENT_CAP, OBSERVED_USE_CAP] {
                let expected = count.checked_add(1).filter(|next| *next <= cap);
                prop_assert_eq!(checked_next(count, cap).ok(), expected);
            }
        }
    }

    #[test]
    fn directory_manifest_is_ordered_bounded_and_rejects_symlinks() {
        let temporary = tempfile::tempdir().expect("private manifest fixture");
        let directory = temporary.path();
        fs::write(directory.join("b"), b"two").unwrap();
        fs::write(directory.join("a"), b"one").unwrap();
        let domain = b"structural-manifest-test\0";
        let mut expected = Sha256::new();
        expected.update(domain);
        for (name, content) in [(b"a".as_slice(), b"one".as_slice()), (b"b", b"two")] {
            expected.update((name.len() as u32).to_le_bytes());
            expected.update(name);
            expected.update((content.len() as u64).to_le_bytes());
            expected.update(Sha256::digest(content));
        }
        assert_eq!(
            directory_manifest(directory, domain, 2, 16, 16).unwrap(),
            <[u8; 32]>::from(expected.finalize())
        );
        assert!(matches!(
            directory_manifest(directory, domain, 1, 16, 16),
            Err(DriverError::ResourceLimit)
        ));
        assert!(matches!(
            directory_manifest(directory, domain, 2, 2, 16),
            Err(DriverError::ResourceLimit)
        ));
        assert!(matches!(
            directory_manifest(directory, domain, 2, 16, 5),
            Err(DriverError::ResourceLimit)
        ));
        symlink(directory.join("a"), directory.join("link")).unwrap();
        assert!(matches!(
            directory_manifest(directory, domain, 3, 16, 16),
            Err(DriverError::CompilerMismatch)
        ));
    }

    #[test]
    fn directory_manifest_hashes_large_files_on_64k_stack() {
        let temporary = tempfile::tempdir().expect("private manifest fixture");
        let path = temporary.path().join("library");
        let content = vec![0xa5_u8; 3 * 64 * 1024 + 7];
        fs::write(&path, &content).expect("write fixture");
        let domain = b"small-stack-manifest\0";
        let mut expected = Sha256::new();
        expected.update(domain);
        expected.update(7_u32.to_le_bytes());
        expected.update(b"library");
        expected.update((content.len() as u64).to_le_bytes());
        expected.update(Sha256::digest(&content));
        let digest: [u8; 32] = expected.finalize().into();
        let directory = temporary.path().to_path_buf();
        let cap = content.len() as u64;
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                assert_eq!(
                    directory_manifest(&directory, domain, 1, cap, cap),
                    Ok(digest)
                );
            })
            .expect("64 KiB worker")
            .join()
            .expect("bounded manifest uses no 64 KiB stack buffer");
    }

    #[test]
    fn environment_validation_is_sorted_bounded_and_closed_world() {
        let accepted = validate_environment([
            (OsString::from("PATH"), OsString::from("/bin")),
            (OsString::from("HOME"), OsString::from("/home/test")),
            (OsString::from("TMPDIR"), OsString::from("/var/tmp")),
        ])
        .unwrap();
        assert_eq!(accepted[0].0, "HOME");
        assert_eq!(accepted[1].0, "PATH");
        assert_eq!(accepted[2].0, "TMPDIR");
        for entries in [
            vec![(OsString::from("UNKNOWN"), OsString::from("secret"))],
            vec![
                (OsString::from("HOME"), OsString::from("a")),
                (OsString::from("HOME"), OsString::from("b")),
            ],
            vec![(OsString::from_vec(vec![0xff]), OsString::from("x"))],
            vec![(
                OsString::from("HOME"),
                OsString::from_vec(vec![b'x'; ENV_VALUE_CAP + 1]),
            )],
            vec![(OsString::from("HOME"), OsString::from("x")); ENV_ENTRY_CAP + 1],
        ] {
            assert!(matches!(
                validate_environment(entries),
                Err(DriverError::UnsupportedMode)
            ));
        }
    }

    #[test]
    fn maximal_flat_body_inventory_tears_down_on_64k_stack() {
        let mut bodies = Vec::new();
        for id in 0..BODY_CAP {
            let body_id = id as u32;
            bodies.push(BodyInventory {
                body: Body {
                    id: body_id,
                    opaque_def_path_hash: (id as u128).to_le_bytes(),
                    diagnostic_name: format!("body-{id}"),
                },
                ledger: Ledger {
                    body_id,
                    visited_eligible: 1,
                    emitted_rows: 0,
                    excluded_scanned_use_sites: 0,
                },
                visited_statements: 1,
                uses: vec![UseObservation {
                    basic_block: 0,
                    statement_index: 0,
                    source_range: Some((0, 1)),
                    eligible: true,
                    relation: Some(1),
                    local_id: Some(0),
                }],
            });
        }
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || drop(bodies))
            .expect("64 KiB worker")
            .join()
            .expect("flat 4,096-body teardown");
    }

    #[test]
    fn maximal_first_site_assembly_and_teardown_fit_64k_owned_stack() {
        let temporary = tempfile::tempdir().expect("private stack fixture");
        let path = temporary.path().join("unit.rs");
        fs::write(&path, b"pub fn value() -> u32 { 7 }\n").expect("source fixture");
        let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT))
            .expect("captured source");
        let prepared = prepare(snapshot).expect("full compile on ordinary compiler stack");
        let expected_environment = sanitized_environment().expect("admitted environment");
        let mut uses = Vec::new();
        uses.try_reserve_exact(OBSERVED_USE_CAP)
            .expect("bounded fixture allocation");
        for n in 0..OBSERVED_USE_CAP {
            uses.push(UseObservation {
                basic_block: 0,
                statement_index: n as u32,
                source_range: Some((0, 1)),
                eligible: true,
                relation: Some(1),
                local_id: Some(n as u32),
            });
        }
        let inventory = Inventory {
            bodies: vec![BodyInventory {
                body: Body {
                    id: 0,
                    opaque_def_path_hash: [0x5a; 16],
                    diagnostic_name: "synthetic-stack-fixture".into(),
                },
                ledger: Ledger {
                    body_id: 0,
                    visited_eligible: OBSERVED_USE_CAP as u64,
                    emitted_rows: 0,
                    excluded_scanned_use_sites: 0,
                },
                visited_statements: OBSERVED_USE_CAP as u64,
                uses,
            }],
            visited_bodies: 1,
            eligible_sites: OBSERVED_USE_CAP as u64,
            observed_uses: OBSERVED_USE_CAP,
            control: None,
            uses: None,
        };
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                let StructuralOutcome::Candidate(candidate) =
                    candidate(prepared, inventory, &expected_environment)
                        .expect("bounded first-site candidate")
                else {
                    panic!("full-coverage synthetic stack fixture must assemble")
                };
                let trusted = TrustedSource {
                    path_label: candidate
                        .prepared()
                        .source()
                        .canonical_path()
                        .to_str()
                        .unwrap()
                        .to_owned(),
                    bytes: candidate.prepared().snapshot().bytes().to_vec(),
                };
                let artifact = decode(candidate.bytes(), &[trusted], &Limits::local_test())
                    .expect("canonical capped SITE rows");
                assert_eq!(artifact.sites.len(), OBSERVED_USE_CAP);
                drop(artifact);
                drop(candidate);
            })
            .expect("64 KiB worker")
            .join()
            .expect("all adapter-owned assembly and teardown stay on shallow stack");
    }
}
