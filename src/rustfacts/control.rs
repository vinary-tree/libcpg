//! Compiler control-flow facts: ingestion, body join and a per-function summary.
//!
//! The driver's control profile records, for every function body it compiled,
//! the basic blocks of the compiler's control-flow graph and how each block
//! ends (its *terminator*): a call, a branch, a return, an assertion, and
//! whether a panic at that point unwinds into cleanup code or leaves the
//! function. None of that is visible in syntax: whether `a + b` can panic, or
//! whether a call can unwind, is decided by the compiler and the build's
//! panic strategy.
//!
//! Three steps mirror the site-fact pipeline:
//!
//! 1. [`ingest_published_control`] reads a control fact file. It is the only
//!    constructor of [`RustControlFacts`] and requires an accepted receipt,
//!    a canonical decode, and typed rows.
//! 2. [`join_bodies`] pairs each compiler body with the graph's function node
//!    by exact byte range, with the same two-sided uniqueness rule as the
//!    site join (`formal/rocq/RustFactsSiteJoin.v`).
//! 3. [`control_summary`] condenses the terminators of the body matched to a
//!    function. A function with no matched body has no summary, never a
//!    default "cannot unwind". The summary is modelled in
//!    `formal/rocq/RustFactsControlSummary.v` (invariants K0 to K5).

use std::sync::Arc;

use libcpg_rust_fact_wire::control::{self, ControlArtifact};
use libcpg_rust_fact_wire::receipt;
use libcpg_rust_fact_wire::TrustedSource;

use crate::graph::{CodePropertyGraph, NodeId};

use super::{match_by_unique_key, FactUnit, JoinRefusal, RustFactError};

pub use libcpg_rust_fact_wire::control::ControlLimits as ControlWireLimits;

/// What a panic does at a terminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum UnwindAction {
    /// The terminator cannot unwind.
    NotApplicable,
    /// An unwind continues out of the function.
    Continue,
    /// The compiler marked unwinding here unreachable.
    Unreachable,
    /// An unwind here aborts the process (foreign-ABI boundary).
    TerminateAbi,
    /// An unwind here aborts the process (already in cleanup).
    TerminateInCleanup,
    /// An unwind enters a cleanup block of the same function.
    Cleanup,
}

/// How a call terminator names its callee.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum CallClass {
    /// The terminator is not a call.
    NotACall,
    /// A call of a function named at the call site.
    Declared,
    /// A call through a function pointer or other value.
    Indirect,
    /// A call whose callee operand the driver could not classify.
    Unknown,
}

/// How one basic block ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct TerminatorFact {
    /// Basic block the terminator ends.
    pub block: u32,
    /// Pinned terminator kind, 1 to 15 (3 is UnwindResume, 8 is Call).
    pub kind: u16,
    /// What a panic does here.
    pub unwind: UnwindAction,
    /// How the callee is named, for a call.
    pub call: CallClass,
    /// Byte range of the terminator's expression in the source text, when
    /// the compiler reported an exact span in the local source file.
    pub range: Option<(usize, usize)>,
}

/// Control facts for one compiled function body.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct BodyControl {
    /// Per-unit opaque hash of the body's definition path.
    pub definition_hash: [u8; 16],
    /// Bounded human-readable name, for diagnostics only.
    pub diagnostic_name: Arc<str>,
    /// Byte range of the body's root scope in the source text, when the
    /// compiler reported an exact local span for it.
    pub root_range: Option<(usize, usize)>,
    /// Number of basic blocks, including cleanup blocks.
    pub blocks: usize,
    /// Number of cleanup blocks (reached only while unwinding).
    pub cleanup_blocks: usize,
    /// One terminator per basic block, in block order.
    pub terminators: Vec<TerminatorFact>,
}

/// What the caller requires of a control fact file.
#[derive(Debug, Clone, Copy)]
pub struct ControlIngestPolicy {
    /// SHA-256 of the driver executable the caller ran.
    pub expected_worker_sha256: [u8; 32],
    /// Admission bounds for the wire bytes, source text and every row table.
    pub limits: ControlWireLimits,
}

/// Verified compiler control facts for one exact source text.
///
/// The fields are private and [`ingest_published_control`] is the only
/// constructor.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RustControlFacts {
    unit: FactUnit,
    bodies: Vec<BodyControl>,
}

impl RustControlFacts {
    /// Identity of the compilation these facts describe.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// The compiled function bodies, in canonical wire order.
    #[must_use]
    pub fn bodies(&self) -> &[BodyControl] {
        &self.bodies
    }
}

fn typed_terminator(
    row: &control::Terminator,
    range: Option<(usize, usize)>,
) -> Option<TerminatorFact> {
    let unwind = match row.unwind_action {
        0 => UnwindAction::NotApplicable,
        1 => UnwindAction::Continue,
        2 => UnwindAction::Unreachable,
        3 => UnwindAction::TerminateAbi,
        4 => UnwindAction::TerminateInCleanup,
        5 => UnwindAction::Cleanup,
        _ => return None,
    };
    let call = match row.call_class {
        0 => CallClass::NotACall,
        1 => CallClass::Declared,
        2 => CallClass::Indirect,
        3 => CallClass::Unknown,
        _ => return None,
    };
    (1..=15).contains(&row.kind).then_some(TerminatorFact {
        block: row.block,
        kind: row.kind,
        unwind,
        call,
        range,
    })
}

const SCOPE_OWNER: u8 = 1;
const TERMINATOR_OWNER: u8 = 4;

/// The exact local byte range of a body's root scope, if the compiler
/// reported one inside the source text.
fn root_range(
    artifact: &ControlArtifact,
    body: u32,
    source_bytes: usize,
) -> Option<(usize, usize)> {
    owner_range(artifact, body, SCOPE_OWNER, 0, source_bytes)
}

/// The exact local byte range the compiler reported for one span owner
/// (a scope or a block's terminator), if it lies inside the source text.
fn owner_range(
    artifact: &ControlArtifact,
    body: u32,
    owner_kind: u8,
    primary: u32,
    source_bytes: usize,
) -> Option<(usize, usize)> {
    const EXACT_ROOT_LOCAL: u8 = 1;
    let mut frames = artifact.span_frames.iter().filter(|frame| {
        frame.body == body
            && frame.owner_kind == owner_kind
            && frame.primary == primary
            && frame.depth == 0
    });
    let frame = frames.next()?;
    if frames.next().is_some() || frame.span_state != EXACT_ROOT_LOCAL {
        return None;
    }
    let start = usize::try_from(frame.start).ok()?;
    let end = usize::try_from(frame.end).ok()?;
    (start < end && end <= source_bytes).then_some((start, end))
}

/// Reads a published control fact file for `source`.
///
/// `path_label` is the label the driver recorded: the canonical absolute
/// path of the file it compiled. Returns the facts when the receipt, the
/// canonical decoding and every terminator row are accepted, and the first
/// refusal otherwise.
pub fn ingest_published_control(
    file: &[u8],
    source: &[u8],
    path_label: &str,
    policy: &ControlIngestPolicy,
) -> Result<RustControlFacts, RustFactError> {
    let limits = &policy.limits;
    if source.len() > limits.base.total_source_bytes || path_label.len() > limits.base.label_bytes {
        return Err(RustFactError::SourceLimit);
    }
    let checked = receipt::check_receipt(
        file,
        source,
        policy.expected_worker_sha256,
        limits.base.artifact_bytes,
    )
    .map_err(RustFactError::Receipt)?;
    let mut source_copy = Vec::new();
    source_copy
        .try_reserve_exact(source.len())
        .map_err(|_| RustFactError::Allocation)?;
    source_copy.extend_from_slice(source);
    let trusted = TrustedSource {
        path_label: path_label.to_owned(),
        bytes: source_copy,
    };
    let artifact = control::decode(checked.wire, core::slice::from_ref(&trusted), limits)
        .map_err(RustFactError::Decode)?;

    let mut bodies = Vec::new();
    bodies
        .try_reserve_exact(artifact.base.bodies.len())
        .map_err(|_| RustFactError::Allocation)?;
    for (index, body) in artifact.base.bodies.iter().enumerate() {
        let id = u32::try_from(index).map_err(|_| RustFactError::ControlRow)?;
        bodies.push(BodyControl {
            definition_hash: body.opaque_def_path_hash,
            diagnostic_name: Arc::from(body.diagnostic_name.as_str()),
            root_range: root_range(&artifact, id, source.len()),
            blocks: 0,
            cleanup_blocks: 0,
            terminators: Vec::new(),
        });
    }
    for block in &artifact.blocks {
        let body = bodies
            .get_mut(block.body as usize)
            .ok_or(RustFactError::ControlRow)?;
        body.blocks += 1;
        body.cleanup_blocks += usize::from(block.is_cleanup);
    }
    for row in &artifact.terminators {
        let range = owner_range(
            &artifact,
            row.body,
            TERMINATOR_OWNER,
            row.block,
            source.len(),
        );
        let fact = typed_terminator(row, range).ok_or(RustFactError::ControlRow)?;
        bodies
            .get_mut(row.body as usize)
            .ok_or(RustFactError::ControlRow)?
            .terminators
            .push(fact);
    }
    for body in &mut bodies {
        body.terminators.sort_unstable();
    }
    Ok(RustControlFacts {
        unit: FactUnit {
            unit_identity: checked.unit_identity,
            source_sha256: checked.source_sha256,
            source_bytes: source.len(),
            worker_sha256: checked.worker_sha256,
            wire_sha256: checked.wire_sha256,
            path_label: Arc::from(path_label),
            schema_minor: artifact.base.minor,
        },
        bodies,
    })
}

/// The result of pairing compiler bodies with graph function nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct BodyJoin {
    unit: FactUnit,
    matched: Vec<(usize, NodeId)>,
    by_function: Vec<(NodeId, usize)>,
    compiler_only: Vec<usize>,
    source_only: Vec<NodeId>,
}

impl BodyJoin {
    /// Identity of the compilation whose bodies were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// `(body index, function node)` pairs, in body order.
    #[must_use]
    pub fn matched(&self) -> &[(usize, NodeId)] {
        &self.matched
    }

    /// Bodies paired with no function: no exact local range, or a range that
    /// is repeated or names no single function.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }

    /// Function nodes paired with no body.
    #[must_use]
    pub fn source_only(&self) -> &[NodeId] {
        &self.source_only
    }

    /// Index of the body matched to `function`, if any.
    #[must_use]
    pub fn body_of(&self, function: NodeId) -> Option<usize> {
        self.by_function
            .binary_search_by_key(&function, |&(node, _)| node)
            .ok()
            .map(|index| self.by_function[index].1)
    }
}

/// Pairs each compiler body with the graph function node that has exactly
/// the same byte range, when that range occurs once on each side.
///
/// Refused when the graph does not carry the source text the facts describe.
pub fn join_bodies(
    cpg: &CodePropertyGraph,
    facts: &RustControlFacts,
) -> Result<BodyJoin, JoinRefusal> {
    let source = cpg.source_code().ok_or(JoinRefusal::SourceUnavailable)?;
    if !facts.unit().describes_source(source.as_bytes()) {
        return Err(JoinRefusal::SourceMismatch);
    }
    let mut functions: Vec<NodeId> = cpg.functions().map(|node| node.id).collect();
    functions.sort_unstable();
    let function_keys: Vec<(usize, usize)> = functions
        .iter()
        .map(|&function| {
            cpg.node(function).map_or((usize::MAX, usize::MAX), |node| {
                (node.range.start as usize, node.range.end as usize)
            })
        })
        .collect();
    // Bodies without an exact local range take part with a key no function
    // can have, so they stay unmatched.
    let located: Vec<usize> = (0..facts.bodies().len())
        .filter(|&body| facts.bodies()[body].root_range.is_some())
        .collect();
    let body_keys: Vec<(usize, usize)> = located
        .iter()
        .filter_map(|&body| facts.bodies()[body].root_range)
        .collect();

    let mut matched = Vec::with_capacity(located.len().min(functions.len()));
    let mut body_matched = vec![false; facts.bodies().len()];
    let mut function_matched = vec![false; functions.len()];
    for (body_position, function_position) in match_by_unique_key(&body_keys, &function_keys) {
        let body = located[body_position];
        body_matched[body] = true;
        function_matched[function_position] = true;
        matched.push((body, functions[function_position]));
    }
    let mut by_function: Vec<_> = matched
        .iter()
        .map(|&(body, function)| (function, body))
        .collect();
    by_function.sort_unstable();
    Ok(BodyJoin {
        unit: facts.unit().clone(),
        matched,
        by_function,
        compiler_only: (0..facts.bodies().len())
            .filter(|&body| !body_matched[body])
            .collect(),
        source_only: functions
            .iter()
            .zip(&function_matched)
            .filter_map(|(&function, &paired)| (!paired).then_some(function))
            .collect(),
    })
}

/// What the compiler observed about how one function's blocks end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct TerminatorSummary {
    /// Terminators at which a panic enters a cleanup block of this function.
    pub cleanup_unwinds: usize,
    /// Terminators at which an unwind leaves this function.
    pub escaping_unwinds: usize,
    /// Calls of a function named at the call site.
    pub declared_calls: usize,
    /// Calls through a function pointer or other value.
    pub indirect_calls: usize,
    /// Calls whose callee could not be classified.
    pub unknown_calls: usize,
    /// Terminators that are not calls.
    pub not_calls: usize,
}

impl TerminatorSummary {
    /// Whether any terminator can unwind, in this build.
    #[must_use]
    pub fn may_unwind(&self) -> bool {
        self.cleanup_unwinds + self.escaping_unwinds > 0
    }
}

/// Counts the terminators of one body by unwind behaviour and call class.
#[must_use]
pub fn summarize_terminators(terminators: &[TerminatorFact]) -> TerminatorSummary {
    const UNWIND_RESUME: u16 = 3;
    let mut summary = TerminatorSummary {
        cleanup_unwinds: 0,
        escaping_unwinds: 0,
        declared_calls: 0,
        indirect_calls: 0,
        unknown_calls: 0,
        not_calls: 0,
    };
    for terminator in terminators {
        if terminator.unwind == UnwindAction::Cleanup {
            summary.cleanup_unwinds += 1;
        }
        if terminator.unwind == UnwindAction::Continue || terminator.kind == UNWIND_RESUME {
            summary.escaping_unwinds += 1;
        }
        match terminator.call {
            CallClass::NotACall => summary.not_calls += 1,
            CallClass::Declared => summary.declared_calls += 1,
            CallClass::Indirect => summary.indirect_calls += 1,
            CallClass::Unknown => summary.unknown_calls += 1,
        }
    }
    summary
}

/// A function's control summary for one compilation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FunctionControlSummary {
    /// The compilation this summary is valid for.
    pub unit: FactUnit,
    /// Function node the summary belongs to.
    pub function: NodeId,
    /// Number of basic blocks, including cleanup blocks.
    pub blocks: usize,
    /// Number of cleanup blocks.
    pub cleanup_blocks: usize,
    /// Terminator counts.
    pub terminators: TerminatorSummary,
}

/// The compiler's control summary for `function`, or `None` when no body
/// was matched to it or `join` was computed from other facts.
#[must_use]
pub fn control_summary(
    facts: &RustControlFacts,
    join: &BodyJoin,
    function: NodeId,
) -> Option<FunctionControlSummary> {
    if join.unit() != facts.unit() {
        return None;
    }
    let body = facts.bodies().get(join.body_of(function)?)?;
    Some(FunctionControlSummary {
        unit: facts.unit().clone(),
        function,
        blocks: body.blocks,
        cleanup_blocks: body.cleanup_blocks,
        terminators: summarize_terminators(&body.terminators),
    })
}

/// What the compiler observed at one call in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CallFact {
    /// Graph node of the call expression.
    pub call: NodeId,
    /// Index of the compiler body that contains the call.
    pub body: usize,
    /// Basic block the call terminates.
    pub block: u32,
    /// How the callee is named.
    pub class: CallClass,
    /// What a panic in the callee does at this call.
    pub unwind: UnwindAction,
}

/// The result of pairing compiler call terminators with graph call nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CallJoin {
    unit: FactUnit,
    matched: Vec<CallFact>,
    compiler_only: usize,
    source_only: Vec<NodeId>,
}

impl CallJoin {
    /// Identity of the compilation whose calls were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// Paired calls, ordered by graph node.
    #[must_use]
    pub fn matched(&self) -> &[CallFact] {
        &self.matched
    }

    /// Number of compiler call terminators paired with no graph call: no
    /// exact local span, or a range that is repeated or names no single call.
    #[must_use]
    pub fn compiler_only(&self) -> usize {
        self.compiler_only
    }

    /// Graph call nodes paired with no compiler call terminator.
    #[must_use]
    pub fn source_only(&self) -> &[NodeId] {
        &self.source_only
    }

    /// What the compiler observed at the graph call node `call`, if paired.
    #[must_use]
    pub fn fact_at(&self, call: NodeId) -> Option<&CallFact> {
        self.matched
            .binary_search_by_key(&call, |fact| fact.call)
            .ok()
            .map(|index| &self.matched[index])
    }
}

/// Pairs each compiler call terminator with the graph call node that has
/// exactly the same byte range, when that range occurs once on each side.
///
/// A call written by a macro, or lowered from an operator, has no exact
/// local span or no call node, and stays unpaired. Refused when the graph
/// does not carry the source text the facts describe.
pub fn join_calls(
    cpg: &CodePropertyGraph,
    facts: &RustControlFacts,
) -> Result<CallJoin, JoinRefusal> {
    let source = cpg.source_code().ok_or(JoinRefusal::SourceUnavailable)?;
    if !facts.unit().describes_source(source.as_bytes()) {
        return Err(JoinRefusal::SourceMismatch);
    }
    let mut calls: Vec<NodeId> = cpg
        .nodes()
        .filter(|node| matches!(node.kind, crate::graph::CpgNodeKind::Call { .. }))
        .map(|node| node.id)
        .collect();
    calls.sort_unstable();
    let call_keys: Vec<(usize, usize)> = calls
        .iter()
        .map(|&call| {
            cpg.node(call).map_or((usize::MAX, usize::MAX), |node| {
                (node.range.start as usize, node.range.end as usize)
            })
        })
        .collect();
    let mut terminators = Vec::new();
    let mut unlocated = 0;
    for (body, control) in facts.bodies().iter().enumerate() {
        for terminator in &control.terminators {
            if terminator.call == CallClass::NotACall {
                continue;
            }
            match terminator.range {
                Some(range) => terminators.push((range, body, *terminator)),
                None => unlocated += 1,
            }
        }
    }
    let terminator_keys: Vec<(usize, usize)> =
        terminators.iter().map(|&(range, _, _)| range).collect();
    let pairs = match_by_unique_key(&terminator_keys, &call_keys);
    let mut call_matched = vec![false; calls.len()];
    let mut matched = Vec::with_capacity(pairs.len());
    for &(terminator_position, call_position) in &pairs {
        let (_, body, terminator) = terminators[terminator_position];
        call_matched[call_position] = true;
        matched.push(CallFact {
            call: calls[call_position],
            body,
            block: terminator.block,
            class: terminator.call,
            unwind: terminator.unwind,
        });
    }
    matched.sort_unstable();
    Ok(CallJoin {
        unit: facts.unit().clone(),
        compiler_only: unlocated + terminators.len() - pairs.len(),
        matched,
        source_only: calls
            .iter()
            .zip(&call_matched)
            .filter_map(|(&call, &paired)| (!paired).then_some(call))
            .collect(),
    })
}
