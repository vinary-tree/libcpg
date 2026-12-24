//! Loan facts: each borrow the borrow checker saw, how long it is live,
//! and which variables each suspension keeps.
//!
//! The rules are pure functions of a few observations so they can be
//! modelled (`formal/rocq/RustFactsLoans.v`, invariants N0 to N6) and
//! tested without a compiler. The pass below computes the observations
//! from the borrow checker's own results.
//!
//! Three compiler facts shape the pass:
//!
//! * Borrow checking consumes the Built MIR the scanner reads, so this
//!   pass runs after the scan of every body is complete.
//! * The borrow checker reports, for each loan, the program points at
//!   which it **goes out of scope**. The points at which the loan is live
//!   are those reachable from the borrow without entering such a point.
//! * The layout of a coroutine (the state of an `async` body) lists, for
//!   each suspension, the variables whose slots are kept across it.

use super::place_use::{UseRows, count_candidate};
use super::structural::{binding_identifier, desugared_source_range, local_source_range};
use super::{DriverError, SourceSnapshot};
use libcpg_rust_fact_wire::loans::{
    LOAN_ACTIVATED, LOAN_LIVE_AT_RETURN, LOAN_LIVE_AT_SUSPENSION, LOAN_MUTABLE, LOAN_SHARED,
    LOAN_TWO_PHASE, LOAN_UNIQUE, Loan, STORED_IGNORED_FOR_TRAITS, StoredVariable,
};
use rustc_borrowck::consumers::{
    BodyWithBorrowckFacts, ConsumerOptions, TwoPhaseActivation,
    calculate_borrows_out_of_scope_at_location, get_bodies_with_borrowck_facts,
};
use rustc_middle::mir::{self, BorrowKind, MutBorrowKind, TerminatorKind};
use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::LocalDefId;

/// Most loan rows and most stored-variable rows emitted for one file.
pub const LOAN_ROW_CAP: usize = 8_192;
/// Most program points visited while computing live extents for one file.
pub const LIVE_POINT_CAP: usize = 16_000_000;

/// How a borrow was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoanShape {
    /// `&place`.
    Shared,
    /// `&mut place`.
    Mutable,
    /// The `&mut` of a call's receiver or argument.
    TwoPhase,
    /// The exclusive borrow a closure takes.
    Unique,
    /// A borrow the compiler inserts only to check a `match`; it has no
    /// run-time meaning.
    Fake,
}

/// What the pass observed about one loan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoanPredicate {
    /// How the borrow was taken.
    pub shape: LoanShape,
    /// The borrow expression is a non-empty range of the admitted source
    /// file, outside any macro expansion.
    pub span_bounded: bool,
}

/// The wire kind of an admitted loan, or `None` when the loan is counted
/// as excluded: a fake borrow, or one whose expression is not user text.
#[must_use]
pub const fn classify_loan(predicate: LoanPredicate) -> Option<u8> {
    if !predicate.span_bounded {
        return None;
    }
    match predicate.shape {
        LoanShape::Shared => Some(LOAN_SHARED),
        LoanShape::Mutable => Some(LOAN_MUTABLE),
        LoanShape::TwoPhase => Some(LOAN_TWO_PHASE),
        LoanShape::Unique => Some(LOAN_UNIQUE),
        LoanShape::Fake => None,
    }
}

/// One basic block as the live-extent computation sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockShape {
    /// Number of statements; the terminator is point `statements`.
    pub statements: u32,
    /// Blocks control may continue in.
    pub successors: Vec<u32>,
}

/// A program point: a block and a position in it. Positions
/// `0..statements` are statements; position `statements` is the
/// terminator.
pub type Point = (u32, u32);

/// The points control may reach directly from `point`. A point outside
/// the body has none.
fn successors(blocks: &[BlockShape], (block, position): Point) -> impl Iterator<Item = Point> {
    let shape = blocks.get(block as usize);
    let inside = shape.is_some_and(|shape| position < shape.statements);
    let next = inside.then_some((block, position + 1));
    let jumps = shape
        .filter(|shape| position == shape.statements)
        .map(|shape| shape.successors.as_slice())
        .unwrap_or(&[]);
    next.into_iter().chain(
        jumps
            .iter()
            .filter(|target| (**target as usize) < blocks.len())
            .map(|target| (*target, 0)),
    )
}

/// The points at which a loan taken at `borrow` is live: every point
/// control can reach from `borrow` by one or more steps without entering
/// a point of `ended`, in ascending order.
///
/// `ended` must be sorted. `budget` is decremented once per point visited;
/// `None` is returned when it runs out.
#[must_use]
pub fn live_points(
    blocks: &[BlockShape],
    borrow: Point,
    ended: &[Point],
    budget: &mut usize,
) -> Option<Vec<Point>> {
    // One bit per point; `offsets[b]` is the index of block `b`'s first
    // point.
    let mut offsets = Vec::with_capacity(blocks.len());
    let mut total = 0_usize;
    for block in blocks {
        offsets.push(total);
        total = total.checked_add(block.statements as usize + 1)?;
    }
    let mut live = vec![false; total];
    let mut pending: Vec<Point> = Vec::with_capacity(16);
    pending.push(borrow);
    while let Some(point) = pending.pop() {
        for next in successors(blocks, point) {
            if ended.binary_search(&next).is_ok() {
                continue;
            }
            let index = offsets[next.0 as usize] + next.1 as usize;
            if !live[index] {
                *budget = budget.checked_sub(1)?;
                live[index] = true;
                pending.push(next);
            }
        }
    }
    let mut points = Vec::with_capacity(live.iter().filter(|point| **point).count());
    for (block, shape) in blocks.iter().enumerate() {
        for position in 0..=shape.statements {
            if live[offsets[block] + position as usize] {
                points.push((block as u32, position));
            }
        }
    }
    Some(points)
}

/// The live extent of a loan: the smallest range that contains the
/// borrow expression and every user-written range at which the loan is
/// live.
#[must_use]
pub fn live_extent(
    borrow: (u64, u64),
    live_ranges: impl IntoIterator<Item = (u64, u64)>,
) -> (u64, u64) {
    live_ranges
        .into_iter()
        .fold(borrow, |(first, last), (start, end)| {
            (first.min(start), last.max(end))
        })
}

/// What the pass observed about one admitted loan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoanObservation {
    /// The body containing the borrow.
    pub body: u32,
    /// The borrow checker's number for the loan.
    pub loan: u32,
    /// The wire kind [`classify_loan`] returned.
    pub kind: u8,
    /// The borrow expression's range.
    pub range: (u64, u64),
    /// [`live_extent`] of the loan.
    pub extent: (u64, u64),
    /// The loan is live at a `yield` terminator.
    pub live_at_suspension: bool,
    /// The loan is live at a `return` terminator.
    pub live_at_return: bool,
    /// The body activates the loan (two-phase loans only).
    pub activated: bool,
}

/// The wire row of an admitted loan. The activated flag is kept only for
/// a two-phase loan.
#[must_use]
pub const fn loan_row(seen: LoanObservation) -> Loan {
    let mut flags = 0;
    if seen.live_at_suspension {
        flags |= LOAN_LIVE_AT_SUSPENSION;
    }
    if seen.live_at_return {
        flags |= LOAN_LIVE_AT_RETURN;
    }
    if seen.activated && seen.kind == LOAN_TWO_PHASE {
        flags |= LOAN_ACTIVATED;
    }
    Loan {
        body: seen.body,
        loan: seen.loan,
        source_id: 0,
        kind: seen.kind,
        flags,
        start_byte: seen.range.0,
        end_byte: seen.range.1,
        live_start: seen.extent.0,
        live_end: seen.extent.1,
    }
}

/// What the pass observed about one variable a suspension keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredPredicate {
    /// The suspension is a non-empty range of the admitted source file.
    pub suspension_bounded: bool,
    /// The variable's binding is such a range, and names an identifier.
    pub binding_bounded: bool,
    /// The same variable was already emitted for the same suspension.
    pub repeated: bool,
}

/// Whether a stored variable is emitted. Compiler temporaries (the future
/// being awaited) have no binding and are counted as excluded.
#[must_use]
pub const fn classify_stored(predicate: StoredPredicate) -> bool {
    predicate.suspension_bounded && predicate.binding_bounded && !predicate.repeated
}

fn loan_shape(kind: BorrowKind) -> LoanShape {
    match kind {
        BorrowKind::Shared => LoanShape::Shared,
        BorrowKind::Fake(_) => LoanShape::Fake,
        BorrowKind::Mut {
            kind: MutBorrowKind::Default,
        } => LoanShape::Mutable,
        BorrowKind::Mut {
            kind: MutBorrowKind::TwoPhaseBorrow,
        } => LoanShape::TwoPhase,
        BorrowKind::Mut {
            kind: MutBorrowKind::ClosureCapture,
        } => LoanShape::Unique,
    }
}

/// The user-written range a point's span stands for: the span itself, or,
/// for code the compiler or a macro generated, the place in the user's
/// text that caused it.
fn user_range(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    span: rustc_span::Span,
) -> Option<(u64, u64)> {
    let span = if span.ctxt().is_root() {
        span
    } else {
        span.source_callsite()
    };
    local_source_range(tcx, snapshot, span).filter(|(start, end)| start < end)
}

fn point_of(location: mir::Location) -> Result<Point, DriverError> {
    Ok((
        location.block.as_u32(),
        u32::try_from(location.statement_index).map_err(|_| DriverError::ResourceLimit)?,
    ))
}

/// Counts every loan of one borrow-checked body in the body's ledger and
/// appends a row for each admitted one.
fn record_body_loans<'tcx>(
    tcx: TyCtxt<'tcx>,
    snapshot: &SourceSnapshot,
    rows: &mut UseRows,
    facts: &BodyWithBorrowckFacts<'tcx>,
    body: u32,
    budget: &mut usize,
) -> Result<(), DriverError> {
    let mir = &facts.body;
    let mut blocks = Vec::new();
    blocks
        .try_reserve_exact(mir.basic_blocks.len())
        .map_err(|_| DriverError::ResourceLimit)?;
    for block in mir.basic_blocks.iter() {
        let mut successors = Vec::new();
        for target in block.terminator().successors() {
            successors
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            successors.push(target.as_u32());
        }
        blocks.push(BlockShape {
            statements: u32::try_from(block.statements.len())
                .map_err(|_| DriverError::ResourceLimit)?,
            successors,
        });
    }
    let mut ended: Vec<Vec<Point>> = Vec::new();
    ended
        .try_reserve_exact(facts.borrow_set.len())
        .map_err(|_| DriverError::ResourceLimit)?;
    ended.resize_with(facts.borrow_set.len(), Vec::new);
    let out_of_scope = calculate_borrows_out_of_scope_at_location(
        mir,
        &facts.region_inference_context,
        &facts.borrow_set,
    );
    for (location, loans) in &out_of_scope {
        let point = point_of(*location)?;
        for loan in loans {
            let points = &mut ended[loan.as_usize()];
            points
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            points.push(point);
        }
    }
    for (index, loan) in facts.borrow_set.iter_enumerated() {
        let borrow = loan.reserve_location();
        let range = local_source_range(tcx, snapshot, mir.source_info(borrow).span)
            .filter(|(start, end)| start < end);
        let kind = classify_loan(LoanPredicate {
            shape: loan_shape(loan.kind()),
            span_bounded: range.is_some(),
        });
        let ledger = rows
            .loans
            .ledgers
            .get_mut(body as usize)
            .ok_or(DriverError::StructuralEncoding)?;
        *ledger = count_candidate(*ledger, kind.is_some()).ok_or(DriverError::ResourceLimit)?;
        let (Some(kind), Some(range)) = (kind, range) else {
            continue;
        };
        let ended = &mut ended[index.as_usize()];
        ended.sort_unstable();
        let live = live_points(&blocks, point_of(borrow)?, ended, budget)
            .ok_or(DriverError::ResourceLimit)?;
        let mut live_at_suspension = false;
        let mut live_at_return = false;
        let mut extent = range;
        for &(block, position) in &live {
            let data = &mir.basic_blocks[mir::BasicBlock::from_u32(block)];
            let location = mir::Location {
                block: mir::BasicBlock::from_u32(block),
                statement_index: position as usize,
            };
            if position as usize == data.statements.len() {
                match data.terminator().kind {
                    TerminatorKind::Yield { .. } => live_at_suspension = true,
                    TerminatorKind::Return => live_at_return = true,
                    _ => {}
                }
            }
            // Unwinding runs only compiler-written cleanup, whose spans
            // name whole items; it is no part of the source extent.
            if data.is_cleanup {
                continue;
            }
            extent = live_extent(
                extent,
                user_range(tcx, snapshot, mir.source_info(location).span),
            );
        }
        if rows.loans.loans.len() == LOAN_ROW_CAP {
            return Err(DriverError::ResourceLimit);
        }
        rows.loans
            .loans
            .try_reserve(1)
            .map_err(|_| DriverError::ResourceLimit)?;
        rows.loans.loans.push(loan_row(LoanObservation {
            body,
            loan: index.as_u32(),
            kind,
            range,
            extent,
            live_at_suspension,
            live_at_return,
            activated: matches!(
                loan.activation_location(),
                TwoPhaseActivation::ActivatedAt(_)
            ),
        }));
    }
    Ok(())
}

/// Counts every variable the coroutine `owner` keeps across each of its
/// suspensions in the body's ledger and appends a row for each admitted
/// one.
fn record_stored(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    rows: &mut UseRows,
    owner: LocalDefId,
    body: u32,
) -> Result<(), DriverError> {
    let Some(layout) = tcx.mir_coroutine_witnesses(owner.to_def_id()) else {
        return Ok(());
    };
    let first_row = rows.loans.stored.len();
    for (variant, fields) in layout.variant_fields.iter_enumerated() {
        let suspension = desugared_source_range(
            tcx,
            snapshot,
            layout.variant_source_info[variant].span,
            rustc_span::DesugaringKind::Await,
        )
        .filter(|(start, end)| start < end);
        for saved in fields {
            let field = &layout.field_tys[*saved];
            let binding = local_source_range(tcx, snapshot, field.source_info.span)
                .filter(|(start, end)| start < end)
                .and_then(|range| binding_identifier(snapshot.bytes(), range));
            let repeated = match (suspension, binding) {
                (Some(suspension), Some(binding)) => {
                    rows.loans.stored[first_row..].iter().any(|row| {
                        (row.suspension_start, row.declaration_start) == (suspension.0, binding.0)
                    })
                }
                _ => false,
            };
            let admitted = classify_stored(StoredPredicate {
                suspension_bounded: suspension.is_some(),
                binding_bounded: binding.is_some(),
                repeated,
            });
            let ledger = rows
                .loans
                .ledgers
                .get_mut(body as usize)
                .ok_or(DriverError::StructuralEncoding)?;
            *ledger = count_candidate(*ledger, admitted).ok_or(DriverError::ResourceLimit)?;
            let (true, Some(suspension), Some(binding)) = (admitted, suspension, binding) else {
                continue;
            };
            if rows.loans.stored.len() == LOAN_ROW_CAP {
                return Err(DriverError::ResourceLimit);
            }
            rows.loans
                .stored
                .try_reserve(1)
                .map_err(|_| DriverError::ResourceLimit)?;
            rows.loans.stored.push(StoredVariable {
                body,
                source_id: 0,
                flags: if field.ignore_for_traits {
                    STORED_IGNORED_FOR_TRAITS
                } else {
                    0
                },
                suspension_start: suspension.0,
                suspension_end: suspension.1,
                declaration_start: binding.0,
                declaration_end: binding.1,
            });
        }
    }
    Ok(())
}

/// Borrow-checks every body of `owners` and records its loans and the
/// variables its suspensions keep. `owners[i]` is the body with ID `i`;
/// `rows.loans.ledgers` must already hold one ledger per body.
///
/// Must run after every read of Built MIR: borrow checking consumes it.
#[inline(never)]
pub(crate) fn record_loans(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    rows: &mut UseRows,
    owners: &[LocalDefId],
) -> Result<(), DriverError> {
    // `LocalDefId` has no order; its index within the crate does.
    let mut ids: Vec<(u32, u32)> = Vec::new();
    ids.try_reserve_exact(owners.len())
        .map_err(|_| DriverError::ResourceLimit)?;
    for (index, owner) in owners.iter().enumerate() {
        ids.push((
            owner.local_def_index.as_u32(),
            u32::try_from(index).map_err(|_| DriverError::ResourceLimit)?,
        ));
    }
    ids.sort_unstable();
    let body_of = |owner: LocalDefId| {
        ids.binary_search_by_key(&owner.local_def_index.as_u32(), |(known, _)| *known)
            .map(|position| ids[position].1)
            .map_err(|_| DriverError::StructuralEncoding)
    };
    let mut budget = LIVE_POINT_CAP;
    for owner in owners {
        // A closure or async block is checked together with the item that
        // contains it.
        if tcx.is_typeck_child(owner.to_def_id()) {
            continue;
        }
        let checked =
            get_bodies_with_borrowck_facts(tcx, *owner, ConsumerOptions::RegionInferenceContext);
        let mut nested: Vec<(u32, LocalDefId)> = Vec::new();
        nested
            .try_reserve_exact(checked.len())
            .map_err(|_| DriverError::ResourceLimit)?;
        for body_owner in checked.keys() {
            nested.push((body_of(*body_owner)?, *body_owner));
        }
        nested.sort_unstable_by_key(|(body, _)| *body);
        for (body, body_owner) in nested {
            record_body_loans(
                tcx,
                snapshot,
                rows,
                &checked[&body_owner],
                body,
                &mut budget,
            )?;
            if tcx.is_coroutine(body_owner.to_def_id()) {
                record_stored(tcx, snapshot, rows, body_owner, body)?;
            }
        }
    }
    Ok(())
}
