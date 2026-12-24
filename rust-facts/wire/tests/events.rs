//! Property tests extracted from `formal/rocq/RustFactsEventWire.v` (E0 to
//! E7), plus golden frames.

use libcpg_rust_fact_wire::events::{
    CAPTURE_BY_VALUE, CAPTURE_BYTES, CAPTURE_LEDGER_TAG, CAPTURE_MUT_REF, CAPTURE_TAG, Capture,
    EVENT_DROP, EVENT_LEDGER_TAG, EVENT_STORAGE_LIVE, EventArtifact, EventLimits,
    PLACE_EVENT_BYTES, PLACE_EVENT_TAG, PlaceEvent, Suspension, decode, encode, validate_capture,
    validate_event, validate_suspension,
};
use libcpg_rust_fact_wire::uses::{self, UseArtifact, UseLedger, UseLimits};
use libcpg_rust_fact_wire::{
    Artifact, Body, Error, Input, Ledger, Limits, Source, TrustedSource, receipt,
    source_manifest_for_one,
};
use proptest::prelude::*;

const LABEL: &str = "unit.rs";
const SOURCE_BYTES: u64 = 64;

fn trusted() -> TrustedSource {
    TrustedSource {
        path_label: LABEL.to_owned(),
        bytes: vec![b'a'; SOURCE_BYTES as usize],
    }
}

fn input(kind: u16, value: impl Into<Vec<u8>>) -> Input {
    Input {
        kind,
        ordinal: 0,
        value: value.into(),
    }
}

/// A valid site artifact with two bodies and no sites. `first` and `second`
/// are the caller's body IDs; canonically the first body is 0.
fn base(first: u32, second: u32) -> Artifact {
    let trusted = trusted();
    let row = Source {
        id: 0,
        sha256: receipt::sha256(&trusted.bytes),
        byte_length: SOURCE_BYTES,
        path_label: LABEL.to_owned(),
    };
    let manifest =
        source_manifest_for_one(&row, &trusted, &Limits::local_test()).expect("source manifest");
    let mut environment = Vec::new();
    environment.extend_from_slice(&6_u16.to_le_bytes());
    environment.extend_from_slice(b"LC_ALL");
    environment.extend_from_slice(&1_u32.to_le_bytes());
    environment.extend_from_slice(b"C");
    let ledger = |body_id| Ledger {
        body_id,
        visited_eligible: 0,
        emitted_rows: 0,
        excluded_scanned_use_sites: 0,
    };
    Artifact {
        minor: 0,
        inputs: vec![
            input(1, [1]),
            input(2, [0x22; 20]),
            input(3, *b"rustc 1.100.0-nightly"),
            input(4, [0x44; 32]),
            input(5, [0x55; 32]),
            input(6, *b"x86_64-unknown-linux-gnu"),
            input(7, 2024_u16.to_le_bytes()),
            input(8, *b"unit"),
            input(9, [1]),
            input(10, *b"rustc"),
            input(11, environment),
            input(12, manifest),
            input(13, *b"LLVM 21"),
            input(14, [0xee; 32]),
        ],
        sources: vec![row],
        bodies: vec![
            Body {
                id: first,
                opaque_def_path_hash: [0xaa; 16],
                diagnostic_name: "f".to_owned(),
            },
            Body {
                id: second,
                opaque_def_path_hash: [0xbb; 16],
                diagnostic_name: "g".to_owned(),
            },
        ],
        sites: vec![],
        ledgers: vec![ledger(first), ledger(second)],
        extensions: vec![],
    }
}

/// Ledgers that close for rows with the given bodies, with `excluded`
/// extra visits per body.
fn closing(bodies: impl Iterator<Item = u32> + Clone, excluded: u64) -> Vec<UseLedger> {
    (0..2)
        .map(|body| {
            let emitted = bodies.clone().filter(|&row| row == body).count() as u64;
            UseLedger {
                body,
                visited: emitted + excluded,
                emitted,
                excluded,
            }
        })
        .collect()
}

fn artifact(events: Vec<PlaceEvent>, ledgers: Vec<UseLedger>) -> EventArtifact {
    EventArtifact {
        uses: UseArtifact {
            base: base(0, 1),
            uses: vec![],
            ledgers: closing(core::iter::empty(), 0),
        },
        events,
        ledgers,
        suspensions: vec![],
        captures: vec![],
        capture_ledgers: closing(core::iter::empty(), 0),
    }
}

fn capture(body: u32, index: u32) -> Capture {
    Capture {
        body,
        index,
        source_id: 0,
        mode: CAPTURE_BY_VALUE,
        path_len: 0,
        use_start: 20,
        use_end: 24,
        declaration_start: 4,
        declaration_end: 8,
        closure_start: 16,
        closure_end: 30,
    }
}

/// An artifact with no events and the given captures.
fn with_captures(captures: Vec<Capture>, capture_ledgers: Vec<UseLedger>) -> EventArtifact {
    let mut value = artifact(vec![], closing(core::iter::empty(), 0));
    value.captures = captures;
    value.capture_ledgers = capture_ledgers;
    value
}

/// Valid captures with pairwise distinct keys.
fn valid_captures() -> impl Strategy<Value = Vec<Capture>> {
    prop::collection::btree_map(
        (0_u32..2, 0_u32..4),
        (
            1_u8..5,
            0_u8..3,
            (0_u64..60, 1_u64..5),
            (0_u64..60, 1_u64..5),
            (0_u64..60, 1_u64..5),
        ),
        0..8,
    )
    .prop_map(|rows| {
        rows.into_iter()
            .map(
                |((body, index), (mode, path_len, used, declared, closure))| Capture {
                    body,
                    index,
                    source_id: 0,
                    mode,
                    path_len,
                    use_start: used.0,
                    use_end: used.0 + used.1,
                    declaration_start: declared.0,
                    declaration_end: declared.0 + declared.1,
                    closure_start: closure.0,
                    closure_end: closure.0 + closure.1,
                },
            )
            .collect()
    })
}

/// Captures whose every field may be out of range.
fn arbitrary_capture() -> impl Strategy<Value = Capture> {
    (
        (0_u32..4, 0_u32..2, 0_u8..7),
        (0_u64..70, 0_u64..70),
        (0_u64..70, 0_u64..70),
        (0_u64..70, 0_u64..70),
    )
        .prop_map(
            |((body, source_id, mode), used, declared, closure)| Capture {
                body,
                index: 0,
                source_id,
                mode,
                path_len: 0,
                use_start: used.0,
                use_end: used.1,
                declaration_start: declared.0,
                declaration_end: declared.1,
                closure_start: closure.0,
                closure_end: closure.1,
            },
        )
}

fn bytes_of(artifact: &EventArtifact) -> Result<Vec<u8>, Error> {
    encode(artifact, &[trusted()], &EventLimits::local_test())
}

fn event(body: u32, block: u32, position: u32) -> PlaceEvent {
    PlaceEvent {
        body,
        basic_block: block,
        position,
        local: 2,
        source_id: 0,
        kind: EVENT_STORAGE_LIVE,
        cleanup: 0,
        start_byte: 4,
        end_byte: 9,
        declaration_start: 4,
        declaration_end: 9,
    }
}

/// Valid events with pairwise distinct keys.
fn valid_events() -> impl Strategy<Value = Vec<PlaceEvent>> {
    prop::collection::btree_map(
        (0_u32..2, 0_u32..3, 0_u32..4),
        (
            1_u32..9,
            1_u8..4,
            0_u8..2,
            (0_u64..60, 1_u64..5),
            (0_u64..60, 1_u64..5),
        ),
        0..8,
    )
    .prop_map(|rows| {
        rows.into_iter()
            .map(
                |((body, block, position), (local, kind, cleanup, span, declaration))| PlaceEvent {
                    body,
                    basic_block: block,
                    position,
                    local,
                    source_id: 0,
                    kind,
                    cleanup,
                    start_byte: span.0,
                    end_byte: span.0 + span.1,
                    declaration_start: declaration.0,
                    declaration_end: declaration.0 + declaration.1,
                },
            )
            .collect()
    })
}

/// Events whose every field may be out of range.
fn arbitrary_event() -> impl Strategy<Value = PlaceEvent> {
    (
        (0_u32..4, prop_oneof![Just(3_u32), Just(u32::MAX)], 0_u32..2),
        (0_u8..6, 0_u8..3),
        (0_u64..70, 0_u64..70),
        (0_u64..70, 0_u64..70),
    )
        .prop_map(
            |((body, local, source_id), (kind, cleanup), span, declaration)| PlaceEvent {
                body,
                basic_block: 0,
                position: 0,
                local,
                source_id,
                kind,
                cleanup,
                start_byte: span.0,
                end_byte: span.1,
                declaration_start: declaration.0,
                declaration_end: declaration.1,
            },
        )
}

/// The acceptance rule of the model, written independently.
fn model_valid(event: &PlaceEvent, bodies: u32, source_bytes: u64) -> bool {
    event.body < bodies
        && event.local != u32::MAX
        && event.source_id == 0
        && (1..=3).contains(&event.kind)
        && event.cleanup <= 1
        && event.start_byte < event.end_byte
        && event.end_byte <= source_bytes
        && event.declaration_start < event.declaration_end
        && event.declaration_end <= source_bytes
}

proptest! {
    #[test]
    fn prop_e0_decoding_returns_exactly_the_encoded_events(events in valid_events(), excluded in 0_u64..3) {
        let ledgers = closing(events.iter().map(|event| event.body), excluded);
        let mut shuffled = events.clone();
        shuffled.reverse();
        let bytes = bytes_of(&artifact(shuffled, ledgers.clone())).expect("valid events encode");
        let decoded = decode(&bytes, &[trusted()], &EventLimits::local_test()).expect("canonical bytes decode");
        // `valid_events` yields key order, which is the canonical order.
        prop_assert_eq!(&decoded.events, &events);
        prop_assert_eq!(&decoded.ledgers, &ledgers);
        prop_assert_eq!(bytes_of(&decoded).expect("decoded value encodes"), bytes);
    }

    #[test]
    fn prop_e1_an_event_is_accepted_exactly_when_it_is_valid(event in arbitrary_event()) {
        let expected = model_valid(&event, 2, SOURCE_BYTES);
        prop_assert_eq!(validate_event(&event, 2, SOURCE_BYTES).is_ok(), expected);
        let ledgers = closing(core::iter::once(event.body), 0);
        prop_assert_eq!(bytes_of(&artifact(vec![event], ledgers)).is_ok(), expected);
    }

    #[test]
    fn prop_e2_two_events_with_one_key_are_refused(events in valid_events(), pick in any::<prop::sample::Index>()) {
        prop_assume!(!events.is_empty());
        let mut repeated = events.clone();
        let mut twin = events[pick.index(events.len())];
        twin.local += 1;
        repeated.push(twin);
        let ledgers = closing(repeated.iter().map(|event| event.body), 0);
        prop_assert_eq!(
            bytes_of(&artifact(repeated, ledgers)),
            Err(Error::Malformed("duplicate place event"))
        );
    }

    #[test]
    fn prop_e3_an_event_ledger_that_does_not_close_is_refused(
        events in valid_events(),
        body in 0_usize..2,
        field in 0_u8..4,
    ) {
        let mut ledgers = closing(events.iter().map(|event| event.body), 1);
        match field {
            0 => ledgers[body].visited += 1,
            1 => ledgers[body].emitted += 1,
            2 => ledgers[body].excluded += 1,
            _ => {
                ledgers.remove(body);
            }
        }
        prop_assert_eq!(bytes_of(&artifact(events, ledgers)), Err(Error::Incomplete));
    }

    #[test]
    fn prop_e4_a_use_file_is_not_an_event_file_and_conversely(events in valid_events()) {
        let ledgers = closing(events.iter().map(|event| event.body), 0);
        let with_events = artifact(events, ledgers);
        let event_bytes = bytes_of(&with_events).expect("valid events encode");
        let use_bytes = uses::encode(&with_events.uses, &[trusted()], &UseLimits::local_test())
            .expect("the place-use part encodes alone");
        // A file with event frames is not a place-use file.
        prop_assert_eq!(
            uses::decode(&event_bytes, &[trusted()], &EventLimits::local_test().uses).err(),
            Some(Error::UnsupportedSchema)
        );
        // A place-use file has no event ledgers, so it is not an event file.
        prop_assert_eq!(
            decode(&use_bytes, &[trusted()], &EventLimits::local_test()).err(),
            Some(Error::Incomplete)
        );
    }
}

proptest! {
    #[test]
    fn prop_e5_a_capture_is_accepted_exactly_when_it_is_valid(row in arbitrary_capture()) {
        let in_source = |start: u64, end: u64| start < end && end <= SOURCE_BYTES;
        let expected = row.body < 2
            && row.source_id == 0
            && (1..=4).contains(&row.mode)
            && in_source(row.use_start, row.use_end)
            && in_source(row.declaration_start, row.declaration_end)
            && in_source(row.closure_start, row.closure_end);
        prop_assert_eq!(validate_capture(&row, 2, SOURCE_BYTES).is_ok(), expected);
        let ledgers = closing(core::iter::once(row.body), 0);
        prop_assert_eq!(bytes_of(&with_captures(vec![row], ledgers)).is_ok(), expected);
    }

    #[test]
    fn prop_e6_captures_round_trip_and_their_ledgers_close(
        captures in valid_captures(),
        excluded in 0_u64..3,
        damage in 0_u8..5,
        body in 0_usize..2,
    ) {
        let ledgers = closing(captures.iter().map(|row| row.body), excluded);
        let mut shuffled = captures.clone();
        shuffled.reverse();
        let bytes = bytes_of(&with_captures(shuffled, ledgers.clone())).expect("valid captures encode");
        let decoded = decode(&bytes, &[trusted()], &EventLimits::local_test()).expect("canonical bytes decode");
        prop_assert_eq!(&decoded.captures, &captures);
        prop_assert_eq!(&decoded.capture_ledgers, &ledgers);
        prop_assert_eq!(bytes_of(&decoded).expect("decoded value encodes"), bytes);

        // A ledger that does not close, or a repeated key, is refused.
        let mut broken = ledgers;
        let mut rows = captures;
        let expected = match damage {
            0 => { broken[body].visited += 1; Error::Incomplete }
            1 => { broken[body].emitted += 1; Error::Incomplete }
            2 => { broken[body].excluded += 1; Error::Incomplete }
            3 => { broken.remove(body); Error::Incomplete }
            _ => {
                prop_assume!(!rows.is_empty());
                let mut twin = rows[0];
                twin.path_len += 1;
                rows.push(twin);
                broken = closing(rows.iter().map(|row| row.body), excluded);
                Error::Malformed("duplicate capture")
            }
        };
        prop_assert_eq!(bytes_of(&with_captures(rows, broken)), Err(expected));
    }
}

proptest! {
    #[test]
    fn prop_e7_suspensions_are_counted_with_the_events_of_their_body(
        events in valid_events(),
        blocks in prop::collection::btree_set((0_u32..2, 0_u32..5), 0..6),
        excluded in 0_u64..3,
    ) {
        let suspensions: Vec<Suspension> = blocks
            .into_iter()
            .map(|(body, basic_block)| Suspension { body, basic_block, start_byte: 8, end_byte: 20 })
            .collect();
        let all_bodies: Vec<u32> = events
            .iter()
            .map(|event| event.body)
            .chain(suspensions.iter().map(|suspension| suspension.body))
            .collect();
        let ledgers = closing(all_bodies.iter().copied(), excluded);
        let mut value = artifact(events.clone(), ledgers.clone());
        value.suspensions = suspensions.clone();
        let bytes = bytes_of(&value).expect("valid rows encode");
        let decoded = decode(&bytes, &[trusted()], &EventLimits::local_test()).expect("canonical bytes decode");
        prop_assert_eq!(&decoded.suspensions, &suspensions);
        prop_assert_eq!(&decoded.events, &events);
        for (body, ledger) in decoded.ledgers.iter().enumerate() {
            let rows = all_bodies.iter().filter(|&&row| row as usize == body).count() as u64;
            prop_assert_eq!(ledger.emitted, rows);
        }
        // A ledger that counts only the events no longer closes.
        if !suspensions.is_empty() {
            value.ledgers = closing(events.iter().map(|event| event.body), excluded);
            prop_assert_eq!(bytes_of(&value), Err(Error::Incomplete));
        }
        // An empty or out-of-source range is refused.
        let bad = Suspension { body: 0, basic_block: 9, start_byte: 30, end_byte: 30 };
        prop_assert!(validate_suspension(&bad, 2, SOURCE_BYTES).is_err());
        let past_end = Suspension { end_byte: SOURCE_BYTES + 1, ..bad };
        prop_assert!(validate_suspension(&past_end, 2, SOURCE_BYTES).is_err());
        let no_body = Suspension { end_byte: 31, body: 2, ..bad };
        prop_assert!(validate_suspension(&no_body, 2, SOURCE_BYTES).is_err());
    }
}

#[test]
fn golden_capture_frame_layout() {
    let mut row = capture(1, 2);
    row.mode = CAPTURE_MUT_REF;
    row.path_len = 1;
    let bytes = bytes_of(&with_captures(vec![row], closing(core::iter::once(1), 0)))
        .expect("valid capture encodes");
    let mut golden = Vec::with_capacity(CAPTURE_BYTES);
    for field in [1_u32, 2, 0] {
        golden.extend_from_slice(&field.to_le_bytes());
    }
    golden.extend_from_slice(&[4, 1, 0, 0]);
    for field in [20_u64, 24, 4, 8, 16, 30] {
        golden.extend_from_slice(&field.to_le_bytes());
    }
    assert_eq!(golden.len(), CAPTURE_BYTES);
    assert!(
        bytes.windows(golden.len()).any(|window| window == golden),
        "the frame payload is the documented layout"
    );
    assert_eq!((CAPTURE_TAG, CAPTURE_LEDGER_TAG), (0x8005, 0x8006));
}

#[test]
fn golden_event_frame_layout() {
    let row = PlaceEvent {
        body: 1,
        basic_block: 0x0102_0304,
        position: 7,
        local: 5,
        source_id: 0,
        kind: EVENT_DROP,
        cleanup: 1,
        start_byte: 10,
        end_byte: 20,
        declaration_start: 3,
        declaration_end: 8,
    };
    let ledgers = closing(core::iter::once(1), 0);
    let bytes = bytes_of(&artifact(vec![row], ledgers)).expect("valid event encodes");
    let mut golden = Vec::with_capacity(PLACE_EVENT_BYTES);
    for field in [1_u32, 0x0102_0304, 7, 5, 0] {
        golden.extend_from_slice(&field.to_le_bytes());
    }
    golden.extend_from_slice(&[3, 1, 0, 0]);
    for field in [10_u64, 20, 3, 8] {
        golden.extend_from_slice(&field.to_le_bytes());
    }
    assert_eq!(golden.len(), PLACE_EVENT_BYTES);
    assert!(
        bytes.windows(golden.len()).any(|window| window == golden),
        "the frame payload is the documented layout"
    );
    assert_eq!((PLACE_EVENT_TAG, EVENT_LEDGER_TAG), (0x8003, 0x8004));
    let _ = event(0, 0, 0);
}

#[test]
fn caller_body_ids_are_made_canonical() {
    let mut value = artifact(vec![event(9, 0, 0)], vec![]);
    value.uses.base = base(9, 4);
    value.uses.ledgers = vec![
        UseLedger {
            body: 9,
            visited: 0,
            emitted: 0,
            excluded: 0,
        },
        UseLedger {
            body: 4,
            visited: 0,
            emitted: 0,
            excluded: 0,
        },
    ];
    value.ledgers = vec![
        UseLedger {
            body: 4,
            visited: 0,
            emitted: 0,
            excluded: 0,
        },
        UseLedger {
            body: 9,
            visited: 1,
            emitted: 1,
            excluded: 0,
        },
    ];
    value.capture_ledgers = vec![
        UseLedger {
            body: 4,
            visited: 0,
            emitted: 0,
            excluded: 0,
        },
        UseLedger {
            body: 9,
            visited: 0,
            emitted: 0,
            excluded: 0,
        },
    ];
    let bytes = bytes_of(&value).expect("caller IDs encode");
    let decoded = decode(&bytes, &[trusted()], &EventLimits::local_test()).expect("decodes");
    // Body 9 has the smaller definition hash, so it is canonical body 0.
    assert_eq!(decoded.events[0].body, 0);
    assert_eq!(decoded.ledgers[0].emitted, 1);
}
