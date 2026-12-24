//! Loan facts: each borrow the borrow checker saw, the extent over which
//! it is live, and the variables each suspension keeps.
//!
//! Syntax shows where a borrow starts. Where it ends depends on region
//! inference, which only the compiler does. A loan fact carries the
//! smallest byte range that contains the borrow expression and every
//! statement at which the compiler considers the loan live. Code wholly
//! outside that range runs when the loan is not live.
//!
//! Two consumers use that:
//!
//! * [`borrow_check_with_loan_facts`] sets aside a conflicting-borrow
//!   finding when every loan of the earlier borrow is over where the later
//!   borrow is taken.
//! * [`join_stored_variables`] lists the variables each `.await` keeps in
//!   the future's state. That is the compiler's own set, so it replaces
//!   the upper bound of
//!   [`variables_in_scope_across_suspensions`](super::variables_in_scope_across_suspensions).
//!
//! The rules are modelled in `formal/rocq/RustFactsLoanJoin.v` (H0 to H5).

use super::closures::{checked_source, nodes_by_unique_range, nodes_with_ranges, source_range};
use super::resolution::{is_binding_name, not_send_among};
use super::{
    borrow_check_with_all_facts, paths_are_disjoint, FactUnit, JoinRefusal, LocalTypeJoin,
    NotSendAcrossSuspension, PlaceAccess, PlaceUseFact, RefinedBorrowReport, RustUseFacts,
    SiteJoin, UseJoin,
};
use crate::analysis::{BorrowViolation, BorrowViolationKind};
use crate::{CodePropertyGraph, NodeId};
use libcpg_rust_fact_wire::loans::{
    Loan, StoredVariable, LOAN_ACTIVATED, LOAN_LIVE_AT_RETURN, LOAN_LIVE_AT_SUSPENSION,
    LOAN_MUTABLE, LOAN_SHARED, LOAN_TWO_PHASE, LOAN_UNIQUE, STORED_IGNORED_FOR_TRAITS,
};

/// How a borrow was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum LoanKind {
    /// `&place`.
    Shared,
    /// `&mut place`.
    Mutable,
    /// The `&mut` of a method call's receiver or of an argument: reserved
    /// first, made exclusive when the call happens.
    TwoPhase,
    /// The exclusive borrow a closure takes of a variable it changes
    /// through a reference.
    Unique,
}

/// One borrow the borrow checker saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LoanFact {
    /// Index of the body that contains the borrow.
    pub body: u32,
    /// The borrow checker's number for the loan within that body.
    pub loan: u32,
    /// How the borrow was taken.
    pub kind: LoanKind,
    /// First byte of the borrow expression.
    pub start_byte: usize,
    /// One past its last byte.
    pub end_byte: usize,
    /// First byte of the live extent; at most `start_byte`.
    pub live_start: usize,
    /// One past the last byte of the live extent; at least `end_byte`.
    pub live_end: usize,
    /// The loan is live at a suspension point of its body.
    pub live_at_suspension: bool,
    /// The loan is live when its body returns: the reference escapes.
    pub live_at_return: bool,
    /// A two-phase loan that the body makes exclusive.
    pub activated: bool,
}

impl LoanFact {
    /// Whether the byte range `start..end` lies wholly outside the live
    /// extent. The loan is not live at any statement inside such a range.
    #[must_use]
    pub const fn is_over_in(&self, start: usize, end: usize) -> bool {
        end <= self.live_start || self.live_end <= start
    }
}

/// One variable a suspension keeps in the state of its async body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct StoredVariableFact {
    /// Index of the suspending body.
    pub body: u32,
    /// First byte of the suspension point (the `await` keyword).
    pub suspension_start: usize,
    /// One past its last byte.
    pub suspension_end: usize,
    /// First byte of the variable's binding name.
    pub declaration_start: usize,
    /// One past its last byte.
    pub declaration_end: usize,
    /// The compiler leaves this variable out when it decides which auto
    /// traits (`Send`, `Sync`) the future has.
    pub ignored_for_traits: bool,
}

/// Converts one decoded loan into a typed fact, or `None` when a field is
/// outside the registry, a range is not inside the source text, or the
/// live extent does not contain the borrow expression. These are the
/// rules the wire applies to the row.
#[must_use]
pub fn admit_loan(row: &Loan, source_bytes: usize, bodies: usize) -> Option<LoanFact> {
    let kind = match row.kind {
        LOAN_SHARED => LoanKind::Shared,
        LOAN_MUTABLE => LoanKind::Mutable,
        LOAN_TWO_PHASE => LoanKind::TwoPhase,
        LOAN_UNIQUE => LoanKind::Unique,
        _ => return None,
    };
    let known = LOAN_LIVE_AT_SUSPENSION | LOAN_LIVE_AT_RETURN | LOAN_ACTIVATED;
    let activated = row.flags & LOAN_ACTIVATED != 0;
    if row.source_id != 0 || row.flags & !known != 0 || (activated && kind != LoanKind::TwoPhase) {
        return None;
    }
    let (start_byte, end_byte) = source_range(row.start_byte, row.end_byte, source_bytes)?;
    let (live_start, live_end) = source_range(row.live_start, row.live_end, source_bytes)?;
    ((row.body as usize) < bodies && live_start <= start_byte && end_byte <= live_end).then_some(
        LoanFact {
            body: row.body,
            loan: row.loan,
            kind,
            start_byte,
            end_byte,
            live_start,
            live_end,
            live_at_suspension: row.flags & LOAN_LIVE_AT_SUSPENSION != 0,
            live_at_return: row.flags & LOAN_LIVE_AT_RETURN != 0,
            activated,
        },
    )
}

/// Converts one decoded stored-variable row into a typed fact, or `None`
/// when a field is outside the registry or a range is not inside the
/// source text.
#[must_use]
pub fn admit_stored(
    row: &StoredVariable,
    source_bytes: usize,
    bodies: usize,
) -> Option<StoredVariableFact> {
    let (suspension_start, suspension_end) =
        source_range(row.suspension_start, row.suspension_end, source_bytes)?;
    let (declaration_start, declaration_end) =
        source_range(row.declaration_start, row.declaration_end, source_bytes)?;
    ((row.body as usize) < bodies && row.flags & !STORED_IGNORED_FOR_TRAITS == 0).then_some(
        StoredVariableFact {
            body: row.body,
            suspension_start,
            suspension_end,
            declaration_start,
            declaration_end,
            ignored_for_traits: row.flags & STORED_IGNORED_FOR_TRAITS != 0,
        },
    )
}

/// Whether the loans of an earlier borrow refute the claim that it is
/// still live where a later borrow, at `later`, is taken: there is at
/// least one loan, and every one is over in `later`.
///
/// No loan means no fact, and no fact never refutes a finding.
#[must_use]
pub fn ended_loans_refute<'facts>(
    earlier: impl IntoIterator<Item = &'facts LoanFact>,
    later: (usize, usize),
) -> bool {
    let mut any = false;
    for loan in earlier {
        if !loan.is_over_in(later.0, later.1) {
            return false;
        }
        any = true;
    }
    any
}

/// Loan facts indexed by the byte range of their borrow expression.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LoanJoin {
    unit: FactUnit,
    /// `(borrow range, fact)` for each loan whose borrow expression is a
    /// node of the graph, ordered by range.
    attached: Vec<((usize, usize), LoanFact)>,
    /// Indices of loans whose borrow expression is no node of the graph.
    compiler_only: Vec<usize>,
}

impl LoanJoin {
    /// The compilation the joined facts describe.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// The loans whose borrow expression has exactly the byte range
    /// `range`. One expression can create several loans (a returned
    /// reborrow creates one per step).
    #[must_use]
    pub fn loans_in(&self, range: (usize, usize)) -> &[((usize, usize), LoanFact)] {
        let start = self.attached.partition_point(|&(key, _)| key < range);
        let end = self.attached.partition_point(|&(key, _)| key <= range);
        &self.attached[start..end]
    }

    /// The loans created by the expression at `node`.
    #[must_use]
    pub fn loans_at(&self, cpg: &CodePropertyGraph, node: NodeId) -> &[((usize, usize), LoanFact)] {
        cpg.node(node).map_or(&[], |node| {
            self.loans_in((node.range.start as usize, node.range.end as usize))
        })
    }

    /// Every attached loan with the range of its borrow expression,
    /// ordered by range.
    #[must_use]
    pub fn attached(&self) -> &[((usize, usize), LoanFact)] {
        &self.attached
    }

    /// Indices, in [`RustUseFacts::loans`], of loans whose borrow
    /// expression is no node of the graph.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }
}

/// Where a loan goes: attached when some node of the graph has exactly
/// the range of its borrow expression, otherwise compiler-only.
#[must_use]
pub fn loan_is_attached(node_ranges: &[(usize, usize)], borrow: (usize, usize)) -> bool {
    node_ranges.binary_search(&borrow).is_ok()
}

/// Joins loan facts to the graph by the byte range of each borrow
/// expression. Every loan is attached or listed as compiler-only.
///
/// Refused when the graph does not carry the source text the facts
/// describe.
pub fn join_loans(cpg: &CodePropertyGraph, facts: &RustUseFacts) -> Result<LoanJoin, JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    let mut node_ranges: Vec<(usize, usize)> = nodes_with_ranges(cpg, |_| true)
        .into_iter()
        .map(|(_, range)| range)
        .collect();
    node_ranges.sort_unstable();
    node_ranges.dedup();
    let loans = facts.loans();
    let mut attached = Vec::with_capacity(loans.len());
    let mut compiler_only = Vec::new();
    for (index, loan) in loans.iter().enumerate() {
        let borrow = (loan.start_byte, loan.end_byte);
        if loan_is_attached(&node_ranges, borrow) {
            attached.push((borrow, *loan));
        } else {
            compiler_only.push(index);
        }
    }
    attached.sort_unstable();
    Ok(LoanJoin {
        unit: facts.unit().clone(),
        attached,
        compiler_only,
    })
}

/// Splits `findings` into the conflicting-borrow findings that `refutes`
/// accepts and the rest, each in its original order. A finding of
/// another kind is never set aside, whatever `refutes` answers.
#[must_use]
pub fn split_conflicts(
    findings: Vec<BorrowViolation>,
    mut refutes: impl FnMut(&BorrowViolation) -> bool,
) -> (Vec<BorrowViolation>, Vec<BorrowViolation>) {
    findings.into_iter().partition(|finding| {
        finding.kind == BorrowViolationKind::ConflictingBorrow && refutes(finding)
    })
}

/// Splits `findings` into those the loan facts refute and those that
/// remain, each in its original order.
///
/// Only a conflicting-borrow finding can be refuted, and only when
/// [`ended_loans_refute`] holds for the loans of its earlier borrow and
/// the range of its later borrow.
#[must_use]
pub fn split_by_ended_loans(
    cpg: &CodePropertyGraph,
    loans: &LoanJoin,
    findings: Vec<BorrowViolation>,
) -> (Vec<BorrowViolation>, Vec<BorrowViolation>) {
    split_conflicts(findings, |finding| {
        cpg.node(finding.operation).is_some_and(|later| {
            ended_loans_refute(
                loans
                    .loans_at(cpg, finding.conflicting_operation)
                    .iter()
                    .map(|(_, loan)| loan),
                (later.range.start as usize, later.range.end as usize),
            )
        })
    })
}

/// Whether two place-use facts are borrows of different fields of one
/// variable: both are borrows, in the same body, of the same local, and
/// their paths first differ at two fields. Such borrows do not conflict,
/// whatever their kinds and however long they are live.
#[must_use]
pub fn different_fields_refute(earlier: &PlaceUseFact, later: &PlaceUseFact) -> bool {
    let is_borrow = |access: PlaceAccess| {
        matches!(
            access,
            PlaceAccess::SharedBorrow | PlaceAccess::MutBorrow | PlaceAccess::TwoPhaseMutBorrow
        )
    };
    is_borrow(earlier.access)
        && is_borrow(later.access)
        && earlier.body == later.body
        && earlier.base_local == later.base_local
        && paths_are_disjoint(&earlier.path, &later.path)
}

/// Splits `findings` into the conflicting-borrow findings whose two
/// borrows [`different_fields_refute`], and the rest, each in its
/// original order.
#[must_use]
pub fn split_by_different_fields(
    uses: &UseJoin,
    findings: Vec<BorrowViolation>,
) -> (Vec<BorrowViolation>, Vec<BorrowViolation>) {
    split_conflicts(findings, |finding| {
        match (
            uses.fact_at(finding.conflicting_operation),
            uses.fact_at(finding.operation),
        ) {
            (Some(earlier), Some(later)) => different_fields_refute(earlier, later),
            _ => false,
        }
    })
}

/// [`borrow_check_with_all_facts`], with conflicting-borrow findings set
/// aside in two cases the compiler's facts decide:
///
/// * the earlier borrow is over where the later one is taken (listed by
///   [`RefinedBorrowReport::refuted_by_ended_loans`]);
/// * the two borrows are of different fields of one variable (added to
///   [`RefinedBorrowReport::refuted_by_disjoint_fields`]).
///
/// Syntax keeps a borrow alive while any later use of the variable that
/// holds the reference is reachable. That is wrong when the variable is
/// given a new reference in between, and around a loop. Syntax also
/// treats a borrow of `pair.left` as a borrow of `pair`.
///
/// Refused when any of the joins describes a different source text than
/// the graph carries, and with [`JoinRefusal::SourceMismatch`] when
/// `loans` was not joined from the same compilation as `uses`.
pub fn borrow_check_with_loan_facts(
    cpg: &CodePropertyGraph,
    function: NodeId,
    sites: &SiteJoin,
    uses: &UseJoin,
    loans: &LoanJoin,
) -> Result<RefinedBorrowReport, JoinRefusal> {
    checked_source(cpg, loans.unit())?;
    if loans.unit() != uses.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let report = borrow_check_with_all_facts(cpg, function, sites, uses)?;
    Ok(report
        .set_aside_ended_loans(|findings| split_by_ended_loans(cpg, loans, findings))
        .set_aside_disjoint_fields(|findings| split_by_different_fields(uses, findings)))
}

/// A variable that a suspension keeps in the state of its async body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct StoredAcrossSuspension {
    /// Index of the suspension in [`RustUseFacts::suspensions`].
    pub suspension: usize,
    /// Identifier node of the variable's binding.
    pub declaration: NodeId,
    /// Index of the fact in [`RustUseFacts::stored_variables`].
    pub stored: usize,
}

/// Stored-variable facts joined to suspensions and binding nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct StoredJoin {
    unit: FactUnit,
    matched: Vec<StoredAcrossSuspension>,
    compiler_only: Vec<usize>,
}

impl StoredJoin {
    /// The compilation the joined facts describe.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// The attached facts, ordered by suspension and then binding node.
    #[must_use]
    pub fn matched(&self) -> &[StoredAcrossSuspension] {
        &self.matched
    }

    /// The variables the suspension with index `suspension` keeps.
    #[must_use]
    pub fn stored_at(&self, suspension: usize) -> &[StoredAcrossSuspension] {
        let start = self
            .matched
            .partition_point(|found| found.suspension < suspension);
        let end = self
            .matched
            .partition_point(|found| found.suspension <= suspension);
        &self.matched[start..end]
    }

    /// Indices of facts whose suspension is no suspension fact of the
    /// file, or whose binding range matched no single identifier node.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }
}

/// Where a stored-variable fact goes: attached when both its suspension
/// and its binding were found, otherwise compiler-only.
pub fn place_stored(
    suspension: Option<usize>,
    declaration: Option<NodeId>,
    stored: usize,
) -> Result<StoredAcrossSuspension, usize> {
    match (suspension, declaration) {
        (Some(suspension), Some(declaration)) => Ok(StoredAcrossSuspension {
            suspension,
            declaration,
            stored,
        }),
        _ => Err(stored),
    }
}

/// Joins each stored-variable fact to the suspension fact with its body
/// and range, and to the identifier node of its binding.
///
/// This is the compiler's own list of what an `.await` keeps. It can
/// contain a variable whose value was moved out before the suspension:
/// the compiler keeps the slot of a variable that was borrowed earlier.
/// Such a variable still decides whether the future is `Send`.
///
/// Refused when the graph does not carry the source text the facts
/// describe.
pub fn join_stored_variables(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<StoredJoin, JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    let stored = facts.stored_variables();
    let mut suspensions: Vec<((u32, usize, usize), usize)> = facts
        .suspensions()
        .iter()
        .enumerate()
        .map(|(index, point)| ((point.body, point.start_byte, point.end_byte), index))
        .collect();
    suspensions.sort_unstable();
    let variables = nodes_by_unique_range(
        stored
            .iter()
            .map(|fact| (fact.declaration_start, fact.declaration_end))
            .collect(),
        &nodes_with_ranges(cpg, is_binding_name),
    );
    let mut matched = Vec::with_capacity(stored.len());
    let mut compiler_only = Vec::new();
    for (index, fact) in stored.iter().enumerate() {
        let suspension = suspensions
            .binary_search_by_key(
                &(fact.body, fact.suspension_start, fact.suspension_end),
                |&(key, _)| key,
            )
            .ok()
            .map(|position| suspensions[position].1);
        let declaration = variables
            .binary_search_by_key(
                &(fact.declaration_start, fact.declaration_end),
                |&(key, _)| key,
            )
            .ok()
            .map(|position| variables[position].1);
        match place_stored(suspension, declaration, index) {
            Ok(found) => matched.push(found),
            Err(fact) => compiler_only.push(fact),
        }
    }
    matched.sort_unstable();
    Ok(StoredJoin {
        unit: facts.unit().clone(),
        matched,
        compiler_only,
    })
}

/// Lists the variables a suspension keeps whose type, in the suspending
/// body, is not `Send`, ordered by suspension and then declaration node.
/// A variable the compiler ignores for auto traits is left out.
///
/// A future that keeps such a variable is itself not `Send`. Unlike
/// [`not_send_across_suspensions`](super::not_send_across_suspensions),
/// which starts from the variables in scope, this starts from the
/// variables the compiler stores, so a variable that is merely in scope
/// is not reported.
///
/// Refused with [`JoinRefusal::SourceMismatch`] when `stored` or `types`
/// was not joined from the same compilation as `facts`.
pub fn not_send_stored_across_suspensions(
    stored: &StoredJoin,
    types: &LocalTypeJoin,
    facts: &RustUseFacts,
) -> Result<Vec<NotSendAcrossSuspension>, JoinRefusal> {
    if stored.unit() != facts.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let rows = facts.stored_variables();
    not_send_among(
        stored
            .matched()
            .iter()
            .filter(|found| !rows[found.stored].ignored_for_traits)
            .map(|found| (found.suspension, found.declaration)),
        types,
        facts,
    )
}
