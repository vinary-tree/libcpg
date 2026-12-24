//! Property tests extracted from `formal/rocq/RustFactsLoanWire.v`
//! (B0 to B6), plus golden frames.

use libcpg_rust_fact_wire::Error;
use libcpg_rust_fact_wire::events::{EventArtifact, EventLimits, decode, encode};
use libcpg_rust_fact_wire::loans::{
    LOAN_ACTIVATED, LOAN_BYTES, LOAN_LEDGER_TAG, LOAN_LIVE_AT_RETURN, LOAN_LIVE_AT_SUSPENSION,
    LOAN_MUTABLE, LOAN_SHARED, LOAN_TAG, LOAN_TWO_PHASE, LOAN_UNIQUE, Loan, LoanRows, STORED_BYTES,
    STORED_IGNORED_FOR_TRAITS, STORED_TAG, StoredVariable, validate_loan, validate_stored,
};
use libcpg_rust_fact_wire::uses::{UseArtifact, UseLedger};
use proptest::prelude::*;

mod support;
use support::{SOURCE_BYTES, base, closing, no_locks, no_resolutions, trusted};

/// An artifact with no rows but the given loan rows.
fn artifact(loans: LoanRows) -> EventArtifact {
    let empty = || closing(core::iter::empty(), 0);
    EventArtifact {
        uses: UseArtifact {
            base: base(0, 1),
            uses: vec![],
            ledgers: empty(),
        },
        events: vec![],
        ledgers: empty(),
        suspensions: vec![],
        captures: vec![],
        capture_ledgers: empty(),
        resolution: no_resolutions(),
        loans,
        locks: no_locks(),
    }
}

fn bytes_of(loans: LoanRows) -> Result<Vec<u8>, Error> {
    encode(&artifact(loans), &[trusted()], &EventLimits::local_test())
}

fn decoded(bytes: &[u8]) -> Result<LoanRows, Error> {
    decode(bytes, &[trusted()], &EventLimits::local_test()).map(|file| file.loans)
}

/// A valid loan `loan` of body `body`.
fn loan(body: u32, loan: u32, kind: u8, flags: u8) -> Loan {
    Loan {
        body,
        loan,
        source_id: 0,
        kind,
        flags,
        start_byte: 4,
        end_byte: 9,
        live_start: 2,
        live_end: 30,
    }
}

/// A valid stored variable of body `body`; `slot` makes its key distinct.
fn stored(body: u32, slot: u64, flags: u32) -> StoredVariable {
    StoredVariable {
        body,
        source_id: 0,
        flags,
        suspension_start: 40,
        suspension_end: 45,
        declaration_start: slot,
        declaration_end: slot + 1,
    }
}

fn ledgers_for(rows: &LoanRows, excluded: u64) -> Vec<UseLedger> {
    let bodies: Vec<u32> = rows
        .loans
        .iter()
        .map(|row| row.body)
        .chain(rows.stored.iter().map(|row| row.body))
        .collect();
    closing(bodies.into_iter(), excluded)
}

fn kinds() -> impl Strategy<Value = u8> {
    prop::sample::select(vec![LOAN_SHARED, LOAN_MUTABLE, LOAN_TWO_PHASE, LOAN_UNIQUE])
}

/// Valid rows with distinct keys and closing ledgers.
fn valid_rows() -> impl Strategy<Value = LoanRows> {
    (
        prop::collection::btree_set((0_u32..2, 0_u32..8), 0..6),
        prop::collection::vec((kinds(), 0_u8..4, any::<bool>()), 6),
        prop::collection::btree_set((0_u32..2, 0_u64..20), 0..6),
        prop::collection::vec(0_u32..2, 6),
        0_u64..3,
    )
        .prop_map(|(loan_keys, shapes, stored_keys, stored_flags, excluded)| {
            let loans = loan_keys
                .into_iter()
                .zip(shapes)
                .map(|((body, index), (kind, live, activated))| {
                    let activation = if kind == LOAN_TWO_PHASE && activated {
                        LOAN_ACTIVATED
                    } else {
                        0
                    };
                    loan(body, index, kind, live | activation)
                })
                .collect();
            let stored = stored_keys
                .into_iter()
                .zip(stored_flags)
                .map(|((body, slot), flags)| stored(body, slot, flags))
                .collect();
            let mut rows = LoanRows {
                loans,
                stored,
                ledgers: vec![],
            };
            rows.ledgers = ledgers_for(&rows, excluded);
            rows
        })
}

/// Loans whose every field may break a rule.
fn arbitrary_loan() -> impl Strategy<Value = Loan> {
    (
        (0_u32..4, 0_u32..3, 0_u32..2, 0_u8..7, 0_u8..17),
        (0_u64..70, 0_u64..70, 0_u64..70, 0_u64..70),
    )
        .prop_map(
            |((body, loan, source_id, kind, flags), (start, end, first, live))| Loan {
                body,
                loan,
                source_id,
                kind,
                flags,
                start_byte: start,
                end_byte: end,
                live_start: first,
                live_end: live,
            },
        )
}

proptest! {
    #[test]
    fn prop_b0_decoding_returns_exactly_the_encoded_rows(rows in valid_rows(), reverse in any::<bool>()) {
        let mut shuffled = rows.clone();
        if reverse {
            shuffled.loans.reverse();
            shuffled.stored.reverse();
            shuffled.ledgers.reverse();
        }
        let bytes = bytes_of(shuffled).expect("valid rows encode");
        // The order the caller supplies rows in does not change the bytes.
        prop_assert_eq!(&bytes, &bytes_of(rows.clone()).expect("valid rows encode"));
        let back = decoded(&bytes).expect("canonical bytes decode");
        prop_assert_eq!(back, rows);
    }

    #[test]
    fn prop_b1_a_loan_is_accepted_exactly_when_it_is_valid(row in arbitrary_loan()) {
        let known = LOAN_LIVE_AT_SUSPENSION | LOAN_LIVE_AT_RETURN | LOAN_ACTIVATED;
        let expected = row.body < 2
            && row.source_id == 0
            && (1..=4).contains(&row.kind)
            && row.flags & !known == 0
            && (row.flags & LOAN_ACTIVATED == 0 || row.kind == LOAN_TWO_PHASE)
            && row.start_byte < row.end_byte
            && row.live_start <= row.start_byte
            && row.end_byte <= row.live_end
            && row.live_end <= SOURCE_BYTES;
        prop_assert_eq!(validate_loan(&row, 2, SOURCE_BYTES).is_ok(), expected);
        // The codec agrees with the rule.
        let rows = LoanRows { loans: vec![row], stored: vec![], ledgers: vec![] };
        let rows = LoanRows { ledgers: ledgers_for(&rows, 0), ..rows };
        if row.body < 2 {
            prop_assert_eq!(bytes_of(rows).is_ok(), expected);
        }
    }

    #[test]
    fn prop_b2_code_outside_the_live_extent_is_outside_the_borrow(
        row in arbitrary_loan(),
        range in (0_u64..80, 1_u64..10),
    ) {
        let (first, last) = (range.0, range.0 + range.1);
        if validate_loan(&row, 2, SOURCE_BYTES).is_ok() {
            if row.is_over_in(first, last) {
                prop_assert!(last <= row.start_byte || row.end_byte <= first);
            }
            // The borrow expression is inside its own live extent.
            prop_assert!(!row.is_over_in(row.start_byte, row.end_byte));
        }
        // An extent that does not contain the borrow is refused.
        let late = Loan { live_start: 5, ..loan(0, 0, LOAN_SHARED, 0) };
        prop_assert_eq!(validate_loan(&late, 2, SOURCE_BYTES), Err(Error::Malformed("loan")));
        let early = Loan { live_end: 8, ..loan(0, 0, LOAN_SHARED, 0) };
        prop_assert_eq!(validate_loan(&early, 2, SOURCE_BYTES), Err(Error::Malformed("loan")));
    }

    #[test]
    fn prop_b3_only_a_two_phase_loan_is_activated(kind in kinds(), live in 0_u8..4) {
        let row = loan(0, 0, kind, live | LOAN_ACTIVATED);
        prop_assert_eq!(validate_loan(&row, 2, SOURCE_BYTES).is_ok(), kind == LOAN_TWO_PHASE);
    }

    #[test]
    fn prop_b4_a_stored_variable_is_accepted_exactly_when_it_is_valid(
        body in 0_u32..4,
        source_id in 0_u32..2,
        flags in 0_u32..4,
        suspension in (0_u64..70, 0_u64..70),
        declaration in (0_u64..70, 0_u64..70),
    ) {
        let row = StoredVariable {
            body,
            source_id,
            flags,
            suspension_start: suspension.0,
            suspension_end: suspension.1,
            declaration_start: declaration.0,
            declaration_end: declaration.1,
        };
        let expected = body < 2
            && source_id == 0
            && flags & !STORED_IGNORED_FOR_TRAITS == 0
            && suspension.0 < suspension.1
            && suspension.1 <= SOURCE_BYTES
            && declaration.0 < declaration.1
            && declaration.1 <= SOURCE_BYTES;
        prop_assert_eq!(validate_stored(&row, 2, SOURCE_BYTES).is_ok(), expected);
    }

    #[test]
    fn prop_b5_one_ledger_counts_loans_and_stored_variables_together(rows in valid_rows()) {
        let bytes = bytes_of(rows.clone()).expect("valid rows encode");
        let back = decoded(&bytes).expect("canonical bytes decode");
        for (body, ledger) in back.ledgers.iter().enumerate() {
            let emitted = rows.loans.iter().filter(|row| row.body as usize == body).count()
                + rows.stored.iter().filter(|row| row.body as usize == body).count();
            prop_assert_eq!(ledger.emitted, emitted as u64);
            prop_assert_eq!(ledger.visited, ledger.emitted + ledger.excluded);
        }
        // A ledger that counts only the loans no longer closes.
        if !rows.stored.is_empty() {
            let mut only_loans = rows.clone();
            only_loans.ledgers =
                closing(rows.loans.iter().map(|row| row.body).collect::<Vec<_>>().into_iter(), 0);
            prop_assert_eq!(bytes_of(only_loans), Err(Error::Incomplete));
        }
        // A file with no loan ledger at all is incomplete.
        let mut none = rows.clone();
        none.ledgers.clear();
        prop_assert_eq!(bytes_of(none), Err(Error::Incomplete));
    }

    #[test]
    fn prop_b6_loan_keys_and_stored_keys_are_unique(rows in valid_rows(), pick in any::<prop::sample::Index>()) {
        let back = decoded(&bytes_of(rows.clone()).expect("valid rows encode")).expect("decodes");
        prop_assert!(back.loans.windows(2).all(|pair| pair[0].key() < pair[1].key()));
        prop_assert!(back.stored.windows(2).all(|pair| pair[0].key() < pair[1].key()));
        // Repeating any row's key is refused.
        if !rows.loans.is_empty() {
            let mut repeated = rows.clone();
            let again = Loan { kind: LOAN_SHARED, flags: 0, ..rows.loans[pick.index(rows.loans.len())] };
            repeated.loans.push(again);
            repeated.ledgers = ledgers_for(&repeated, 0);
            prop_assert_eq!(bytes_of(repeated), Err(Error::Malformed("duplicate loan")));
        }
        if !rows.stored.is_empty() {
            let mut repeated = rows.clone();
            let again = StoredVariable {
                declaration_end: 60,
                ..rows.stored[pick.index(rows.stored.len())]
            };
            repeated.stored.push(again);
            repeated.ledgers = ledgers_for(&repeated, 0);
            prop_assert_eq!(bytes_of(repeated), Err(Error::Malformed("duplicate stored variable")));
        }
    }
}

#[test]
fn golden_loan_frame_layout() {
    let rows = LoanRows {
        loans: vec![loan(
            1,
            7,
            LOAN_TWO_PHASE,
            LOAN_ACTIVATED | LOAN_LIVE_AT_SUSPENSION,
        )],
        stored: vec![stored(0, 12, STORED_IGNORED_FOR_TRAITS)],
        ledgers: vec![
            UseLedger {
                body: 0,
                visited: 3,
                emitted: 1,
                excluded: 2,
            },
            UseLedger {
                body: 1,
                visited: 1,
                emitted: 1,
                excluded: 0,
            },
        ],
    };
    let bytes = bytes_of(rows).expect("golden rows encode");
    let file =
        libcpg_rust_fact_wire::decode(&bytes, &[trusted()], &EventLimits::local_test().uses.base)
            .expect("the base file decodes");
    let frames = |tag: u16| -> Vec<Vec<u8>> {
        file.extensions
            .iter()
            .filter(|extension| extension.tag == tag)
            .map(|extension| extension.payload.clone())
            .collect()
    };
    let loans = frames(LOAN_TAG);
    assert_eq!(loans.len(), 1);
    let frame = &loans[0];
    assert_eq!(frame.len(), LOAN_BYTES);
    assert_eq!(frame[..12], [1, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(frame[12], LOAN_TWO_PHASE);
    assert_eq!(frame[13], LOAN_ACTIVATED | LOAN_LIVE_AT_SUSPENSION);
    assert_eq!(frame[14..16], [0, 0]);
    assert_eq!(frame[16..24], 4_u64.to_le_bytes());
    assert_eq!(frame[24..32], 9_u64.to_le_bytes());
    assert_eq!(frame[32..40], 2_u64.to_le_bytes());
    assert_eq!(frame[40..48], 30_u64.to_le_bytes());
    let stored = frames(STORED_TAG);
    assert_eq!(stored.len(), 1);
    let frame = &stored[0];
    assert_eq!(frame.len(), STORED_BYTES);
    assert_eq!(
        frame[..16],
        [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(frame[16..24], 40_u64.to_le_bytes());
    assert_eq!(frame[24..32], 45_u64.to_le_bytes());
    assert_eq!(frame[32..40], 12_u64.to_le_bytes());
    assert_eq!(frame[40..48], 13_u64.to_le_bytes());
    assert_eq!(frames(LOAN_LEDGER_TAG).len(), 2);
    // The loan frames follow every earlier frame kind.
    let tags: Vec<u16> = file
        .extensions
        .iter()
        .map(|extension| extension.tag)
        .collect();
    assert!(tags.windows(2).all(|pair| pair[0] <= pair[1]), "{tags:?}");
}

#[test]
fn nonzero_padding_is_refused() {
    let rows = LoanRows {
        loans: vec![loan(0, 0, LOAN_SHARED, 0)],
        stored: vec![stored(0, 12, 0)],
        ledgers: closing([0_u32, 0].into_iter(), 0),
    };
    let bytes = bytes_of(rows).expect("rows encode");
    let limits = EventLimits::local_test();
    let mut file = libcpg_rust_fact_wire::decode(&bytes, &[trusted()], &limits.uses.base)
        .expect("the base file decodes");
    for (tag, offset) in [(LOAN_TAG, 14), (STORED_TAG, 12)] {
        let mut changed = file.clone();
        let frame = changed
            .extensions
            .iter_mut()
            .find(|extension| extension.tag == tag)
            .expect("the frame is present");
        frame.payload[offset] = 1;
        let bytes = libcpg_rust_fact_wire::encode(&changed, &[trusted()], &limits.uses.base)
            .expect("the base codec does not read extension payloads");
        assert!(
            decode(&bytes, &[trusted()], &limits).is_err(),
            "tag {tag:#x}"
        );
    }
    file.extensions.clear();
}
