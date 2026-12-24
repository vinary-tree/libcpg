//! Missing-authorization findings whose site is guarded by the same
//! check, reached through a different expression.
//!
//! `analyze_missing_authz` compares guards by their syntax. It reports a
//! mutation as unguarded when most comparable mutations are guarded by a
//! check of one shape and this one is not. Two calls of the same method
//! written through different receivers, `policy.authorize(user)` and
//! `self.policy.authorize(user)`, have different shapes, so a site
//! guarded by the second is reported as lacking the first.
//!
//! The compiler says which definition each call reaches. When the calls
//! in the expected guard and calls guarding the site reach the same
//! definitions, the site does carry that check and the finding rested on
//! a difference of spelling.
//!
//! Modelled in `formal/rocq/RustFactsAuthzRefute.v` (Z0 to Z5).

use super::resolution::ResolutionJoin;
use super::{FactUnit, JoinRefusal, RustUseFacts};
use crate::analysis::security::{AuthzAnalysis, AuthzFinding};
use crate::graph::{CpgEdgeKind, CpgNodeKind, NodeId};
use crate::CodePropertyGraph;

/// Whether the calls of one expected guard are all present among the
/// calls that guard a site.
///
/// `expected` has one entry per call in a guard that comparable sites
/// carry: the definition the compiler resolved it to, or `None` when it
/// attached no exact resolution to that call. `present` holds the
/// definitions reached by the calls that guard the site in question.
///
/// The guard is covered when it has at least one call, every one of its
/// calls is resolved, and each resolved definition is also reached by a
/// call guarding the site. An unresolved call never counts.
#[must_use]
pub fn resolved_guards_cover(expected: &[Option<[u8; 16]>], present: &[[u8; 16]]) -> bool {
    !expected.is_empty()
        && expected
            .iter()
            .all(|call| call.is_some_and(|definition| present.contains(&definition)))
}

/// Whether a finding is refuted: it expects at least one guard, and every
/// expected guard has a witness that `covers` accepts.
///
/// `guards` has one entry per expected guard, listing for each of its
/// witnesses whether [`resolved_guards_cover`] holds for it.
#[must_use]
pub fn every_expected_guard_is_covered(guards: &[Vec<bool>]) -> bool {
    !guards.is_empty()
        && guards
            .iter()
            .all(|witnesses| witnesses.iter().any(|&covered| covered))
}

/// Splits `findings` into those `refutes` accepts and the rest, each in
/// its original order.
#[must_use]
pub fn split_authz_findings(
    findings: Vec<AuthzFinding>,
    refutes: impl FnMut(&AuthzFinding) -> bool,
) -> (Vec<AuthzFinding>, Vec<AuthzFinding>) {
    findings.into_iter().partition(refutes)
}

/// The definition the compiler resolved `call` to, when it attached an
/// exact resolution there.
fn exact_definition(
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
    call: NodeId,
) -> Option<[u8; 16]> {
    let found = resolutions.resolution_at(call)?;
    let fact = facts.calls().get(found.fact)?;
    if fact.kind.is_exact() {
        fact.resolved
    } else {
        None
    }
}

/// The call nodes in the syntax subtree rooted at `root`, `root` included.
fn calls_under(cpg: &CodePropertyGraph, root: NodeId) -> Vec<NodeId> {
    let mut nodes = cpg.ast_descendants(root);
    nodes.push(root);
    nodes.retain(|&node| {
        cpg.node(node)
            .is_some_and(|found| matches!(found.kind, CpgNodeKind::Call { .. }))
    });
    nodes.sort_unstable();
    nodes.dedup();
    nodes
}

/// The nodes `site` is control dependent on, directly or through one of
/// its syntactic ancestors: the conditions that decide whether it runs.
fn guards_of(cpg: &CodePropertyGraph, site: NodeId) -> Vec<NodeId> {
    let mut dependents = cpg.ast_ancestors(site);
    dependents.push(site);
    let mut guards: Vec<NodeId> = dependents
        .into_iter()
        .flat_map(|dependent| {
            cpg.incoming_edges(dependent)
                .filter(|edge| matches!(edge.kind, CpgEdgeKind::ControlDependence))
                .map(|edge| edge.source)
        })
        .collect();
    guards.sort_unstable();
    guards.dedup();
    guards
}

/// Splits `findings` into those refuted by resolved guard calls and those
/// that remain, each in its original order.
///
/// A finding is refuted when [`every_expected_guard_is_covered`] holds
/// for it, with [`resolved_guards_cover`] deciding each witness from the
/// calls under the witness and the calls under the conditions the
/// finding's site depends on.
#[must_use]
pub fn split_by_resolved_guards(
    cpg: &CodePropertyGraph,
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
    findings: Vec<AuthzFinding>,
) -> (Vec<AuthzFinding>, Vec<AuthzFinding>) {
    split_authz_findings(findings, |finding| {
        let present: Vec<[u8; 16]> = guards_of(cpg, finding.site)
            .into_iter()
            .flat_map(|guard| calls_under(cpg, guard))
            .filter_map(|call| exact_definition(resolutions, facts, call))
            .collect();
        let guards: Vec<Vec<bool>> = finding
            .expected_guards
            .iter()
            .map(|guard| {
                finding
                    .guard_witnesses
                    .get(guard)
                    .map(|witnesses| {
                        witnesses
                            .iter()
                            .map(|&witness| {
                                let expected: Vec<Option<[u8; 16]>> = calls_under(cpg, witness)
                                    .into_iter()
                                    .map(|call| exact_definition(resolutions, facts, call))
                                    .collect();
                                resolved_guards_cover(&expected, &present)
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect();
        every_expected_guard_is_covered(&guards)
    })
}

/// A missing-authorization analysis refined for one compilation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedAuthzAnalysis {
    unit: FactUnit,
    analysis: AuthzAnalysis,
    refuted: Vec<AuthzFinding>,
}

impl RefinedAuthzAnalysis {
    /// The compilation this result is valid for.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// The analysis with the refuted findings removed from its findings.
    /// Everything else in it is unchanged.
    #[must_use]
    pub fn analysis(&self) -> &AuthzAnalysis {
        &self.analysis
    }

    /// Findings the syntactic analysis made whose site is guarded by
    /// calls that reach the same definitions as an expected guard. They
    /// are not in [`Self::analysis`].
    #[must_use]
    pub fn refuted_by_resolved_guards(&self) -> &[AuthzFinding] {
        &self.refuted
    }
}

/// Sets aside the findings of `analysis` that
/// [`split_by_resolved_guards`] refutes.
///
/// The comparison is of which definitions the guard calls reach. It does
/// not compare their arguments or whether the condition is negated, so a
/// finding set aside is one whose site calls the same check, not one
/// proved to be authorised.
///
/// Refused when the graph does not carry the source text the facts
/// describe, and with [`JoinRefusal::SourceMismatch`] when `resolutions`
/// was not joined from the same compilation as `facts`.
pub fn refine_authz_with_resolutions(
    cpg: &CodePropertyGraph,
    mut analysis: AuthzAnalysis,
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
) -> Result<RefinedAuthzAnalysis, JoinRefusal> {
    super::closures::checked_source(cpg, facts.unit())?;
    if resolutions.unit() != facts.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let (refuted, kept) = split_by_resolved_guards(
        cpg,
        resolutions,
        facts,
        core::mem::take(&mut analysis.findings),
    );
    analysis.findings = kept;
    Ok(RefinedAuthzAnalysis {
        unit: facts.unit().clone(),
        analysis,
        refuted,
    })
}
