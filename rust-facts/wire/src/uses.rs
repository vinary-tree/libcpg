//! Place-use facts: uses through a field path, and borrows.
//!
//! The site profile records a use of a whole local (`x`). It does not record
//! a use through a path (`pair.left`) or a borrow (`&x`, or the implicit
//! borrow in `text.len()`). This module carries those as two extra frame
//! kinds in an LCPGRF1 file of minor version 1. A minor-0 file has no such
//! frames, so site and control files are byte-for-byte unchanged.
//!
//! * [`PLACE_USE_TAG`] frames hold one [`PlaceUse`] each (76 bytes).
//! * [`USE_LEDGER_TAG`] frames hold one [`UseLedger`] per body (32 bytes),
//!   stating how many candidate statements the producer visited, emitted and
//!   excluded, so a reader can tell a complete scan from a partial one.
//!
//! [`decode`] returns rows only when every row is valid, no two rows share a
//! key, and every body's ledger closes. The rules are modelled in
//! `formal/rocq/RustFactsUseWire.v` (invariants W0 to W5); the byte layout is
//! documented in `docs/use-v1.md`.

use crate::{Artifact, Error, Extension, Limits, TrustedSource, make_id_map, map_id, order};

/// Frame tag of a [`PlaceUse`] row.
pub const PLACE_USE_TAG: u16 = 0x8001;
/// Frame tag of a [`UseLedger`] row.
pub const USE_LEDGER_TAG: u16 = 0x8002;
/// Encoded size of a [`PlaceUse`] row.
pub const PLACE_USE_BYTES: usize = 76;
/// Encoded size of a [`UseLedger`] row.
pub const USE_LEDGER_BYTES: usize = 32;
/// Longest path a row can carry.
pub const MAX_PATH: usize = 8;

/// The place is copied.
pub const ACCESS_COPY: u8 = 1;
/// The place is moved out of.
pub const ACCESS_MOVE: u8 = 2;
/// The place is borrowed shared (`&place`).
pub const ACCESS_SHARED_BORROW: u8 = 3;
/// The place is borrowed mutably (`&mut place`).
pub const ACCESS_MUT_BORROW: u8 = 4;
/// The place is borrowed mutably in two phases (an implicit `&mut` receiver).
pub const ACCESS_TWO_PHASE_MUT_BORROW: u8 = 5;

/// Largest field index a path step can name; larger values are reserved.
pub const PATH_FIELD_LIMIT: u32 = 0x8000_0000;
/// Path step: enum variant `v`, encoded as `PATH_DOWNCAST_BASE + v`.
pub const PATH_DOWNCAST_BASE: u32 = 0x8000_0000;
/// One past the largest encoded enum-variant step.
pub const PATH_DOWNCAST_LIMIT: u32 = 0xC000_0000;
/// Path step: a subslice (`[a..b]` pattern).
pub const PATH_SUBSLICE: u32 = 0xFFFF_FFFB;
/// Path step: an element at a constant offset (slice pattern).
pub const PATH_CONSTANT_INDEX: u32 = 0xFFFF_FFFC;
/// Path step: an element at a run-time index (`a[i]`).
pub const PATH_INDEX: u32 = 0xFFFF_FFFD;
/// Path step: dereference.
pub const PATH_DEREF: u32 = 0xFFFF_FFFE;
/// Filler for path slots at or past the path length.
pub const PATH_UNUSED: u32 = 0xFFFF_FFFF;

/// Whether `step` is a registered path step: a field index, an enum
/// variant, an index, a constant index, a subslice or a dereference.
#[must_use]
pub const fn is_path_step(step: u32) -> bool {
    step < PATH_DOWNCAST_LIMIT
        || matches!(
            step,
            PATH_SUBSLICE | PATH_CONSTANT_INDEX | PATH_INDEX | PATH_DEREF
        )
}

/// One use of a place through a path, or one borrow of a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlaceUse {
    /// Arbitrary caller body ID on encode; canonical zero-based ID on decode.
    pub body: u32,
    /// Basic block of the statement.
    pub basic_block: u32,
    /// Index of the statement in its block.
    pub statement_index: u32,
    /// Operand position in the statement; always 0 in this version.
    pub operand_index: u32,
    /// Local the path starts from.
    pub base_local: u32,
    /// Caller source ID on encode; 0 on decode.
    pub source_id: u32,
    /// First byte of the expression in the source text.
    pub start_byte: u64,
    /// One past the last byte of the expression.
    pub end_byte: u64,
    /// One of the `ACCESS_*` codes.
    pub access: u8,
    /// Number of path steps, at most [`MAX_PATH`].
    pub path_len: u8,
    /// Path steps accepted by [`is_path_step`]; unused slots hold
    /// [`PATH_UNUSED`].
    pub path: [u32; MAX_PATH],
}

impl PlaceUse {
    /// The key no two rows of one file may share.
    #[must_use]
    pub const fn key(&self) -> (u32, u32, u32, u32) {
        (
            self.body,
            self.basic_block,
            self.statement_index,
            self.operand_index,
        )
    }
}

/// Per-body account of the producer's scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UseLedger {
    /// Arbitrary caller body ID on encode; canonical zero-based ID on decode.
    pub body: u32,
    /// Candidate statements the producer looked at.
    pub visited: u64,
    /// Candidates it emitted as rows.
    pub emitted: u64,
    /// Candidates it counted but did not emit.
    pub excluded: u64,
}

/// A site artifact extended with place-use rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseArtifact {
    /// The site-profile content. Its `extensions` must be empty.
    pub base: Artifact,
    /// Place-use rows. Decoding returns them ordered by key.
    pub uses: Vec<PlaceUse>,
    /// One ledger per body. Decoding returns them ordered by body.
    pub ledgers: Vec<UseLedger>,
}

/// Admission bounds for a place-use file.
#[derive(Debug, Clone, Copy)]
pub struct UseLimits {
    /// Bounds for the underlying LCPGRF1 file.
    pub base: Limits,
    /// Most place-use rows accepted.
    pub uses: usize,
}

impl UseLimits {
    /// A deliberately small local-test budget; production callers must
    /// qualify their own.
    #[must_use]
    pub const fn local_test() -> Self {
        let mut base = Limits::local_test();
        base.extensions = 16_384 + 4_096;
        base.frames = 65_536;
        Self { base, uses: 16_384 }
    }
}

/// Whether `row` satisfies every per-row rule, for a file with `bodies`
/// bodies whose source text is `source_bytes` long.
pub fn validate_row(row: &PlaceUse, bodies: usize, source_bytes: u64) -> Result<(), Error> {
    let path_len = usize::from(row.path_len);
    let valid = (row.body as usize) < bodies
        && row.operand_index == 0
        && row.base_local != u32::MAX
        && row.source_id == 0
        && row.start_byte < row.end_byte
        && row.end_byte <= source_bytes
        && matches!(row.access, ACCESS_COPY..=ACCESS_TWO_PHASE_MUT_BORROW)
        && path_len <= MAX_PATH
        && (path_len >= 1 || !matches!(row.access, ACCESS_COPY | ACCESS_MOVE))
        && row.path.iter().enumerate().all(|(slot, &step)| {
            if slot < path_len {
                is_path_step(step)
            } else {
                step == PATH_UNUSED
            }
        });
    if valid {
        Ok(())
    } else {
        Err(Error::Malformed("place use"))
    }
}

/// Checks the rules that span rows: unique keys, and one closing ledger per
/// body. `uses` must be ordered by key and `ledgers` by body.
pub(crate) fn check_closed(
    uses: &[PlaceUse],
    ledgers: &[UseLedger],
    bodies: usize,
) -> Result<(), Error> {
    if uses.windows(2).any(|pair| pair[0].key() == pair[1].key()) {
        return Err(Error::Malformed("duplicate place use"));
    }
    check_closed_counts(uses.iter().map(|row| row.body), ledgers, bodies)
}

/// Checks that `ledgers` holds one ledger per body, in body order, and that
/// each closes over the rows of its body: `visited = emitted + excluded`
/// and `emitted` is the number of rows. `row_bodies` yields the body of
/// each row, in body order.
pub(crate) fn check_closed_counts(
    row_bodies: impl Iterator<Item = u32>,
    ledgers: &[UseLedger],
    bodies: usize,
) -> Result<(), Error> {
    if ledgers.len() != bodies {
        return Err(Error::Incomplete);
    }
    let mut row_bodies = row_bodies.peekable();
    for (body, ledger) in ledgers.iter().enumerate() {
        if ledger.body as usize != body {
            return Err(Error::Incomplete);
        }
        let mut emitted = 0_u64;
        while row_bodies.next_if(|&row| row as usize == body).is_some() {
            emitted = emitted.checked_add(1).ok_or(Error::Overflow)?;
        }
        let closes = ledger
            .emitted
            .checked_add(ledger.excluded)
            .is_some_and(|total| total == ledger.visited);
        if !closes || ledger.emitted != emitted {
            return Err(Error::Incomplete);
        }
    }
    Ok(())
}

fn pack_use(row: &PlaceUse) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(PLACE_USE_BYTES)
        .map_err(|_| Error::Limit("allocation"))?;
    for field in [
        row.body,
        row.basic_block,
        row.statement_index,
        row.operand_index,
        row.base_local,
        row.source_id,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&row.start_byte.to_le_bytes());
    bytes.extend_from_slice(&row.end_byte.to_le_bytes());
    bytes.push(row.access);
    bytes.push(row.path_len);
    bytes.extend_from_slice(&[0, 0]);
    for step in row.path {
        bytes.extend_from_slice(&step.to_le_bytes());
    }
    Ok(bytes)
}

pub(crate) fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    let mut field = [0_u8; 4];
    field.copy_from_slice(&bytes[offset..offset + 4]);
    u32::from_le_bytes(field)
}

pub(crate) fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    let mut field = [0_u8; 8];
    field.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(field)
}

fn unpack_use(bytes: &[u8]) -> Result<PlaceUse, Error> {
    if bytes.len() != PLACE_USE_BYTES || bytes[42..44] != [0, 0] {
        return Err(Error::Malformed("place use frame"));
    }
    let mut path = [0_u32; MAX_PATH];
    for (slot, step) in path.iter_mut().enumerate() {
        *step = u32_at(bytes, 44 + 4 * slot);
    }
    Ok(PlaceUse {
        body: u32_at(bytes, 0),
        basic_block: u32_at(bytes, 4),
        statement_index: u32_at(bytes, 8),
        operand_index: u32_at(bytes, 12),
        base_local: u32_at(bytes, 16),
        source_id: u32_at(bytes, 20),
        start_byte: u64_at(bytes, 24),
        end_byte: u64_at(bytes, 32),
        access: bytes[40],
        path_len: bytes[41],
        path,
    })
}

pub(crate) fn pack_ledger(ledger: &UseLedger) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(USE_LEDGER_BYTES)
        .map_err(|_| Error::Limit("allocation"))?;
    bytes.extend_from_slice(&ledger.body.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    for field in [ledger.visited, ledger.emitted, ledger.excluded] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    Ok(bytes)
}

pub(crate) fn unpack_ledger(bytes: &[u8]) -> Result<UseLedger, Error> {
    if bytes.len() != USE_LEDGER_BYTES || bytes[4..8] != [1, 0, 0, 0] {
        return Err(Error::Malformed("use ledger frame"));
    }
    Ok(UseLedger {
        body: u32_at(bytes, 0),
        visited: u64_at(bytes, 8),
        emitted: u64_at(bytes, 16),
        excluded: u64_at(bytes, 24),
    })
}

pub(crate) fn reserve<T>(capacity: usize) -> Result<Vec<T>, Error> {
    let mut rows = Vec::new();
    rows.try_reserve_exact(capacity)
        .map_err(|_| Error::Limit("allocation"))?;
    Ok(rows)
}

/// Encodes a place-use file: the canonical LCPGRF1 minor-1 bytes of
/// `artifact.base` plus one frame per row and per ledger.
///
/// Row and ledger order in the input does not affect the bytes.
pub fn encode(
    artifact: &UseArtifact,
    trusted_sources: &[TrustedSource],
    limits: &UseLimits,
) -> Result<Vec<u8>, Error> {
    encode_with(artifact, trusted_sources, limits, |_| Ok(Vec::new()))
}

/// [`encode`], followed by the frames `more` builds from the canonical
/// body-ID map. Their tags must be above [`USE_LEDGER_TAG`].
pub(crate) fn encode_with(
    artifact: &UseArtifact,
    trusted_sources: &[TrustedSource],
    limits: &UseLimits,
    more: impl FnOnce(&[(u32, u32)]) -> Result<Vec<Extension>, Error>,
) -> Result<Vec<u8>, Error> {
    let base = &artifact.base;
    if artifact.uses.len() > limits.uses {
        return Err(Error::Limit("place uses"));
    }
    if artifact.ledgers.len() > limits.base.bodies {
        return Err(Error::Limit("bodies"));
    }
    if !base.extensions.is_empty() || base.sources.len() != 1 {
        return Err(Error::UnsupportedSchema);
    }
    let body_order = order(&base.bodies, |x, y| {
        (x.opaque_def_path_hash, x.diagnostic_name.as_bytes())
            .cmp(&(y.opaque_def_path_hash, y.diagnostic_name.as_bytes()))
    })?;
    let body_map = make_id_map(&base.bodies, &body_order, |body| body.id)?;
    let source = &base.sources[0];

    let mut uses = reserve(artifact.uses.len())?;
    for row in &artifact.uses {
        if row.source_id != source.id {
            return Err(Error::Malformed("place use"));
        }
        let canonical = PlaceUse {
            body: map_id(&body_map, row.body)?,
            source_id: 0,
            ..*row
        };
        validate_row(&canonical, base.bodies.len(), source.byte_length)?;
        uses.push(canonical);
    }
    uses.sort_unstable_by_key(PlaceUse::key);
    let mut ledgers = reserve(artifact.ledgers.len())?;
    for ledger in &artifact.ledgers {
        ledgers.push(UseLedger {
            body: map_id(&body_map, ledger.body)?,
            ..*ledger
        });
    }
    ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_closed(&uses, &ledgers, base.bodies.len())?;

    let mut extended = base.clone();
    extended.minor = 1;
    extended.extensions = reserve(uses.len() + ledgers.len())?;
    for row in &uses {
        extended.extensions.push(Extension {
            tag: PLACE_USE_TAG,
            payload: pack_use(row)?,
        });
    }
    for ledger in &ledgers {
        extended.extensions.push(Extension {
            tag: USE_LEDGER_TAG,
            payload: pack_ledger(ledger)?,
        });
    }
    let more = more(&body_map)?;
    extended
        .extensions
        .try_reserve_exact(more.len())
        .map_err(|_| Error::Limit("allocation"))?;
    extended.extensions.extend(more);
    crate::encode(&extended, trusted_sources, &limits.base)
}

/// Decodes a place-use file.
///
/// Returns the rows only when the underlying file is canonical for
/// `trusted_sources`, has minor version 1, carries only place-use and
/// ledger frames, every row is valid, no two rows share a key, and every
/// body has one closing ledger.
pub fn decode(
    bytes: &[u8],
    trusted_sources: &[TrustedSource],
    limits: &UseLimits,
) -> Result<UseArtifact, Error> {
    decode_with(bytes, trusted_sources, limits, |_| {
        Err(Error::UnsupportedSchema)
    })
}

/// [`decode`], handing every frame that is neither a place-use row nor a
/// use ledger to `other`.
pub(crate) fn decode_with(
    bytes: &[u8],
    trusted_sources: &[TrustedSource],
    limits: &UseLimits,
    mut other: impl FnMut(&Extension) -> Result<(), Error>,
) -> Result<UseArtifact, Error> {
    let mut base = crate::decode(bytes, trusted_sources, &limits.base)?;
    if base.minor != 1 || base.sources.len() != 1 {
        return Err(Error::UnsupportedSchema);
    }
    let source_bytes = base.sources[0].byte_length;
    let mut uses = Vec::new();
    let mut ledgers = Vec::new();
    for extension in &base.extensions {
        match extension.tag {
            PLACE_USE_TAG => {
                if uses.len() == limits.uses {
                    return Err(Error::Limit("place uses"));
                }
                let row = unpack_use(&extension.payload)?;
                validate_row(&row, base.bodies.len(), source_bytes)?;
                uses.try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                uses.push(row);
            }
            USE_LEDGER_TAG => {
                if ledgers.len() == limits.base.bodies {
                    return Err(Error::Limit("bodies"));
                }
                ledgers
                    .try_reserve(1)
                    .map_err(|_| Error::Limit("allocation"))?;
                ledgers.push(unpack_ledger(&extension.payload)?);
            }
            _ => other(extension)?,
        }
    }
    uses.sort_unstable_by_key(PlaceUse::key);
    ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_closed(&uses, &ledgers, base.bodies.len())?;
    base.extensions = Vec::new();
    Ok(UseArtifact {
        base,
        uses,
        ledgers,
    })
}
