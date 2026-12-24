//! Lock order from compiler facts.
//!
//! libcpg's lock-order analysis needs to know, for each function, which
//! locks it takes, in which order, and when each is given back. For Rust
//! the syntax does not say: `guard.lock()` may be any method named
//! `lock`, two fields reached through `self` are two different locks, and
//! a lock is given back when its **guard** (the value the acquiring call
//! returns) is dropped, which no call marks.
//!
//! The compiler knows all three. Its lock-acquisition facts name each call
//! it resolved to `Mutex::lock`, `RwLock::read` or `RwLock::write` of the
//! standard library, the `static` or struct field the lock is, and the
//! variable holding the guard. Its place events and place uses say where
//! that variable is dropped or moved away. This module turns those facts
//! into [`LockEvidence`] and gives it to [`lock_order_deadlocks`], the
//! same solver the label-based analysis uses.
//!
//! Every finding here is one the syntactic analysis cannot make. It is
//! returned in a report of its own, tagged with the compilation it came
//! from; nothing is added to the graph and no syntactic finding is
//! changed.
//!
//! What a finding means: two functions take the same two lock classes in
//! opposite orders, and at least one acquisition is exclusive. A lock
//! named by a field is a class: the field of every value of the struct.
//!
//! The rules are modelled in `formal/rocq/RustFactsLockOrder.v` (O0 to
//! O6).

use super::closures::{checked_source, nodes_by_unique_range, nodes_with_ranges, source_range};
use super::resolution::{is_binding_name, is_call_site};
use super::{
    enclosing_definition, without_parentheses, CallTargets, FactUnit, JoinRefusal, PlaceEventKind,
    ResolutionJoin, RustUseFacts, SiteRelation, StoredJoin,
};
use crate::analysis::{lock_order_deadlocks, DeadlockFinding, LockEvidence, LockStep};
use crate::{CodePropertyGraph, CpgNodeKind, LockMode, NodeId, SourceRange};
use libcpg_rust_fact_wire::locks::{
    LockAcquisition, LOCK_EXCLUSIVE, LOCK_SHARED, PRIMITIVE_MUTEX, PRIMITIVE_RWLOCK,
    RESOURCE_FIELD, RESOURCE_STATIC, RESOURCE_UNTRACED,
};
use std::collections::BTreeMap;

/// The standard-library lock type of an acquisition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum LockPrimitive {
    /// `std::sync::Mutex`.
    Mutex,
    /// `std::sync::RwLock`.
    RwLock,
}

/// What kind of declaration names a lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum LockResourceKind {
    /// A `static`: one lock.
    Static,
    /// A field of a struct: the lock class of that field.
    Field,
}

/// The lock an acquisition takes, as the compiler named it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LockResourceFact {
    /// Whether the lock is a `static` or a field.
    pub kind: LockResourceKind,
    /// Path hash of the `static` or the field.
    pub definition: [u8; 16],
    /// Byte range of its declared name, when it is declared in this
    /// source file.
    pub declared: Option<(usize, usize)>,
}

/// One call the compiler resolved to an acquiring method of a
/// standard-library lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LockAcquisitionFact {
    /// Index of the body that contains the call.
    pub body: u32,
    /// Basic block the call ends.
    pub basic_block: u32,
    /// `Write` for an exclusive acquisition, `Read` for a shared one.
    pub mode: LockMode,
    /// The lock type.
    pub primitive: LockPrimitive,
    /// The lock, or `None` when the compiler-side trace did not reach a
    /// `static` or a field.
    pub resource: Option<LockResourceFact>,
    /// First byte of the acquiring call expression.
    pub call_start: usize,
    /// One past its last byte.
    pub call_end: usize,
    /// Byte range of the name of the variable that holds the guard, or
    /// `None` when the guard is a temporary.
    pub guard: Option<(usize, usize)>,
}

/// The pair `0, 0` as "no range", otherwise a range inside the source.
/// The outer `None` is a range that is neither.
fn optional_source_range(
    start: u64,
    end: u64,
    source_bytes: usize,
) -> Option<Option<(usize, usize)>> {
    match (start, end) {
        (0, 0) => Some(None),
        _ => source_range(start, end, source_bytes).map(Some),
    }
}

/// Converts one decoded acquisition into a typed fact, or `None` when a
/// field is outside the registry, a range is not inside the source text,
/// a mutex is acquired shared, or the lock's name and its kind disagree.
/// These are the rules the wire applies to the row.
#[must_use]
pub fn admit_lock(
    row: &LockAcquisition,
    source_bytes: usize,
    bodies: usize,
) -> Option<LockAcquisitionFact> {
    let (primitive, mode) = match (row.primitive, row.mode) {
        (PRIMITIVE_MUTEX, LOCK_EXCLUSIVE) => (LockPrimitive::Mutex, LockMode::Write),
        (PRIMITIVE_RWLOCK, LOCK_EXCLUSIVE) => (LockPrimitive::RwLock, LockMode::Write),
        (PRIMITIVE_RWLOCK, LOCK_SHARED) => (LockPrimitive::RwLock, LockMode::Read),
        _ => return None,
    };
    let declared = optional_source_range(row.resource_start, row.resource_end, source_bytes)?;
    let named = row.resource != [0; 16];
    let resource = match (row.resource_kind, named, declared) {
        (RESOURCE_STATIC, true, declared) => Some(LockResourceFact {
            kind: LockResourceKind::Static,
            definition: row.resource,
            declared,
        }),
        (RESOURCE_FIELD, true, declared) => Some(LockResourceFact {
            kind: LockResourceKind::Field,
            definition: row.resource,
            declared,
        }),
        (RESOURCE_UNTRACED, false, None) => None,
        _ => return None,
    };
    let (call_start, call_end) = source_range(row.call_start, row.call_end, source_bytes)?;
    let guard = optional_source_range(row.guard_start, row.guard_end, source_bytes)?;
    ((row.body as usize) < bodies && row.source_id == 0).then_some(LockAcquisitionFact {
        body: row.body,
        basic_block: row.basic_block,
        mode,
        primitive,
        resource,
        call_start,
        call_end,
        guard,
    })
}

/// A lock acquisition attached to the graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LockSite {
    /// The acquiring call node.
    pub call: NodeId,
    /// Index of the fact in [`RustUseFacts::lock_acquisitions`].
    pub fact: usize,
    /// The function or closure whose body contains the call.
    pub process: NodeId,
    /// Identifier node of the declared name of the `static` or field, when
    /// the lock is named and declared in this source file.
    pub resource: Option<NodeId>,
    /// Identifier node of the binding of the variable that holds the
    /// guard, when the guard is bound and its binding was located.
    pub guard: Option<NodeId>,
}

/// Lock-acquisition facts joined to the graph.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LockJoin {
    unit: FactUnit,
    reported: bool,
    matched: Vec<LockSite>,
    compiler_only: Vec<usize>,
}

impl LockJoin {
    /// The compilation the joined facts describe.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Whether the fact file reports locks at all. `false` for a file
    /// published before lock facts existed; such a join is empty and says
    /// nothing about the locks the source takes.
    #[must_use]
    pub fn reported(&self) -> bool {
        self.reported
    }

    /// The attached acquisitions, ordered by call node.
    #[must_use]
    pub fn matched(&self) -> &[LockSite] {
        &self.matched
    }

    /// The acquisition attached to the node `call`, if any.
    #[must_use]
    pub fn site_at(&self, call: NodeId) -> Option<&LockSite> {
        self.matched
            .binary_search_by_key(&call, |site| site.call)
            .ok()
            .map(|position| &self.matched[position])
    }

    /// Indices of facts whose call range matched no single call node, or
    /// whose call lies in no function or closure of the graph.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }
}

/// Where an acquisition fact goes: attached when both its call node and
/// the function around it were found, otherwise compiler-only.
pub fn place_lock(
    call: Option<NodeId>,
    process: Option<NodeId>,
    resource: Option<NodeId>,
    guard: Option<NodeId>,
    fact: usize,
) -> Result<LockSite, usize> {
    match (call, process) {
        (Some(call), Some(process)) => Ok(LockSite {
            call,
            fact,
            process,
            resource,
            guard,
        }),
        _ => Err(fact),
    }
}

fn is_definition(kind: &CpgNodeKind) -> bool {
    matches!(
        kind,
        CpgNodeKind::Function { .. } | CpgNodeKind::Lambda { .. }
    )
}

fn found_at(found: &[((usize, usize), NodeId)], range: (usize, usize)) -> Option<NodeId> {
    found
        .binary_search_by_key(&range, |&(key, _)| key)
        .ok()
        .map(|position| found[position].1)
}

/// Attaches every lock-acquisition fact to the call node whose byte range
/// is exactly the call's range, and locates the function or closure
/// around it, the declared name of the lock and the binding of the guard
/// variable.
///
/// Refused when the graph does not carry the source text the facts
/// describe.
pub fn join_lock_acquisitions(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<LockJoin, JoinRefusal> {
    let source = checked_source(cpg, facts.unit())?;
    let locks = facts.lock_acquisitions();
    let site_range =
        |lock: &LockAcquisitionFact| without_parentheses(source, (lock.call_start, lock.call_end));
    let calls = nodes_by_unique_range(
        locks.iter().map(site_range).collect(),
        &nodes_with_ranges(cpg, is_call_site),
    );
    let names = nodes_by_unique_range(
        locks
            .iter()
            .flat_map(|lock| {
                lock.resource
                    .and_then(|resource| resource.declared)
                    .into_iter()
                    .chain(lock.guard)
            })
            .collect(),
        &nodes_with_ranges(cpg, is_binding_name),
    );
    let definitions = nodes_with_ranges(cpg, is_definition);
    let mut matched = Vec::with_capacity(locks.len());
    let mut compiler_only = Vec::new();
    for (index, lock) in locks.iter().enumerate() {
        let range = site_range(lock);
        let placed = place_lock(
            found_at(&calls, range),
            enclosing_definition(&definitions, range),
            lock.resource
                .and_then(|resource| resource.declared)
                .and_then(|declared| found_at(&names, declared)),
            lock.guard.and_then(|guard| found_at(&names, guard)),
            index,
        );
        match placed {
            Ok(site) => matched.push(site),
            Err(fact) => compiler_only.push(fact),
        }
    }
    matched.sort_unstable();
    Ok(LockJoin {
        unit: facts.unit().clone(),
        reported: facts.locks_reported(),
        matched,
        compiler_only,
    })
}

/// Where a guard acquired at byte `acquired` stops holding its lock, from
/// the compiler's record of the guard variable.
///
/// `moves` are the start bytes of the statements that move the whole
/// variable away (`drop(guard)`, `return guard`, passing it to a
/// function); `drops` are the end bytes of the places the compiler drops
/// it on a path that does not unwind. Only positions at or after
/// `acquired` count.
///
/// The hold ends at the first move, because from there some path no
/// longer holds the lock. Without a move it ends at the last drop,
/// because until there some path still holds it. With neither, the
/// compiler recorded nothing about the variable and the answer is `None`.
#[must_use]
pub fn hold_end(
    acquired: usize,
    moves: impl IntoIterator<Item = usize>,
    drops: impl IntoIterator<Item = usize>,
) -> Option<usize> {
    let first_move = moves
        .into_iter()
        .filter(|&position| position >= acquired)
        .min();
    let last_drop = drops
        .into_iter()
        .filter(|&position| position >= acquired)
        .max();
    first_move.or(last_drop)
}

/// One lock held over a byte interval of one function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockHold {
    /// The declared name of the lock.
    pub resource: NodeId,
    /// Shared or exclusive.
    pub mode: LockMode,
    /// The acquiring call node.
    pub site: NodeId,
    /// Source range of the acquiring call.
    pub range: SourceRange,
    /// The byte after the acquiring call: the lock is held from here.
    pub acquired: usize,
    /// The byte at which the lock stops being held; at least `acquired`.
    pub released: usize,
}

/// A call to another function of the graph, at byte `at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockCall {
    /// First byte of the call expression.
    pub at: usize,
    /// The call node.
    pub site: NodeId,
    /// The function or closure the compiler resolved the call to.
    pub callee: NodeId,
}

/// The steps of one function in the order of their byte positions.
///
/// Each hold gives one acquire at `acquired` and one release at
/// `released`; each call gives one call step at `at`. At one position,
/// releases of locks acquired earlier come first, then acquires and calls
/// in the order given, then the releases of locks acquired at that same
/// position. So a hold's acquire always precedes its own release, and a
/// lock released where another is acquired is not held with it.
#[must_use]
pub fn ordered_steps(holds: &[LockHold], calls: &[LockCall]) -> Vec<LockStep> {
    // (position, rank, index): rank 0 releases an earlier acquire, rank 1
    // acquires or calls, rank 2 releases an acquire at the same position.
    let mut keyed: Vec<((usize, u8, usize), LockStep)> =
        Vec::with_capacity(2 * holds.len() + calls.len());
    for (index, hold) in holds.iter().enumerate() {
        let released = hold.released.max(hold.acquired);
        keyed.push((
            (hold.acquired, 1, index),
            LockStep::Acquire {
                resource: hold.resource,
                mode: hold.mode,
                site: hold.site,
                range: hold.range,
            },
        ));
        keyed.push((
            (
                released,
                if released == hold.acquired { 2 } else { 0 },
                index,
            ),
            LockStep::Release {
                resource: Some(hold.resource),
            },
        ));
    }
    for (index, call) in calls.iter().enumerate() {
        keyed.push((
            (call.at, 1, holds.len() + index),
            LockStep::Call {
                site: call.site,
                callee: call.callee,
            },
        ));
    }
    keyed.sort_unstable_by_key(|&(key, _)| key);
    keyed.into_iter().map(|(_, step)| step).collect()
}

/// Why an attached acquisition contributes no step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum LockNotOrdered {
    /// The compiler-side trace did not reach a `static` or a field.
    UntracedLock,
    /// The lock is named, but its declaration is not a node of this
    /// graph: it is declared in another file.
    LockDeclaredElsewhere,
}

/// What an attached acquisition contributes: the hold, or the reason it
/// has none. An acquisition whose lock is not a node of the graph is
/// never given a made-up identity.
pub fn hold_of(
    resource: Option<NodeId>,
    traced: bool,
    hold: impl FnOnce(NodeId) -> LockHold,
) -> Result<LockHold, LockNotOrdered> {
    match (resource, traced) {
        (Some(resource), _) => Ok(hold(resource)),
        (None, true) => Err(LockNotOrdered::LockDeclaredElsewhere),
        (None, false) => Err(LockNotOrdered::UntracedLock),
    }
}

/// The compiler's number of the variable bound at `declaration` in
/// `body`.
fn local_of(facts: &RustUseFacts, body: u32, declaration: (usize, usize)) -> Option<u32> {
    facts
        .local_types()
        .iter()
        .find(|local| {
            local.body == body && (local.declaration_start, local.declaration_end) == declaration
        })
        .map(|local| local.local)
        .or_else(|| {
            facts
                .events()
                .iter()
                .find(|event| {
                    event.body == body
                        && (event.declaration_start, event.declaration_end) == declaration
                })
                .map(|event| event.local)
        })
}

/// The byte at which the lock taken by `lock` stops being held. A
/// temporary guard, and a guard variable the compiler recorded neither a
/// move nor a drop of, hold nothing past the acquiring call.
fn released_at(facts: &RustUseFacts, lock: &LockAcquisitionFact) -> usize {
    let acquired = lock.call_end;
    let Some(local) = lock
        .guard
        .and_then(|guard| local_of(facts, lock.body, guard))
    else {
        return acquired;
    };
    let moves = facts
        .variable_transfers()
        .iter()
        .filter(|site| {
            site.body == lock.body && site.local == local && site.relation == SiteRelation::Move
        })
        .map(|site| site.start_byte);
    let drops = facts
        .events()
        .iter()
        .filter(|event| {
            event.body == lock.body
                && event.local == local
                && event.kind == PlaceEventKind::Drop
                && !event.on_unwind
        })
        .map(|event| event.end_byte);
    hold_end(acquired, moves, drops).unwrap_or(acquired)
}

/// Lock-order deadlock candidates found from compiler facts.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LockOrderReport {
    unit: FactUnit,
    reported: bool,
    findings: Vec<DeadlockFinding>,
    not_ordered: Vec<(usize, LockNotOrdered)>,
}

impl LockOrderReport {
    /// The compilation the facts behind every finding describe.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Whether the fact file reports locks at all. When it does not, the
    /// report is empty and says nothing about the source.
    #[must_use]
    pub fn reported(&self) -> bool {
        self.reported
    }

    /// The lock-order cycles. Each is a finding the syntactic analysis
    /// does not make; its resources are the declared names of the locks
    /// and its processes are functions and closures.
    #[must_use]
    pub fn findings(&self) -> &[DeadlockFinding] {
        &self.findings
    }

    /// Attached acquisitions that contribute no step, by fact index, each
    /// with the reason. A cycle through one of these is not found.
    #[must_use]
    pub fn not_ordered(&self) -> &[(usize, LockNotOrdered)] {
        &self.not_ordered
    }
}

fn node_range(cpg: &CodePropertyGraph, node: NodeId) -> Option<SourceRange> {
    cpg.node(node).map(|node| node.range)
}

/// Builds the lock steps of every function from the joined facts: one
/// hold for each acquisition whose lock is a node of the graph, and one
/// call step for each call the compiler resolved to exactly one function
/// or closure of the graph.
///
/// Returns the evidence and the acquisitions that contribute no step.
///
/// Refused when the graph does not carry the source text the facts
/// describe, or when `locks` or `calls` was joined from other facts.
pub fn lock_evidence_from_facts(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
    locks: &LockJoin,
    calls: &ResolutionJoin,
) -> Result<(LockEvidence, Vec<(usize, LockNotOrdered)>), JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    if locks.unit() != facts.unit() || calls.unit() != facts.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let rows = facts.lock_acquisitions();
    let mut holds: BTreeMap<NodeId, Vec<LockHold>> = BTreeMap::new();
    let mut not_ordered = Vec::new();
    for site in locks.matched() {
        let lock = &rows[site.fact];
        let Some(range) = node_range(cpg, site.call) else {
            continue;
        };
        let hold = hold_of(site.resource, lock.resource.is_some(), |resource| {
            LockHold {
                resource,
                mode: lock.mode,
                site: site.call,
                range,
                acquired: lock.call_end,
                released: released_at(facts, lock),
            }
        });
        match hold {
            Ok(hold) => holds.entry(site.process).or_default().push(hold),
            Err(reason) => not_ordered.push((site.fact, reason)),
        }
    }
    not_ordered.sort_unstable();

    let definitions = nodes_with_ranges(cpg, is_definition);
    let mut made: BTreeMap<NodeId, Vec<LockCall>> = BTreeMap::new();
    for found in calls.matched() {
        let Some(CallTargets::One(callee)) = calls.targets_at(found.call, facts) else {
            continue;
        };
        let (Some(range), true) = (
            node_range(cpg, found.call),
            cpg.node(callee)
                .is_some_and(|node| is_definition(&node.kind)),
        ) else {
            continue;
        };
        let range = (range.start as usize, range.end as usize);
        let Some(process) = enclosing_definition(&definitions, range) else {
            continue;
        };
        made.entry(process).or_default().push(LockCall {
            at: range.0,
            site: found.call,
            callee,
        });
    }

    let mut evidence = LockEvidence::new();
    let mut processes: Vec<NodeId> = holds.keys().chain(made.keys()).copied().collect();
    processes.sort_unstable();
    processes.dedup();
    for process in processes {
        let holds = holds.get(&process).map_or(&[][..], Vec::as_slice);
        let calls = made.get(&process).map_or(&[][..], Vec::as_slice);
        evidence.set_steps(process, ordered_steps(holds, calls));
    }
    Ok((evidence, not_ordered))
}

/// Finds lock-order deadlock candidates from compiler facts: cycles in
/// the order in which functions take standard-library locks, with at
/// least one exclusive acquisition.
///
/// The graph is not changed, and the result of
/// [`communication_deadlocks`](crate::communication_deadlocks) on it is
/// not affected. When the fact file does not report locks the report is
/// empty and [`LockOrderReport::reported`] is `false`.
///
/// Refused when the graph does not carry the source text the facts
/// describe, or when `locks` or `calls` was joined from other facts.
pub fn lock_order_with_facts(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
    locks: &LockJoin,
    calls: &ResolutionJoin,
) -> Result<LockOrderReport, JoinRefusal> {
    let (evidence, not_ordered) = lock_evidence_from_facts(cpg, facts, locks, calls)?;
    Ok(LockOrderReport {
        unit: facts.unit().clone(),
        reported: facts.locks_reported(),
        findings: lock_order_deadlocks(&evidence),
        not_ordered,
    })
}

/// A lock whose guard is kept in the state of an async body while it is
/// suspended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct GuardAcrossSuspension {
    /// Index of the suspension in [`RustUseFacts::suspensions`].
    pub suspension: usize,
    /// The acquiring call node.
    pub call: NodeId,
    /// Identifier node of the guard variable's binding.
    pub guard: NodeId,
    /// Index of the acquisition in [`RustUseFacts::lock_acquisitions`].
    pub fact: usize,
}

/// Whether a suspension at byte `suspension` happens while a guard
/// acquired at `acquired` and released at `released` is held, given that
/// the compiler stores the guard variable at that suspension.
///
/// Both are needed. The compiler also stores a variable whose value was
/// moved away before the suspension, so being stored is not enough; and a
/// position inside the interval is not enough either, because the
/// interval is read from source order.
#[must_use]
pub const fn guard_is_held_at(
    stored: bool,
    acquired: usize,
    released: usize,
    suspension: usize,
) -> bool {
    stored && acquired <= suspension && suspension < released
}

/// Lists the standard-library lock guards an async body keeps across an
/// `.await`, ordered by suspension and then call node.
///
/// While the body is suspended the lock stays held: every other task that
/// wants it blocks its thread, and if the body is resumed on the thread
/// of one of those tasks, or is never resumed, they wait for ever. The
/// guards of `std::sync` locks are also not `Send`, so such a future
/// cannot move between threads.
///
/// Refused with [`JoinRefusal::SourceMismatch`] when `locks` or `stored`
/// was not joined from the same compilation as `facts`.
pub fn guards_stored_across_suspensions(
    locks: &LockJoin,
    stored: &StoredJoin,
    facts: &RustUseFacts,
) -> Result<Vec<GuardAcrossSuspension>, JoinRefusal> {
    if locks.unit() != facts.unit() || stored.unit() != facts.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let rows = facts.lock_acquisitions();
    let suspensions = facts.suspensions();
    let mut found = Vec::new();
    for site in locks.matched() {
        let Some(guard) = site.guard else {
            continue;
        };
        let lock = &rows[site.fact];
        let released = released_at(facts, lock);
        for kept in stored
            .matched()
            .iter()
            .filter(|kept| kept.declaration == guard)
        {
            let suspension = &suspensions[kept.suspension];
            if suspension.body == lock.body
                && guard_is_held_at(true, lock.call_end, released, suspension.start_byte)
            {
                found.push(GuardAcrossSuspension {
                    suspension: kept.suspension,
                    call: site.call,
                    guard,
                    fact: site.fact,
                });
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}
