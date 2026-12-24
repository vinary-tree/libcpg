//! Place-event facts: where a variable's storage begins and ends, and where
//! it is dropped.
//!
//! A place-use file ([`crate::uses`]) says how a statement uses a place. It
//! does not say when a variable stops existing. This module adds two more
//! frame kinds to the same minor-1 file:
//!
//! * [`PLACE_EVENT_TAG`] frames hold one [`PlaceEvent`] each (56 bytes): a
//!   storage-live marker, a storage-dead marker, or a drop of a variable.
//! * [`EVENT_LEDGER_TAG`] frames hold one [`crate::uses::UseLedger`] per
//!   body, counting the candidates the producer visited, emitted and
//!   excluded.
//!
//! * [`SUSPENSION_TAG`] frames hold one [`Suspension`] each (24 bytes): a
//!   point where an async body may suspend. They are counted in the event
//!   ledger.
//! * [`CAPTURE_TAG`] frames hold one [`Capture`] each (64 bytes): a
//!   variable captured by a closure or by an async body, and how.
//! * [`CAPTURE_LEDGER_TAG`] frames hold one ledger per body for captures.
//!
//! A drop recorded here comes from MIR before drop elaboration, so it means
//! "the variable is dropped here if it still holds a value", not "a
//! destructor runs here".
//!
//! [`decode`] returns rows only when the place-use part is accepted, every
//! event row is valid, no two events share a key, and every body's event
//! ledger closes. The rules are modelled in
//! `formal/rocq/RustFactsEventWire.v` (invariants E0 to E7); the byte layout
//! is documented in `docs/use-v1.md`.

use crate::loans::{self, LoanRows};
use crate::locks::{self, LockRows};
use crate::resolution::{self, ResolutionRows};
use crate::uses::{
    self, UseArtifact, UseLedger, UseLimits, check_closed_counts, pack_ledger, reserve, u32_at,
    u64_at, unpack_ledger,
};
use crate::{Error, Extension, TrustedSource, map_id};

/// Frame tag of a [`PlaceEvent`] row.
pub const PLACE_EVENT_TAG: u16 = 0x8003;
/// Frame tag of an event ledger row.
pub const EVENT_LEDGER_TAG: u16 = 0x8004;
/// Encoded size of a [`PlaceEvent`] row.
pub const PLACE_EVENT_BYTES: usize = 56;
/// Frame tag of a [`Suspension`] row.
pub const SUSPENSION_TAG: u16 = 0x8007;
/// Encoded size of a [`Suspension`] row.
pub const SUSPENSION_BYTES: usize = 24;
/// Frame tag of a [`Capture`] row.
pub const CAPTURE_TAG: u16 = 0x8005;
/// Frame tag of a capture ledger row.
pub const CAPTURE_LEDGER_TAG: u16 = 0x8006;
/// Encoded size of a [`Capture`] row.
pub const CAPTURE_BYTES: usize = 64;

/// Capture mode: the variable is moved or copied into the closure.
pub const CAPTURE_BY_VALUE: u8 = 1;
/// Capture mode: the closure holds a shared reference.
pub const CAPTURE_SHARED_REF: u8 = 2;
/// Capture mode: the closure holds a unique reference it does not mutate
/// through (a `&mut` variable used immutably).
pub const CAPTURE_UNIQUE_REF: u8 = 3;
/// Capture mode: the closure holds a mutable reference.
pub const CAPTURE_MUT_REF: u8 = 4;

/// Event kind: the variable's storage becomes live.
pub const EVENT_STORAGE_LIVE: u8 = 1;
/// Event kind: the variable's storage is dead from here.
pub const EVENT_STORAGE_DEAD: u8 = 2;
/// Event kind: the variable is dropped here if it still holds a value.
pub const EVENT_DROP: u8 = 3;

/// One storage or drop event of a source variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlaceEvent {
    /// Arbitrary caller body ID on encode; canonical zero-based ID on decode.
    pub body: u32,
    /// Basic block of the event.
    pub basic_block: u32,
    /// Statement index in the block; for a drop, the number of statements
    /// in the block (the terminator's position).
    pub position: u32,
    /// Compiler local of the variable.
    pub local: u32,
    /// Caller source ID on encode; zero on decode.
    pub source_id: u32,
    /// [`EVENT_STORAGE_LIVE`], [`EVENT_STORAGE_DEAD`] or [`EVENT_DROP`].
    pub kind: u8,
    /// 1 when the event is in a cleanup block (reached only while
    /// unwinding), else 0.
    pub cleanup: u8,
    /// First byte of the event's span in the source text.
    pub start_byte: u64,
    /// One past the last byte of the event's span.
    pub end_byte: u64,
    /// First byte of the variable's binding (the name in `let name`).
    pub declaration_start: u64,
    /// One past the last byte of the variable's binding.
    pub declaration_end: u64,
}

impl PlaceEvent {
    /// The key no two events of one file may share.
    #[must_use]
    pub const fn key(&self) -> (u32, u32, u32) {
        (self.body, self.basic_block, self.position)
    }
}

/// One point where an async body or generator may suspend (`.await`,
/// `yield`). Suspensions are counted in the event ledger of their body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Suspension {
    /// Arbitrary caller body ID on encode; canonical zero-based ID on decode.
    pub body: u32,
    /// Basic block that ends with the suspension.
    pub basic_block: u32,
    /// First byte of the suspension point in the source text: the `await`
    /// keyword of `expr.await`, or the `yield` expression.
    pub start_byte: u64,
    /// One past its last byte.
    pub end_byte: u64,
}

impl Suspension {
    /// The key no two suspensions of one file may share.
    #[must_use]
    pub const fn key(&self) -> (u32, u32) {
        (self.body, self.basic_block)
    }
}

/// One variable captured by a closure or async body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Capture {
    /// The closure's or async body's ID: an arbitrary caller ID on encode,
    /// the canonical zero-based ID on decode.
    pub body: u32,
    /// Position of this capture among the body's captures.
    pub index: u32,
    /// Caller source ID on encode; zero on decode.
    pub source_id: u32,
    /// [`CAPTURE_BY_VALUE`] to [`CAPTURE_MUT_REF`].
    pub mode: u8,
    /// Number of field or dereference steps from the variable to the
    /// captured place; 0 when the whole variable is captured.
    pub path_len: u8,
    /// First byte of the use that caused the capture.
    pub use_start: u64,
    /// One past the last byte of that use.
    pub use_end: u64,
    /// First byte of the captured variable's binding.
    pub declaration_start: u64,
    /// One past the last byte of the binding.
    pub declaration_end: u64,
    /// First byte of the closure expression or async body.
    pub closure_start: u64,
    /// One past its last byte.
    pub closure_end: u64,
}

impl Capture {
    /// The key no two captures of one file may share.
    #[must_use]
    pub const fn key(&self) -> (u32, u32) {
        (self.body, self.index)
    }
}

/// A place-use artifact extended with place events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventArtifact {
    /// The place-use content.
    pub uses: UseArtifact,
    /// Event rows. Decoding returns them ordered by key.
    pub events: Vec<PlaceEvent>,
    /// One event ledger per body. Decoding returns them ordered by body.
    pub ledgers: Vec<UseLedger>,
    /// Suspension rows. Decoding returns them ordered by key.
    pub suspensions: Vec<Suspension>,
    /// Capture rows. Decoding returns them ordered by key.
    pub captures: Vec<Capture>,
    /// One capture ledger per body. Decoding returns them ordered by body.
    pub capture_ledgers: Vec<UseLedger>,
    /// Call resolutions, call candidates and variable type facts, with
    /// their per-body ledgers ([`crate::resolution`]).
    pub resolution: ResolutionRows,
    /// Loans and the variables each suspension stores, with their
    /// per-body ledgers ([`crate::loans`]).
    pub loans: LoanRows,
    /// Lock acquisitions, with their per-body ledgers
    /// ([`crate::locks`]). Not reported by a file written before these
    /// rows existed.
    pub locks: LockRows,
}

/// Admission bounds for a file with place events.
#[derive(Debug, Clone, Copy)]
pub struct EventLimits {
    /// Bounds for the place-use part and the underlying file.
    pub uses: UseLimits,
    /// Most event rows accepted.
    pub events: usize,
    /// Most capture rows accepted.
    pub captures: usize,
    /// Most rows accepted of each resolution kind: calls, candidates and
    /// variable types.
    pub resolutions: usize,
    /// Most rows accepted of each loan kind: loans and stored variables.
    pub loans: usize,
    /// Most lock-acquisition rows accepted.
    pub locks: usize,
}

impl EventLimits {
    /// A deliberately small local-test budget; production callers must
    /// qualify their own.
    #[must_use]
    pub const fn local_test() -> Self {
        let mut uses = UseLimits::local_test();
        uses.base.extensions = 16_384
            + 16_384
            + 16_384
            + 4_096
            + 12_288
            + 3 * 8_192
            + 4_096
            + 2 * 8_192
            + 4_096
            + 4_096
            + 4_096;
        Self {
            uses,
            events: 16_384,
            captures: 4_096,
            resolutions: 8_192,
            loans: 8_192,
            locks: 4_096,
        }
    }
}

/// Whether `event` satisfies every per-row rule, for a file with `bodies`
/// bodies whose source text is `source_bytes` long.
pub fn validate_event(event: &PlaceEvent, bodies: usize, source_bytes: u64) -> Result<(), Error> {
    let valid = (event.body as usize) < bodies
        && event.local != u32::MAX
        && event.source_id == 0
        && matches!(event.kind, EVENT_STORAGE_LIVE..=EVENT_DROP)
        && event.cleanup <= 1
        && event.start_byte < event.end_byte
        && event.end_byte <= source_bytes
        && event.declaration_start < event.declaration_end
        && event.declaration_end <= source_bytes;
    if valid {
        Ok(())
    } else {
        Err(Error::Malformed("place event"))
    }
}

/// Whether `capture` satisfies every per-row rule, for a file with `bodies`
/// bodies whose source text is `source_bytes` long.
pub fn validate_capture(capture: &Capture, bodies: usize, source_bytes: u64) -> Result<(), Error> {
    let in_source = |start: u64, end: u64| start < end && end <= source_bytes;
    let valid = (capture.body as usize) < bodies
        && capture.source_id == 0
        && matches!(capture.mode, CAPTURE_BY_VALUE..=CAPTURE_MUT_REF)
        && in_source(capture.use_start, capture.use_end)
        && in_source(capture.declaration_start, capture.declaration_end)
        && in_source(capture.closure_start, capture.closure_end);
    if valid {
        Ok(())
    } else {
        Err(Error::Malformed("capture"))
    }
}

/// Checks the rules that span captures: unique keys, and one closing
/// ledger per body. Both slices must be ordered.
fn check_captures_closed(
    captures: &[Capture],
    ledgers: &[UseLedger],
    bodies: usize,
) -> Result<(), Error> {
    if captures
        .windows(2)
        .any(|pair| pair[0].key() == pair[1].key())
    {
        return Err(Error::Malformed("duplicate capture"));
    }
    check_closed_counts(captures.iter().map(|capture| capture.body), ledgers, bodies)
}

fn pack_capture(capture: &Capture) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(CAPTURE_BYTES)?;
    for field in [capture.body, capture.index, capture.source_id] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&[capture.mode, capture.path_len, 0, 0]);
    for field in [
        capture.use_start,
        capture.use_end,
        capture.declaration_start,
        capture.declaration_end,
        capture.closure_start,
        capture.closure_end,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    Ok(bytes)
}

fn unpack_capture(bytes: &[u8]) -> Result<Capture, Error> {
    if bytes.len() != CAPTURE_BYTES || bytes[14..16] != [0, 0] {
        return Err(Error::Malformed("capture frame"));
    }
    Ok(Capture {
        body: u32_at(bytes, 0),
        index: u32_at(bytes, 4),
        source_id: u32_at(bytes, 8),
        mode: bytes[12],
        path_len: bytes[13],
        use_start: u64_at(bytes, 16),
        use_end: u64_at(bytes, 24),
        declaration_start: u64_at(bytes, 32),
        declaration_end: u64_at(bytes, 40),
        closure_start: u64_at(bytes, 48),
        closure_end: u64_at(bytes, 56),
    })
}

/// Whether `suspension` names a body of the file and a non-empty range of
/// its source text.
pub fn validate_suspension(
    suspension: &Suspension,
    bodies: usize,
    source_bytes: u64,
) -> Result<(), Error> {
    if (suspension.body as usize) < bodies
        && suspension.start_byte < suspension.end_byte
        && suspension.end_byte <= source_bytes
    {
        Ok(())
    } else {
        Err(Error::Malformed("suspension"))
    }
}

/// Checks the rules that span events and suspensions: unique keys, and one
/// closing ledger per body that counts both. All three slices must be
/// ordered.
fn check_events_closed(
    events: &[PlaceEvent],
    suspensions: &[Suspension],
    ledgers: &[UseLedger],
    bodies: usize,
) -> Result<(), Error> {
    if events.windows(2).any(|pair| pair[0].key() == pair[1].key()) {
        return Err(Error::Malformed("duplicate place event"));
    }
    if suspensions
        .windows(2)
        .any(|pair| pair[0].key() == pair[1].key())
    {
        return Err(Error::Malformed("duplicate suspension"));
    }
    let mut row_bodies = reserve(events.len() + suspensions.len())?;
    row_bodies.extend(events.iter().map(|event| event.body));
    row_bodies.extend(suspensions.iter().map(|suspension| suspension.body));
    row_bodies.sort_unstable();
    check_closed_counts(row_bodies.into_iter(), ledgers, bodies)
}

fn pack_suspension(suspension: &Suspension) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(SUSPENSION_BYTES)?;
    bytes.extend_from_slice(&suspension.body.to_le_bytes());
    bytes.extend_from_slice(&suspension.basic_block.to_le_bytes());
    bytes.extend_from_slice(&suspension.start_byte.to_le_bytes());
    bytes.extend_from_slice(&suspension.end_byte.to_le_bytes());
    Ok(bytes)
}

fn unpack_suspension(bytes: &[u8]) -> Result<Suspension, Error> {
    if bytes.len() != SUSPENSION_BYTES {
        return Err(Error::Malformed("suspension frame"));
    }
    Ok(Suspension {
        body: u32_at(bytes, 0),
        basic_block: u32_at(bytes, 4),
        start_byte: u64_at(bytes, 8),
        end_byte: u64_at(bytes, 16),
    })
}

fn pack_event(event: &PlaceEvent) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(PLACE_EVENT_BYTES)?;
    for field in [
        event.body,
        event.basic_block,
        event.position,
        event.local,
        event.source_id,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&[event.kind, event.cleanup, 0, 0]);
    for field in [
        event.start_byte,
        event.end_byte,
        event.declaration_start,
        event.declaration_end,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    Ok(bytes)
}

fn unpack_event(bytes: &[u8]) -> Result<PlaceEvent, Error> {
    if bytes.len() != PLACE_EVENT_BYTES || bytes[22..24] != [0, 0] {
        return Err(Error::Malformed("place event frame"));
    }
    Ok(PlaceEvent {
        body: u32_at(bytes, 0),
        basic_block: u32_at(bytes, 4),
        position: u32_at(bytes, 8),
        local: u32_at(bytes, 12),
        source_id: u32_at(bytes, 16),
        kind: bytes[20],
        cleanup: bytes[21],
        start_byte: u64_at(bytes, 24),
        end_byte: u64_at(bytes, 32),
        declaration_start: u64_at(bytes, 40),
        declaration_end: u64_at(bytes, 48),
    })
}

/// Encodes a file with place uses and place events.
///
/// Row and ledger order in the input does not affect the bytes.
pub fn encode(
    artifact: &EventArtifact,
    trusted_sources: &[TrustedSource],
    limits: &EventLimits,
) -> Result<Vec<u8>, Error> {
    if artifact.events.len() > limits.events {
        return Err(Error::Limit("place events"));
    }
    if artifact.captures.len() > limits.captures {
        return Err(Error::Limit("captures"));
    }
    if artifact.suspensions.len() > limits.events {
        return Err(Error::Limit("suspensions"));
    }
    let resolved = &artifact.resolution;
    if resolved
        .calls
        .len()
        .max(resolved.candidates.len())
        .max(resolved.local_types.len())
        > limits.resolutions
    {
        return Err(Error::Limit("resolutions"));
    }
    if artifact.loans.loans.len().max(artifact.loans.stored.len()) > limits.loans {
        return Err(Error::Limit("loans"));
    }
    if artifact.locks.acquisitions.len() > limits.locks {
        return Err(Error::Limit("lock acquisitions"));
    }
    let base = &artifact.uses.base;
    if artifact
        .ledgers
        .len()
        .max(artifact.capture_ledgers.len())
        .max(resolved.ledgers.len())
        .max(artifact.loans.ledgers.len())
        .max(artifact.locks.ledgers.len())
        > limits.uses.base.bodies
    {
        return Err(Error::Limit("bodies"));
    }
    if base.sources.len() != 1 {
        return Err(Error::UnsupportedSchema);
    }
    let source = &base.sources[0];
    let bodies = base.bodies.len();
    uses::encode_with(&artifact.uses, trusted_sources, &limits.uses, |body_map| {
        let mut events = reserve(artifact.events.len())?;
        for event in &artifact.events {
            if event.source_id != source.id {
                return Err(Error::Malformed("place event"));
            }
            let canonical = PlaceEvent {
                body: map_id(body_map, event.body)?,
                source_id: 0,
                ..*event
            };
            validate_event(&canonical, bodies, source.byte_length)?;
            events.push(canonical);
        }
        events.sort_unstable_by_key(PlaceEvent::key);
        let mut ledgers = reserve(artifact.ledgers.len())?;
        for ledger in &artifact.ledgers {
            ledgers.push(UseLedger {
                body: map_id(body_map, ledger.body)?,
                ..*ledger
            });
        }
        ledgers.sort_unstable_by_key(|ledger| ledger.body);
        let mut suspensions = reserve(artifact.suspensions.len())?;
        for suspension in &artifact.suspensions {
            let canonical = Suspension {
                body: map_id(body_map, suspension.body)?,
                ..*suspension
            };
            validate_suspension(&canonical, bodies, source.byte_length)?;
            suspensions.push(canonical);
        }
        suspensions.sort_unstable_by_key(Suspension::key);
        check_events_closed(&events, &suspensions, &ledgers, bodies)?;
        let mut captures = reserve(artifact.captures.len())?;
        for capture in &artifact.captures {
            if capture.source_id != source.id {
                return Err(Error::Malformed("capture"));
            }
            let canonical = Capture {
                body: map_id(body_map, capture.body)?,
                source_id: 0,
                ..*capture
            };
            validate_capture(&canonical, bodies, source.byte_length)?;
            captures.push(canonical);
        }
        captures.sort_unstable_by_key(Capture::key);
        let mut capture_ledgers = reserve(artifact.capture_ledgers.len())?;
        for ledger in &artifact.capture_ledgers {
            capture_ledgers.push(UseLedger {
                body: map_id(body_map, ledger.body)?,
                ..*ledger
            });
        }
        capture_ledgers.sort_unstable_by_key(|ledger| ledger.body);
        check_captures_closed(&captures, &capture_ledgers, bodies)?;
        let resolution_frames =
            resolution::frames(resolved, body_map, source.id, bodies, source.byte_length)?;
        let loan_frames = loans::frames(
            &artifact.loans,
            body_map,
            source.id,
            bodies,
            source.byte_length,
        )?;
        let lock_frames = locks::frames(
            &artifact.locks,
            body_map,
            source.id,
            bodies,
            source.byte_length,
        )?;
        let mut frames = reserve(
            events.len()
                + ledgers.len()
                + captures.len()
                + capture_ledgers.len()
                + suspensions.len()
                + resolution_frames.len()
                + loan_frames.len()
                + lock_frames.len(),
        )?;
        for event in &events {
            frames.push(Extension {
                tag: PLACE_EVENT_TAG,
                payload: pack_event(event)?,
            });
        }
        for ledger in &ledgers {
            frames.push(Extension {
                tag: EVENT_LEDGER_TAG,
                payload: pack_ledger(ledger)?,
            });
        }
        for capture in &captures {
            frames.push(Extension {
                tag: CAPTURE_TAG,
                payload: pack_capture(capture)?,
            });
        }
        for ledger in &capture_ledgers {
            frames.push(Extension {
                tag: CAPTURE_LEDGER_TAG,
                payload: pack_ledger(ledger)?,
            });
        }
        for suspension in &suspensions {
            frames.push(Extension {
                tag: SUSPENSION_TAG,
                payload: pack_suspension(suspension)?,
            });
        }
        frames.extend(resolution_frames);
        frames.extend(loan_frames);
        frames.extend(lock_frames);
        Ok(frames)
    })
}

/// Decodes a file with place uses and place events.
///
/// Returns the rows only when the place-use part is accepted by the rules
/// of [`crate::uses::decode`], every event row is valid, no two events
/// share a key, every capture row is valid, no two captures share a key,
/// and every body has one closing event ledger and one closing capture
/// ledger. The resolution rows are accepted by the rules of
/// [`crate::resolution`].
pub fn decode(
    bytes: &[u8],
    trusted_sources: &[TrustedSource],
    limits: &EventLimits,
) -> Result<EventArtifact, Error> {
    let mut events = Vec::new();
    let mut ledgers = Vec::new();
    let mut captures = Vec::new();
    let mut capture_ledgers = Vec::new();
    let mut suspensions = Vec::new();
    let mut resolved = ResolutionRows::default();
    let mut loan_rows = LoanRows::default();
    let mut lock_rows = LockRows::default();
    let uses = uses::decode_with(bytes, trusted_sources, &limits.uses, |extension| {
        match extension.tag {
            PLACE_EVENT_TAG => {
                if events.len() == limits.events {
                    return Err(Error::Limit("place events"));
                }
                events
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                events.push(unpack_event(&extension.payload)?);
            }
            EVENT_LEDGER_TAG => {
                if ledgers.len() == limits.uses.base.bodies {
                    return Err(Error::Limit("bodies"));
                }
                ledgers
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                ledgers.push(unpack_ledger(&extension.payload)?);
            }
            SUSPENSION_TAG => {
                if suspensions.len() == limits.events {
                    return Err(Error::Limit("suspensions"));
                }
                suspensions
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                suspensions.push(unpack_suspension(&extension.payload)?);
            }
            CAPTURE_TAG => {
                if captures.len() == limits.captures {
                    return Err(Error::Limit("captures"));
                }
                captures
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                captures.push(unpack_capture(&extension.payload)?);
            }
            CAPTURE_LEDGER_TAG => {
                if capture_ledgers.len() == limits.uses.base.bodies {
                    return Err(Error::Limit("bodies"));
                }
                capture_ledgers
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                capture_ledgers.push(unpack_ledger(&extension.payload)?);
            }
            _ => {
                if !resolution::accept(
                    &mut resolved,
                    extension,
                    limits.resolutions,
                    limits.uses.base.bodies,
                )? && !loans::accept(
                    &mut loan_rows,
                    extension,
                    limits.loans,
                    limits.uses.base.bodies,
                )? && !locks::accept(
                    &mut lock_rows,
                    extension,
                    limits.locks,
                    limits.uses.base.bodies,
                )? {
                    return Err(Error::UnsupportedSchema);
                }
            }
        }
        Ok(())
    })?;
    let bodies = uses.base.bodies.len();
    let source_bytes = uses.base.sources[0].byte_length;
    for event in &events {
        validate_event(event, bodies, source_bytes)?;
    }
    events.sort_unstable_by_key(PlaceEvent::key);
    ledgers.sort_unstable_by_key(|ledger| ledger.body);
    for suspension in &suspensions {
        validate_suspension(suspension, bodies, source_bytes)?;
    }
    suspensions.sort_unstable_by_key(Suspension::key);
    check_events_closed(&events, &suspensions, &ledgers, bodies)?;
    for capture in &captures {
        validate_capture(capture, bodies, source_bytes)?;
    }
    captures.sort_unstable_by_key(Capture::key);
    capture_ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_captures_closed(&captures, &capture_ledgers, bodies)?;
    resolution::finish(&mut resolved, bodies, source_bytes)?;
    loans::finish(&mut loan_rows, bodies, source_bytes)?;
    locks::finish(&mut lock_rows, bodies, source_bytes)?;
    Ok(EventArtifact {
        uses,
        events,
        ledgers,
        suspensions,
        captures,
        capture_ledgers,
        resolution: resolved,
        loans: loan_rows,
        locks: lock_rows,
    })
}
