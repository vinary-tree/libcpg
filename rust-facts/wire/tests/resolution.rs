//! Property tests extracted from `formal/rocq/RustFactsResolutionWire.v`
//! (V0 to V7), plus golden frames.

use libcpg_rust_fact_wire::Error;
use libcpg_rust_fact_wire::events::{EventArtifact, EventLimits, decode, encode};
use libcpg_rust_fact_wire::resolution::{
    CALL_BUILTIN, CALL_BYTES, CALL_CANDIDATE_BYTES, CALL_CANDIDATE_TAG, CALL_GENERIC,
    CALL_INDIRECT, CALL_STATIC, CALL_TAG, CALL_TRAIT_IMPL, CALL_TRAIT_PROVIDED, CALL_UNRESOLVED,
    CALL_VIRTUAL, CallCandidate, CallResolution, DOES_NOT_HOLD, FLAG_CANDIDATES_COMPLETE,
    FLAG_TARGET_IN_SOURCE, FLAG_TRAIT_METHOD, HOLDS, LOCAL_TYPE_BYTES, LOCAL_TYPE_TAG, LocalType,
    NO_DEFINITION, RESOLUTION_LEDGER_TAG, ResolutionRows, UNDECIDED, validate_call,
    validate_candidate, validate_local_type,
};
use libcpg_rust_fact_wire::uses::{UseArtifact, UseLedger};
use proptest::prelude::*;

mod support;
use support::{SOURCE_BYTES, base, closing, no_loans, no_locks, trusted};

const DECLARED: [u8; 16] = [0x11; 16];
const IMPLEMENTED: [u8; 16] = [0x22; 16];

/// An artifact with no rows but the given resolution rows.
fn artifact(resolution: ResolutionRows) -> EventArtifact {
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
        resolution,
        loans: no_loans(),
        locks: no_locks(),
    }
}

fn bytes_of(resolution: ResolutionRows) -> Result<Vec<u8>, Error> {
    encode(
        &artifact(resolution),
        &[trusted()],
        &EventLimits::local_test(),
    )
}

fn decoded(bytes: &[u8]) -> Result<ResolutionRows, Error> {
    decode(bytes, &[trusted()], &EventLimits::local_test()).map(|file| file.resolution)
}

/// A valid call of `kind` ending block `block` of body `body`, with
/// `candidates` candidate rows expected when the kind is open.
fn call(body: u32, block: u32, kind: u8, candidates: u16) -> CallResolution {
    let (flags, declared, resolved, target) = match kind {
        CALL_STATIC => (FLAG_TARGET_IN_SOURCE, DECLARED, DECLARED, (40, 44)),
        CALL_TRAIT_IMPL => (
            FLAG_TRAIT_METHOD | FLAG_TARGET_IN_SOURCE,
            DECLARED,
            IMPLEMENTED,
            (40, 44),
        ),
        CALL_TRAIT_PROVIDED => (FLAG_TRAIT_METHOD, DECLARED, DECLARED, (0, 0)),
        CALL_VIRTUAL | CALL_GENERIC => (FLAG_TRAIT_METHOD, DECLARED, NO_DEFINITION, (0, 0)),
        CALL_INDIRECT => (0, NO_DEFINITION, NO_DEFINITION, (0, 0)),
        _ => (0, DECLARED, NO_DEFINITION, (0, 0)),
    };
    CallResolution {
        body,
        basic_block: block,
        source_id: 0,
        kind,
        flags,
        candidates: if matches!(kind, CALL_VIRTUAL | CALL_GENERIC) {
            candidates
        } else {
            0
        },
        declared,
        resolved,
        call_start: 8,
        call_end: 20,
        target_start: target.0,
        target_end: target.1,
    }
}

fn candidates_of(call: &CallResolution) -> Vec<CallCandidate> {
    (0..u32::from(call.candidates))
        .map(|index| CallCandidate {
            body: call.body,
            basic_block: call.basic_block,
            index,
            source_id: 0,
            definition: [0x30 + index as u8; 16],
            target_start: 30,
            target_end: 34,
        })
        .collect()
}

fn local(body: u32, number: u32, codes: [u8; 4]) -> LocalType {
    LocalType {
        body,
        local: number,
        source_id: 0,
        copy: codes[0],
        send: codes[1],
        sync: codes[2],
        needs_drop: codes[3],
        declaration_start: 4,
        declaration_end: 9,
    }
}

/// Valid rows: calls with distinct keys and their candidates, variables
/// with distinct keys, and ledgers that close with `excluded` extra visits.
fn valid_rows() -> impl Strategy<Value = ResolutionRows> {
    (
        prop::collection::btree_map((0_u32..2, 0_u32..6), (1_u8..9, 0_u16..4), 0..8),
        prop::collection::btree_map(
            (0_u32..2, 1_u32..6),
            (1_u8..4, 1_u8..4, 1_u8..4, 1_u8..4),
            0..8,
        ),
        0_u64..3,
    )
        .prop_map(|(calls, locals, excluded)| {
            let calls: Vec<CallResolution> = calls
                .into_iter()
                .map(|((body, block), (kind, count))| call(body, block, kind, count))
                .collect();
            let candidates = calls.iter().flat_map(candidates_of).collect();
            let local_types: Vec<LocalType> = locals
                .into_iter()
                .map(|((body, number), (copy, send, sync, needs_drop))| {
                    // A Copy type never needs dropping.
                    let needs_drop = if copy == HOLDS && needs_drop == HOLDS {
                        DOES_NOT_HOLD
                    } else {
                        needs_drop
                    };
                    local(body, number, [copy, send, sync, needs_drop])
                })
                .collect();
            let ledgers = closing(
                calls
                    .iter()
                    .map(|row| row.body)
                    .chain(local_types.iter().map(|row| row.body))
                    .collect::<Vec<_>>()
                    .into_iter(),
                excluded,
            );
            ResolutionRows {
                calls,
                candidates,
                local_types,
                ledgers,
            }
        })
}

/// Calls whose every field may break a rule.
fn arbitrary_call() -> impl Strategy<Value = CallResolution> {
    (
        (0_u32..4, 0_u32..2, 0_u8..10, 0_u8..16, 0_u16..3),
        (0_u8..3, 0_u8..3),
        (0_u64..70, 0_u64..70),
        (0_u64..70, 0_u64..70),
    )
        .prop_map(
            |((body, source_id, kind, flags, candidates), hashes, called, target)| {
                let hash = |choice: u8| match choice {
                    0 => NO_DEFINITION,
                    1 => DECLARED,
                    _ => IMPLEMENTED,
                };
                CallResolution {
                    body,
                    basic_block: 0,
                    source_id,
                    kind,
                    flags,
                    candidates,
                    declared: hash(hashes.0),
                    resolved: hash(hashes.1),
                    call_start: called.0,
                    call_end: called.1,
                    target_start: target.0,
                    target_end: target.1,
                }
            },
        )
}

/// The acceptance rule of the model, written out independently of the
/// implementation.
fn model_accepts(call: &CallResolution, bodies: usize, source_bytes: u64) -> bool {
    let in_source = |start: u64, end: u64| start < end && end <= source_bytes;
    let trait_method = call.flags & FLAG_TRAIT_METHOD != 0;
    let target_in_source = call.flags & FLAG_TARGET_IN_SOURCE != 0;
    let complete = call.flags & FLAG_CANDIDATES_COMPLETE != 0;
    let named = call.declared != NO_DEFINITION;
    let reached = call.resolved != NO_DEFINITION;
    let same = call.resolved == call.declared;
    let kind_rules = match call.kind {
        1 => named && !trait_method && same,
        2 => named && trait_method && reached && !same,
        3 => named && trait_method && same,
        4 | 5 => named && trait_method && !reached,
        6 | 8 => named && !reached,
        7 => !named && !trait_method && !reached,
        _ => false,
    };
    let exact = (1..=3).contains(&call.kind);
    let open = (4..=5).contains(&call.kind);
    (call.body as usize) < bodies
        && call.source_id == 0
        && call.flags < 8
        && kind_rules
        && in_source(call.call_start, call.call_end)
        && (open || (call.candidates == 0 && !complete))
        && (exact || !target_in_source)
        && if target_in_source {
            in_source(call.target_start, call.target_end)
        } else {
            call.target_start == 0 && call.target_end == 0
        }
}

proptest! {
    #[test]
    fn prop_v0_decoding_returns_exactly_the_encoded_rows(rows in valid_rows(), seed in any::<u64>()) {
        let bytes = bytes_of(rows.clone()).expect("valid rows encode");
        prop_assert_eq!(&decoded(&bytes).expect("canonical bytes decode"), &rows);
        // Row order in the input does not change the bytes.
        let mut shuffled = rows.clone();
        let turn = |length: usize| if length == 0 { 0 } else { (seed as usize) % length };
        let by = turn(shuffled.calls.len());
        shuffled.calls.rotate_left(by);
        let by = turn(shuffled.candidates.len());
        shuffled.candidates.rotate_left(by);
        let by = turn(shuffled.local_types.len());
        shuffled.local_types.rotate_left(by);
        shuffled.ledgers.reverse();
        prop_assert_eq!(bytes_of(shuffled).expect("reordered rows encode"), bytes);
    }

    #[test]
    fn prop_v1_a_call_is_accepted_exactly_when_it_is_valid(row in arbitrary_call()) {
        prop_assert_eq!(
            validate_call(&row, 2, SOURCE_BYTES).is_ok(),
            model_accepts(&row, 2, SOURCE_BYTES)
        );
    }

    #[test]
    fn prop_v2_an_exact_call_names_one_definition_and_has_no_candidates(row in arbitrary_call()) {
        if validate_call(&row, 2, SOURCE_BYTES).is_ok() && row.is_exact() {
            prop_assert_ne!(row.resolved, NO_DEFINITION);
            prop_assert_eq!(row.candidates, 0);
            prop_assert_eq!(row.flags & FLAG_CANDIDATES_COMPLETE, 0);
        }
        // Each exact kind is refused once it claims a candidate.
        for kind in [CALL_STATIC, CALL_TRAIT_IMPL, CALL_TRAIT_PROVIDED] {
            let good = call(0, 0, kind, 0);
            prop_assert!(validate_call(&good, 2, SOURCE_BYTES).is_ok());
            let with_candidate = CallResolution { candidates: 1, ..good };
            prop_assert!(validate_call(&with_candidate, 2, SOURCE_BYTES).is_err());
            let unnamed = CallResolution { resolved: NO_DEFINITION, ..good };
            prop_assert!(validate_call(&unnamed, 2, SOURCE_BYTES).is_err());
        }
    }

    #[test]
    fn prop_v3_an_open_call_names_no_definition(row in arbitrary_call(), count in 0_u16..4) {
        if validate_call(&row, 2, SOURCE_BYTES).is_ok() {
            if row.is_open() {
                prop_assert_eq!(row.resolved, NO_DEFINITION);
                prop_assert_eq!(row.flags & FLAG_TARGET_IN_SOURCE, 0);
                prop_assert_eq!((row.target_start, row.target_end), (0, 0));
            } else {
                // Only an open call has candidates.
                prop_assert_eq!(row.candidates, 0);
            }
        }
        for kind in [CALL_VIRTUAL, CALL_GENERIC] {
            let good = call(0, 0, kind, count);
            prop_assert!(validate_call(&good, 2, SOURCE_BYTES).is_ok());
            let reached = CallResolution { resolved: IMPLEMENTED, ..good };
            prop_assert!(validate_call(&reached, 2, SOURCE_BYTES).is_err());
            let with_target = CallResolution {
                flags: good.flags | FLAG_TARGET_IN_SOURCE,
                target_start: 40,
                target_end: 44,
                ..good
            };
            prop_assert!(validate_call(&with_target, 2, SOURCE_BYTES).is_err());
        }
        for kind in [CALL_BUILTIN, CALL_INDIRECT, CALL_UNRESOLVED] {
            let good = call(0, 0, kind, 0);
            prop_assert!(validate_call(&good, 2, SOURCE_BYTES).is_ok());
            let with_candidate = CallResolution { candidates: 1, ..good };
            prop_assert!(validate_call(&with_candidate, 2, SOURCE_BYTES).is_err());
        }
    }

    #[test]
    fn prop_v4_candidates_are_numbered_from_zero_without_gaps(
        count in 1_u16..5,
        kind in prop::sample::select(vec![CALL_VIRTUAL, CALL_GENERIC]),
        victim in 0_usize..4,
        change in 0_u8..3,
    ) {
        let open = call(0, 2, kind, count);
        let good = candidates_of(&open);
        let ledgers = closing([0_u32].into_iter(), 0);
        let rows = |candidates: Vec<CallCandidate>| ResolutionRows {
            calls: vec![open],
            candidates,
            local_types: vec![],
            ledgers: ledgers.clone(),
        };
        let back = decoded(&bytes_of(rows(good.clone())).expect("numbered candidates encode"))
            .expect("numbered candidates decode");
        let indices: Vec<u32> = back.candidates.iter().map(|row| row.index).collect();
        prop_assert_eq!(indices, (0..u32::from(count)).collect::<Vec<_>>());
        let victim = victim % good.len();
        let mut broken = good.clone();
        match change {
            // A gap: one index moved past the end.
            0 => broken[victim].index = u32::from(count) + 1,
            // One candidate missing.
            1 => {
                broken.remove(victim);
            }
            // One candidate too many.
            _ => broken.push(CallCandidate { index: u32::from(count), ..good[0] }),
        }
        prop_assert!(matches!(bytes_of(rows(broken)), Err(Error::Malformed(_))));
    }

    #[test]
    fn prop_v5_a_candidate_without_an_open_call_is_refused(
        kind in 1_u8..9,
        block in 0_u32..4,
    ) {
        let owner = call(0, 1, kind, 1);
        let orphan = CallCandidate {
            body: 0,
            basic_block: if block == 1 { 5 } else { block },
            index: 0,
            source_id: 0,
            definition: IMPLEMENTED,
            target_start: 30,
            target_end: 34,
        };
        let mut candidates = candidates_of(&owner);
        candidates.push(orphan);
        let rows = ResolutionRows {
            calls: vec![owner],
            candidates,
            local_types: vec![],
            ledgers: closing([0_u32].into_iter(), 0),
        };
        // The orphan names a block that ends in no call row.
        prop_assert!(matches!(bytes_of(rows), Err(Error::Malformed(_))));
        // A candidate attached to a call that is not open is refused too.
        if !owner.is_open() {
            let attached = CallCandidate { basic_block: 1, ..orphan };
            let rows = ResolutionRows {
                calls: vec![owner],
                candidates: vec![attached],
                local_types: vec![],
                ledgers: closing([0_u32].into_iter(), 0),
            };
            prop_assert!(matches!(bytes_of(rows), Err(Error::Malformed(_))));
        }
        let unnamed = CallCandidate { definition: NO_DEFINITION, ..orphan };
        prop_assert!(validate_candidate(&unnamed, 2, SOURCE_BYTES).is_err());
        let empty = CallCandidate { target_end: 30, ..orphan };
        prop_assert!(validate_candidate(&empty, 2, SOURCE_BYTES).is_err());
    }

    #[test]
    fn prop_v6_a_copy_type_never_needs_dropping(
        body in 0_u32..3,
        codes in (0_u8..5, 0_u8..5, 0_u8..5, 0_u8..5),
        range in (0_u64..70, 0_u64..70),
    ) {
        let row = LocalType {
            declaration_start: range.0,
            declaration_end: range.1,
            ..local(body, 1, [codes.0, codes.1, codes.2, codes.3])
        };
        let code = |value: u8| (1..=3).contains(&value);
        let expected = body < 2
            && code(codes.0) && code(codes.1) && code(codes.2) && code(codes.3)
            && !(codes.0 == HOLDS && codes.3 == HOLDS)
            && range.0 < range.1 && range.1 <= SOURCE_BYTES;
        prop_assert_eq!(validate_local_type(&row, 2, SOURCE_BYTES).is_ok(), expected);
        if validate_local_type(&row, 2, SOURCE_BYTES).is_ok() && row.copy == HOLDS {
            prop_assert_ne!(row.needs_drop, HOLDS);
        }
    }

    #[test]
    fn prop_v7_one_ledger_counts_calls_and_variables_together(rows in valid_rows()) {
        let bytes = bytes_of(rows.clone()).expect("valid rows encode");
        let back = decoded(&bytes).expect("canonical bytes decode");
        for (body, ledger) in back.ledgers.iter().enumerate() {
            let emitted = rows.calls.iter().filter(|row| row.body as usize == body).count()
                + rows.local_types.iter().filter(|row| row.body as usize == body).count();
            prop_assert_eq!(ledger.emitted, emitted as u64);
            prop_assert_eq!(ledger.visited, ledger.emitted + ledger.excluded);
        }
        // A ledger that counts only the calls no longer closes.
        if !rows.local_types.is_empty() {
            let mut only_calls = rows.clone();
            only_calls.ledgers = closing(rows.calls.iter().map(|row| row.body).collect::<Vec<_>>().into_iter(), 0);
            prop_assert_eq!(bytes_of(only_calls), Err(Error::Incomplete));
        }
        // A file with no resolution ledger at all is incomplete.
        let mut none = rows.clone();
        none.ledgers.clear();
        prop_assert_eq!(bytes_of(none), Err(Error::Incomplete));
    }
}

#[test]
fn two_calls_ending_one_block_are_refused() {
    let rows = ResolutionRows {
        calls: vec![call(0, 3, CALL_STATIC, 0), call(0, 3, CALL_INDIRECT, 0)],
        candidates: vec![],
        local_types: vec![],
        ledgers: closing([0_u32, 0].into_iter(), 0),
    };
    assert_eq!(
        bytes_of(rows),
        Err(Error::Malformed("duplicate call resolution"))
    );
    let rows = ResolutionRows {
        calls: vec![],
        candidates: vec![],
        local_types: vec![local(1, 2, [1, 1, 1, 2]), local(1, 2, [2, 1, 1, 1])],
        ledgers: closing([1_u32, 1].into_iter(), 0),
    };
    assert_eq!(
        bytes_of(rows),
        Err(Error::Malformed("duplicate local type"))
    );
}

#[test]
fn golden_resolution_frame_layout() {
    let open = CallResolution {
        flags: FLAG_TRAIT_METHOD | FLAG_CANDIDATES_COMPLETE,
        ..call(1, 7, CALL_VIRTUAL, 1)
    };
    let rows = ResolutionRows {
        calls: vec![call(0, 2, CALL_TRAIT_IMPL, 0), open],
        candidates: candidates_of(&open),
        local_types: vec![local(0, 3, [DOES_NOT_HOLD, HOLDS, UNDECIDED, HOLDS])],
        ledgers: vec![
            UseLedger {
                body: 0,
                visited: 3,
                emitted: 2,
                excluded: 1,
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
    let frame = |tag: u16, nth: usize| {
        file.extensions
            .iter()
            .filter(|extension| extension.tag == tag)
            .nth(nth)
            .expect("the frame is present")
            .payload
            .clone()
    };
    let first = frame(CALL_TAG, 0);
    assert_eq!(first.len(), CALL_BYTES);
    assert_eq!(first[..12], [0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(first[12], CALL_TRAIT_IMPL);
    assert_eq!(first[13], FLAG_TRAIT_METHOD | FLAG_TARGET_IN_SOURCE);
    assert_eq!(first[14..16], [0, 0]);
    assert_eq!(first[16..32], DECLARED);
    assert_eq!(first[32..48], IMPLEMENTED);
    assert_eq!(first[48..56], 8_u64.to_le_bytes());
    assert_eq!(first[56..64], 20_u64.to_le_bytes());
    assert_eq!(first[64..72], 40_u64.to_le_bytes());
    assert_eq!(first[72..80], 44_u64.to_le_bytes());
    let second = frame(CALL_TAG, 1);
    assert_eq!(
        second[12..16],
        [
            CALL_VIRTUAL,
            FLAG_TRAIT_METHOD | FLAG_CANDIDATES_COMPLETE,
            1,
            0
        ]
    );
    let candidate = frame(CALL_CANDIDATE_TAG, 0);
    assert_eq!(candidate.len(), CALL_CANDIDATE_BYTES);
    assert_eq!(
        candidate[..16],
        [1, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(candidate[16..32], [0x30; 16]);
    assert_eq!(candidate[32..40], 30_u64.to_le_bytes());
    assert_eq!(candidate[40..48], 34_u64.to_le_bytes());
    let variable = frame(LOCAL_TYPE_TAG, 0);
    assert_eq!(variable.len(), LOCAL_TYPE_BYTES);
    assert_eq!(variable[..12], [0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(variable[12..16], [DOES_NOT_HOLD, HOLDS, UNDECIDED, HOLDS]);
    assert_eq!(variable[16..24], 4_u64.to_le_bytes());
    assert_eq!(variable[24..32], 9_u64.to_le_bytes());
    let ledger = frame(RESOLUTION_LEDGER_TAG, 0);
    assert_eq!(ledger[8..16], 3_u64.to_le_bytes());
    // Frames are written in ascending tag order.
    let tags: Vec<u16> = file
        .extensions
        .iter()
        .map(|extension| extension.tag)
        .filter(|tag| (CALL_TAG..=LOCAL_TYPE_TAG).contains(tag))
        .collect();
    assert_eq!(
        tags,
        [
            CALL_TAG,
            CALL_TAG,
            CALL_CANDIDATE_TAG,
            RESOLUTION_LEDGER_TAG,
            RESOLUTION_LEDGER_TAG,
            LOCAL_TYPE_TAG
        ]
    );
}
