//! What a cancellation at an await drops.
//!
//! An async body is cancelled by dropping its future while it is
//! suspended. The values the body holds at that suspension are then
//! dropped without the rest of the body running: a lock guard is
//! released, a buffer is freed, a transaction is rolled back. Which
//! values those are is not visible in the syntax. The compiler knows it
//! exactly: it lays out, per suspension, the variables the suspended
//! state stores, and it knows which of their types have drop code.
//!
//! [`cancellation_drops`] combines the two fact families. It adds no
//! finding and removes none; it answers a question the graph alone
//! cannot. Modelled in `formal/rocq/RustFactsCancellation.v` (Y0 to Y4).

use super::closures::SuspensionJoin;
use super::loans::StoredJoin;
use super::resolution::LocalTypeJoin;
use super::{JoinRefusal, RustUseFacts, TypeProperty};
use crate::graph::NodeId;

/// Whether dropping a stored variable at a cancellation runs drop code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum DropAtCancellation {
    /// The compiler treats the variable's type as needing drop. For a
    /// concrete type this means drop code runs; for a type parameter it
    /// means some instantiation may have drop code.
    Needed,
    /// The compiler phase the driver reads could not decide whether the
    /// type needs drop (it involves an `impl Trait` value or async state).
    Undecided,
}

/// What dropping a stored variable whose type has the `needs_drop`
/// answer does at a cancellation; `None` when the type has no drop code.
#[must_use]
pub const fn drop_at_cancellation(needs_drop: TypeProperty) -> Option<DropAtCancellation> {
    match needs_drop {
        TypeProperty::Holds => Some(DropAtCancellation::Needed),
        TypeProperty::Undecided => Some(DropAtCancellation::Undecided),
        TypeProperty::DoesNotHold => None,
    }
}

/// A variable that is dropped when its async body is cancelled at one
/// suspension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct DroppedAtCancellation {
    /// Index of the suspension in [`RustUseFacts::suspensions`].
    pub suspension: usize,
    /// Identifier node of the variable's binding.
    pub declaration: NodeId,
    /// Whether the drop runs code, or that is unknown.
    pub drop: DropAtCancellation,
    /// Index of the fact in [`RustUseFacts::stored_variables`].
    pub stored: usize,
    /// Index of the fact in [`RustUseFacts::local_types`].
    pub local_type: usize,
    /// The await expression of the suspension, when the graph has one. A
    /// suspension written inside a macro call has none and is still a
    /// point where the body can be cancelled.
    pub await_node: Option<NodeId>,
}

/// One type fact of a variable, as [`cancellation_rows`] reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredType {
    /// Index of the fact in [`RustUseFacts::local_types`].
    pub fact: usize,
    /// Body the fact describes the variable in.
    pub body: u32,
    /// Whether the type has drop code.
    pub needs_drop: TypeProperty,
}

/// The rule of [`cancellation_drops`] over plain values.
///
/// `kept` lists `(suspension, variable, stored fact)` for each variable a
/// suspension stores. `body_of(suspension)` is the body that suspends
/// there, `types_of(variable)` the variable's type facts, and
/// `await_of(suspension)` the suspension's await expression.
///
/// A row is produced for a kept variable and each of its type facts in
/// the suspending body whose type has, or may have, drop code. Rows are
/// sorted and distinct.
#[must_use]
pub fn cancellation_rows(
    kept: &[(usize, NodeId, usize)],
    body_of: impl Fn(usize) -> Option<u32>,
    types_of: impl Fn(NodeId) -> Vec<StoredType>,
    await_of: impl Fn(usize) -> Option<NodeId>,
) -> Vec<DroppedAtCancellation> {
    let mut rows = Vec::with_capacity(kept.len());
    for &(suspension, declaration, stored) in kept {
        let Some(body) = body_of(suspension) else {
            continue;
        };
        for local in types_of(declaration) {
            if local.body != body {
                continue;
            }
            if let Some(drop) = drop_at_cancellation(local.needs_drop) {
                rows.push(DroppedAtCancellation {
                    suspension,
                    declaration,
                    drop,
                    stored,
                    local_type: local.fact,
                    await_node: await_of(suspension),
                });
            }
        }
    }
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// Lists, for each suspension, the stored variables that are dropped
/// when the body is cancelled there and whose type has, or may have,
/// drop code. Ordered by suspension and then binding node.
///
/// The list is the compiler's layout of the suspended state. A slot the
/// compiler keeps for a variable whose value was already moved out is
/// listed too, so a row means the variable may be dropped there, not
/// that it holds a value on every path. A variable with no type fact is
/// not listed: the list is no proof that nothing else is dropped.
///
/// Refused with [`JoinRefusal::SourceMismatch`] when the joins were not
/// made from the same compilation as `facts`.
pub fn cancellation_drops(
    suspensions: &SuspensionJoin,
    stored: &StoredJoin,
    types: &LocalTypeJoin,
    facts: &RustUseFacts,
) -> Result<Vec<DroppedAtCancellation>, JoinRefusal> {
    if suspensions.unit() != facts.unit()
        || stored.unit() != facts.unit()
        || types.unit() != facts.unit()
    {
        return Err(JoinRefusal::SourceMismatch);
    }
    let points = facts.suspensions();
    let local_types = facts.local_types();
    let kept: Vec<(usize, NodeId, usize)> = stored
        .matched()
        .iter()
        .map(|found| (found.suspension, found.declaration, found.stored))
        .collect();
    Ok(cancellation_rows(
        &kept,
        |suspension| points.get(suspension).map(|point| point.body),
        |declaration| {
            types
                .types_of(declaration)
                .iter()
                .map(|&(_, fact)| StoredType {
                    fact,
                    body: local_types[fact].body,
                    needs_drop: local_types[fact].needs_drop,
                })
                .collect()
        },
        |suspension| {
            suspensions
                .matched()
                .iter()
                .find(|found| found.fact == suspension)
                .map(|found| found.await_node)
        },
    ))
}
