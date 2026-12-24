//! Which definition a call reaches, and which marker traits a variable's
//! type has.
//!
//! Syntax shows `shape.area()`. Which `area` runs is decided by the
//! compiler: an inherent method, the method of one `impl`, the body a
//! trait provides, or, for a `dyn` pointer or a type parameter, one of
//! several that only run time or instantiation selects. A place-use fact
//! file carries one **call resolution** per call written in the source,
//! the **candidates** of each call that has no single answer, and one
//! **type fact** per variable (`Copy`, `Send`, `Sync`, needs dropping).
//!
//! * [`join_call_resolutions`] attaches each resolution to its call node
//!   and to the definition nodes it reaches.
//! * [`ResolutionJoin::targets_at`] answers "what can this call run?" as a
//!   [`CallTargets`] value that never names a definition the compiler did
//!   not.
//! * [`join_local_types`] attaches each type fact to the identifier node
//!   of the variable's binding.
//! * [`not_send_across_suspensions`] lists the variables that are in scope
//!   across an `.await` and whose type is not `Send`.
//!
//! Modelled in `formal/rocq/RustFactsCallJoin.v` (invariants G0 to G5).

use libcpg_rust_fact_wire::resolution::{
    validate_call, validate_candidate, validate_local_type, CallCandidate, CallResolution,
    LocalType, CALL_BUILTIN, CALL_GENERIC, CALL_INDIRECT, CALL_STATIC, CALL_TRAIT_IMPL,
    CALL_TRAIT_PROVIDED, CALL_UNRESOLVED, CALL_VIRTUAL, DOES_NOT_HOLD, FLAG_CANDIDATES_COMPLETE,
    FLAG_TARGET_IN_SOURCE, FLAG_TRAIT_METHOD, HOLDS, NO_DEFINITION, UNDECIDED,
};

use crate::graph::{CodePropertyGraph, CpgNodeKind, NodeId};

use super::closures::{checked_source, nodes_by_unique_range, nodes_with_ranges};
use super::{FactUnit, JoinRefusal, RustUseFacts, ScopeAcrossSuspension};

/// How the compiler resolved a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum CallKind {
    /// A free function or an inherent method: the name written is the
    /// definition reached.
    Static,
    /// A trait method, resolved to the method one `impl` defines. Calling
    /// a closure is reported this way, with the closure as the definition.
    TraitImpl,
    /// A trait method, resolved to the body the trait provides.
    TraitProvided,
    /// A trait method called through a `dyn` pointer.
    Virtual,
    /// A trait method whose receiver type is a type parameter or an
    /// `impl Trait` value.
    Generic,
    /// A method the compiler implements itself, or an intrinsic.
    Builtin,
    /// The callee is a value, such as a function pointer.
    Indirect,
    /// The compiler selected no implementation in the calling body.
    Unresolved,
}

impl CallKind {
    /// Whether the kind names exactly one reached definition.
    #[must_use]
    pub const fn is_exact(self) -> bool {
        matches!(self, Self::Static | Self::TraitImpl | Self::TraitProvided)
    }

    /// Whether the call is decided at run time or per instantiation, and
    /// so may carry candidates.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Virtual | Self::Generic)
    }
}

/// One call written in the source and how the compiler resolved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CallResolutionFact {
    /// Index of the calling body in the fact file.
    pub body: u32,
    /// Basic block the call ends.
    pub basic_block: u32,
    /// How the call was resolved.
    pub kind: CallKind,
    /// Whether the name written at the call is a trait's method.
    pub trait_method: bool,
    /// Whether the candidates are every implementation the compiler could
    /// see. Without it they are only those written in this source file.
    pub candidates_complete: bool,
    /// Path hash of the definition named at the call; `None` for a value.
    pub declared: Option<[u8; 16]>,
    /// Path hash of the one definition reached, for an exact kind.
    pub resolved: Option<[u8; 16]>,
    /// First byte of the call expression.
    pub call_start: usize,
    /// One past its last byte.
    pub call_end: usize,
    /// Byte range of the reached definition's name (or of the closure
    /// expression), when it is written in this source file.
    pub target: Option<(usize, usize)>,
    /// Position of the call's first candidate in
    /// [`RustUseFacts::call_candidates`].
    pub first_candidate: usize,
    /// Number of candidates.
    pub candidate_count: usize,
}

/// One definition an open call may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CallCandidateFact {
    /// Index of the calling body in the fact file.
    pub body: u32,
    /// Basic block the call ends.
    pub basic_block: u32,
    /// Path hash of the candidate definition.
    pub definition: [u8; 16],
    /// First byte of the candidate's name.
    pub target_start: usize,
    /// One past its last byte.
    pub target_end: usize,
}

/// The compiler's answer to "does this type have the property?".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum TypeProperty {
    /// The property holds.
    Holds,
    /// The property does not hold in the body's environment. For a type
    /// parameter this means "not guaranteed by the bounds".
    DoesNotHold,
    /// The compiler phase the driver reads cannot decide it (the type
    /// involves an `impl Trait` value or async state), or the answer was
    /// ambiguous.
    Undecided,
}

/// Type facts of one variable written in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LocalTypeFact {
    /// Index of the declaring body in the fact file.
    pub body: u32,
    /// The compiler's number for the variable in that body.
    pub local: u32,
    /// Whether the type is `Copy`.
    pub copy: TypeProperty,
    /// Whether the type is `Send`.
    pub send: TypeProperty,
    /// Whether the type is `Sync`.
    pub sync: TypeProperty,
    /// Whether a value of the type needs dropping.
    pub needs_drop: TypeProperty,
    /// First byte of the variable's name where it is bound.
    pub declaration_start: usize,
    /// One past its last byte.
    pub declaration_end: usize,
}

/// The position of each call's first candidate, when the candidates of a
/// file are stored in one list grouped by call in call order and
/// `counts[i]` of them belong to call `i`. `None` when the counts do not
/// add up to `total`, the number of candidates in the file.
#[must_use]
pub fn candidate_offsets(counts: &[usize], total: usize) -> Option<Vec<usize>> {
    let mut offsets = Vec::with_capacity(counts.len());
    let mut next = 0_usize;
    for &count in counts {
        offsets.push(next);
        next = next.checked_add(count)?;
    }
    (next == total).then_some(offsets)
}

fn named(hash: [u8; 16]) -> Option<[u8; 16]> {
    (hash != NO_DEFINITION).then_some(hash)
}

/// Converts one decoded call row into a typed fact, or `None` when the row
/// breaks a rule of the wire format. `first_candidate` is the position of
/// the call's first candidate among all candidates of the file.
#[must_use]
pub fn admit_call(
    row: &CallResolution,
    source_bytes: usize,
    bodies: usize,
    first_candidate: usize,
) -> Option<CallResolutionFact> {
    validate_call(row, bodies, source_bytes as u64).ok()?;
    let kind = match row.kind {
        CALL_STATIC => CallKind::Static,
        CALL_TRAIT_IMPL => CallKind::TraitImpl,
        CALL_TRAIT_PROVIDED => CallKind::TraitProvided,
        CALL_VIRTUAL => CallKind::Virtual,
        CALL_GENERIC => CallKind::Generic,
        CALL_BUILTIN => CallKind::Builtin,
        CALL_INDIRECT => CallKind::Indirect,
        CALL_UNRESOLVED => CallKind::Unresolved,
        _ => return None,
    };
    Some(CallResolutionFact {
        body: row.body,
        basic_block: row.basic_block,
        kind,
        trait_method: row.flags & FLAG_TRAIT_METHOD != 0,
        candidates_complete: row.flags & FLAG_CANDIDATES_COMPLETE != 0,
        declared: named(row.declared),
        resolved: named(row.resolved),
        // Validated above: both ranges lie inside the source text.
        call_start: row.call_start as usize,
        call_end: row.call_end as usize,
        target: (row.flags & FLAG_TARGET_IN_SOURCE != 0)
            .then_some((row.target_start as usize, row.target_end as usize)),
        first_candidate,
        candidate_count: usize::from(row.candidates),
    })
}

/// Converts one decoded candidate row into a typed fact, or `None` when
/// the row breaks a rule of the wire format.
#[must_use]
pub fn admit_candidate(
    row: &CallCandidate,
    source_bytes: usize,
    bodies: usize,
) -> Option<CallCandidateFact> {
    validate_candidate(row, bodies, source_bytes as u64).ok()?;
    Some(CallCandidateFact {
        body: row.body,
        basic_block: row.basic_block,
        definition: row.definition,
        target_start: row.target_start as usize,
        target_end: row.target_end as usize,
    })
}

/// Converts one decoded variable type row into a typed fact, or `None`
/// when the row breaks a rule of the wire format.
#[must_use]
pub fn admit_local_type(
    row: &LocalType,
    source_bytes: usize,
    bodies: usize,
) -> Option<LocalTypeFact> {
    validate_local_type(row, bodies, source_bytes as u64).ok()?;
    let property = |code: u8| match code {
        HOLDS => Some(TypeProperty::Holds),
        DOES_NOT_HOLD => Some(TypeProperty::DoesNotHold),
        UNDECIDED => Some(TypeProperty::Undecided),
        _ => None,
    };
    Some(LocalTypeFact {
        body: row.body,
        local: row.local,
        copy: property(row.copy)?,
        send: property(row.send)?,
        sync: property(row.sync)?,
        needs_drop: property(row.needs_drop)?,
        declaration_start: row.declaration_start as usize,
        declaration_end: row.declaration_end as usize,
    })
}

/// What a call can run, as far as the compiler decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallTargets<'join> {
    /// Exactly this definition of the graph.
    One(NodeId),
    /// Exactly one definition, which is not a node of this graph: a
    /// library function, or one the join could not locate.
    Elsewhere,
    /// One of these definitions of the graph, chosen at run time or per
    /// instantiation. `complete` says whether the list is every
    /// implementation the compiler could see; when it is false, the call
    /// may also reach definitions that are not listed.
    OneOf {
        /// The candidate definitions located in the graph.
        definitions: &'join [NodeId],
        /// Whether no other definition can be reached.
        complete: bool,
    },
    /// The compiler names no definition: the callee is a value, a builtin,
    /// or unresolved.
    Unknown,
}

/// The answer for one call, from what the join located.
///
/// `target` is the node of the reached definition when one was located;
/// `candidates` are the located candidate nodes of the `listed` candidates
/// the compiler reported; `flagged_complete` is the compiler's own claim.
/// The list is complete only when the compiler said so and every
/// candidate was located.
#[must_use]
pub const fn call_targets<'join>(
    kind: CallKind,
    target: Option<NodeId>,
    candidates: &'join [NodeId],
    listed: usize,
    flagged_complete: bool,
) -> CallTargets<'join> {
    if kind.is_exact() {
        match target {
            Some(definition) => CallTargets::One(definition),
            None => CallTargets::Elsewhere,
        }
    } else if kind.is_open() {
        CallTargets::OneOf {
            definitions: candidates,
            complete: flagged_complete && candidates.len() == listed,
        }
    } else {
        CallTargets::Unknown
    }
}

/// The definition whose byte range is the smallest one containing
/// `range`, or `None` when no definition contains it or two of the
/// smallest size do.
///
/// A function's name lies inside the function's own node and inside every
/// definition that encloses it; the smallest is the function itself. A
/// closure's range is its own node.
#[must_use]
pub fn enclosing_definition(
    definitions: &[(NodeId, (usize, usize))],
    range: (usize, usize),
) -> Option<NodeId> {
    let mut best: Option<(usize, NodeId)> = None;
    let mut tied = false;
    for &(node, (start, end)) in definitions {
        if !(start <= range.0 && range.1 <= end) {
            continue;
        }
        let size = end - start;
        match best {
            Some((smallest, _)) if size > smallest => {}
            Some((smallest, _)) if size == smallest => tied = true,
            _ => {
                best = Some((size, node));
                tied = false;
            }
        }
    }
    match (best, tied) {
        (Some((_, node)), false) => Some(node),
        _ => None,
    }
}

/// A call resolution attached to its call node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ResolvedCall {
    /// Call node (`shape.area()`), or the operator node of an overloaded
    /// operator (`left + right`).
    pub call: NodeId,
    /// Index of the fact in [`RustUseFacts::calls`].
    pub fact: usize,
    /// Node of the one reached definition, when it is in the graph.
    pub target: Option<NodeId>,
    first_candidate: usize,
    candidate_count: usize,
}

/// The result of attaching call resolutions to the graph.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ResolutionJoin {
    unit: FactUnit,
    matched: Vec<ResolvedCall>,
    candidate_nodes: Vec<NodeId>,
    compiler_only: Vec<usize>,
}

impl ResolutionJoin {
    /// Identity of the compilation whose facts were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Every attached call, ordered by call node.
    #[must_use]
    pub fn matched(&self) -> &[ResolvedCall] {
        &self.matched
    }

    /// Indices of resolutions whose call range matched no single node: a
    /// call the compiler inserts (an implicit dereference), or an
    /// expression the graph represents differently.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }

    /// The resolution attached to the node `call`, if any.
    #[must_use]
    pub fn resolution_at(&self, call: NodeId) -> Option<&ResolvedCall> {
        self.matched
            .binary_search_by_key(&call, |found| found.call)
            .ok()
            .map(|position| &self.matched[position])
    }

    /// The located candidate definitions of an attached call.
    #[must_use]
    pub fn candidates_of(&self, found: &ResolvedCall) -> &[NodeId] {
        &self.candidate_nodes[found.first_candidate..found.first_candidate + found.candidate_count]
    }

    /// What the call at `call` can run, or `None` when no resolution is
    /// attached to that node. `facts` must be the facts this join was
    /// built from; with any other facts the answer is `None`.
    #[must_use]
    pub fn targets_at<'join>(
        &'join self,
        call: NodeId,
        facts: &RustUseFacts,
    ) -> Option<CallTargets<'join>> {
        if facts.unit() != &self.unit {
            return None;
        }
        let found = self.resolution_at(call)?;
        let fact = facts.calls().get(found.fact)?;
        Some(call_targets(
            fact.kind,
            found.target,
            self.candidates_of(found),
            fact.candidate_count,
            fact.candidates_complete,
        ))
    }
}

/// Whether a node can be the site of a call the compiler sees: a call
/// expression, or an operator, which calls the operator trait's method
/// when its operands are not primitive.
pub(super) fn is_call_site(kind: &CpgNodeKind) -> bool {
    matches!(
        kind,
        CpgNodeKind::Call { .. }
            | CpgNodeKind::BinaryOp { .. }
            | CpgNodeKind::UnaryOp { .. }
            | CpgNodeKind::IndexAccess
    )
}

/// The range of `range` without the parentheses that enclose all of it:
/// `(left + right)` becomes `left + right`. A pair is removed only when
/// the opening parenthesis at the start closes at the end; white space
/// inside the removed pair is removed too.
///
/// The compiler gives a parenthesised operand the range of the
/// parentheses; the graph gives the operator node the range of their
/// content.
#[must_use]
pub fn without_parentheses(source: &[u8], mut range: (usize, usize)) -> (usize, usize) {
    loop {
        let Some(text) = source.get(range.0..range.1) else {
            return range;
        };
        if text.len() < 2 || text[0] != b'(' || text[text.len() - 1] != b')' {
            return range;
        }
        // The first parenthesis must stay open until the last byte.
        let mut depth = 0_usize;
        for (position, byte) in text.iter().enumerate() {
            match byte {
                b'(' => depth += 1,
                b')' => {
                    depth = match depth.checked_sub(1) {
                        Some(depth) => depth,
                        None => return range,
                    };
                    if depth == 0 && position + 1 != text.len() {
                        return range;
                    }
                }
                _ => {}
            }
        }
        if depth != 0 {
            return range;
        }
        let inner = &text[1..text.len() - 1];
        let leading = inner
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count();
        let trailing = inner[leading..]
            .iter()
            .rev()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count();
        range = (range.0 + 1 + leading, range.1 - 1 - trailing);
    }
}

/// Attaches every call resolution to the node whose byte range is exactly
/// the call's range (without enclosing parentheses), when exactly one
/// call-site node has that range, and
/// locates the definitions it reaches: the function or closure node with
/// the smallest range containing the reached definition's name.
///
/// Refused when the graph does not carry the source text the facts
/// describe.
pub fn join_call_resolutions(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<ResolutionJoin, JoinRefusal> {
    let source = checked_source(cpg, facts.unit())?;
    let calls = facts.calls();
    let site_range =
        |call: &CallResolutionFact| without_parentheses(source, (call.call_start, call.call_end));
    let sites = nodes_by_unique_range(
        calls.iter().map(site_range).collect(),
        &nodes_with_ranges(cpg, is_call_site),
    );
    let definitions = nodes_with_ranges(cpg, |kind| {
        matches!(
            kind,
            CpgNodeKind::Function { .. } | CpgNodeKind::Lambda { .. }
        )
    });
    let mut matched = Vec::with_capacity(calls.len());
    let mut candidate_nodes = Vec::with_capacity(facts.call_candidates().len());
    let mut compiler_only = Vec::new();
    for (fact, call) in calls.iter().enumerate() {
        let site = sites
            .binary_search_by_key(&site_range(call), |&(key, _)| key)
            .ok()
            .map(|position| sites[position].1);
        let Some(site) = site else {
            compiler_only.push(fact);
            continue;
        };
        let first_candidate = candidate_nodes.len();
        candidate_nodes.extend(facts.candidates_of(call).iter().filter_map(|candidate| {
            enclosing_definition(&definitions, (candidate.target_start, candidate.target_end))
        }));
        matched.push(ResolvedCall {
            call: site,
            fact,
            target: call
                .target
                .and_then(|range| enclosing_definition(&definitions, range)),
            first_candidate,
            candidate_count: candidate_nodes.len() - first_candidate,
        });
    }
    matched.sort_unstable();
    Ok(ResolutionJoin {
        unit: facts.unit().clone(),
        matched,
        candidate_nodes,
        compiler_only,
    })
}

/// The result of attaching variable type facts to the graph.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LocalTypeJoin {
    unit: FactUnit,
    matched: Vec<(NodeId, usize)>,
    compiler_only: Vec<usize>,
}

impl LocalTypeJoin {
    /// Identity of the compilation whose facts were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Every attached fact as (name node of the binding, index in
    /// [`RustUseFacts::local_types`]), ordered by node and then fact.
    #[must_use]
    pub fn matched(&self) -> &[(NodeId, usize)] {
        &self.matched
    }

    /// The facts attached to the binding at `variable`: one for each body
    /// in which the compiler treats it as a user variable. That is one
    /// body for every binding the fixture exercises, but the compiler
    /// does not promise it, so the answer is a slice.
    #[must_use]
    pub fn types_of(&self, variable: NodeId) -> &[(NodeId, usize)] {
        let start = self.matched.partition_point(|&(node, _)| node < variable);
        let end = self.matched.partition_point(|&(node, _)| node <= variable);
        &self.matched[start..end]
    }

    /// Indices of facts whose binding range matched no single identifier
    /// node.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }
}

/// Whether a node is the name of a binding: an identifier, or the `self`
/// of a method's receiver parameter (which the Rust frontend records as an
/// unclassified node of syntax kind `self`).
pub(super) fn is_binding_name(kind: &CpgNodeKind) -> bool {
    match kind {
        CpgNodeKind::Identifier { .. } => true,
        CpgNodeKind::Unknown { kind } => &**kind == "self",
        _ => false,
    }
}

/// Attaches every variable type fact to the binding-name node whose byte
/// range is exactly the variable's binding range, when exactly one such
/// node has that range.
///
/// Refused when the graph does not carry the source text the facts
/// describe.
pub fn join_local_types(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<LocalTypeJoin, JoinRefusal> {
    checked_source(cpg, facts.unit())?;
    let types = facts.local_types();
    let variables = nodes_by_unique_range(
        types
            .iter()
            .map(|local| (local.declaration_start, local.declaration_end))
            .collect(),
        &nodes_with_ranges(cpg, is_binding_name),
    );
    let mut matched = Vec::with_capacity(types.len());
    let mut compiler_only = Vec::new();
    for (fact, local) in types.iter().enumerate() {
        match variables.binary_search_by_key(
            &(local.declaration_start, local.declaration_end),
            |&(key, _)| key,
        ) {
            Ok(position) => matched.push((variables[position].1, fact)),
            Err(_) => compiler_only.push(fact),
        }
    }
    matched.sort_unstable();
    Ok(LocalTypeJoin {
        unit: facts.unit().clone(),
        matched,
        compiler_only,
    })
}

/// A variable that is in scope across a suspension and whose type is not
/// `Send`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct NotSendAcrossSuspension {
    /// Index of the suspension in [`RustUseFacts::suspensions`].
    pub suspension: usize,
    /// Identifier node of the variable's binding.
    pub declaration: NodeId,
    /// Index of the variable's type fact in [`RustUseFacts::local_types`].
    pub local_type: usize,
}

/// Whether a `Send` answer is reported by [`not_send_across_suspensions`]:
/// only a definite "does not hold". An undecided type is never reported.
#[must_use]
pub const fn withholds_send(send: TypeProperty) -> bool {
    matches!(send, TypeProperty::DoesNotHold)
}

/// Lists the variables of `scopes` whose type, in the suspending body, is
/// not `Send`, ordered by suspension and then declaration node.
///
/// A future that keeps such a variable across an `.await` is itself not
/// `Send`, so it cannot be spawned on a multi-threaded executor. `scopes`
/// is the result of
/// [`variables_in_scope_across_suspensions`](super::variables_in_scope_across_suspensions),
/// which lists variables in scope, including ones whose value was already
/// moved out; this list inherits that bound.
///
/// Refused with [`JoinRefusal::SourceMismatch`] when `types` was not
/// joined from the same compilation as `facts`.
pub fn not_send_across_suspensions(
    scopes: &[ScopeAcrossSuspension],
    types: &LocalTypeJoin,
    facts: &RustUseFacts,
) -> Result<Vec<NotSendAcrossSuspension>, JoinRefusal> {
    not_send_among(
        scopes
            .iter()
            .map(|scope| (scope.suspension, scope.declaration)),
        types,
        facts,
    )
}

/// The `(suspension, binding)` pairs of `kept` whose binding has, in the
/// suspending body, a type that is not `Send`, ordered by suspension and
/// then declaration node.
pub(super) fn not_send_among(
    kept: impl IntoIterator<Item = (usize, NodeId)>,
    types: &LocalTypeJoin,
    facts: &RustUseFacts,
) -> Result<Vec<NotSendAcrossSuspension>, JoinRefusal> {
    if types.unit() != facts.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let suspensions = facts.suspensions();
    let local_types = facts.local_types();
    let mut found = Vec::new();
    for (suspension, declaration) in kept {
        let Some(point) = suspensions.get(suspension) else {
            continue;
        };
        for &(_, fact) in types.types_of(declaration) {
            let local = &local_types[fact];
            if local.body == point.body && withholds_send(local.send) {
                found.push(NotSendAcrossSuspension {
                    suspension,
                    declaration,
                    local_type: fact,
                });
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}
