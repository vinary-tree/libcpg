//! Compiler storage and drop events, grouped by source variable.
//!
//! Syntax shows where a variable is declared. It does not show where the
//! compiler ends the variable's storage or drops its value: that depends on
//! scopes, temporaries and unwinding. A place-use fact file carries those
//! points as **place events**; [`join_variable_lifetimes`] attaches them to
//! the identifier node of the variable's binding.
//!
//! A drop event comes from MIR before drop elaboration. It means "the
//! variable is dropped here if it still holds a value"; a value moved out
//! earlier is not dropped. Modelled in `formal/rocq/RustFactsLifetimes.v`
//! (invariants L0 to L3).

use libcpg_rust_fact_wire::events::{
    PlaceEvent, EVENT_DROP, EVENT_STORAGE_DEAD, EVENT_STORAGE_LIVE,
};

use crate::graph::{CodePropertyGraph, CpgNodeKind, NodeId};

use super::{match_by_unique_key, FactUnit, JoinRefusal, RustUseFacts};

/// What happens to a variable at an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum PlaceEventKind {
    /// The variable's storage becomes live.
    StorageLive,
    /// The variable's storage is dead from here.
    StorageDead,
    /// The variable is dropped here if it still holds a value.
    Drop,
}

/// One compiler storage or drop event of a source variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct PlaceEventFact {
    /// Index of the function body in the fact file.
    pub body: u32,
    /// Basic block of the event.
    pub basic_block: u32,
    /// Position in the block (a drop is at the terminator's position).
    pub position: u32,
    /// Compiler local of the variable.
    pub local: u32,
    /// What happens.
    pub kind: PlaceEventKind,
    /// Whether the event is reached only while unwinding from a panic.
    pub on_unwind: bool,
    /// First byte of the event's span in the source text.
    pub start_byte: usize,
    /// One past the last byte of the event's span.
    pub end_byte: usize,
    /// First byte of the variable's binding.
    pub declaration_start: usize,
    /// One past the last byte of the variable's binding.
    pub declaration_end: usize,
}

/// Converts one decoded event into a typed fact, or `None` when a field is
/// outside the registry or a range is not inside the source text.
#[must_use]
pub fn admit_place_event(
    event: &PlaceEvent,
    source_bytes: usize,
    bodies: usize,
) -> Option<PlaceEventFact> {
    let kind = match event.kind {
        EVENT_STORAGE_LIVE => PlaceEventKind::StorageLive,
        EVENT_STORAGE_DEAD => PlaceEventKind::StorageDead,
        EVENT_DROP => PlaceEventKind::Drop,
        _ => return None,
    };
    let on_unwind = match event.cleanup {
        0 => false,
        1 => true,
        _ => return None,
    };
    let range = |start: u64, end: u64| {
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        (start < end && end <= source_bytes).then_some((start, end))
    };
    let (start_byte, end_byte) = range(event.start_byte, event.end_byte)?;
    let (declaration_start, declaration_end) =
        range(event.declaration_start, event.declaration_end)?;
    ((event.body as usize) < bodies).then_some(PlaceEventFact {
        body: event.body,
        basic_block: event.basic_block,
        position: event.position,
        local: event.local,
        kind,
        on_unwind,
        start_byte,
        end_byte,
        declaration_start,
        declaration_end,
    })
}

/// The compiler's storage and drop points of one source variable.
///
/// Each list holds indices into [`RustUseFacts::events`], in fact order.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct VariableLifetime {
    /// Identifier node of the variable's binding.
    pub declaration: NodeId,
    /// Where storage becomes live.
    pub storage_live: Vec<usize>,
    /// Where storage ends.
    pub storage_dead: Vec<usize>,
    /// Drops on ordinary paths.
    pub drops: Vec<usize>,
    /// Drops reached only while unwinding.
    pub unwind_drops: Vec<usize>,
}

impl VariableLifetime {
    /// Whether the compiler emits any drop for the variable: its type needs
    /// dropping.
    #[must_use]
    pub fn needs_drop(&self) -> bool {
        !self.drops.is_empty() || !self.unwind_drops.is_empty()
    }

    /// The number of events attached to the variable.
    #[must_use]
    pub fn event_count(&self) -> usize {
        self.storage_live.len()
            + self.storage_dead.len()
            + self.drops.len()
            + self.unwind_drops.len()
    }
}

/// The result of attaching place events to variable bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LifetimeJoin {
    unit: FactUnit,
    lifetimes: Vec<VariableLifetime>,
    compiler_only: Vec<usize>,
}

impl LifetimeJoin {
    /// Identity of the compilation whose facts were joined.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// One entry per matched variable, ordered by declaration node.
    #[must_use]
    pub fn lifetimes(&self) -> &[VariableLifetime] {
        &self.lifetimes
    }

    /// The lifetime of the variable bound at `declaration`, if matched.
    #[must_use]
    pub fn lifetime_of(&self, declaration: NodeId) -> Option<&VariableLifetime> {
        self.lifetimes
            .binary_search_by_key(&declaration, |lifetime| lifetime.declaration)
            .ok()
            .map(|index| &self.lifetimes[index])
    }

    /// Indices of events whose binding matched no single identifier node.
    #[must_use]
    pub fn compiler_only(&self) -> &[usize] {
        &self.compiler_only
    }
}

/// Places each event in the list of its kind. An event belongs to exactly
/// one list.
pub fn group_event(lifetime: &mut VariableLifetime, index: usize, event: &PlaceEventFact) {
    let list = match (event.kind, event.on_unwind) {
        (PlaceEventKind::StorageLive, _) => &mut lifetime.storage_live,
        (PlaceEventKind::StorageDead, _) => &mut lifetime.storage_dead,
        (PlaceEventKind::Drop, false) => &mut lifetime.drops,
        (PlaceEventKind::Drop, true) => &mut lifetime.unwind_drops,
    };
    list.push(index);
}

/// Attaches every place event to the identifier node whose byte range is
/// exactly the event's binding range, when one identifier has that range.
///
/// Refused when the graph does not carry the source text the facts
/// describe.
pub fn join_variable_lifetimes(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<LifetimeJoin, JoinRefusal> {
    let source = cpg
        .source_code()
        .ok_or(JoinRefusal::SourceUnavailable)?
        .as_bytes();
    if !facts.unit().describes_source(source) {
        return Err(JoinRefusal::SourceMismatch);
    }
    let events = facts.events();
    // Distinct binding ranges, in order.
    let mut bindings: Vec<(usize, usize)> = events
        .iter()
        .map(|event| (event.declaration_start, event.declaration_end))
        .collect();
    bindings.sort_unstable();
    bindings.dedup();
    let identifiers: Vec<(NodeId, (usize, usize))> = cpg
        .nodes()
        .filter(|node| matches!(node.kind, CpgNodeKind::Identifier { .. }))
        .map(|node| {
            (
                node.id,
                (node.range.start as usize, node.range.end as usize),
            )
        })
        .collect();
    let identifier_keys: Vec<(usize, usize)> = identifiers.iter().map(|&(_, key)| key).collect();
    // binding range -> declaration node, for ranges with one identifier.
    let mut declared: Vec<((usize, usize), NodeId)> =
        match_by_unique_key(&bindings, &identifier_keys)
            .into_iter()
            .map(|(binding, identifier)| (bindings[binding], identifiers[identifier].0))
            .collect();
    declared.sort_unstable();
    let mut lifetimes: Vec<VariableLifetime> = declared
        .iter()
        .map(|&(_, declaration)| VariableLifetime {
            declaration,
            storage_live: Vec::new(),
            storage_dead: Vec::new(),
            drops: Vec::new(),
            unwind_drops: Vec::new(),
        })
        .collect();
    let mut compiler_only = Vec::new();
    for (index, event) in events.iter().enumerate() {
        let binding = (event.declaration_start, event.declaration_end);
        match declared.binary_search_by_key(&binding, |&(key, _)| key) {
            Ok(position) => group_event(&mut lifetimes[position], index, event),
            Err(_) => compiler_only.push(index),
        }
    }
    lifetimes.sort_unstable_by_key(|lifetime| lifetime.declaration);
    Ok(LifetimeJoin {
        unit: facts.unit().clone(),
        lifetimes,
        compiler_only,
    })
}
