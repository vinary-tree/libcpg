//! What closures capture, where async bodies may suspend, and which
//! variables are in scope across a suspension.
//!
//! Syntax shows that a closure mentions a variable. It does not show
//! whether the closure takes the variable by value or by reference, or
//! only one of its fields: the compiler decides that from how the closure
//! uses it. A place-use fact file carries one **capture** per captured
//! place and one **suspension** per point where an async body or generator
//! may suspend (`.await`, `yield`).
//!
//! * [`join_captures`] attaches each capture to its closure node and to
//!   the identifier node of the captured variable's binding.
//! * [`join_suspensions`] attaches each suspension to its await node.
//! * [`variables_in_scope_across_suspensions`] lists, for each suspension,
//!   the variables whose storage is live across it.
//!
//! Modelled in `formal/rocq/RustFactsClosures.v` (invariants C0 to C5).

use libcpg_rust_fact_wire::events::{
    Capture, Suspension, CAPTURE_BY_VALUE, CAPTURE_MUT_REF, CAPTURE_SHARED_REF, CAPTURE_UNIQUE_REF,
};

use crate::graph::{CodePropertyGraph, CpgNodeKind, NodeId};

use super::{
    match_by_unique_key, FactUnit, JoinRefusal, LifetimeJoin, PlaceEventFact, PlaceEventKind,
    RustUseFacts,
};

/// How a closure or async body takes a captured place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum CaptureMode {
    /// The place is moved or copied into the closure.
    ByValue,
    /// The closure holds a shared reference.
    SharedRef,
    /// The closure holds a reference that is immutable but not aliasable.
    /// Source code cannot write this kind; the compiler uses it when a
    /// closure assigns through a captured `&mut` reference.
    UniqueRef,
    /// The closure holds a mutable reference.
    MutRef,
}

/// One place captured by a closure or async body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CaptureFact {
    /// Index of the closure's body in the fact file.
    pub body: u32,
    /// Position of the capture in the closure's capture list.
    pub index: u32,
    /// How the place is taken.
    pub mode: CaptureMode,
    /// Number of field or dereference steps from the variable to the
    /// captured place (`0` for the whole variable, `1` for `pair.right`).
    pub path_len: u8,
    /// First byte of the use inside the closure that caused the capture.
    pub use_start: usize,
    /// One past the last byte of that use.
    pub use_end: usize,
    /// First byte of the captured variable's binding.
    pub declaration_start: usize,
    /// One past the last byte of the binding.
    pub declaration_end: usize,
    /// First byte of the closure expression.
    pub closure_start: usize,
    /// One past the last byte of the closure expression.
    pub closure_end: usize,
}

/// One point where an async body or generator may suspend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SuspensionFact {
    /// Index of the suspending body in the fact file.
    pub body: u32,
    /// Basic block that ends with the suspension.
    pub basic_block: u32,
    /// First byte of the suspension point: the `await` keyword of
    /// `expr.await`, or the `yield` expression.
    pub start_byte: usize,
    /// One past its last byte.
    pub end_byte: usize,
}

/// A non-empty byte range inside a source text of `source_bytes` bytes.
pub(super) fn source_range(start: u64, end: u64, source_bytes: usize) -> Option<(usize, usize)> {
    let start = usize::try_from(start).ok()?;
    let end = usize::try_from(end).ok()?;
    (start < end && end <= source_bytes).then_some((start, end))
}

/// Converts one decoded capture into a typed fact, or `None` when a field
/// is outside the registry or a range is not inside the source text.
#[must_use]
pub fn admit_capture(row: &Capture, source_bytes: usize, bodies: usize) -> Option<CaptureFact> {
    let mode = match row.mode {
        CAPTURE_BY_VALUE => CaptureMode::ByValue,
        CAPTURE_SHARED_REF => CaptureMode::SharedRef,
        CAPTURE_UNIQUE_REF => CaptureMode::UniqueRef,
        CAPTURE_MUT_REF => CaptureMode::MutRef,
        _ => return None,
    };
    let (use_start, use_end) = source_range(row.use_start, row.use_end, source_bytes)?;
    let (declaration_start, declaration_end) =
        source_range(row.declaration_start, row.declaration_end, source_bytes)?;
    let (closure_start, closure_end) =
        source_range(row.closure_start, row.closure_end, source_bytes)?;
    ((row.body as usize) < bodies).then_some(CaptureFact {
        body: row.body,
        index: row.index,
        mode,
        path_len: row.path_len,
        use_start,
        use_end,
        declaration_start,
        declaration_end,
        closure_start,
        closure_end,
    })
}

/// Converts one decoded suspension into a typed fact, or `None` when its
/// body is not in the file or its range is not inside the source text.
#[must_use]
pub fn admit_suspension(
    row: &Suspension,
    source_bytes: usize,
    bodies: usize,
) -> Option<SuspensionFact> {
    let (start_byte, end_byte) = source_range(row.start_byte, row.end_byte, source_bytes)?;
    ((row.body as usize) < bodies).then_some(SuspensionFact {
        body: row.body,
        basic_block: row.basic_block,
        start_byte,
        end_byte,
    })
}

/// A capture paired with the graph nodes it relates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CaptureMatch {
    /// Closure or `async` block node (`|| text.len()`).
    pub closure: NodeId,
    /// Index of the fact in [`RustUseFacts::captures`].
    pub fact: usize,
    /// Identifier node of the captured variable's binding.
    pub variable: NodeId,
}

/// The result of attaching captures to closures and variables.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CaptureJoin {
    unit: FactUnit,
    matched: Vec<CaptureMatch>,
    compiler_only: Vec<usize>,
}

impl CaptureJoin {
    /// Identity of the compilation whose facts were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Every attached capture, ordered by closure node and then fact.
    #[must_use]
    pub fn matched(&self) -> &[CaptureMatch] {
        &self.matched
    }

    /// The captures of the closure at `closure`, in fact order.
    #[must_use]
    pub fn captures_of(&self, closure: NodeId) -> &[CaptureMatch] {
        let start = self
            .matched
            .partition_point(|found| found.closure < closure);
        let end = self
            .matched
            .partition_point(|found| found.closure <= closure);
        &self.matched[start..end]
    }

    /// Indices of captures whose closure or variable matched no single
    /// graph node.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }
}

/// Maps each distinct range in `ranges` to the one node of `nodes` that has
/// exactly that range. Ranges with no node or several are absent. The
/// result is ordered by range.
pub(super) fn nodes_by_unique_range(
    mut ranges: Vec<(usize, usize)>,
    nodes: &[(NodeId, (usize, usize))],
) -> Vec<((usize, usize), NodeId)> {
    ranges.sort_unstable();
    ranges.dedup();
    let keys: Vec<(usize, usize)> = nodes.iter().map(|&(_, key)| key).collect();
    let mut found: Vec<((usize, usize), NodeId)> = match_by_unique_key(&ranges, &keys)
        .into_iter()
        .map(|(range, node)| (ranges[range], nodes[node].0))
        .collect();
    found.sort_unstable();
    found
}

/// The nodes accepted by `wanted`, each with its byte range.
pub(super) fn nodes_with_ranges(
    cpg: &CodePropertyGraph,
    wanted: impl Fn(&CpgNodeKind) -> bool,
) -> Vec<(NodeId, (usize, usize))> {
    cpg.nodes()
        .filter(|node| wanted(&node.kind))
        .map(|node| {
            (
                node.id,
                (node.range.start as usize, node.range.end as usize),
            )
        })
        .collect()
}

/// The source text the facts must describe, or the reason they cannot be
/// joined to `cpg`.
pub(super) fn checked_source<'graph>(
    cpg: &'graph CodePropertyGraph,
    unit: &FactUnit,
) -> Result<&'graph [u8], JoinRefusal> {
    let source = cpg
        .source_code()
        .ok_or(JoinRefusal::SourceUnavailable)?
        .as_bytes();
    if unit.describes_source(source) {
        Ok(source)
    } else {
        Err(JoinRefusal::SourceMismatch)
    }
}

/// Whether a node is an expression that captures from the function around
/// it: a closure, or an `async` block (which the Rust frontend records as
/// an unclassified node of syntax kind `async_block`).
fn captures_its_surroundings(kind: &CpgNodeKind) -> bool {
    match kind {
        CpgNodeKind::Lambda { .. } => true,
        CpgNodeKind::Unknown { kind } => &**kind == "async_block",
        _ => false,
    }
}

/// Where a capture goes: attached when its closure range and its binding
/// range each resolved to one node, otherwise compiler-only.
pub fn place_capture(
    fact: usize,
    closure: Option<NodeId>,
    variable: Option<NodeId>,
) -> Result<CaptureMatch, usize> {
    match (closure, variable) {
        (Some(closure), Some(variable)) => Ok(CaptureMatch {
            closure,
            fact,
            variable,
        }),
        _ => Err(fact),
    }
}

/// Attaches every capture to the closure or `async` block node whose byte
/// range is exactly the capture's closure range and to the identifier node
/// whose byte range is exactly its binding range, when exactly one node has
/// each range.
///
/// Refused when the graph does not carry the source text the facts
/// describe.
pub fn join_captures(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<CaptureJoin, JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    let captures = facts.captures();
    let closures = nodes_by_unique_range(
        captures
            .iter()
            .map(|capture| (capture.closure_start, capture.closure_end))
            .collect(),
        &nodes_with_ranges(cpg, captures_its_surroundings),
    );
    let variables = nodes_by_unique_range(
        captures
            .iter()
            .map(|capture| (capture.declaration_start, capture.declaration_end))
            .collect(),
        &nodes_with_ranges(cpg, |kind| matches!(kind, CpgNodeKind::Identifier { .. })),
    );
    let node_at = |found: &[((usize, usize), NodeId)], range: (usize, usize)| {
        found
            .binary_search_by_key(&range, |&(key, _)| key)
            .ok()
            .map(|position| found[position].1)
    };
    let mut matched = Vec::with_capacity(captures.len());
    let mut compiler_only = Vec::new();
    for (fact, capture) in captures.iter().enumerate() {
        let closure = node_at(&closures, (capture.closure_start, capture.closure_end));
        let variable = node_at(
            &variables,
            (capture.declaration_start, capture.declaration_end),
        );
        match place_capture(fact, closure, variable) {
            Ok(found) => matched.push(found),
            Err(fact) => compiler_only.push(fact),
        }
    }
    matched.sort_unstable();
    Ok(CaptureJoin {
        unit: facts.unit().clone(),
        matched,
        compiler_only,
    })
}

/// A suspension paired with its await node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SuspensionMatch {
    /// Index of the fact in [`RustUseFacts::suspensions`].
    pub fact: usize,
    /// Await node (`leaf(1).await`).
    pub await_node: NodeId,
}

/// The result of attaching suspensions to await nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SuspensionJoin {
    unit: FactUnit,
    matched: Vec<SuspensionMatch>,
    compiler_only: Vec<usize>,
}

impl SuspensionJoin {
    /// Identity of the compilation whose facts were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Every attached suspension, in fact order.
    #[must_use]
    pub fn matched(&self) -> &[SuspensionMatch] {
        &self.matched
    }

    /// Indices of suspensions that matched no single await node.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }
}

/// Attaches every suspension to the await node that ends where the
/// suspension ends, when exactly one await node and one suspension end
/// there. The compiler places a suspension at the `await` keyword, which is
/// the last token of the await expression.
///
/// Refused when the graph does not carry the source text the facts
/// describe.
pub fn join_suspensions(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<SuspensionJoin, JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    let suspensions = facts.suspensions();
    let ends: Vec<usize> = suspensions.iter().map(|point| point.end_byte).collect();
    let awaits: Vec<(NodeId, usize)> = cpg
        .nodes()
        .filter(|node| matches!(node.kind, CpgNodeKind::Await))
        .map(|node| (node.id, node.range.end as usize))
        .collect();
    let await_ends: Vec<usize> = awaits.iter().map(|&(_, end)| end).collect();
    let matched: Vec<SuspensionMatch> = match_by_unique_key(&ends, &await_ends)
        .into_iter()
        .map(|(fact, node)| SuspensionMatch {
            fact,
            await_node: awaits[node].0,
        })
        .collect();
    let mut attached = vec![false; suspensions.len()];
    for found in &matched {
        attached[found.fact] = true;
    }
    let compiler_only = (0..suspensions.len())
        .filter(|&fact| !attached[fact])
        .collect();
    Ok(SuspensionJoin {
        unit: facts.unit().clone(),
        matched,
        compiler_only,
    })
}

/// Whether a variable is in scope across a suspension of the same body.
///
/// `declaration_end` is one past the statement that declares the variable
/// (see [`declaring_statement_end`]); `scope_end` is one past the last
/// storage-end or drop point the compiler reported for it in that body, or
/// `None` when it reported none. The variable is in scope when its
/// declaration was complete before the suspension and no reported end
/// precedes the end of the suspension.
#[must_use]
pub fn scope_spans_suspension(
    declaration_end: usize,
    scope_end: Option<usize>,
    suspension: (usize, usize),
) -> bool {
    declaration_end <= suspension.0
        && match scope_end {
            Some(end) => suspension.1 <= end,
            None => true,
        }
}

/// One past the statement that declares the variable bound at `binding`:
/// the end of the smallest declaration in `declarations` that contains the
/// binding, or the end of the binding itself when none does (a parameter).
///
/// The compiler makes a variable's storage live before it evaluates the
/// initialiser, so in `let got = fetch().await;` the storage of `got` is
/// live across the await although `got` holds nothing yet. Measuring from
/// the end of the statement excludes it.
#[must_use]
pub fn declaring_statement_end(declarations: &[(usize, usize)], binding: (usize, usize)) -> usize {
    declarations
        .iter()
        .filter(|&&(start, end)| start <= binding.0 && binding.1 <= end)
        .min_by_key(|&&(start, end)| end - start)
        .map_or(binding.1, |&(_, end)| end)
}

/// A variable whose storage is live across a suspension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ScopeAcrossSuspension {
    /// Index of the suspension in [`RustUseFacts::suspensions`].
    pub suspension: usize,
    /// Identifier node of the variable's binding.
    pub declaration: NodeId,
    /// Whether the compiler emits a drop for the variable in this body: its
    /// type needs dropping (a guard, a buffer), so keeping it across the
    /// suspension keeps a resource.
    pub needs_drop: bool,
}

/// Lists, for every suspension, the matched variables that are in scope
/// across it, ordered by suspension and then declaration node.
///
/// Only the variable's events in the suspending body count: the parameter
/// of an `async fn` has events in the outer function and in the generated
/// body, and only the latter suspends.
///
/// "In scope" means the variable's declaring statement is complete and its
/// storage is live. A variable whose value was moved out before the
/// suspension is still listed: this query does not track moves.
///
/// Refused when the graph does not carry the source text the facts
/// describe, and with [`JoinRefusal::SourceMismatch`] when `lifetimes` was
/// not joined from the same compilation as `facts`.
pub fn variables_in_scope_across_suspensions(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
    lifetimes: &LifetimeJoin,
) -> Result<Vec<ScopeAcrossSuspension>, JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    if lifetimes.unit() != facts.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let declarations: Vec<(usize, usize)> =
        nodes_with_ranges(cpg, |kind| matches!(kind, CpgNodeKind::Variable { .. }))
            .into_iter()
            .map(|(_, range)| range)
            .collect();
    let events = facts.events();
    let mut found = Vec::new();
    for (suspension, point) in facts.suspensions().iter().enumerate() {
        for lifetime in lifetimes.lifetimes() {
            let in_body = |index: &&usize| events[**index].body == point.body;
            let all = lifetime
                .storage_live
                .iter()
                .chain(&lifetime.storage_dead)
                .chain(&lifetime.drops)
                .chain(&lifetime.unwind_drops);
            let mut here = all.filter(in_body).map(|&index| &events[index]).peekable();
            let Some(first) = here.peek() else {
                continue;
            };
            let declaration_end = declaring_statement_end(
                &declarations,
                (first.declaration_start, first.declaration_end),
            );
            let (scope_end, needs_drop) = scope_end_and_drop(here);
            if scope_spans_suspension(
                declaration_end,
                scope_end,
                (point.start_byte, point.end_byte),
            ) {
                found.push(ScopeAcrossSuspension {
                    suspension,
                    declaration: lifetime.declaration,
                    needs_drop,
                });
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// One past the last storage-end or drop point among `events`, and whether
/// any of them is a drop.
fn scope_end_and_drop<'events>(
    events: impl Iterator<Item = &'events PlaceEventFact>,
) -> (Option<usize>, bool) {
    let mut scope_end = None;
    let mut needs_drop = false;
    for event in events {
        match event.kind {
            PlaceEventKind::StorageLive => {}
            PlaceEventKind::StorageDead => scope_end = scope_end.max(Some(event.end_byte)),
            PlaceEventKind::Drop => {
                needs_drop = true;
                scope_end = scope_end.max(Some(event.end_byte));
            }
        }
    }
    (scope_end, needs_drop)
}
