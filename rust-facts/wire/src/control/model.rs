//! Owned, compiler-independent rows for the required MIR-control v2 profile.
//!
//! Numeric IDs and enum discriminants are the versioned wire contract. These
//! types deliberately carry observations, not a claim that rustc produced them.

use crate::{Artifact, Limits};

/// Every v2 call supplies explicit row and byte admission bounds.
#[derive(Clone, Copy, Debug)]
pub struct ControlLimits {
    pub base: Limits,
    pub scopes: usize,
    pub blocks: usize,
    pub statements: usize,
    pub terminators: usize,
    pub edges: usize,
    pub span_frames: usize,
    pub span_depth: usize,
    pub span_label_bytes: usize,
    pub total_span_label_bytes: usize,
    pub admitted_memory_bytes: usize,
}

impl ControlLimits {
    /// Initial bounded qualification profile; callers may choose tighter caps.
    #[must_use]
    pub const fn qualification() -> Self {
        Self {
            base: Limits {
                artifact_bytes: 128 * 1024 * 1024,
                frames: 1_300_000,
                inputs: 4_096,
                sources: 1,
                bodies: 4_096,
                sites: 16_384,
                extensions: 0,
                label_bytes: 4_096,
                value_bytes: 65_536,
                extension_bytes: 0,
                total_source_bytes: 4 * 1024 * 1024,
            },
            scopes: 65_536,
            blocks: 32_768,
            statements: 262_144,
            terminators: 32_768,
            edges: 262_144,
            span_frames: 524_288,
            span_depth: 256,
            span_label_bytes: 256,
            total_span_label_bytes: 16 * 1024 * 1024,
            admitted_memory_bytes: 1024 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub body: u32,
    pub scope: u32,
    pub parent_scope: Option<u32>,
    pub inlined: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub body: u32,
    pub block: u32,
    pub statement_count: u32,
    pub is_cleanup: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub body: u32,
    pub block: u32,
    pub index: u32,
    /// Pinned StatementKind ID, 1..=12.
    pub kind: u16,
    pub source_scope: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terminator {
    pub body: u32,
    pub block: u32,
    /// Pinned TerminatorKind ID, 1..=15.
    pub kind: u16,
    /// Bits 0..4: asm fallthrough/naked/noreturn/may-unwind, drop replace.
    pub term_flags: u16,
    pub source_scope: u32,
    pub call_class: u8,
    pub unwind_action: u8,
    /// 0/1 for Assert; 2 otherwise.
    pub assert_expected: u8,
    pub switch_type: u8,
    pub switch_bits: u8,
    pub declared_fn_def_hash: [u8; 16],
    /// Independently observed non-unwind target-list cardinality.
    pub observed_target_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub body: u32,
    pub from_block: u32,
    /// For inline assembly this is semantic target_index, not input-row order.
    pub ordinal: u32,
    pub target_block: u32,
    pub role: u16,
    pub operational: bool,
    pub switch_value: [u8; 16],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpanFrame {
    pub body: u32,
    pub owner_kind: u8,
    pub span_state: u8,
    pub depth: u16,
    pub primary: u32,
    pub secondary: u32,
    pub source_id: Option<u32>,
    pub start: u64,
    pub end: u64,
    pub expansion_kind: u16,
    /// Diagnostic text only; not stable identity.
    pub label: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CountPair {
    pub visited: u64,
    pub emitted: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlLedger {
    pub body: u32,
    pub scopes: CountPair,
    pub blocks: CountPair,
    pub statements: CountPair,
    pub terminators: CountPair,
    pub edges: CountPair,
    pub span_frames: CountPair,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlArtifact {
    /// Existing v1 SOURCE/BODY/SITE semantics reused without a second codec.
    pub base: Artifact,
    pub scopes: Vec<Scope>,
    pub blocks: Vec<Block>,
    pub statements: Vec<Statement>,
    pub terminators: Vec<Terminator>,
    pub edges: Vec<Edge>,
    pub span_frames: Vec<SpanFrame>,
    pub control_ledgers: Vec<ControlLedger>,
}
