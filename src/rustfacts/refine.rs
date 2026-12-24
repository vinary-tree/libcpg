//! Refines the place-capability graph with matched compiler Copy facts.
//!
//! The graph reconstructed from syntax cannot always tell whether a use of a
//! place copies or moves it. When it cannot, it assumes a move and records an
//! `UnknownCopySemantics` issue, which marks every finding on that place as
//! qualified. A compiler fact removes the doubt for one use.
//!
//! The refinement is deliberately narrow:
//!
//! - only a **Copy** fact matched to a move relation's operand acts: it
//!   removes that one relation, and its issue once no move it concerns is left;
//! - a **Move** fact changes nothing, and neither does an absent, unmatched or
//!   stale fact;
//! - borrow relations are never touched;
//! - the result is tagged with the compilation it is valid for and cannot be
//!   written into the graph, because it holds for that build only.
//!
//! The rule is modelled in `formal/rocq/RustFactsPcgRefinement.v`
//! (invariants P0 to P5).

use crate::analysis::{
    borrow_check_from_pcg, place_capability_graph, BorrowViolation, CapabilityPlace, Pcg, PcgIssue,
    PlaceCapabilityEdge,
};
use crate::graph::{CodePropertyGraph, NodeId, PlaceCapabilityEdgeKind};

use super::{FactUnit, JoinRefusal, SiteJoin, SiteRelation};

/// One move relation removed because the compiler copied its operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct AppliedCopyFact {
    /// Place that was thought to be moved from.
    pub place: NodeId,
    /// Expression that performs the use.
    pub operation: NodeId,
    /// Operand node the compiler fact was matched to.
    pub operand: NodeId,
}

/// A place-capability graph refined for one compilation.
///
/// The inner graph is private: a refined graph is valid only for the build
/// named by [`RefinedPcg::unit`], so it is never handed to
/// `materialize_place_capability_overlay`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RefinedPcg {
    unit: FactUnit,
    pcg: Pcg,
    applied: Vec<AppliedCopyFact>,
}

impl RefinedPcg {
    /// Assembles a refinement computed elsewhere in this module tree.
    pub(super) fn from_parts(unit: FactUnit, pcg: Pcg, applied: Vec<AppliedCopyFact>) -> Self {
        Self { unit, pcg, applied }
    }

    /// The refined graph, for the checks that run over it.
    pub(super) fn pcg(&self) -> &Pcg {
        &self.pcg
    }

    /// The compilation this refinement is valid for.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Function whose ownership operations were analysed.
    #[must_use]
    pub fn function(&self) -> NodeId {
        self.pcg.function
    }

    /// Represented memory places.
    #[must_use]
    pub fn places(&self) -> &[CapabilityPlace] {
        &self.pcg.places
    }

    /// Move, borrow and reborrow relations that remain.
    #[must_use]
    pub fn capability_edges(&self) -> &[PlaceCapabilityEdge] {
        &self.pcg.capability_edges
    }

    /// Evidence limitations that remain.
    #[must_use]
    pub fn issues(&self) -> &[PcgIssue] {
        &self.pcg.issues
    }

    /// Whether every remaining transfer has decisive type evidence.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.pcg.issues.is_empty()
    }

    /// The compiler Copy facts that changed the graph.
    #[must_use]
    pub fn applied(&self) -> &[AppliedCopyFact] {
        &self.applied
    }
}

/// Advisory ownership findings refined for one compilation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RefinedBorrowReport {
    unit: FactUnit,
    violations: Vec<BorrowViolation>,
    applied: Vec<AppliedCopyFact>,
    refuted: Vec<BorrowViolation>,
}

impl RefinedBorrowReport {
    /// Assembles the report of a check that ran over `refined`.
    pub(super) fn from_parts(
        refined: RefinedPcg,
        violations: Vec<BorrowViolation>,
        refuted: Vec<BorrowViolation>,
    ) -> Self {
        Self {
            unit: refined.unit,
            violations,
            applied: refined.applied,
            refuted,
        }
    }

    /// Findings the syntactic check made that compiler facts refute without
    /// changing the graph: the move and the later use touch different
    /// fields of the same local. They are not in [`Self::violations`].
    #[must_use]
    pub fn refuted_by_disjoint_fields(&self) -> &[BorrowViolation] {
        &self.refuted
    }

    /// The compilation this report is valid for.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Findings that remain after refinement.
    #[must_use]
    pub fn violations(&self) -> &[BorrowViolation] {
        &self.violations
    }

    /// The compiler Copy facts that changed the underlying graph.
    #[must_use]
    pub fn applied(&self) -> &[AppliedCopyFact] {
        &self.applied
    }
}

/// Removes each move relation whose operand `has_copy_fact`, and each
/// `UnknownCopySemantics` issue left without a move it concerns.
///
/// This is the whole refinement rule. Everything else in the graph is
/// returned unchanged and in the same order.
pub fn refine_with_copy_facts(
    mut pcg: Pcg,
    has_copy_fact: impl Fn(NodeId) -> bool,
) -> (Pcg, Vec<AppliedCopyFact>) {
    let mut applied = Vec::new();
    pcg.capability_edges.retain(|edge| {
        let removed =
            edge.kind == PlaceCapabilityEdgeKind::Move && has_copy_fact(edge.evidence.operand);
        if removed {
            applied.push(AppliedCopyFact {
                place: edge.source,
                operation: edge.operation,
                operand: edge.evidence.operand,
            });
        }
        !removed
    });
    if applied.is_empty() {
        return (pcg, applied);
    }
    let edges = &pcg.capability_edges;
    pcg.issues.retain(|issue| match *issue {
        PcgIssue::UnknownCopySemantics { place, operation } => {
            let lost_a_move = applied
                .iter()
                .any(|fact| fact.place == place && fact.operation == operation);
            let still_moved = edges.iter().any(|edge| {
                edge.kind == PlaceCapabilityEdgeKind::Move
                    && edge.source == place
                    && edge.operation == operation
            });
            !lost_a_move || still_moved
        }
        PcgIssue::MissingSource { .. } => true,
    });
    (pcg, applied)
}

/// Confirms that `join` was computed for the source text `cpg` carries.
fn confirm_same_source(cpg: &CodePropertyGraph, join: &SiteJoin) -> Result<(), JoinRefusal> {
    let source = cpg.source_code().ok_or(JoinRefusal::SourceUnavailable)?;
    if join.unit().describes_source(source.as_bytes()) {
        Ok(())
    } else {
        Err(JoinRefusal::SourceMismatch)
    }
}

/// [`place_capability_graph`] refined by the compiler facts in `join`.
///
/// Refused when the graph does not carry the source text the facts describe.
pub fn place_capability_graph_with_facts(
    cpg: &CodePropertyGraph,
    function: NodeId,
    join: &SiteJoin,
) -> Result<RefinedPcg, JoinRefusal> {
    confirm_same_source(cpg, join)?;
    let source_only = place_capability_graph(cpg, function)?;
    let (pcg, applied) = refine_with_copy_facts(source_only, |operand| {
        join.relation_at(operand) == Some(SiteRelation::Copy)
    });
    Ok(RefinedPcg {
        unit: join.unit().clone(),
        pcg,
        applied,
    })
}

/// `borrow_check` over the graph refined by the compiler facts in `join`.
///
/// Findings that rested only on a use the compiler copied disappear. Every
/// other finding, including its `qualified` flag, is exactly what the
/// source-only check reports.
pub fn borrow_check_with_facts(
    cpg: &CodePropertyGraph,
    function: NodeId,
    join: &SiteJoin,
) -> Result<RefinedBorrowReport, JoinRefusal> {
    let refined = place_capability_graph_with_facts(cpg, function, join)?;
    let violations = borrow_check_from_pcg(cpg, function, &refined.pcg);
    Ok(RefinedBorrowReport {
        unit: refined.unit,
        violations,
        applied: refined.applied,
        refuted: Vec::new(),
    })
}
