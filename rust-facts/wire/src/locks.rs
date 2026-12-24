//! Lock acquisitions, as the compiler resolved them.
//!
//! A **lock acquisition** is a call that returns a **guard**: a value that
//! keeps a lock held until it is dropped. This module carries one row for
//! each call the compiler resolved to `Mutex::lock`, `RwLock::read` or
//! `RwLock::write` of the standard library. The row says which lock is
//! taken, when the producer could trace the receiver of the call back to
//! a `static` or to a field of a struct, and which variable the guard is
//! bound to, when it is bound to one.
//!
//! A lock named by a field stands for the field of every value of the
//! struct: it is a **lock class**, not one lock.
//!
//! Two frame kinds follow the loan frames, in ascending tag order: lock
//! acquisitions (`0x800F`) and one ledger per body (`0x8010`). A file
//! written before these kinds existed has neither; it decodes to rows for
//! which [`LockRows::reported`] is `false`, and says nothing about locks.
//!
//! Formal model: `formal/rocq/RustFactsLockWire.v` (A0 to A5).

use crate::resolution::NO_DEFINITION;
use crate::uses::{UseLedger, check_closed_counts, pack_ledger, reserve, u32_at, u64_at};
use crate::{Error, Extension, map_id};

/// Frame tag of a lock acquisition.
pub const LOCK_TAG: u16 = 0x800F;
/// Frame tag of the per-body ledger that counts lock acquisitions.
pub const LOCK_LEDGER_TAG: u16 = 0x8010;

/// Size of a lock-acquisition frame payload.
pub const LOCK_BYTES: usize = 80;

/// The guard excludes every other holder (`Mutex::lock`, `RwLock::write`).
pub const LOCK_EXCLUSIVE: u8 = 1;
/// The guard excludes only exclusive holders (`RwLock::read`).
pub const LOCK_SHARED: u8 = 2;

/// `std::sync::Mutex`.
pub const PRIMITIVE_MUTEX: u8 = 1;
/// `std::sync::RwLock`.
pub const PRIMITIVE_RWLOCK: u8 = 2;

/// The lock is a `static`.
pub const RESOURCE_STATIC: u8 = 1;
/// The lock is a field of a struct.
pub const RESOURCE_FIELD: u8 = 2;
/// The producer could not trace the receiver to a `static` or a field.
pub const RESOURCE_UNTRACED: u8 = 3;

/// One lock acquisition written in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LockAcquisition {
    /// Arbitrary caller body ID on encode; canonical zero-based ID on
    /// decode.
    pub body: u32,
    /// The basic block the acquiring call ends.
    pub basic_block: u32,
    /// Caller source ID on encode; 0 on decode.
    pub source_id: u32,
    /// [`LOCK_EXCLUSIVE`] or [`LOCK_SHARED`].
    pub mode: u8,
    /// [`PRIMITIVE_MUTEX`] or [`PRIMITIVE_RWLOCK`].
    pub primitive: u8,
    /// [`RESOURCE_STATIC`], [`RESOURCE_FIELD`] or [`RESOURCE_UNTRACED`].
    pub resource_kind: u8,
    /// The definition path hash of the `static` or the field, or
    /// [`NO_DEFINITION`] when untraced.
    pub resource: [u8; 16],
    /// First byte of the acquiring call expression.
    pub call_start: u64,
    /// One past its last byte.
    pub call_end: u64,
    /// First byte of the name of the `static` or field where it is
    /// declared, or 0 when it is untraced or declared outside the
    /// admitted source file.
    pub resource_start: u64,
    /// One past its last byte, or 0.
    pub resource_end: u64,
    /// First byte of the name of the variable the guard is bound to, or 0
    /// when the guard is a temporary.
    pub guard_start: u64,
    /// One past its last byte, or 0.
    pub guard_end: u64,
}

impl LockAcquisition {
    /// The row's unique key: a block ends in at most one call.
    #[must_use]
    pub const fn key(&self) -> (u32, u32) {
        (self.body, self.basic_block)
    }

    /// Whether the lock is identified.
    #[must_use]
    pub const fn is_traced(&self) -> bool {
        self.resource_kind != RESOURCE_UNTRACED
    }

    /// The range of the lock's declared name, when the lock is identified
    /// and declared in the admitted source file.
    #[must_use]
    pub const fn resource_range(&self) -> Option<(u64, u64)> {
        if self.resource_start < self.resource_end {
            Some((self.resource_start, self.resource_end))
        } else {
            None
        }
    }

    /// The range of the name of the variable holding the guard, or `None`
    /// for a temporary guard.
    #[must_use]
    pub const fn guard_range(&self) -> Option<(u64, u64)> {
        if self.guard_start < self.guard_end {
            Some((self.guard_start, self.guard_end))
        } else {
            None
        }
    }
}

/// The lock rows of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockRows {
    /// Acquisition rows. Decoding returns them ordered by key.
    pub acquisitions: Vec<LockAcquisition>,
    /// One ledger per body, or none when the producer did not report
    /// locks.
    pub ledgers: Vec<UseLedger>,
}

impl LockRows {
    /// Whether the producer reported locks. `false` for a file written
    /// before lock rows existed, and for a file with no body. Rows that
    /// are not reported say nothing: in particular they do not say that a
    /// body takes no lock.
    #[must_use]
    pub fn reported(&self) -> bool {
        !self.ledgers.is_empty()
    }
}

/// Whether `start..end` is a non-empty range of the source, or the pair
/// `0, 0` that stands for "no range".
const fn optional_range(start: u64, end: u64, source_bytes: u64) -> bool {
    (start == 0 && end == 0) || (start < end && end <= source_bytes)
}

/// Whether `lock` satisfies every per-row rule, for a file with `bodies`
/// bodies whose source text is `source_bytes` long.
pub fn validate_lock(
    lock: &LockAcquisition,
    bodies: usize,
    source_bytes: u64,
) -> Result<(), Error> {
    let mode_fits = matches!(
        (lock.primitive, lock.mode),
        (PRIMITIVE_MUTEX, LOCK_EXCLUSIVE) | (PRIMITIVE_RWLOCK, LOCK_EXCLUSIVE | LOCK_SHARED)
    );
    let named = !matches!(lock.resource, NO_DEFINITION);
    let resource_fits = match lock.resource_kind {
        RESOURCE_STATIC | RESOURCE_FIELD => {
            named && optional_range(lock.resource_start, lock.resource_end, source_bytes)
        }
        RESOURCE_UNTRACED => !named && lock.resource_start == 0 && lock.resource_end == 0,
        _ => false,
    };
    let valid = (lock.body as usize) < bodies
        && lock.source_id == 0
        && mode_fits
        && resource_fits
        && lock.call_start < lock.call_end
        && lock.call_end <= source_bytes
        && optional_range(lock.guard_start, lock.guard_end, source_bytes);
    if valid {
        Ok(())
    } else {
        Err(Error::Malformed("lock acquisition"))
    }
}

/// Checks the rules that span rows: unique keys, and either one closing
/// ledger per body or no ledger and no row. The rows must be ordered.
fn check_closed(rows: &LockRows, bodies: usize) -> Result<(), Error> {
    if rows
        .acquisitions
        .windows(2)
        .any(|pair| pair[0].key() == pair[1].key())
    {
        return Err(Error::Malformed("duplicate lock acquisition"));
    }
    match (rows.ledgers.is_empty(), rows.acquisitions.is_empty()) {
        (true, true) => Ok(()),
        (true, false) => Err(Error::Incomplete),
        (false, _) => check_closed_counts(
            rows.acquisitions.iter().map(|lock| lock.body),
            &rows.ledgers,
            bodies,
        ),
    }
}

fn pack_lock(lock: &LockAcquisition) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(LOCK_BYTES)?;
    for field in [lock.body, lock.basic_block, lock.source_id] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&[lock.mode, lock.primitive, lock.resource_kind, 0]);
    bytes.extend_from_slice(&lock.resource);
    for field in [
        lock.call_start,
        lock.call_end,
        lock.resource_start,
        lock.resource_end,
        lock.guard_start,
        lock.guard_end,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    Ok(bytes)
}

fn unpack_lock(bytes: &[u8]) -> Result<LockAcquisition, Error> {
    if bytes.len() != LOCK_BYTES || bytes[15] != 0 {
        return Err(Error::Malformed("lock acquisition frame"));
    }
    let mut resource = [0; 16];
    resource.copy_from_slice(&bytes[16..32]);
    Ok(LockAcquisition {
        body: u32_at(bytes, 0),
        basic_block: u32_at(bytes, 4),
        source_id: u32_at(bytes, 8),
        mode: bytes[12],
        primitive: bytes[13],
        resource_kind: bytes[14],
        resource,
        call_start: u64_at(bytes, 32),
        call_end: u64_at(bytes, 40),
        resource_start: u64_at(bytes, 48),
        resource_end: u64_at(bytes, 56),
        guard_start: u64_at(bytes, 64),
        guard_end: u64_at(bytes, 72),
    })
}

/// The canonical frames of `rows`: body IDs mapped through `body_map`,
/// rows validated and ordered, cross-row rules checked. Rows that are not
/// reported produce no frame.
///
/// `source_id` is the caller's ID of the one source file; every row must
/// name it.
pub(crate) fn frames(
    rows: &LockRows,
    body_map: &[(u32, u32)],
    source_id: u32,
    bodies: usize,
    source_bytes: u64,
) -> Result<Vec<Extension>, Error> {
    let mut canonical = LockRows {
        acquisitions: reserve(rows.acquisitions.len())?,
        ledgers: reserve(rows.ledgers.len())?,
    };
    for lock in &rows.acquisitions {
        if lock.source_id != source_id {
            return Err(Error::Malformed("lock acquisition"));
        }
        let row = LockAcquisition {
            body: map_id(body_map, lock.body)?,
            source_id: 0,
            ..*lock
        };
        validate_lock(&row, bodies, source_bytes)?;
        canonical.acquisitions.push(row);
    }
    for ledger in &rows.ledgers {
        canonical.ledgers.push(UseLedger {
            body: map_id(body_map, ledger.body)?,
            ..*ledger
        });
    }
    canonical
        .acquisitions
        .sort_unstable_by_key(LockAcquisition::key);
    canonical.ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_closed(&canonical, bodies)?;
    let mut frames = reserve(canonical.acquisitions.len() + canonical.ledgers.len())?;
    for lock in &canonical.acquisitions {
        frames.push(Extension {
            tag: LOCK_TAG,
            payload: pack_lock(lock)?,
        });
    }
    for ledger in &canonical.ledgers {
        frames.push(Extension {
            tag: LOCK_LEDGER_TAG,
            payload: pack_ledger(ledger)?,
        });
    }
    Ok(frames)
}

/// Adds the row of one frame to `rows`. Returns `false` when the tag is
/// not a lock tag, so the caller can try its other kinds.
///
/// `row_limit` bounds the acquisitions; `body_limit` bounds the ledgers.
pub(crate) fn accept(
    rows: &mut LockRows,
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
        LOCK_TAG => push(
            &mut rows.acquisitions,
            unpack_lock(&extension.payload)?,
            row_limit,
            "lock acquisitions",
        )?,
        LOCK_LEDGER_TAG => push(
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
pub(crate) fn finish(rows: &mut LockRows, bodies: usize, source_bytes: u64) -> Result<(), Error> {
    for lock in &rows.acquisitions {
        validate_lock(lock, bodies, source_bytes)?;
    }
    rows.acquisitions.sort_unstable_by_key(LockAcquisition::key);
    rows.ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_closed(rows, bodies)
}
