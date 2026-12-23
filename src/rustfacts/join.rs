//! Joins compiler site facts to graph operand nodes by exact source range.
//!
//! A compiler fact says "the local used at bytes 226..234 was copied". The
//! graph has its own node for that use. This module pairs the two, and it
//! never guesses: a fact and a node are paired only when
//!
//! 1. the facts describe exactly the source text the graph carries;
//! 2. exactly one fact has that byte range;
//! 3. exactly one candidate operand node has that byte range;
//! 4. the text under the range is a plain identifier.
//!
//! Everything else is reported, with a reason, as compiler-only or
//! source-only. The rule is modelled in `formal/rocq/RustFactsSiteJoin.v`
//! (invariants J0 to J5).
//!
//! The candidate nodes are the operands of the move relations that
//! [`place_capability_graph`] reconstructs, because those are the uses whose
//! classification a Copy or Move fact can inform.

use crate::analysis::{place_capability_graph, AnalysisError};
use crate::graph::{CodePropertyGraph, NodeId, PlaceCapabilityEdgeKind};

use super::{FactUnit, RustFacts, SiteRelation};

/// One compiler fact paired with the graph node for the same use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SiteMatch {
    /// Index of the fact in [`RustFacts::sites`].
    pub site: usize,
    /// Graph node of the operand.
    pub operand: NodeId,
    /// What the compiler did with the operand.
    pub relation: SiteRelation,
}

/// Why a compiler fact was paired with no graph node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum UnmatchedSite {
    /// Another fact has the same byte range.
    DuplicateRange,
    /// No candidate operand node has this byte range.
    NoOperand,
    /// More than one candidate operand node has this byte range.
    AmbiguousOperand,
    /// The text under the range is not a plain ASCII identifier.
    NotAnIdentifier,
}

/// Why no join was attempted. No pairing is returned with any of these.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JoinRefusal {
    /// The graph does not carry its source text, so the facts cannot be
    /// shown to describe it. Attach it with `CodePropertyGraph::with_source_code`.
    #[error("the graph carries no source text to compare the facts against")]
    SourceUnavailable,
    /// The facts describe a different source text than the graph carries.
    #[error("the facts describe a different source text than the graph carries")]
    SourceMismatch,
    /// A function in the graph could not be analysed.
    #[error("place-capability analysis failed: {0}")]
    Analysis(#[from] AnalysisError),
}

/// The result of joining one set of facts to one graph.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SiteJoin {
    unit: FactUnit,
    matched: Vec<SiteMatch>,
    by_operand: Vec<(NodeId, SiteRelation)>,
    compiler_only: Vec<(usize, UnmatchedSite)>,
    source_only: Vec<NodeId>,
}

impl SiteJoin {
    /// Identity of the compilation whose facts were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Paired facts, in fact order.
    #[must_use]
    pub fn matched(&self) -> &[SiteMatch] {
        &self.matched
    }

    /// Facts paired with no node, with the reason, in fact order.
    #[must_use]
    pub fn compiler_only(&self) -> &[(usize, UnmatchedSite)] {
        &self.compiler_only
    }

    /// Candidate operand nodes paired with no fact, in node order.
    #[must_use]
    pub fn source_only(&self) -> &[NodeId] {
        &self.source_only
    }

    /// What the compiler did at `operand`, when a fact was paired with it.
    #[must_use]
    pub fn relation_at(&self, operand: NodeId) -> Option<SiteRelation> {
        self.by_operand
            .binary_search_by_key(&operand, |&(node, _)| node)
            .ok()
            .map(|index| self.by_operand[index].1)
    }
}

/// Pairs the positions of `sites` and `nodes` whose key occurs exactly once
/// in each slice. Returns `(site position, node position)` in site order.
///
/// This is the whole pairing rule: no key that is repeated on either side is
/// ever paired, so the result is a partial one-to-one map that does not
/// depend on the order of either slice.
pub fn match_by_unique_key<K: Ord + Copy>(sites: &[K], nodes: &[K]) -> Vec<(usize, usize)> {
    let mut site_order: Vec<usize> = (0..sites.len()).collect();
    site_order.sort_unstable_by_key(|&position| sites[position]);
    let mut node_order: Vec<usize> = (0..nodes.len()).collect();
    node_order.sort_unstable_by_key(|&position| nodes[position]);

    let mut pairs = Vec::with_capacity(sites.len().min(nodes.len()));
    let mut node_cursor = 0;
    let mut site_cursor = 0;
    while site_cursor < site_order.len() {
        let key = sites[site_order[site_cursor]];
        let site_group = run_length(&site_order[site_cursor..], |position| {
            sites[position] == key
        });
        while node_cursor < node_order.len() && nodes[node_order[node_cursor]] < key {
            node_cursor += 1;
        }
        let node_group = run_length(&node_order[node_cursor..], |position| {
            nodes[position] == key
        });
        if site_group == 1 && node_group == 1 {
            pairs.push((site_order[site_cursor], node_order[node_cursor]));
        }
        site_cursor += site_group;
        node_cursor += node_group;
    }
    pairs.sort_unstable();
    pairs
}

fn run_length(order: &[usize], same_key: impl Fn(usize) -> bool) -> usize {
    order
        .iter()
        .take_while(|&&position| same_key(position))
        .count()
}

fn is_plain_identifier(text: &[u8]) -> bool {
    match text.split_first() {
        Some((first, rest)) => {
            (first.is_ascii_alphabetic() || *first == b'_')
                && rest
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        }
        None => false,
    }
}

/// Joins `facts` to the operand nodes of `cpg`.
///
/// The graph must carry its source text and the facts must describe exactly
/// that text; otherwise the join is refused and nothing is paired.
pub fn join_sites(cpg: &CodePropertyGraph, facts: &RustFacts) -> Result<SiteJoin, JoinRefusal> {
    let source = cpg
        .source_code()
        .ok_or(JoinRefusal::SourceUnavailable)?
        .as_bytes();
    if !facts.describes_source(source) {
        return Err(JoinRefusal::SourceMismatch);
    }

    // Candidate nodes: operands of reconstructed move relations.
    let mut operands = Vec::new();
    for function in cpg.functions() {
        let pcg = place_capability_graph(cpg, function.id)?;
        operands.extend(
            pcg.capability_edges
                .iter()
                .filter(|edge| edge.kind == PlaceCapabilityEdgeKind::Move)
                .map(|edge| edge.evidence.operand),
        );
    }
    operands.sort_unstable();
    operands.dedup();
    let node_keys: Vec<(usize, usize)> = operands
        .iter()
        .map(|&operand| {
            cpg.node(operand).map_or((usize::MAX, usize::MAX), |node| {
                (node.range.start as usize, node.range.end as usize)
            })
        })
        .collect();
    let sites = facts.sites();
    let site_keys: Vec<(usize, usize)> = sites
        .iter()
        .map(|site| (site.start_byte, site.end_byte))
        .collect();

    let mut matched = Vec::with_capacity(sites.len().min(operands.len()));
    let mut site_matched = vec![false; sites.len()];
    let mut node_matched = vec![false; operands.len()];
    let mut compiler_only = Vec::with_capacity(sites.len());
    for (site, node) in match_by_unique_key(&site_keys, &node_keys) {
        let fact = &sites[site];
        // Ingestion guarantees the range lies inside the source text.
        if is_plain_identifier(&source[fact.start_byte..fact.end_byte]) {
            site_matched[site] = true;
            node_matched[node] = true;
            matched.push(SiteMatch {
                site,
                operand: operands[node],
                relation: fact.relation,
            });
        } else {
            site_matched[site] = true;
            compiler_only.push((site, UnmatchedSite::NotAnIdentifier));
        }
    }
    for (site, key) in site_keys.iter().enumerate() {
        if site_matched[site] {
            continue;
        }
        let reason = if site_keys.iter().filter(|other| *other == key).count() > 1 {
            UnmatchedSite::DuplicateRange
        } else if node_keys.contains(key) {
            UnmatchedSite::AmbiguousOperand
        } else {
            UnmatchedSite::NoOperand
        };
        compiler_only.push((site, reason));
    }
    compiler_only.sort_unstable();
    let source_only = operands
        .iter()
        .zip(&node_matched)
        .filter_map(|(&operand, &paired)| (!paired).then_some(operand))
        .collect();
    let mut by_operand: Vec<_> = matched
        .iter()
        .map(|pair| (pair.operand, pair.relation))
        .collect();
    by_operand.sort_unstable();
    Ok(SiteJoin {
        unit: facts.unit().clone(),
        matched,
        by_operand,
        compiler_only,
        source_only,
    })
}
