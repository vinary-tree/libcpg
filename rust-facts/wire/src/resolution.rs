//! Resolution facts: which function a call reaches, and which marker
//! traits a variable's type has.
//!
//! Source text names a method; the compiler decides which definition that
//! name reaches. `shape.area()` may be an inherent method, the method of
//! one particular `impl`, a method the trait provides, or a call through a
//! `dyn` pointer that no single definition answers. This module adds four
//! frame kinds to the place-use file ([`crate::uses`], [`crate::events`]):
//!
//! * [`CALL_TAG`] frames hold one [`CallResolution`] each (80 bytes): one
//!   call written in the source, how the compiler resolved it, and the
//!   definition it reaches when there is exactly one.
//! * [`CALL_CANDIDATE_TAG`] frames hold one [`CallCandidate`] each (48
//!   bytes): one definition a call *may* reach, for calls that are decided
//!   at run time (`dyn`) or per instantiation (a type parameter).
//! * [`LOCAL_TYPE_TAG`] frames hold one [`LocalType`] each (32 bytes):
//!   whether a variable's type is `Copy`, `Send`, `Sync`, and whether it
//!   needs dropping.
//! * [`RESOLUTION_LEDGER_TAG`] frames hold one [`crate::uses::UseLedger`]
//!   per body, counting the calls and variables the producer visited,
//!   emitted and excluded.
//!
//! Definitions are named by the compiler's 16-byte definition path hash.
//! The hash is stable for one compiler version and one crate identity; it
//! is not a cross-version type identity. A definition written in the
//! admitted source file also carries the byte range of its name, which is
//! what a consumer joins on.
//!
//! The rules are modelled in `formal/rocq/RustFactsResolutionWire.v`
//! (invariants V0 to V7); the byte layout is documented in
//! `docs/use-v1.md`.

use crate::uses::{UseLedger, check_closed_counts, pack_ledger, reserve, u32_at, u64_at};
use crate::{Error, Extension, map_id};

/// Frame tag of a call resolution.
pub const CALL_TAG: u16 = 0x8008;
/// Frame tag of a call candidate.
pub const CALL_CANDIDATE_TAG: u16 = 0x8009;
/// Frame tag of a per-body resolution ledger.
pub const RESOLUTION_LEDGER_TAG: u16 = 0x800A;
/// Frame tag of a variable's type facts.
pub const LOCAL_TYPE_TAG: u16 = 0x800B;
/// Payload size of a call resolution.
pub const CALL_BYTES: usize = 80;
/// Payload size of a call candidate.
pub const CALL_CANDIDATE_BYTES: usize = 48;
/// Payload size of a variable's type facts.
pub const LOCAL_TYPE_BYTES: usize = 32;

/// The callee is a free function or an inherent method: the name written
/// is the definition reached.
pub const CALL_STATIC: u8 = 1;
/// A trait method, resolved to the method one `impl` defines.
pub const CALL_TRAIT_IMPL: u8 = 2;
/// A trait method, resolved to the body the trait itself provides,
/// because the selected `impl` does not override it.
pub const CALL_TRAIT_PROVIDED: u8 = 3;
/// A trait method called through a `dyn` pointer: decided at run time.
pub const CALL_VIRTUAL: u8 = 4;
/// A trait method whose receiver type is a type parameter (or is otherwise
/// satisfied by a `where` clause): decided per instantiation.
pub const CALL_GENERIC: u8 = 5;
/// A trait method the compiler implements itself (calling a closure
/// through `Fn`, cloning a tuple, and the like), or a compiler intrinsic.
pub const CALL_BUILTIN: u8 = 6;
/// The callee is a value (a function pointer or a closure called
/// directly), not a named definition.
pub const CALL_INDIRECT: u8 = 7;
/// The compiler could not select an implementation in the calling body's
/// environment.
pub const CALL_UNRESOLVED: u8 = 8;

/// The name written at the call is a trait's method.
pub const FLAG_TRAIT_METHOD: u8 = 1;
/// The definition reached is written in the admitted source file, and the
/// row carries the range of its name.
pub const FLAG_TARGET_IN_SOURCE: u8 = 2;
/// The candidate rows of this call are every implementation of the trait
/// method the compiler can see. Without the flag they are only those
/// written in the admitted source file.
pub const FLAG_CANDIDATES_COMPLETE: u8 = 4;

/// The property holds for the type.
pub const HOLDS: u8 = 1;
/// The property does not hold in the body's environment.
pub const DOES_NOT_HOLD: u8 = 2;
/// The property cannot be decided at the compiler phase the producer
/// reads (the type involves an `impl Trait` or async state), or the
/// compiler's answer was ambiguous.
pub const UNDECIDED: u8 = 3;

/// A definition path hash that names nothing.
pub const NO_DEFINITION: [u8; 16] = [0; 16];

/// One call written in the source and how the compiler resolved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallResolution {
    /// The body containing the call.
    pub body: u32,
    /// The basic block the call ends.
    pub basic_block: u32,
    /// The source file of the ranges.
    pub source_id: u32,
    /// How the call was resolved, [`CALL_STATIC`] to [`CALL_UNRESOLVED`].
    pub kind: u8,
    /// A set of [`FLAG_TRAIT_METHOD`], [`FLAG_TARGET_IN_SOURCE`] and
    /// [`FLAG_CANDIDATES_COMPLETE`].
    pub flags: u8,
    /// Number of candidate rows of this call.
    pub candidates: u16,
    /// The definition named at the call, or [`NO_DEFINITION`] for an
    /// indirect call.
    pub declared: [u8; 16],
    /// The one definition reached, or [`NO_DEFINITION`] when there is not
    /// exactly one.
    pub resolved: [u8; 16],
    /// First byte of the call expression.
    pub call_start: u64,
    /// One past its last byte.
    pub call_end: u64,
    /// First byte of the reached definition's name, or 0.
    pub target_start: u64,
    /// One past its last byte, or 0.
    pub target_end: u64,
}

impl CallResolution {
    /// The sort and uniqueness key: a block ends in at most one call.
    #[must_use]
    pub const fn key(&self) -> (u32, u32) {
        (self.body, self.basic_block)
    }

    /// Whether the kind names exactly one reached definition.
    #[must_use]
    pub const fn is_exact(&self) -> bool {
        matches!(
            self.kind,
            CALL_STATIC | CALL_TRAIT_IMPL | CALL_TRAIT_PROVIDED
        )
    }

    /// Whether the kind may carry candidate rows.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        matches!(self.kind, CALL_VIRTUAL | CALL_GENERIC)
    }
}

/// One definition a call may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallCandidate {
    /// The body containing the call.
    pub body: u32,
    /// The basic block the call ends.
    pub basic_block: u32,
    /// Position among the call's candidates, from 0.
    pub index: u32,
    /// The source file of the range.
    pub source_id: u32,
    /// The candidate definition.
    pub definition: [u8; 16],
    /// First byte of the candidate's name.
    pub target_start: u64,
    /// One past its last byte.
    pub target_end: u64,
}

impl CallCandidate {
    /// The sort and uniqueness key.
    #[must_use]
    pub const fn key(&self) -> (u32, u32, u32) {
        (self.body, self.basic_block, self.index)
    }
}

/// Type facts of one variable written in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalType {
    /// The body declaring the variable.
    pub body: u32,
    /// The compiler's number for the variable in that body.
    pub local: u32,
    /// The source file of the range.
    pub source_id: u32,
    /// Whether the type is `Copy`: [`HOLDS`], [`DOES_NOT_HOLD`] or
    /// [`UNDECIDED`].
    pub copy: u8,
    /// Whether the type is `Send`.
    pub send: u8,
    /// Whether the type is `Sync`.
    pub sync: u8,
    /// Whether a value of the type needs dropping.
    pub needs_drop: u8,
    /// First byte of the variable's name where it is bound.
    pub declaration_start: u64,
    /// One past its last byte.
    pub declaration_end: u64,
}

impl LocalType {
    /// The sort and uniqueness key.
    #[must_use]
    pub const fn key(&self) -> (u32, u32) {
        (self.body, self.local)
    }
}

/// The resolution rows of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolutionRows {
    /// Call rows. Decoding returns them ordered by key.
    pub calls: Vec<CallResolution>,
    /// Candidate rows. Decoding returns them ordered by key.
    pub candidates: Vec<CallCandidate>,
    /// Variable type rows. Decoding returns them ordered by key.
    pub local_types: Vec<LocalType>,
    /// One ledger per body, counting calls and variables. Decoding returns
    /// them ordered by body.
    pub ledgers: Vec<UseLedger>,
}

const fn in_source(start: u64, end: u64, source_bytes: u64) -> bool {
    start < end && end <= source_bytes
}

/// Whether `call` satisfies every per-row rule, for a file with `bodies`
/// bodies whose source text is `source_bytes` long.
pub fn validate_call(call: &CallResolution, bodies: usize, source_bytes: u64) -> Result<(), Error> {
    let trait_method = call.flags & FLAG_TRAIT_METHOD != 0;
    let target_in_source = call.flags & FLAG_TARGET_IN_SOURCE != 0;
    let complete = call.flags & FLAG_CANDIDATES_COMPLETE != 0;
    let named = call.declared != NO_DEFINITION;
    let reached = call.resolved != NO_DEFINITION;
    let kind_rules = match call.kind {
        CALL_STATIC => named && !trait_method && call.resolved == call.declared,
        CALL_TRAIT_IMPL => named && trait_method && reached && call.resolved != call.declared,
        CALL_TRAIT_PROVIDED => named && trait_method && call.resolved == call.declared,
        CALL_VIRTUAL | CALL_GENERIC => named && trait_method && !reached,
        CALL_BUILTIN | CALL_UNRESOLVED => named && !reached,
        CALL_INDIRECT => !named && !trait_method && !reached,
        _ => false,
    };
    let valid = (call.body as usize) < bodies
        && call.source_id == 0
        && call.flags & !(FLAG_TRAIT_METHOD | FLAG_TARGET_IN_SOURCE | FLAG_CANDIDATES_COMPLETE)
            == 0
        && kind_rules
        && in_source(call.call_start, call.call_end, source_bytes)
        && (call.is_open() || (call.candidates == 0 && !complete))
        && (call.is_exact() || !target_in_source)
        && if target_in_source {
            in_source(call.target_start, call.target_end, source_bytes)
        } else {
            call.target_start == 0 && call.target_end == 0
        };
    if valid {
        Ok(())
    } else {
        Err(Error::Malformed("call resolution"))
    }
}

/// Whether `candidate` satisfies every per-row rule.
pub fn validate_candidate(
    candidate: &CallCandidate,
    bodies: usize,
    source_bytes: u64,
) -> Result<(), Error> {
    if (candidate.body as usize) < bodies
        && candidate.source_id == 0
        && candidate.definition != NO_DEFINITION
        && in_source(candidate.target_start, candidate.target_end, source_bytes)
    {
        Ok(())
    } else {
        Err(Error::Malformed("call candidate"))
    }
}

/// Whether `local` satisfies every per-row rule. A `Copy` type never needs
/// dropping, so a row claiming both is refused.
pub fn validate_local_type(
    local: &LocalType,
    bodies: usize,
    source_bytes: u64,
) -> Result<(), Error> {
    let code = |value: u8| matches!(value, HOLDS..=UNDECIDED);
    if (local.body as usize) < bodies
        && local.local != u32::MAX
        && local.source_id == 0
        && code(local.copy)
        && code(local.send)
        && code(local.sync)
        && code(local.needs_drop)
        && !(local.copy == HOLDS && local.needs_drop == HOLDS)
        && in_source(local.declaration_start, local.declaration_end, source_bytes)
    {
        Ok(())
    } else {
        Err(Error::Malformed("local type"))
    }
}

/// Checks the rules that span rows: unique keys, every candidate belongs
/// to a call that may have candidates, a call's candidates are numbered
/// from 0 without gaps and match its count, and one ledger per body closes
/// over calls and variables together. All slices must be ordered.
fn check_closed(rows: &ResolutionRows, bodies: usize) -> Result<(), Error> {
    if rows
        .calls
        .windows(2)
        .any(|pair| pair[0].key() == pair[1].key())
    {
        return Err(Error::Malformed("duplicate call resolution"));
    }
    if rows
        .local_types
        .windows(2)
        .any(|pair| pair[0].key() == pair[1].key())
    {
        return Err(Error::Malformed("duplicate local type"));
    }
    // Both slices are ordered by (body, block), so one forward pass pairs
    // each call with its run of candidates.
    let mut candidates = rows.candidates.iter().peekable();
    for call in &rows.calls {
        let mut expected = 0_u32;
        while let Some(candidate) =
            candidates.next_if(|row| (row.body, row.basic_block) == call.key())
        {
            if candidate.index != expected {
                return Err(Error::Malformed("call candidate order"));
            }
            expected = expected
                .checked_add(1)
                .ok_or(Error::Malformed("call candidate order"))?;
        }
        if expected != u32::from(call.candidates) {
            return Err(Error::Malformed("call candidate count"));
        }
    }
    if candidates.next().is_some() {
        return Err(Error::Malformed("call candidate without call"));
    }
    let mut row_bodies = reserve(rows.calls.len() + rows.local_types.len())?;
    row_bodies.extend(rows.calls.iter().map(|call| call.body));
    row_bodies.extend(rows.local_types.iter().map(|local| local.body));
    row_bodies.sort_unstable();
    check_closed_counts(row_bodies.into_iter(), &rows.ledgers, bodies)
}

fn pack_call(call: &CallResolution) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(CALL_BYTES)?;
    for field in [call.body, call.basic_block, call.source_id] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&[call.kind, call.flags]);
    bytes.extend_from_slice(&call.candidates.to_le_bytes());
    bytes.extend_from_slice(&call.declared);
    bytes.extend_from_slice(&call.resolved);
    for field in [
        call.call_start,
        call.call_end,
        call.target_start,
        call.target_end,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    Ok(bytes)
}

fn hash_at(bytes: &[u8], offset: usize) -> [u8; 16] {
    let mut hash = [0_u8; 16];
    hash.copy_from_slice(&bytes[offset..offset + 16]);
    hash
}

fn unpack_call(bytes: &[u8]) -> Result<CallResolution, Error> {
    if bytes.len() != CALL_BYTES {
        return Err(Error::Malformed("call resolution frame"));
    }
    let mut candidates = [0_u8; 2];
    candidates.copy_from_slice(&bytes[14..16]);
    Ok(CallResolution {
        body: u32_at(bytes, 0),
        basic_block: u32_at(bytes, 4),
        source_id: u32_at(bytes, 8),
        kind: bytes[12],
        flags: bytes[13],
        candidates: u16::from_le_bytes(candidates),
        declared: hash_at(bytes, 16),
        resolved: hash_at(bytes, 32),
        call_start: u64_at(bytes, 48),
        call_end: u64_at(bytes, 56),
        target_start: u64_at(bytes, 64),
        target_end: u64_at(bytes, 72),
    })
}

fn pack_candidate(candidate: &CallCandidate) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(CALL_CANDIDATE_BYTES)?;
    for field in [
        candidate.body,
        candidate.basic_block,
        candidate.index,
        candidate.source_id,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&candidate.definition);
    bytes.extend_from_slice(&candidate.target_start.to_le_bytes());
    bytes.extend_from_slice(&candidate.target_end.to_le_bytes());
    Ok(bytes)
}

fn unpack_candidate(bytes: &[u8]) -> Result<CallCandidate, Error> {
    if bytes.len() != CALL_CANDIDATE_BYTES {
        return Err(Error::Malformed("call candidate frame"));
    }
    Ok(CallCandidate {
        body: u32_at(bytes, 0),
        basic_block: u32_at(bytes, 4),
        index: u32_at(bytes, 8),
        source_id: u32_at(bytes, 12),
        definition: hash_at(bytes, 16),
        target_start: u64_at(bytes, 32),
        target_end: u64_at(bytes, 40),
    })
}

fn pack_local_type(local: &LocalType) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(LOCAL_TYPE_BYTES)?;
    for field in [local.body, local.local, local.source_id] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&[local.copy, local.send, local.sync, local.needs_drop]);
    bytes.extend_from_slice(&local.declaration_start.to_le_bytes());
    bytes.extend_from_slice(&local.declaration_end.to_le_bytes());
    Ok(bytes)
}

fn unpack_local_type(bytes: &[u8]) -> Result<LocalType, Error> {
    if bytes.len() != LOCAL_TYPE_BYTES {
        return Err(Error::Malformed("local type frame"));
    }
    Ok(LocalType {
        body: u32_at(bytes, 0),
        local: u32_at(bytes, 4),
        source_id: u32_at(bytes, 8),
        copy: bytes[12],
        send: bytes[13],
        sync: bytes[14],
        needs_drop: bytes[15],
        declaration_start: u64_at(bytes, 16),
        declaration_end: u64_at(bytes, 24),
    })
}

/// The canonical frames of `rows`: body IDs mapped through `body_map`,
/// rows validated and ordered, cross-row rules checked.
///
/// `source_id` is the caller's ID of the one source file; every row must
/// name it.
pub(crate) fn frames(
    rows: &ResolutionRows,
    body_map: &[(u32, u32)],
    source_id: u32,
    bodies: usize,
    source_bytes: u64,
) -> Result<Vec<Extension>, Error> {
    let mut canonical = ResolutionRows {
        calls: reserve(rows.calls.len())?,
        candidates: reserve(rows.candidates.len())?,
        local_types: reserve(rows.local_types.len())?,
        ledgers: reserve(rows.ledgers.len())?,
    };
    for call in &rows.calls {
        if call.source_id != source_id {
            return Err(Error::Malformed("call resolution"));
        }
        let row = CallResolution {
            body: map_id(body_map, call.body)?,
            source_id: 0,
            ..*call
        };
        validate_call(&row, bodies, source_bytes)?;
        canonical.calls.push(row);
    }
    for candidate in &rows.candidates {
        if candidate.source_id != source_id {
            return Err(Error::Malformed("call candidate"));
        }
        let row = CallCandidate {
            body: map_id(body_map, candidate.body)?,
            source_id: 0,
            ..*candidate
        };
        validate_candidate(&row, bodies, source_bytes)?;
        canonical.candidates.push(row);
    }
    for local in &rows.local_types {
        if local.source_id != source_id {
            return Err(Error::Malformed("local type"));
        }
        let row = LocalType {
            body: map_id(body_map, local.body)?,
            source_id: 0,
            ..*local
        };
        validate_local_type(&row, bodies, source_bytes)?;
        canonical.local_types.push(row);
    }
    for ledger in &rows.ledgers {
        canonical.ledgers.push(UseLedger {
            body: map_id(body_map, ledger.body)?,
            ..*ledger
        });
    }
    canonical.calls.sort_unstable_by_key(CallResolution::key);
    canonical
        .candidates
        .sort_unstable_by_key(CallCandidate::key);
    canonical.local_types.sort_unstable_by_key(LocalType::key);
    canonical.ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_closed(&canonical, bodies)?;
    let mut frames = reserve(
        canonical.calls.len()
            + canonical.candidates.len()
            + canonical.local_types.len()
            + canonical.ledgers.len(),
    )?;
    for call in &canonical.calls {
        frames.push(Extension {
            tag: CALL_TAG,
            payload: pack_call(call)?,
        });
    }
    for candidate in &canonical.candidates {
        frames.push(Extension {
            tag: CALL_CANDIDATE_TAG,
            payload: pack_candidate(candidate)?,
        });
    }
    for ledger in &canonical.ledgers {
        frames.push(Extension {
            tag: RESOLUTION_LEDGER_TAG,
            payload: pack_ledger(ledger)?,
        });
    }
    for local in &canonical.local_types {
        frames.push(Extension {
            tag: LOCAL_TYPE_TAG,
            payload: pack_local_type(local)?,
        });
    }
    Ok(frames)
}

/// Adds the row of one frame to `rows`. Returns `false` when the tag is
/// not a resolution tag, so the caller can try its other kinds.
///
/// `row_limit` bounds each of the three row kinds; `body_limit` bounds the
/// ledgers.
pub(crate) fn accept(
    rows: &mut ResolutionRows,
    extension: &Extension,
    row_limit: usize,
    body_limit: usize,
) -> Result<bool, Error> {
    fn push<T>(rows: &mut Vec<T>, row: T, limit: usize, name: &'static str) -> Result<(), Error> {
        if rows.len() == limit {
            return Err(Error::Limit(name));
        }
        rows.try_reserve(1)
            .map_err(|_| Error::Limit("allocation"))?;
        rows.push(row);
        Ok(())
    }
    match extension.tag {
        CALL_TAG => push(
            &mut rows.calls,
            unpack_call(&extension.payload)?,
            row_limit,
            "call resolutions",
        )?,
        CALL_CANDIDATE_TAG => push(
            &mut rows.candidates,
            unpack_candidate(&extension.payload)?,
            row_limit,
            "call candidates",
        )?,
        LOCAL_TYPE_TAG => push(
            &mut rows.local_types,
            unpack_local_type(&extension.payload)?,
            row_limit,
            "local types",
        )?,
        RESOLUTION_LEDGER_TAG => push(
            &mut rows.ledgers,
            crate::uses::unpack_ledger(&extension.payload)?,
            body_limit,
            "bodies",
        )?,
        _ => return Ok(false),
    }
    Ok(true)
}

/// Validates and orders decoded rows, and checks the cross-row rules.
pub(crate) fn finish(
    rows: &mut ResolutionRows,
    bodies: usize,
    source_bytes: u64,
) -> Result<(), Error> {
    for call in &rows.calls {
        validate_call(call, bodies, source_bytes)?;
    }
    for candidate in &rows.candidates {
        validate_candidate(candidate, bodies, source_bytes)?;
    }
    for local in &rows.local_types {
        validate_local_type(local, bodies, source_bytes)?;
    }
    rows.calls.sort_unstable_by_key(CallResolution::key);
    rows.candidates.sort_unstable_by_key(CallCandidate::key);
    rows.local_types.sort_unstable_by_key(LocalType::key);
    rows.ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_closed(rows, bodies)
}
