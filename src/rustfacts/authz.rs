//! Missing-authorization findings whose site is guarded by the same
//! check, reached through a different receiver.
//!
//! `analyze_missing_authz` compares guards by their syntax. It reports a
//! mutation as unguarded when most comparable mutations are guarded by a
//! check of one shape and this one is not. Two calls of the same method
//! written through different receivers, `policy.authorize(user)` and
//! `self.policy.authorize(user)`, have different shapes, so a site
//! guarded by the second is reported as lacking the first.
//!
//! The compiler says which definition each call reaches. This module
//! re-reads a guard with each exactly resolved call named by its
//! definition instead of by the spelling of its callee, and sets a
//! finding aside only when a condition at its site then has exactly the
//! shape of a guard its peers carry. Everything else about the guard
//! (operators, arguments, field accesses, literals) is compared as the
//! syntactic analysis compares it, so a negated check, a check combined
//! with another condition, or a different check is not accepted.
//!
//! Modelled in `formal/rocq/RustFactsAuthzRefute.v` (Z0 to Z6).

use super::resolution::ResolutionJoin;
use super::{FactUnit, JoinRefusal, RustUseFacts};
use crate::analysis::bugs::{normalized_kind, CheckFingerprintNode};
use crate::analysis::security::{AuthzAnalysis, AuthzFinding};
use crate::graph::{CpgEdgeKind, CpgNodeKind, NodeId};
use crate::CodePropertyGraph;

/// Largest guard, in graph nodes, that is re-read. A larger one has no
/// shape and so covers nothing.
const MAX_GUARD_NODES: usize = 1024;

/// One node of a guard, in postorder, as [`guard_shape`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardToken {
    /// A call the compiler resolved to exactly one definition. Its callee
    /// expression, receiver included, is not part of the shape;
    /// `operands` counts its other children, which precede it.
    Resolved {
        /// The definition the call reaches.
        definition: [u8; 16],
        /// Number of non-callee children.
        operands: u32,
    },
    /// A call with no attached exact resolution: decided at run time or
    /// per instantiation, or written inside a macro call.
    UnresolvedCall,
    /// Any other node, exactly as the syntactic analysis fingerprints it.
    Syntax(CheckFingerprintNode),
}

/// Whether a guard that peers carry is present at a site.
///
/// `witness` is the shape of one guard at a peer site; `site_guards` are
/// the shapes of the conditions at the site in question. The witness is
/// covered when it contains at least one resolved call, contains no
/// unresolved call, and one of the site's guards has exactly its shape.
#[must_use]
pub fn guard_shape_is_covered(witness: &[GuardToken], site_guards: &[Vec<GuardToken>]) -> bool {
    witness
        .iter()
        .any(|token| matches!(token, GuardToken::Resolved { .. }))
        && !witness
            .iter()
            .any(|token| matches!(token, GuardToken::UnresolvedCall))
        && site_guards.iter().any(|guard| guard.as_slice() == witness)
}

/// Whether a finding is refuted: it expects at least one guard, and every
/// expected guard has a covered witness.
///
/// `guards` has one entry per expected guard, listing for each of its
/// witnesses whether [`guard_shape_is_covered`] holds for it.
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

/// The non-comment children of `node` in source order, as the syntactic
/// fingerprint orders them.
fn ordered_children(cpg: &CodePropertyGraph, node: NodeId) -> Vec<NodeId> {
    let mut children: Vec<(u32, u32, NodeId)> = cpg
        .ast_children(node)
        .iter()
        .filter_map(|&child| {
            let found = cpg.node(child)?;
            (!matches!(found.kind, CpgNodeKind::Comment { .. })).then_some((
                found.range.start,
                found.range.end,
                child,
            ))
        })
        .collect();
    children.sort_unstable();
    children.into_iter().map(|(_, _, child)| child).collect()
}

/// The shape of the guard rooted at `root`: its nodes in postorder, with
/// each exactly resolved call named by its definition and its callee
/// expression left out.
///
/// `None` when the guard has more than [`MAX_GUARD_NODES`] nodes or
/// names a node the graph does not hold.
#[must_use]
pub fn guard_shape(
    cpg: &CodePropertyGraph,
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
    root: NodeId,
) -> Option<Vec<GuardToken>> {
    enum Frame {
        Enter(NodeId),
        Exit(GuardToken),
    }
    let mut shape = Vec::new();
    let mut stack = vec![Frame::Enter(root)];
    let mut entered = 0_usize;
    while let Some(frame) = stack.pop() {
        match frame {
            Frame::Exit(token) => shape.push(token),
            Frame::Enter(node) => {
                entered += 1;
                if entered > MAX_GUARD_NODES {
                    return None;
                }
                let found = cpg.node(node)?;
                let mut children = ordered_children(cpg, node);
                let token = match found.kind {
                    CpgNodeKind::Call { .. } => match exact_definition(resolutions, facts, node) {
                        Some(definition) => {
                            // The first child in source order is the callee
                            // expression (`policy.authorize`); the rest are
                            // the operands.
                            if !children.is_empty() {
                                children.remove(0);
                            }
                            GuardToken::Resolved {
                                definition,
                                operands: u32::try_from(children.len()).ok()?,
                            }
                        }
                        None => {
                            children.clear();
                            GuardToken::UnresolvedCall
                        }
                    },
                    _ => GuardToken::Syntax(CheckFingerprintNode {
                        kind: normalized_kind(cpg, node, 0).ok()?,
                        child_count: u32::try_from(children.len()).ok()?,
                    }),
                };
                stack.push(Frame::Exit(token));
                stack.extend(children.into_iter().rev().map(Frame::Enter));
            }
        }
    }
    Some(shape)
}

/// Whether `guard` is the condition of an `if` or a `while`: the only
/// position in which its value decides whether the guarded code runs.
/// A call statement whose result is discarded is not one.
fn is_branch_condition(cpg: &CodePropertyGraph, guard: NodeId) -> bool {
    cpg.ast_parent(guard)
        .and_then(|parent| cpg.node(parent))
        .is_some_and(|parent| matches!(parent.kind, CpgNodeKind::If | CpgNodeKind::While))
}

/// The branch conditions `site` is control dependent on, directly or
/// through one of its syntactic ancestors. A node that contains the site
/// is never one of them: a condition does not contain what it guards.
fn conditions_of(cpg: &CodePropertyGraph, site: NodeId) -> Vec<NodeId> {
    let ancestors = cpg.ast_ancestors(site);
    let mut guards: Vec<NodeId> = ancestors
        .iter()
        .copied()
        .chain(core::iter::once(site))
        .flat_map(|dependent| {
            cpg.incoming_edges(dependent)
                .filter(|edge| matches!(edge.kind, CpgEdgeKind::ControlDependence))
                .map(|edge| edge.source)
        })
        .filter(|guard| !ancestors.contains(guard) && is_branch_condition(cpg, *guard))
        .collect();
    guards.sort_unstable();
    guards.dedup();
    guards
}

/// Splits `findings` into those refuted by resolved guard calls and those
/// that remain, each in its original order.
///
/// A finding is refuted when [`every_expected_guard_is_covered`] holds
/// for it. A witness of an expected guard counts only when it is itself
/// a branch condition, and [`guard_shape_is_covered`] decides it against
/// the shapes of the branch conditions the finding's site depends on.
#[must_use]
pub fn split_by_resolved_guards(
    cpg: &CodePropertyGraph,
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
    findings: Vec<AuthzFinding>,
) -> (Vec<AuthzFinding>, Vec<AuthzFinding>) {
    split_authz_findings(findings, |finding| {
        let site_guards: Vec<Vec<GuardToken>> = conditions_of(cpg, finding.site)
            .into_iter()
            .filter_map(|guard| guard_shape(cpg, resolutions, facts, guard))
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
                                is_branch_condition(cpg, witness)
                                    && guard_shape(cpg, resolutions, facts, witness).is_some_and(
                                        |shape| guard_shape_is_covered(&shape, &site_guards),
                                    )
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

    /// Findings the syntactic analysis made whose site has a branch
    /// condition of exactly the shape of each guard it was expected to
    /// carry, once resolved calls are named by their definitions. They
    /// are not in [`Self::analysis`].
    #[must_use]
    pub fn refuted_by_resolved_guards(&self) -> &[AuthzFinding] {
        &self.refuted
    }
}

/// Sets aside the findings of `analysis` that
/// [`split_by_resolved_guards`] refutes.
///
/// The comparison is the syntactic analysis's own comparison of guards,
/// with each exactly resolved call named by the definition it reaches
/// instead of by the spelling of its callee. Like that analysis, it does
/// not know on which branch of the condition the site lies, so a finding
/// set aside is one whose site is governed by the same check as its
/// peers, not one proved to be authorised.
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
