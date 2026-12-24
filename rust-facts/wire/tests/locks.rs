//! Property tests extracted from `formal/rocq/RustFactsLockWire.v`
//! (A0 to A6), plus golden frames.

use libcpg_rust_fact_wire::Error;
use libcpg_rust_fact_wire::events::{EventArtifact, EventLimits, decode, encode};
use libcpg_rust_fact_wire::locks::{
    LOCK_BYTES, LOCK_EXCLUSIVE, LOCK_LEDGER_TAG, LOCK_SHARED, LOCK_TAG, LockAcquisition, LockRows,
    PRIMITIVE_MUTEX, PRIMITIVE_RWLOCK, RESOURCE_FIELD, RESOURCE_STATIC, RESOURCE_UNTRACED,
    validate_lock,
};
use libcpg_rust_fact_wire::resolution::NO_DEFINITION;
use libcpg_rust_fact_wire::uses::{UseArtifact, UseLedger};
use proptest::prelude::*;

mod support;
use support::{SOURCE_BYTES, base, closing, no_loans, no_resolutions, trusted};

/// An artifact with no rows but the given lock rows.
fn artifact(locks: LockRows) -> EventArtifact {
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
        loans: no_loans(),
        locks,
    }
}

fn bytes_of(locks: LockRows) -> Result<Vec<u8>, Error> {
    encode(&artifact(locks), &[trusted()], &EventLimits::local_test())
}

fn decoded(bytes: &[u8]) -> Result<LockRows, Error> {
    decode(bytes, &[trusted()], &EventLimits::local_test()).map(|file| file.locks)
}

const NAME: [u8; 16] = [7; 16];

/// A valid acquisition ending block `basic_block` of body `body`.
fn lock(
    body: u32,
    basic_block: u32,
    primitive: u8,
    mode: u8,
    resource_kind: u8,
) -> LockAcquisition {
    let traced = resource_kind != RESOURCE_UNTRACED;
    LockAcquisition {
        body,
        basic_block,
        source_id: 0,
        mode,
        primitive,
        resource_kind,
        resource: if traced { NAME } else { NO_DEFINITION },
        call_start: 20,
        call_end: 31,
        resource_start: if traced { 3 } else { 0 },
        resource_end: if traced { 7 } else { 0 },
        guard_start: 12,
        guard_end: 16,
    }
}

fn ledgers_for(rows: &LockRows, excluded: u64) -> Vec<UseLedger> {
    let bodies: Vec<u32> = rows.acquisitions.iter().map(|row| row.body).collect();
    closing(bodies.into_iter(), excluded)
}

/// The primitive and mode pairs the standard library has.
fn shapes() -> impl Strategy<Value = (u8, u8)> {
    prop::sample::select(vec![
        (PRIMITIVE_MUTEX, LOCK_EXCLUSIVE),
        (PRIMITIVE_RWLOCK, LOCK_EXCLUSIVE),
        (PRIMITIVE_RWLOCK, LOCK_SHARED),
    ])
}

fn resource_kinds() -> impl Strategy<Value = u8> {
    prop::sample::select(vec![RESOURCE_STATIC, RESOURCE_FIELD, RESOURCE_UNTRACED])
}

/// Valid rows with distinct keys and closing ledgers.
fn valid_rows() -> impl Strategy<Value = LockRows> {
    (
        prop::collection::btree_set((0_u32..2, 0_u32..8), 0..6),
        prop::collection::vec(
            (shapes(), resource_kinds(), any::<bool>(), any::<bool>()),
            6,
        ),
        0_u64..3,
    )
        .prop_map(|(keys, details, excluded)| {
            let acquisitions = keys
                .into_iter()
                .zip(details)
                .map(
                    |((body, block), ((primitive, mode), kind, temporary, outside))| {
                        let mut row = lock(body, block, primitive, mode, kind);
                        if temporary {
                            (row.guard_start, row.guard_end) = (0, 0);
                        }
                        if outside {
                            (row.resource_start, row.resource_end) = (0, 0);
                        }
                        row
                    },
                )
                .collect();
            let mut rows = LockRows {
                acquisitions,
                ledgers: vec![],
            };
            rows.ledgers = ledgers_for(&rows, excluded);
            rows
        })
}

/// Acquisitions whose every field may break a rule.
fn arbitrary_lock() -> impl Strategy<Value = LockAcquisition> {
    (
        (0_u32..4, 0_u32..2, 0_u8..4, 0_u8..4, 0_u8..5, any::<bool>()),
        (0_u64..70, 0_u64..70),
        (0_u64..70, 0_u64..70, any::<bool>()),
        (0_u64..70, 0_u64..70, any::<bool>()),
    )
        .prop_map(
            |(
                (body, source_id, mode, primitive, resource_kind, named),
                (call_start, call_end),
                (resource_start, resource_end, no_resource_range),
                (guard_start, guard_end, no_guard_range),
            )| {
                let absent = |none: bool, range: (u64, u64)| if none { (0, 0) } else { range };
                let (resource_start, resource_end) =
                    absent(no_resource_range, (resource_start, resource_end));
                let (guard_start, guard_end) = absent(no_guard_range, (guard_start, guard_end));
                LockAcquisition {
                    body,
                    basic_block: 0,
                    source_id,
                    mode,
                    primitive,
                    resource_kind,
                    resource: if named { NAME } else { NO_DEFINITION },
                    call_start,
                    call_end,
                    resource_start,
                    resource_end,
                    guard_start,
                    guard_end,
                }
            },
        )
}

/// The model's `is_optional_range`.
fn optional_range(start: u64, end: u64) -> bool {
    (start == 0 && end == 0) || (start < end && end <= SOURCE_BYTES)
}

proptest! {
    #[test]
    fn prop_a0_decoding_returns_exactly_the_encoded_rows(rows in valid_rows(), reverse in any::<bool>()) {
        let mut shuffled = rows.clone();
        if reverse {
            shuffled.acquisitions.reverse();
            shuffled.ledgers.reverse();
        }
        let bytes = bytes_of(shuffled).expect("valid rows encode");
        // The order the caller supplies rows in does not change the bytes.
        prop_assert_eq!(&bytes, &bytes_of(rows.clone()).expect("valid rows encode"));
        let back = decoded(&bytes).expect("canonical bytes decode");
        prop_assert!(back.reported());
        prop_assert_eq!(back, rows);
    }

    #[test]
    fn prop_a1_an_acquisition_is_accepted_exactly_when_it_is_valid(row in arbitrary_lock()) {
        let named = row.resource != NO_DEFINITION;
        let mode_fits = (row.primitive == PRIMITIVE_MUTEX && row.mode == LOCK_EXCLUSIVE)
            || (row.primitive == PRIMITIVE_RWLOCK
                && (row.mode == LOCK_EXCLUSIVE || row.mode == LOCK_SHARED));
        let traced = (row.resource_kind == RESOURCE_STATIC || row.resource_kind == RESOURCE_FIELD)
            && named
            && optional_range(row.resource_start, row.resource_end);
        let untraced = row.resource_kind == RESOURCE_UNTRACED
            && !named
            && row.resource_start == 0
            && row.resource_end == 0;
        let expected = row.body < 2
            && row.source_id == 0
            && mode_fits
            && (traced || untraced)
            && row.call_start < row.call_end
            && row.call_end <= SOURCE_BYTES
            && optional_range(row.guard_start, row.guard_end);
        prop_assert_eq!(validate_lock(&row, 2, SOURCE_BYTES).is_ok(), expected);
        // The encoder applies the same rule.
        let mut rows = LockRows { acquisitions: vec![row], ledgers: vec![] };
        rows.ledgers = ledgers_for(&rows, 0);
        prop_assert_eq!(bytes_of(rows).is_ok(), expected);
    }

    #[test]
    fn prop_a2_a_mutex_is_never_acquired_shared(kind in resource_kinds(), mode in 0_u8..4) {
        let row = lock(0, 0, PRIMITIVE_MUTEX, mode, kind);
        prop_assert_eq!(validate_lock(&row, 2, SOURCE_BYTES).is_ok(), mode == LOCK_EXCLUSIVE);
    }

    #[test]
    fn prop_a3_a_lock_is_named_exactly_when_it_is_traced(row in arbitrary_lock()) {
        if validate_lock(&row, 2, SOURCE_BYTES).is_ok() {
            prop_assert_eq!(row.resource != NO_DEFINITION, row.is_traced());
            prop_assert!(row.resource_range().is_none() || row.is_traced());
        }
    }

    #[test]
    fn prop_a4_a_closing_ledger_counts_every_acquisition(rows in valid_rows()) {
        for ledger in &rows.ledgers {
            let emitted = rows.acquisitions.iter().filter(|row| row.body == ledger.body).count() as u64;
            prop_assert_eq!(ledger.visited, emitted + ledger.excluded);
        }
        prop_assert!(bytes_of(rows.clone()).is_ok());
        // A ledger that counts one row fewer, or one more, does not close.
        for change in [-1_i64, 1] {
            let mut off = rows.clone();
            let ledger = &mut off.ledgers[0];
            let Some(emitted) = ledger.emitted.checked_add_signed(change) else { continue };
            ledger.emitted = emitted;
            ledger.visited = emitted + ledger.excluded;
            prop_assert_eq!(bytes_of(off), Err(Error::Incomplete));
        }
        // One ledger for each body: a missing one is refused.
        let mut short = rows;
        short.ledgers.pop();
        prop_assert_eq!(bytes_of(short), Err(Error::Incomplete));
    }

    #[test]
    fn prop_a5_rows_without_ledgers_hold_no_acquisition(rows in valid_rows()) {
        let unreported = LockRows { acquisitions: rows.acquisitions, ledgers: vec![] };
        let accepted = bytes_of(unreported.clone());
        prop_assert_eq!(accepted.is_ok(), unreported.acquisitions.is_empty());
        if let Ok(bytes) = accepted {
            // No lock frame is written, and the file reads back as not reported.
            let file = libcpg_rust_fact_wire::decode(
                &bytes,
                &[trusted()],
                &EventLimits::local_test().uses.base,
            )
            .expect("the base file decodes");
            prop_assert!(file.extensions.iter().all(|frame| frame.tag < LOCK_TAG));
            let back = decoded(&bytes).expect("a file without lock frames decodes");
            prop_assert!(!back.reported());
            prop_assert!(back.acquisitions.is_empty());
        }
    }

    #[test]
    fn prop_a6_acquisition_keys_are_unique(rows in valid_rows(), pick in any::<prop::sample::Index>()) {
        let keys: Vec<_> = rows.acquisitions.iter().map(LockAcquisition::key).collect();
        let back = decoded(&bytes_of(rows.clone()).expect("valid rows encode")).expect("decodes");
        prop_assert!(back.acquisitions.windows(2).all(|pair| pair[0].key() < pair[1].key()));
        if !keys.is_empty() {
            let mut repeated = rows.clone();
            let again = LockAcquisition {
                call_end: 40,
                ..rows.acquisitions[pick.index(keys.len())]
            };
            repeated.acquisitions.push(again);
            repeated.ledgers = ledgers_for(&repeated, 0);
            prop_assert_eq!(bytes_of(repeated), Err(Error::Malformed("duplicate lock acquisition")));
        }
    }
}

#[test]
fn golden_lock_frame_layout() {
    let rows = LockRows {
        acquisitions: vec![lock(1, 5, PRIMITIVE_RWLOCK, LOCK_SHARED, RESOURCE_FIELD)],
        ledgers: vec![
            UseLedger {
                body: 0,
                visited: 2,
                emitted: 0,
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
    let locks = frames(LOCK_TAG);
    assert_eq!(locks.len(), 1);
    let frame = &locks[0];
    assert_eq!(frame.len(), LOCK_BYTES);
    assert_eq!(frame[..12], [1, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        frame[12..16],
        [LOCK_SHARED, PRIMITIVE_RWLOCK, RESOURCE_FIELD, 0]
    );
    assert_eq!(frame[16..32], NAME);
    for (offset, value) in [(32, 20_u64), (40, 31), (48, 3), (56, 7), (64, 12), (72, 16)] {
        assert_eq!(frame[offset..offset + 8], value.to_le_bytes(), "{offset}");
    }
    assert_eq!(frames(LOCK_LEDGER_TAG).len(), 2);
    // The lock frames follow every earlier frame kind.
    let tags: Vec<u16> = file
        .extensions
        .iter()
        .map(|extension| extension.tag)
        .collect();
    assert!(tags.windows(2).all(|pair| pair[0] <= pair[1]), "{tags:?}");
    assert_eq!(tags.last(), Some(&LOCK_LEDGER_TAG));
}

#[test]
fn nonzero_padding_is_refused() {
    let rows = LockRows {
        acquisitions: vec![lock(0, 0, PRIMITIVE_MUTEX, LOCK_EXCLUSIVE, RESOURCE_STATIC)],
        ledgers: closing([0_u32].into_iter(), 0),
    };
    let bytes = bytes_of(rows).expect("rows encode");
    let limits = EventLimits::local_test();
    let mut file = libcpg_rust_fact_wire::decode(&bytes, &[trusted()], &limits.uses.base)
        .expect("the base file decodes");
    let frame = file
        .extensions
        .iter_mut()
        .find(|extension| extension.tag == LOCK_TAG)
        .expect("the frame is present");
    frame.payload[15] = 1;
    let bytes = libcpg_rust_fact_wire::encode(&file, &[trusted()], &limits.uses.base)
        .expect("the base codec does not read extension payloads");
    assert_eq!(
        decode(&bytes, &[trusted()], &limits).map(|file| file.locks),
        Err(Error::Malformed("lock acquisition frame"))
    );
}

#[test]
fn more_acquisitions_than_the_limit_are_refused() {
    let mut limits = EventLimits::local_test();
    limits.locks = 1;
    let mut rows = LockRows {
        acquisitions: vec![
            lock(0, 0, PRIMITIVE_MUTEX, LOCK_EXCLUSIVE, RESOURCE_STATIC),
            lock(0, 1, PRIMITIVE_MUTEX, LOCK_EXCLUSIVE, RESOURCE_UNTRACED),
        ],
        ledgers: vec![],
    };
    rows.ledgers = ledgers_for(&rows, 0);
    assert_eq!(
        encode(&artifact(rows.clone()), &[trusted()], &limits),
        Err(Error::Limit("lock acquisitions"))
    );
    let bytes = bytes_of(rows).expect("rows encode within the default limit");
    assert_eq!(
        decode(&bytes, &[trusted()], &limits).map(|file| file.locks),
        Err(Error::Limit("lock acquisitions"))
    );
}
