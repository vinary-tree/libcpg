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
//! A drop recorded here comes from MIR before drop elaboration, so it means
//! "the variable is dropped here if it still holds a value", not "a
//! destructor runs here".
//!
//! [`decode`] returns rows only when the place-use part is accepted, every
//! event row is valid, no two events share a key, and every body's event
//! ledger closes. The rules are modelled in
//! `formal/rocq/RustFactsEventWire.v` (invariants E0 to E4); the byte layout
//! is documented in `docs/use-v1.md`.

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

/// A place-use artifact extended with place events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventArtifact {
    /// The place-use content.
    pub uses: UseArtifact,
    /// Event rows. Decoding returns them ordered by key.
    pub events: Vec<PlaceEvent>,
    /// One event ledger per body. Decoding returns them ordered by body.
    pub ledgers: Vec<UseLedger>,
}

/// Admission bounds for a file with place events.
#[derive(Debug, Clone, Copy)]
pub struct EventLimits {
    /// Bounds for the place-use part and the underlying file.
    pub uses: UseLimits,
    /// Most event rows accepted.
    pub events: usize,
}

impl EventLimits {
    /// A deliberately small local-test budget; production callers must
    /// qualify their own.
    #[must_use]
    pub const fn local_test() -> Self {
        let mut uses = UseLimits::local_test();
        uses.base.extensions = 16_384 + 16_384 + 8_192;
        Self {
            uses,
            events: 16_384,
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

/// Checks the rules that span events: unique keys, and one closing ledger
/// per body. `events` must be ordered by key and `ledgers` by body.
fn check_events_closed(
    events: &[PlaceEvent],
    ledgers: &[UseLedger],
    bodies: usize,
) -> Result<(), Error> {
    if events.windows(2).any(|pair| pair[0].key() == pair[1].key()) {
        return Err(Error::Malformed("duplicate place event"));
    }
    check_closed_counts(events.iter().map(|event| event.body), ledgers, bodies)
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
    let base = &artifact.uses.base;
    if artifact.ledgers.len() > limits.uses.base.bodies {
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
        check_events_closed(&events, &ledgers, bodies)?;
        let mut frames = reserve(events.len() + ledgers.len())?;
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
        Ok(frames)
    })
}

/// Decodes a file with place uses and place events.
///
/// Returns the rows only when the place-use part is accepted by the rules
/// of [`crate::uses::decode`], every event row is valid, no two events
/// share a key, and every body has one closing event ledger.
pub fn decode(
    bytes: &[u8],
    trusted_sources: &[TrustedSource],
    limits: &EventLimits,
) -> Result<EventArtifact, Error> {
    let mut events = Vec::new();
    let mut ledgers = Vec::new();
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
            _ => return Err(Error::UnsupportedSchema),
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
    check_events_closed(&events, &ledgers, bodies)?;
    Ok(EventArtifact {
        uses,
        events,
        ledgers,
    })
}
