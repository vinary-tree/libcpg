//! One report of how completely a fact file was joined to a graph.
//!
//! Each join attaches the facts it can to graph nodes and lists the rest
//! as compiler-only. A caller that wants to know how far it can rely on
//! the facts for one file needs both numbers for every family, and needs
//! to tell two reasons apart:
//!
//! * **no node**: no node of the graph has the fact's byte range. The
//!   graph does not represent that text as a unit, for example the inside
//!   of a macro call or code the compiler generated.
//! * **not joinable**: some node has that range, but the family's join
//!   did not accept it: it is of another kind, or several candidates
//!   compete, or another fact was paired with it first.
//!
//! [`reconcile`] runs the joins and returns the counts. It attaches
//! nothing itself and never guesses a node. Modelled in
//! `formal/rocq/RustFactsReconcile.v` (M0 to M4).

use super::closures::{checked_source, nodes_with_ranges};
use super::loans::{join_loans, join_stored_variables};
use super::locks::join_lock_acquisitions;
use super::{
    join_call_resolutions, join_captures, join_local_types, join_place_uses, join_suspensions,
    join_variable_lifetimes, FactUnit, JoinRefusal, RustUseFacts,
};
use crate::graph::CpgNodeKind;
use crate::CodePropertyGraph;

/// A kind of compiler fact that is joined to graph nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum FactFamily {
    /// Uses of a place through a field path, and borrows
    /// ([`join_place_uses`]).
    PlaceUses,
    /// Storage and drop events of variables
    /// ([`join_variable_lifetimes`]).
    StorageAndDrops,
    /// Which definition each call reaches
    /// ([`join_call_resolutions`]).
    Calls,
    /// Marker traits of each variable's type ([`join_local_types`]).
    VariableTypes,
    /// What each closure or async block captures ([`join_captures`]).
    /// A capture is joined by two ranges, the closure and the captured
    /// variable's binding; it has no node when either has none.
    Captures,
    /// Where a coroutine body suspends ([`join_suspensions`]). A
    /// suspension is joined to the await expression that ends where it
    /// ends; it has no node when no await expression ends there.
    Suspensions,
    /// Which variables a suspension keeps ([`join_stored_variables`]).
    /// Joined by the range of the variable's binding.
    StoredVariables,
    /// Where each borrow is live ([`join_loans`]). Joined by the range
    /// of the borrow expression.
    Loans,
    /// Which calls take a standard-library lock
    /// ([`join_lock_acquisitions`]). Joined by the range of the
    /// acquiring call. Empty for a fact file that does not report locks.
    LockAcquisitions,
}

/// Why a fact is attached to no graph node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum Unattached {
    /// No node of the graph has the fact's byte range.
    NoNode,
    /// A node has that range, but the family's join did not accept it.
    NotJoinable,
}

/// Why the fact with byte range `range` is unattached, given the sorted,
/// distinct byte ranges of every node of the graph.
#[must_use]
pub fn classify_unattached(node_ranges: &[(usize, usize)], range: (usize, usize)) -> Unattached {
    match node_ranges.binary_search(&range) {
        Ok(_) => Unattached::NotJoinable,
        Err(_) => Unattached::NoNode,
    }
}

/// How the facts of one family were joined.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FamilyReconciliation {
    /// The family.
    pub family: FactFamily,
    /// Number of facts of the family in the file.
    pub facts: usize,
    /// Indices of unattached facts whose range no node has, ascending.
    pub no_node: Vec<usize>,
    /// Indices of unattached facts whose range some node has, ascending.
    pub not_joinable: Vec<usize>,
}

impl FamilyReconciliation {
    /// Number of facts attached to a graph node.
    #[must_use]
    pub fn attached(&self) -> usize {
        self.facts - self.no_node.len() - self.not_joinable.len()
    }

    /// Whether every fact of the family is attached.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.no_node.is_empty() && self.not_joinable.is_empty()
    }
}

/// Splits the compiler-only facts of one family by reason.
///
/// `fact_ranges[i]` is the byte range fact `i` is joined by;
/// `compiler_only` are the indices its join left unattached, each below
/// `fact_ranges.len()` and listed once; `node_ranges` are the sorted,
/// distinct ranges of every graph node. An index outside the facts is
/// ignored.
#[must_use]
pub fn reconcile_family(
    family: FactFamily,
    fact_ranges: &[(usize, usize)],
    compiler_only: &[usize],
    node_ranges: &[(usize, usize)],
) -> FamilyReconciliation {
    reconcile_family_by(family, fact_ranges.len(), compiler_only, |fact| {
        classify_unattached(node_ranges, fact_ranges[fact])
    })
}

/// [`reconcile_family`] for a family whose facts are joined by more than
/// one range: `reason(fact)` says why fact `fact`, below `facts`, is
/// unattached. An index of `compiler_only` that names no fact is ignored.
#[must_use]
pub fn reconcile_family_by(
    family: FactFamily,
    facts: usize,
    compiler_only: &[usize],
    reason: impl Fn(usize) -> Unattached,
) -> FamilyReconciliation {
    let mut no_node = Vec::with_capacity(compiler_only.len());
    let mut not_joinable = Vec::with_capacity(compiler_only.len());
    for &fact in compiler_only {
        match (fact < facts).then(|| reason(fact)) {
            Some(Unattached::NoNode) => no_node.push(fact),
            Some(Unattached::NotJoinable) => not_joinable.push(fact),
            None => {}
        }
    }
    no_node.sort_unstable();
    not_joinable.sort_unstable();
    FamilyReconciliation {
        family,
        facts,
        no_node,
        not_joinable,
    }
}

/// Why a fact joined by both `first` and `second` is unattached: it has
/// no node when either range has none.
#[must_use]
pub fn classify_unattached_pair(
    node_ranges: &[(usize, usize)],
    first: (usize, usize),
    second: (usize, usize),
) -> Unattached {
    match (
        classify_unattached(node_ranges, first),
        classify_unattached(node_ranges, second),
    ) {
        (Unattached::NotJoinable, Unattached::NotJoinable) => Unattached::NotJoinable,
        _ => Unattached::NoNode,
    }
}

/// How every joined family of one fact file relates to one graph.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Reconciliation {
    unit: FactUnit,
    families: Vec<FamilyReconciliation>,
}

impl Reconciliation {
    /// The compilation the report is valid for.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// One entry per family, in the order of [`FactFamily`].
    #[must_use]
    pub fn families(&self) -> &[FamilyReconciliation] {
        &self.families
    }

    /// The entry of `family`.
    #[must_use]
    pub fn family(&self, family: FactFamily) -> Option<&FamilyReconciliation> {
        self.families.iter().find(|entry| entry.family == family)
    }

    /// Number of facts over all families.
    #[must_use]
    pub fn facts(&self) -> usize {
        total_facts(&self.families)
    }

    /// Number of attached facts over all families.
    #[must_use]
    pub fn attached(&self) -> usize {
        total_attached(&self.families)
    }

    /// Whether every fact of every family is attached.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.families.iter().all(FamilyReconciliation::is_complete)
    }
}

/// Number of facts over `families`.
#[must_use]
pub fn total_facts(families: &[FamilyReconciliation]) -> usize {
    families.iter().map(|family| family.facts).sum()
}

/// Number of attached facts over `families`.
#[must_use]
pub fn total_attached(families: &[FamilyReconciliation]) -> usize {
    families.iter().map(FamilyReconciliation::attached).sum()
}

/// Joins every family of `facts` to `cpg` and reports, per family, how
/// many facts are attached and why each of the others is not.
///
/// Refused when the graph does not carry the source text the facts
/// describe; no partial report is returned.
pub fn reconcile(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<Reconciliation, JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    let mut node_ranges: Vec<(usize, usize)> = nodes_with_ranges(cpg, |_| true)
        .into_iter()
        .map(|(_, range)| range)
        .collect();
    node_ranges.sort_unstable();
    node_ranges.dedup();
    let mut families = Vec::with_capacity(9);

    let uses = join_place_uses(cpg, facts)?;
    let ranges: Vec<(usize, usize)> = facts
        .uses()
        .iter()
        .map(|fact| (fact.start_byte, fact.end_byte))
        .collect();
    families.push(reconcile_family(
        FactFamily::PlaceUses,
        &ranges,
        uses.compiler_only(),
        &node_ranges,
    ));

    let lifetimes = join_variable_lifetimes(cpg, facts)?;
    let ranges: Vec<(usize, usize)> = facts
        .events()
        .iter()
        .map(|event| (event.declaration_start, event.declaration_end))
        .collect();
    families.push(reconcile_family(
        FactFamily::StorageAndDrops,
        &ranges,
        lifetimes.compiler_only(),
        &node_ranges,
    ));

    let calls = join_call_resolutions(cpg, facts)?;
    let ranges: Vec<(usize, usize)> = facts
        .calls()
        .iter()
        .map(|call| (call.call_start, call.call_end))
        .collect();
    families.push(reconcile_family(
        FactFamily::Calls,
        &ranges,
        calls.compiler_only(),
        &node_ranges,
    ));

    let types = join_local_types(cpg, facts)?;
    let ranges: Vec<(usize, usize)> = facts
        .local_types()
        .iter()
        .map(|local| (local.declaration_start, local.declaration_end))
        .collect();
    families.push(reconcile_family(
        FactFamily::VariableTypes,
        &ranges,
        types.compiler_only(),
        &node_ranges,
    ));

    let captures = join_captures(cpg, facts)?;
    let rows = facts.captures();
    families.push(reconcile_family_by(
        FactFamily::Captures,
        rows.len(),
        captures.compiler_only(),
        |fact| {
            let capture = &rows[fact];
            classify_unattached_pair(
                &node_ranges,
                (capture.closure_start, capture.closure_end),
                (capture.declaration_start, capture.declaration_end),
            )
        },
    ));

    let suspensions = join_suspensions(cpg, facts)?;
    let mut await_ends: Vec<usize> = cpg
        .nodes()
        .filter(|node| matches!(node.kind, CpgNodeKind::Await))
        .map(|node| node.range.end as usize)
        .collect();
    await_ends.sort_unstable();
    let points = facts.suspensions();
    families.push(reconcile_family_by(
        FactFamily::Suspensions,
        points.len(),
        suspensions.compiler_only(),
        |fact| match await_ends.binary_search(&points[fact].end_byte) {
            Ok(_) => Unattached::NotJoinable,
            Err(_) => Unattached::NoNode,
        },
    ));

    let stored = join_stored_variables(cpg, facts)?;
    let ranges: Vec<(usize, usize)> = facts
        .stored_variables()
        .iter()
        .map(|kept| (kept.declaration_start, kept.declaration_end))
        .collect();
    families.push(reconcile_family(
        FactFamily::StoredVariables,
        &ranges,
        stored.compiler_only(),
        &node_ranges,
    ));

    let loans = join_loans(cpg, facts)?;
    let ranges: Vec<(usize, usize)> = facts
        .loans()
        .iter()
        .map(|loan| (loan.start_byte, loan.end_byte))
        .collect();
    families.push(reconcile_family(
        FactFamily::Loans,
        &ranges,
        loans.compiler_only(),
        &node_ranges,
    ));

    let locks = join_lock_acquisitions(cpg, facts)?;
    let ranges: Vec<(usize, usize)> = facts
        .lock_acquisitions()
        .iter()
        .map(|lock| (lock.call_start, lock.call_end))
        .collect();
    families.push(reconcile_family(
        FactFamily::LockAcquisitions,
        &ranges,
        locks.compiler_only(),
        &node_ranges,
    ));

    Ok(Reconciliation {
        unit: facts.unit().clone(),
        families,
    })
}
