//! Loans and the variables an await keeps, as the borrow checker saw them.
//!
//! A **loan** is one borrow: the act of taking `&place` or `&mut place`.
//! The borrow checker computes, for every loan, the set of program points
//! at which the reference it produced may still be used. The loan is
//! **live** at those points. This module carries, for each loan written in
//! the source, the byte range of the borrow expression and its **live
//! extent**: the smallest byte range that contains the borrow expression
//! and every user-written statement at which the loan is live. Code
//! whose range lies wholly outside the live extent runs when the loan is
//! not live.
//!
//! A **stored variable** is one whose slot is part of the state an async
//! body (or a generator) keeps while it is suspended at a particular
//! `.await` or `yield`.
//!
//! Three frame kinds follow the call-resolution frames, in ascending tag
//! order: loans (`0x800C`), stored variables (`0x800D`) and one ledger per
//! body (`0x800E`) that counts both.
//!
//! Formal model: `formal/rocq/RustFactsLoanWire.v` (B0 to B6).

use crate::uses::{UseLedger, check_closed_counts, pack_ledger, reserve, u32_at, u64_at};
use crate::{Error, Extension, map_id};

/// Frame tag of a loan.
pub const LOAN_TAG: u16 = 0x800C;
/// Frame tag of a stored variable.
pub const STORED_TAG: u16 = 0x800D;
/// Frame tag of the per-body ledger that counts loans and stored
/// variables.
pub const LOAN_LEDGER_TAG: u16 = 0x800E;

/// Size of a loan frame payload.
pub const LOAN_BYTES: usize = 48;
/// Size of a stored-variable frame payload.
pub const STORED_BYTES: usize = 48;

/// `&place`.
pub const LOAN_SHARED: u8 = 1;
/// `&mut place`.
pub const LOAN_MUTABLE: u8 = 2;
/// The `&mut` the compiler takes for the receiver or an argument of a
/// call, which becomes exclusive only when the call starts (a
/// **two-phase** borrow).
pub const LOAN_TWO_PHASE: u8 = 3;
/// The exclusive borrow a closure takes of a variable it assigns through.
pub const LOAN_UNIQUE: u8 = 4;

/// The loan is live at a point where the body suspends.
pub const LOAN_LIVE_AT_SUSPENSION: u8 = 1 << 0;
/// The loan is live where the body returns: the reference outlives the
/// call.
pub const LOAN_LIVE_AT_RETURN: u8 = 1 << 1;
/// A two-phase loan that the body activates.
pub const LOAN_ACTIVATED: u8 = 1 << 2;

/// The compiler leaves the variable out when it decides which traits the
/// future implements.
pub const STORED_IGNORED_FOR_TRAITS: u32 = 1 << 0;

/// One loan written in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Loan {
    /// Arbitrary caller body ID on encode; canonical zero-based ID on
    /// decode.
    pub body: u32,
    /// The borrow checker's number for the loan in its body.
    pub loan: u32,
    /// Caller source ID on encode; 0 on decode.
    pub source_id: u32,
    /// One of the `LOAN_*` kinds.
    pub kind: u8,
    /// Any of the `LOAN_LIVE_*` and `LOAN_ACTIVATED` bits.
    pub flags: u8,
    /// First byte of the borrow expression.
    pub start_byte: u64,
    /// One past its last byte.
    pub end_byte: u64,
    /// First byte of the live extent; at most `start_byte`.
    pub live_start: u64,
    /// One past the last byte of the live extent; at least `end_byte`.
    pub live_end: u64,
}

impl Loan {
    /// The row's unique key.
    #[must_use]
    pub const fn key(&self) -> (u32, u32) {
        (self.body, self.loan)
    }

    /// Whether the byte range `start..end` lies wholly outside the live
    /// extent: it ends at or before the extent starts, or starts at or
    /// after the extent ends. The loan is not live at any user-written
    /// statement inside such a range.
    #[must_use]
    pub const fn is_over_in(&self, start: u64, end: u64) -> bool {
        end <= self.live_start || self.live_end <= start
    }
}

/// One variable kept in the state of a suspended body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoredVariable {
    /// Arbitrary caller body ID on encode; canonical zero-based ID on
    /// decode. The suspending body.
    pub body: u32,
    /// Caller source ID on encode; 0 on decode.
    pub source_id: u32,
    /// Any of the `STORED_*` bits.
    pub flags: u32,
    /// First byte of the suspension: the `await` keyword or the `yield`
    /// expression.
    pub suspension_start: u64,
    /// One past its last byte.
    pub suspension_end: u64,
    /// First byte of the variable's name where it is bound.
    pub declaration_start: u64,
    /// One past its last byte.
    pub declaration_end: u64,
}

impl StoredVariable {
    /// The row's unique key.
    #[must_use]
    pub const fn key(&self) -> (u32, u64, u64) {
        (self.body, self.suspension_start, self.declaration_start)
    }
}

/// The loan rows of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoanRows {
    /// Loan rows. Decoding returns them ordered by key.
    pub loans: Vec<Loan>,
    /// Stored-variable rows. Decoding returns them ordered by key.
    pub stored: Vec<StoredVariable>,
    /// One ledger per body, counting loans and stored variables together.
    pub ledgers: Vec<UseLedger>,
}

const fn in_source(start: u64, end: u64, source_bytes: u64) -> bool {
    start < end && end <= source_bytes
}

/// Whether `loan` satisfies every per-row rule, for a file with `bodies`
/// bodies whose source text is `source_bytes` long.
pub fn validate_loan(loan: &Loan, bodies: usize, source_bytes: u64) -> Result<(), Error> {
    let known_flags = LOAN_LIVE_AT_SUSPENSION | LOAN_LIVE_AT_RETURN | LOAN_ACTIVATED;
    let valid = (loan.body as usize) < bodies
        && loan.source_id == 0
        && matches!(
            loan.kind,
            LOAN_SHARED | LOAN_MUTABLE | LOAN_TWO_PHASE | LOAN_UNIQUE
        )
        && loan.flags & !known_flags == 0
        && (loan.kind == LOAN_TWO_PHASE || loan.flags & LOAN_ACTIVATED == 0)
        && in_source(loan.start_byte, loan.end_byte, source_bytes)
        && loan.live_start <= loan.start_byte
        && loan.end_byte <= loan.live_end
        && loan.live_end <= source_bytes;
    if valid {
        Ok(())
    } else {
        Err(Error::Malformed("loan"))
    }
}

/// Whether `stored` satisfies every per-row rule.
pub fn validate_stored(
    stored: &StoredVariable,
    bodies: usize,
    source_bytes: u64,
) -> Result<(), Error> {
    let valid = (stored.body as usize) < bodies
        && stored.source_id == 0
        && stored.flags & !STORED_IGNORED_FOR_TRAITS == 0
        && in_source(stored.suspension_start, stored.suspension_end, source_bytes)
        && in_source(
            stored.declaration_start,
            stored.declaration_end,
            source_bytes,
        );
    if valid {
        Ok(())
    } else {
        Err(Error::Malformed("stored variable"))
    }
}

/// Checks the rules that span rows: unique keys, and one ledger per body
/// that closes over loans and stored variables together. Both slices must
/// be ordered.
fn check_closed(rows: &LoanRows, bodies: usize) -> Result<(), Error> {
    if rows
        .loans
        .windows(2)
        .any(|pair| pair[0].key() == pair[1].key())
    {
        return Err(Error::Malformed("duplicate loan"));
    }
    if rows
        .stored
        .windows(2)
        .any(|pair| pair[0].key() == pair[1].key())
    {
        return Err(Error::Malformed("duplicate stored variable"));
    }
    let mut row_bodies = reserve(rows.loans.len() + rows.stored.len())?;
    row_bodies.extend(rows.loans.iter().map(|loan| loan.body));
    row_bodies.extend(rows.stored.iter().map(|stored| stored.body));
    row_bodies.sort_unstable();
    check_closed_counts(row_bodies.into_iter(), &rows.ledgers, bodies)
}

fn pack_loan(loan: &Loan) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(LOAN_BYTES)?;
    for field in [loan.body, loan.loan, loan.source_id] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&[loan.kind, loan.flags, 0, 0]);
    for field in [
        loan.start_byte,
        loan.end_byte,
        loan.live_start,
        loan.live_end,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    Ok(bytes)
}

fn unpack_loan(bytes: &[u8]) -> Result<Loan, Error> {
    if bytes.len() != LOAN_BYTES || bytes[14] != 0 || bytes[15] != 0 {
        return Err(Error::Malformed("loan frame"));
    }
    Ok(Loan {
        body: u32_at(bytes, 0),
        loan: u32_at(bytes, 4),
        source_id: u32_at(bytes, 8),
        kind: bytes[12],
        flags: bytes[13],
        start_byte: u64_at(bytes, 16),
        end_byte: u64_at(bytes, 24),
        live_start: u64_at(bytes, 32),
        live_end: u64_at(bytes, 40),
    })
}

fn pack_stored(stored: &StoredVariable) -> Result<Vec<u8>, Error> {
    let mut bytes = reserve(STORED_BYTES)?;
    for field in [stored.body, stored.source_id, stored.flags, 0] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    for field in [
        stored.suspension_start,
        stored.suspension_end,
        stored.declaration_start,
        stored.declaration_end,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    Ok(bytes)
}

fn unpack_stored(bytes: &[u8]) -> Result<StoredVariable, Error> {
    if bytes.len() != STORED_BYTES || u32_at(bytes, 12) != 0 {
        return Err(Error::Malformed("stored variable frame"));
    }
    Ok(StoredVariable {
        body: u32_at(bytes, 0),
        source_id: u32_at(bytes, 4),
        flags: u32_at(bytes, 8),
        suspension_start: u64_at(bytes, 16),
        suspension_end: u64_at(bytes, 24),
        declaration_start: u64_at(bytes, 32),
        declaration_end: u64_at(bytes, 40),
    })
}

/// The canonical frames of `rows`: body IDs mapped through `body_map`,
/// rows validated and ordered, cross-row rules checked.
///
/// `source_id` is the caller's ID of the one source file; every row must
/// name it.
pub(crate) fn frames(
    rows: &LoanRows,
    body_map: &[(u32, u32)],
    source_id: u32,
    bodies: usize,
    source_bytes: u64,
) -> Result<Vec<Extension>, Error> {
    let mut canonical = LoanRows {
        loans: reserve(rows.loans.len())?,
        stored: reserve(rows.stored.len())?,
        ledgers: reserve(rows.ledgers.len())?,
    };
    for loan in &rows.loans {
        if loan.source_id != source_id {
            return Err(Error::Malformed("loan"));
        }
        let row = Loan {
            body: map_id(body_map, loan.body)?,
            source_id: 0,
            ..*loan
        };
        validate_loan(&row, bodies, source_bytes)?;
        canonical.loans.push(row);
    }
    for stored in &rows.stored {
        if stored.source_id != source_id {
            return Err(Error::Malformed("stored variable"));
        }
        let row = StoredVariable {
            body: map_id(body_map, stored.body)?,
            source_id: 0,
            ..*stored
        };
        validate_stored(&row, bodies, source_bytes)?;
        canonical.stored.push(row);
    }
    for ledger in &rows.ledgers {
        canonical.ledgers.push(UseLedger {
            body: map_id(body_map, ledger.body)?,
            ..*ledger
        });
    }
    canonical.loans.sort_unstable_by_key(Loan::key);
    canonical.stored.sort_unstable_by_key(StoredVariable::key);
    canonical.ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_closed(&canonical, bodies)?;
    let mut frames =
        reserve(canonical.loans.len() + canonical.stored.len() + canonical.ledgers.len())?;
    for loan in &canonical.loans {
        frames.push(Extension {
            tag: LOAN_TAG,
            payload: pack_loan(loan)?,
        });
    }
    for stored in &canonical.stored {
        frames.push(Extension {
            tag: STORED_TAG,
            payload: pack_stored(stored)?,
        });
    }
    for ledger in &canonical.ledgers {
        frames.push(Extension {
            tag: LOAN_LEDGER_TAG,
            payload: pack_ledger(ledger)?,
        });
    }
    Ok(frames)
}

/// Adds the row of one frame to `rows`. Returns `false` when the tag is
/// not a loan tag, so the caller can try its other kinds.
///
/// `row_limit` bounds each of the two row kinds; `body_limit` bounds the
/// ledgers.
pub(crate) fn accept(
    rows: &mut LoanRows,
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
        LOAN_TAG => push(
            &mut rows.loans,
            unpack_loan(&extension.payload)?,
            row_limit,
            "loans",
        )?,
        STORED_TAG => push(
            &mut rows.stored,
            unpack_stored(&extension.payload)?,
            row_limit,
            "stored variables",
        )?,
        LOAN_LEDGER_TAG => push(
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
pub(crate) fn finish(rows: &mut LoanRows, bodies: usize, source_bytes: u64) -> Result<(), Error> {
    for loan in &rows.loans {
        validate_loan(loan, bodies, source_bytes)?;
    }
    for stored in &rows.stored {
        validate_stored(stored, bodies, source_bytes)?;
    }
    rows.loans.sort_unstable_by_key(Loan::key);
    rows.stored.sort_unstable_by_key(StoredVariable::key);
    rows.ledgers.sort_unstable_by_key(|ledger| ledger.body);
    check_closed(rows, bodies)
}
