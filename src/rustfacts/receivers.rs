//! Use-after-move findings whose move was only a borrow of the receiver.
//!
//! Without types, the syntactic ownership check cannot tell
//! `text.len()` (borrows `text`) from `text.into_bytes()` (moves it), so it
//! records a method call as a move of its receiver and reports every later
//! use of the receiver as a use after move. The compiler records how it
//! took each receiver. When it borrowed the receiver, the receiver was not
//! moved at that call and the finding rested on a wrong assumption.
//!
//! Modelled in `formal/rocq/RustFactsReceiverRefute.v` (X0 to X4).

use super::{PlaceAccess, UseJoin};
use crate::analysis::{BorrowViolation, BorrowViolationKind};
use crate::graph::{CpgEdgeKind, DfgEdgeKind, NodeId};
use crate::CodePropertyGraph;

/// Whether a use-after-move finding is refuted by how the compiler took
/// the receiver of the method call the finding names as the move.
///
/// `receiver` is how the compiler took the receiver of that call, or
/// `None` when it recorded no receiver borrow there (the receiver was
/// taken by value, the call is no method call, or the code is not
/// represented in the facts). `receiver_is_the_place` says the receiver
/// expression is a use of the place the finding is about.
///
/// The finding is refuted only when the compiler borrowed the receiver
/// and that receiver is the place: the place was then not moved at the
/// call. Absence of a fact never refutes.
#[must_use]
pub fn borrowed_receiver_refutes(
    receiver: Option<PlaceAccess>,
    receiver_is_the_place: bool,
) -> bool {
    receiver_is_the_place && receiver.is_some_and(PlaceAccess::is_borrow)
}

/// Splits `findings` into the use-after-move findings that `refutes`
/// accepts and the rest, each in its original order. A finding of
/// another kind is never set aside, whatever `refutes` answers.
#[must_use]
pub fn split_moves(
    findings: Vec<BorrowViolation>,
    mut refutes: impl FnMut(&BorrowViolation) -> bool,
) -> (Vec<BorrowViolation>, Vec<BorrowViolation>) {
    findings
        .into_iter()
        .partition(|finding| finding.kind == BorrowViolationKind::UseAfterMove && refutes(finding))
}

/// Whether some use of the variable defined at `place` has exactly the
/// byte range `range`.
fn is_use_of(cpg: &CodePropertyGraph, place: NodeId, range: (usize, usize)) -> bool {
    cpg.outgoing_edges(place).any(|edge| {
        matches!(
            edge.kind,
            CpgEdgeKind::DataFlow(DfgEdgeKind::DefUse | DfgEdgeKind::ReachingDef)
        ) && cpg
            .node(edge.target)
            .is_some_and(|node| (node.range.start as usize, node.range.end as usize) == range)
    })
}

/// Splits `findings` into those refuted by a borrowed receiver and those
/// that remain, each in its original order.
///
/// Only a use-after-move finding can be refuted, and only when
/// [`borrowed_receiver_refutes`] holds for the method call it names as
/// the move.
#[must_use]
pub fn split_by_borrowed_receivers(
    cpg: &CodePropertyGraph,
    uses: &UseJoin,
    findings: Vec<BorrowViolation>,
) -> (Vec<BorrowViolation>, Vec<BorrowViolation>) {
    split_moves(findings, |finding| {
        let receiver = uses.borrowed_receiver_at(finding.conflicting_operation);
        borrowed_receiver_refutes(
            receiver.map(|(_, access)| access),
            receiver.is_some_and(|(range, _)| is_use_of(cpg, finding.place, range)),
        )
    })
}
