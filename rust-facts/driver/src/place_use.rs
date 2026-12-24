//! Admission rule for place-use rows: a use through a path, or a borrow.
//!
//! The rule is a pure function of five observations so it can be modelled
//! (`formal/rocq/RustFactsPlaceUse.v`, invariants U0 to U5) and tested
//! without a compiler. The scanner in `structural.rs` computes the
//! observations from Built MIR and counts every candidate as either emitted
//! or excluded.

use libcpg_rust_fact_wire::events::{Capture, PlaceEvent, Suspension};
use libcpg_rust_fact_wire::loans::LoanRows;
use libcpg_rust_fact_wire::locks::LockRows;
use libcpg_rust_fact_wire::resolution::ResolutionRows;
use libcpg_rust_fact_wire::uses::{
    ACCESS_COPY, ACCESS_MOVE, ACCESS_MUT_BORROW, ACCESS_SHARED_BORROW, ACCESS_TWO_PHASE_MUT_BORROW,
    MAX_PATH, PATH_CONSTANT_INDEX, PATH_DEREF, PATH_DOWNCAST_BASE, PATH_DOWNCAST_LIMIT,
    PATH_FIELD_LIMIT, PATH_INDEX, PATH_SUBSLICE, PATH_UNUSED, PlaceUse, UseLedger,
};

/// What a candidate statement does with its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseAccess {
    /// The place is copied.
    Copy,
    /// The place is moved out of.
    Move,
    /// `&place`.
    SharedBorrow,
    /// `&mut place`.
    MutBorrow,
    /// The implicit `&mut` of a method receiver.
    TwoPhaseMutBorrow,
    /// A borrow kind that is not source-level (compiler-internal borrows,
    /// closure captures) or a raw pointer creation.
    Unsupported,
}

/// One step of a place path, as the scanner sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathStep {
    /// A field, by index.
    Field(u32),
    /// A dereference.
    Deref,
    /// An enum variant, by index.
    Downcast(u32),
    /// An element at a run-time index.
    Index,
    /// An element at a constant offset.
    ConstantIndex,
    /// A subslice.
    Subslice,
    /// Any other step (an opaque-type or binder cast).
    Other,
}

/// The observations the admission rule depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceUsePredicate {
    /// What the statement does with the place.
    pub access: UseAccess,
    /// Every path step is a field below the index limit or a dereference.
    pub path_supported: bool,
    /// Number of path steps.
    pub path_len: usize,
    /// The statement's span is written in the source, not produced by a macro.
    pub root_span: bool,
    /// The span lies inside the one admitted source file.
    pub span_bounded: bool,
}

/// The access code to emit for a candidate, or `None` to exclude it.
///
/// A transfer (Copy or Move) of a whole local is excluded here: it belongs
/// to the site profile, which keeps the two profiles disjoint.
#[must_use]
pub const fn classify_place_use(predicate: PlaceUsePredicate) -> Option<u8> {
    let code = match predicate.access {
        UseAccess::Copy => ACCESS_COPY,
        UseAccess::Move => ACCESS_MOVE,
        UseAccess::SharedBorrow => ACCESS_SHARED_BORROW,
        UseAccess::MutBorrow => ACCESS_MUT_BORROW,
        UseAccess::TwoPhaseMutBorrow => ACCESS_TWO_PHASE_MUT_BORROW,
        UseAccess::Unsupported => return None,
    };
    let transfer = matches!(predicate.access, UseAccess::Copy | UseAccess::Move);
    if predicate.path_supported
        && predicate.path_len <= MAX_PATH
        && predicate.root_span
        && predicate.span_bounded
        && !(transfer && predicate.path_len == 0)
    {
        Some(code)
    } else {
        None
    }
}

/// Whether every step can be carried, and the padded wire path if the
/// steps also fit in [`MAX_PATH`] slots.
#[must_use]
pub fn wire_path(steps: &[PathStep]) -> (bool, Option<[u32; MAX_PATH]>) {
    let supported = steps.iter().all(|step| match step {
        PathStep::Field(index) => *index < PATH_FIELD_LIMIT,
        PathStep::Downcast(variant) => *variant < PATH_DOWNCAST_LIMIT - PATH_DOWNCAST_BASE,
        PathStep::Deref | PathStep::Index | PathStep::ConstantIndex | PathStep::Subslice => true,
        PathStep::Other => false,
    });
    if !supported || steps.len() > MAX_PATH {
        return (supported, None);
    }
    let mut path = [PATH_UNUSED; MAX_PATH];
    for (slot, step) in path.iter_mut().zip(steps) {
        *slot = match step {
            PathStep::Field(index) => *index,
            PathStep::Downcast(variant) => PATH_DOWNCAST_BASE + *variant,
            PathStep::Index => PATH_INDEX,
            PathStep::ConstantIndex => PATH_CONSTANT_INDEX,
            PathStep::Subslice => PATH_SUBSLICE,
            PathStep::Deref | PathStep::Other => PATH_DEREF,
        };
    }
    (true, Some(path))
}

/// Rows and per-body ledgers collected by one scan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UseRows {
    /// Emitted rows, in scan order.
    pub rows: Vec<PlaceUse>,
    /// One ledger per scanned body.
    pub ledgers: Vec<UseLedger>,
    /// Emitted storage and drop events, in scan order.
    pub events: Vec<PlaceEvent>,
    /// One event ledger per scanned body.
    pub event_ledgers: Vec<UseLedger>,
    /// Emitted suspension points, in scan order; counted in
    /// `event_ledgers`.
    pub suspensions: Vec<Suspension>,
    /// Emitted captures, in scan order.
    pub captures: Vec<Capture>,
    /// One capture ledger per scanned body.
    pub capture_ledgers: Vec<UseLedger>,
    /// Call resolutions, their candidates and variable type facts, with
    /// one ledger per scanned body (`resolution.rs`).
    pub resolution: ResolutionRows,
    /// Loans and the variables each suspension keeps, with one ledger
    /// per scanned body (`loans.rs`).
    pub loans: LoanRows,
    /// Lock acquisitions, with one ledger per scanned body (`locks.rs`).
    pub locks: LockRows,
}

/// What the scanner observed about one variable a closure or async body
/// captures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapturePredicate {
    /// The capture is by value or by one of the three reference kinds.
    pub mode_supported: bool,
    /// The use that caused the capture is a non-empty range of the
    /// admitted source file, outside any macro expansion.
    pub use_bounded: bool,
    /// The variable's binding is such a range.
    pub binding_bounded: bool,
    /// The closure expression or async body is such a range.
    pub closure_bounded: bool,
}

/// Whether a capture is emitted as a row. Every capture that is not
/// emitted is counted as excluded.
#[must_use]
pub const fn classify_capture(predicate: CapturePredicate) -> bool {
    predicate.mode_supported
        && predicate.use_bounded
        && predicate.binding_bounded
        && predicate.closure_bounded
}

/// What the scanner observed about one storage marker or drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceEventPredicate {
    /// The local is a variable written in the source (not a compiler
    /// temporary).
    pub user_variable: bool,
    /// The event concerns the whole local, not a part of it.
    pub whole_local: bool,
    /// The event's span is a non-empty range of the admitted source file,
    /// outside any macro expansion.
    pub span_bounded: bool,
    /// The variable's binding is such a range too.
    pub declaration_bounded: bool,
}

/// Whether a storage marker or drop is emitted as an event row. Every
/// candidate that is not emitted is counted as excluded.
#[must_use]
pub const fn classify_place_event(predicate: PlaceEventPredicate) -> bool {
    predicate.user_variable
        && predicate.whole_local
        && predicate.span_bounded
        && predicate.declaration_bounded
}

/// Adds one candidate to a body's ledger: every candidate is visited, and
/// is then either emitted or excluded.
#[must_use]
pub const fn count_candidate(ledger: UseLedger, emitted: bool) -> Option<UseLedger> {
    let Some(visited) = ledger.visited.checked_add(1) else {
        return None;
    };
    let (emitted_rows, excluded) = if emitted {
        (ledger.emitted.checked_add(1), Some(ledger.excluded))
    } else {
        (Some(ledger.emitted), ledger.excluded.checked_add(1))
    };
    match (emitted_rows, excluded) {
        (Some(emitted), Some(excluded)) => Some(UseLedger {
            body: ledger.body,
            visited,
            emitted,
            excluded,
        }),
        _ => None,
    }
}
