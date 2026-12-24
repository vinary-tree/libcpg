//! Interprocedural summaries over the call graph the compiler resolved.
//!
//! libcpg's summary solver ([`crate::solve_summaries`]) computes one
//! summary per function and composes it at each call, callees first, with a
//! fixed point over recursive groups. It reads each call's target from the
//! graph, where a call is resolved by name. On Rust that reading is wrong in
//! two directions:
//!
//! * a method named like one function of the file is taken for a call of
//!   that function (`self.items.len()` inside `Stack::len`), which invents
//!   a call edge, here a recursion;
//! * a method with two implementations in the file is not resolved at all,
//!   which loses a call edge and any recursion through it.
//!
//! [`call_overrides`] turns the compiler's call resolutions into a map of
//! per-call-site callees, and [`analyze_effects_with_facts`] solves effect
//! summaries over it. The same map feeds the call-graph components and the
//! call resolver, so a call the compiler adds is evaluated in the right
//! order. Nothing is written to the graph, and a call without a matched
//! fact keeps the graph's answer.
//!
//! No pushdown system is involved. The solver is the procedure-summary form
//! of IFDS (Reps, Horwitz and Sagiv, 1995,
//! [doi:10.1145/199448.199462](https://doi.org/10.1145/199448.199462)),
//! which is the instance of a weighted pushdown system whose weights are
//! distributive functions (Reps, Schwoon, Jha and Melski, 2005,
//! [doi:10.1016/j.scico.2005.02.009](https://doi.org/10.1016/j.scico.2005.02.009)).
//!
//! Modelled in `formal/rocq/RustFactsCallGraph.v` (F0 to F5).

use std::collections::BTreeSet;
use std::sync::Arc;

use super::closures::checked_source;
use super::{CallTargets, FactUnit, JoinRefusal, ResolutionJoin, RustUseFacts};
use crate::analysis::{call_graph_edges_with_overrides, CallOverrides, CalleeRef};
use crate::graph::CpgNodeKind;
use crate::{
    analyze_effects, analyze_effects_with_overrides, call_graph_sccs,
    call_graph_sccs_with_overrides, CodePropertyGraph, EffectAnalysis, IfdsCaps, NodeId,
    SccDecomposition,
};

/// A call-graph edge: the calling function, then the called function.
pub type CallEdge = (NodeId, NodeId);

/// What the compiler's answer for one call means for the solver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CalleeOverride {
    /// The call enters this function of the graph.
    Function(NodeId),
    /// The call enters one definition outside the graph.
    Outside,
    /// The compiler names no single definition the solver can enter: a set
    /// of candidates, a value, or a definition that is not a function node.
    NoSingleFunction,
}

/// The override for a call, from what the compiler resolved it to.
///
/// `targets` is `None` when no resolution is attached to the call; the
/// answer is then `None` and the call keeps the graph's target.
/// `is_function` says whether a node is a function of the graph.
#[must_use]
pub fn callee_override(
    targets: Option<CallTargets<'_>>,
    is_function: impl Fn(NodeId) -> bool,
) -> Option<CalleeOverride> {
    Some(match targets? {
        CallTargets::One(definition) if is_function(definition) => {
            CalleeOverride::Function(definition)
        }
        CallTargets::Elsewhere => CalleeOverride::Outside,
        CallTargets::One(_) | CallTargets::OneOf { .. } | CallTargets::Unknown => {
            CalleeOverride::NoSingleFunction
        }
    })
}

/// The compiler-resolved callee of each call it resolved, and how the call
/// graph changes as a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallGraphOverrides {
    unit: FactUnit,
    overrides: CallOverrides,
    removed: Vec<CallEdge>,
    added: Vec<CallEdge>,
    not_call_nodes: usize,
}

impl CallGraphOverrides {
    /// The compilation the overrides come from.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// The map to pass to [`crate::call_graph_sccs_with_overrides`] and
    /// [`crate::solve_summaries_with_overrides`].
    #[must_use]
    pub fn overrides(&self) -> &CallOverrides {
        &self.overrides
    }

    /// Caller-to-callee edges of the graph's call graph that no call
    /// supports once the overrides apply, ordered.
    #[must_use]
    pub fn removed_edges(&self) -> &[CallEdge] {
        &self.removed
    }

    /// Caller-to-callee edges that exist only because of an override,
    /// ordered. They hold for the compilation [`Self::unit`] names.
    #[must_use]
    pub fn added_edges(&self) -> &[CallEdge] {
        &self.added
    }

    /// Number of attached resolutions whose node is not a call node, such
    /// as an overloaded operator. The solver asks only about call nodes, so
    /// these are not overridden.
    #[must_use]
    pub fn not_call_nodes(&self) -> usize {
        self.not_call_nodes
    }

    /// The call graph's components with the overrides applied.
    #[must_use]
    pub fn components(&self, cpg: &CodePropertyGraph) -> SccDecomposition {
        call_graph_sccs_with_overrides(cpg, &self.overrides)
    }
}

/// Builds the per-call overrides from the compiler's call resolutions.
///
/// Refused when the graph does not carry the source text the facts
/// describe, or when `join` was built from other facts.
pub fn call_overrides(
    cpg: &CodePropertyGraph,
    join: &ResolutionJoin,
    facts: &RustUseFacts,
) -> Result<CallGraphOverrides, JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    if join.unit() != facts.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let is_function = |node: NodeId| {
        cpg.node(node)
            .is_some_and(|node| matches!(node.kind, CpgNodeKind::Function { .. }))
    };
    let mut overrides = CallOverrides::new();
    let mut not_call_nodes = 0;
    for found in join.matched() {
        let is_call = cpg
            .node(found.call)
            .is_some_and(|node| matches!(node.kind, CpgNodeKind::Call { .. }));
        if !is_call {
            not_call_nodes += 1;
            continue;
        }
        let Some(chosen) = callee_override(join.targets_at(found.call, facts), is_function) else {
            continue;
        };
        overrides.insert(found.call, callee_ref(cpg, found.call, chosen));
    }

    let before = call_edges(cpg, &CallOverrides::new());
    let after = call_edges(cpg, &overrides);
    let (removed, added) = edge_changes(&before, &after);
    Ok(CallGraphOverrides {
        unit: facts.unit().clone(),
        overrides,
        removed,
        added,
        not_call_nodes,
    })
}

/// The caller-to-callee edges of the call graph with each overridden call
/// read from `overrides`. These are the edges the components are built
/// from, so they are also the order the solver works in.
pub(super) fn call_edges(cpg: &CodePropertyGraph, overrides: &CallOverrides) -> BTreeSet<CallEdge> {
    let mut functions: Vec<NodeId> = cpg.functions().map(|node| node.id).collect();
    functions.sort_unstable();
    call_graph_edges_with_overrides(cpg, &functions, overrides)
        .into_iter()
        .collect()
}

/// The edges only in `before` and the edges only in `after`, each ordered.
#[must_use]
pub fn edge_changes(
    before: &BTreeSet<CallEdge>,
    after: &BTreeSet<CallEdge>,
) -> (Vec<CallEdge>, Vec<CallEdge>) {
    (
        before.difference(after).copied().collect(),
        after.difference(before).copied().collect(),
    )
}

fn callee_ref(cpg: &CodePropertyGraph, call: NodeId, chosen: CalleeOverride) -> CalleeRef {
    match chosen {
        CalleeOverride::Function(function) => CalleeRef::Resolved(function),
        CalleeOverride::Outside => CalleeRef::External(callee_text(cpg, call)),
        CalleeOverride::NoSingleFunction => CalleeRef::Unresolved(callee_text(cpg, call)),
    }
}

/// The text of the call up to its argument list, as a label.
fn callee_text(cpg: &CodePropertyGraph, call: NodeId) -> Arc<str> {
    let text = cpg
        .node(call)
        .and_then(|node| node.text.as_deref())
        .unwrap_or_default();
    Arc::from(text.split('(').next().unwrap_or_default().trim())
}

/// Effect summaries from the graph alone and over the compiler-resolved
/// call graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedEffects {
    unit: FactUnit,
    syntactic: EffectAnalysis,
    refined: EffectAnalysis,
}

impl RefinedEffects {
    /// The compilation the refined summaries hold for.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// What [`crate::analyze_effects`] returns for the graph, unchanged.
    #[must_use]
    pub fn syntactic(&self) -> &EffectAnalysis {
        &self.syntactic
    }

    /// The summaries with each overridden call read from the compiler.
    #[must_use]
    pub fn refined(&self) -> &EffectAnalysis {
        &self.refined
    }

    /// Functions whose summary differs between the two, ascending.
    #[must_use]
    pub fn changed(&self) -> Vec<NodeId> {
        self.refined
            .summaries
            .iter()
            .filter(|(function, summary)| self.syntactic.summaries.get(function) != Some(summary))
            .map(|(&function, _)| function)
            .collect()
    }
}

/// Solves effect summaries twice: from the graph alone, and with each call
/// the compiler resolved read from `overrides`.
///
/// Refused when the graph does not carry the source text the overrides
/// were built for.
pub fn analyze_effects_with_facts(
    cpg: &CodePropertyGraph,
    caps: &IfdsCaps,
    overrides: &CallGraphOverrides,
) -> Result<RefinedEffects, JoinRefusal> {
    checked_source(cpg, overrides.unit())?;
    let syntactic = analyze_effects(cpg, &call_graph_sccs(cpg), caps);
    let refined = analyze_effects_with_overrides(
        cpg,
        &overrides.components(cpg),
        caps,
        overrides.overrides(),
    );
    Ok(RefinedEffects {
        unit: overrides.unit().clone(),
        syntactic,
        refined,
    })
}
