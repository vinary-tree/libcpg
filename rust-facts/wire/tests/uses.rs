//! Property tests extracted from `formal/rocq/RustFactsUseWire.v` (W0 to W5),
//! plus a golden frame and identifier-remapping tests.

use libcpg_rust_fact_wire::uses::{
    ACCESS_COPY, ACCESS_MOVE, ACCESS_SHARED_BORROW, MAX_PATH, PATH_DEREF, PATH_FIELD_LIMIT,
    PATH_UNUSED, PLACE_USE_BYTES, PLACE_USE_TAG, PlaceUse, USE_LEDGER_TAG, UseArtifact, UseLedger,
    UseLimits, decode, encode, validate_row,
};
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

fn path_of(steps: &[u32]) -> (u8, [u32; MAX_PATH]) {
    let mut path = [PATH_UNUSED; MAX_PATH];
    path[..steps.len()].copy_from_slice(steps);
    (steps.len() as u8, path)
}

/// Ledgers that close for `uses`, with `excluded` extra visits per body.
fn closing_ledgers(uses: &[PlaceUse], excluded: u64) -> Vec<UseLedger> {
    (0..2)
        .map(|body| {
            let emitted = uses.iter().filter(|row| row.body == body).count() as u64;
            UseLedger {
                body,
                visited: emitted + excluded,
                emitted,
                excluded,
            }
        })
        .collect()
}

fn artifact(uses: Vec<PlaceUse>, ledgers: Vec<UseLedger>) -> UseArtifact {
    UseArtifact {
        base: base(0, 1),
        uses,
        ledgers,
    }
}

fn bytes_of(artifact: &UseArtifact) -> Result<Vec<u8>, Error> {
    encode(artifact, &[trusted()], &UseLimits::local_test())
}

fn step() -> impl Strategy<Value = u32> {
    prop_oneof![
        0_u32..6,
        (0_u32..3).prop_map(|variant| 0x8000_0000 + variant),
        Just(0xFFFF_FFFB_u32),
        Just(0xFFFF_FFFC_u32),
        Just(0xFFFF_FFFD_u32),
        Just(PATH_DEREF)
    ]
}

/// Valid rows with distinct keys.
fn valid_rows() -> impl Strategy<Value = Vec<PlaceUse>> {
    prop::collection::btree_map(
        (0_u32..2, 0_u32..4, 0_u32..4),
        (
            0_u32..9,
            0_u64..60,
            1_u64..4,
            1_u8..=5,
            prop::collection::vec(step(), 0..=3),
        ),
        0..12,
    )
    .prop_map(|rows| {
        rows.into_iter()
            .map(
                |((body, basic_block, statement_index), (local, start, length, access, steps))| {
                    // A transfer needs a path; a borrow may name the local itself.
                    let steps = match (access, steps.is_empty()) {
                        (ACCESS_COPY | ACCESS_MOVE, true) => vec![0],
                        _ => steps,
                    };
                    let (path_len, path) = path_of(&steps);
                    PlaceUse {
                        body,
                        basic_block,
                        statement_index,
                        operand_index: 0,
                        base_local: local,
                        source_id: 0,
                        start_byte: start,
                        end_byte: start + length,
                        access,
                        path_len,
                        path,
                    }
                },
            )
            .collect()
    })
}

/// Rows whose every field may be out of range.
fn arbitrary_row() -> impl Strategy<Value = PlaceUse> {
    let slot = prop_oneof![
        Just(0_u32),
        Just(5),
        Just(PATH_FIELD_LIMIT - 1),
        Just(PATH_FIELD_LIMIT),
        Just(0xBFFF_FFFF_u32),
        Just(0xC000_0000_u32),
        Just(0xFFFF_FFFA_u32),
        Just(0xFFFF_FFFB_u32),
        Just(0xFFFF_FFFC_u32),
        Just(0xFFFF_FFFD_u32),
        Just(PATH_DEREF),
        Just(PATH_UNUSED),
    ];
    (
        (
            0_u32..4,
            0_u32..2,
            prop_oneof![Just(3_u32), Just(u32::MAX)],
            0_u32..2,
        ),
        (0_u64..70, 0_u64..70),
        (0_u8..8, 0_u8..11),
        prop::collection::vec(slot, MAX_PATH),
    )
        .prop_map(
            |(
                (body, operand_index, base_local, source_id),
                (start, end),
                (access, path_len),
                slots,
            )| {
                let mut path = [0_u32; MAX_PATH];
                path.copy_from_slice(&slots);
                PlaceUse {
                    body,
                    basic_block: 0,
                    statement_index: 0,
                    operand_index,
                    base_local,
                    source_id,
                    start_byte: start,
                    end_byte: end,
                    access,
                    path_len,
                    path,
                }
            },
        )
}

/// The row rule of the model, written independently of the production check.
fn model_valid(row: &PlaceUse, bodies: u32, source_bytes: u64) -> bool {
    if row.body >= bodies || row.operand_index != 0 || row.source_id != 0 {
        return false;
    }
    if row.base_local == u32::MAX || row.start_byte >= row.end_byte || row.end_byte > source_bytes {
        return false;
    }
    let transfer = row.access == 1 || row.access == 2;
    let borrow = (3..=5).contains(&row.access);
    if !(transfer || borrow) || row.path_len > 8 || (transfer && row.path_len == 0) {
        return false;
    }
    for slot in 0..8 {
        let step = row.path[slot];
        let used = slot < usize::from(row.path_len);
        let is_step = step < 0xC000_0000 || (0xFFFF_FFFB..=0xFFFF_FFFE).contains(&step);
        if (used && !is_step) || (!used && step != 0xFFFF_FFFF) {
            return false;
        }
    }
    true
}

proptest! {
    #[test]
    fn prop_w0_decoding_returns_exactly_the_encoded_rows(rows in valid_rows(), excluded in 0_u64..3) {
        let ledgers = closing_ledgers(&rows, excluded);
        let bytes = bytes_of(&artifact(rows.clone(), ledgers.clone())).expect("valid rows encode");
        let decoded = decode(&bytes, &[trusted()], &UseLimits::local_test()).expect("canonical bytes decode");
        let mut expected = rows;
        expected.sort_unstable_by_key(PlaceUse::key);
        prop_assert_eq!(&decoded.uses, &expected);
        prop_assert_eq!(&decoded.ledgers, &ledgers);
        // Re-encoding the decoded value reproduces the bytes.
        prop_assert_eq!(bytes_of(&decoded).expect("decoded value encodes"), bytes);
    }

    #[test]
    fn prop_w1_a_row_is_accepted_exactly_when_it_is_valid(row in arbitrary_row()) {
        let expected = model_valid(&row, 2, SOURCE_BYTES);
        prop_assert_eq!(validate_row(&row, 2, SOURCE_BYTES).is_ok(), expected);
        // The encoder agrees: a file with this one row exists only if it is valid.
        let ledgers = closing_ledgers(core::slice::from_ref(&row), 0);
        prop_assert_eq!(bytes_of(&artifact(vec![row], ledgers)).is_ok(), expected);
    }

    #[test]
    fn prop_w2_two_rows_with_one_key_are_refused(rows in valid_rows(), pick in any::<prop::sample::Index>()) {
        prop_assume!(!rows.is_empty());
        let mut repeated = rows.clone();
        let mut twin = rows[pick.index(rows.len())];
        twin.base_local += 1;
        repeated.push(twin);
        let ledgers = closing_ledgers(&repeated, 0);
        prop_assert_eq!(
            bytes_of(&artifact(repeated, ledgers)),
            Err(Error::Malformed("duplicate place use"))
        );
    }

    #[test]
    fn prop_w3_a_ledger_that_does_not_close_is_refused(
        rows in valid_rows(),
        body in 0_usize..2,
        field in 0_u8..4,
    ) {
        let mut ledgers = closing_ledgers(&rows, 1);
        match field {
            0 => ledgers[body].visited += 1,
            1 => ledgers[body].emitted += 1,
            2 => ledgers[body].excluded += 1,
            _ => { ledgers.remove(body); }
        }
        prop_assert_eq!(bytes_of(&artifact(rows, ledgers)), Err(Error::Incomplete));
    }

    #[test]
    fn prop_w4_row_order_does_not_change_the_bytes(
        (rows, reordered) in valid_rows().prop_flat_map(|rows| (Just(rows.clone()), Just(rows).prop_shuffle())),
    ) {
        let ledgers = closing_ledgers(&rows, 0);
        let mut reversed_ledgers = ledgers.clone();
        reversed_ledgers.reverse();
        prop_assert_eq!(
            bytes_of(&artifact(rows, ledgers)),
            bytes_of(&artifact(reordered, reversed_ledgers))
        );
    }

    #[test]
    fn prop_w5_a_file_without_use_frames_is_not_a_use_file(minor in 0_u16..2) {
        // A plain site file (minor 0) is refused outright. A minor-1 file
        // that lacks the ledgers is refused as incomplete.
        let mut plain = base(0, 1);
        plain.minor = minor;
        let bytes = libcpg_rust_fact_wire::encode(&plain, &[trusted()], &Limits::local_test())
            .expect("site file encodes");
        let expected = if minor == 0 { Error::UnsupportedSchema } else { Error::Incomplete };
        prop_assert_eq!(decode(&bytes, &[trusted()], &UseLimits::local_test()), Err(expected));
    }
}

#[test]
fn caller_body_ids_are_replaced_by_canonical_ones() {
    // Caller IDs 7 and 3 name the bodies that are canonically 0 and 1.
    let (path_len, path) = path_of(&[1]);
    let row = |body| PlaceUse {
        body,
        basic_block: 0,
        statement_index: 0,
        operand_index: 0,
        base_local: 1,
        source_id: 0,
        start_byte: 4,
        end_byte: 9,
        access: ACCESS_COPY,
        path_len,
        path,
    };
    let ledger = |body| UseLedger {
        body,
        visited: 1,
        emitted: 1,
        excluded: 0,
    };
    let renamed = UseArtifact {
        base: base(7, 3),
        uses: vec![row(3), row(7)],
        ledgers: vec![ledger(3), ledger(7)],
    };
    let canonical = artifact(vec![row(0), row(1)], vec![ledger(0), ledger(1)]);
    assert_eq!(bytes_of(&renamed), bytes_of(&canonical));
    let unknown = UseArtifact {
        base: base(7, 3),
        uses: vec![row(9)],
        ledgers: vec![ledger(3), ledger(7)],
    };
    assert!(bytes_of(&unknown).is_err());
}

#[test]
fn place_use_frame_matches_an_independently_assembled_golden() {
    let (path_len, path) = path_of(&[2, PATH_DEREF]);
    let row = PlaceUse {
        body: 1,
        basic_block: 3,
        statement_index: 5,
        operand_index: 0,
        base_local: 6,
        source_id: 0,
        start_byte: 10,
        end_byte: 19,
        access: ACCESS_SHARED_BORROW,
        path_len,
        path,
    };
    let bytes = bytes_of(&artifact(vec![row], closing_ledgers(&[row], 2))).expect("row encodes");

    let mut golden = Vec::with_capacity(PLACE_USE_BYTES);
    for field in [1_u32, 3, 5, 0, 6, 0] {
        golden.extend_from_slice(&field.to_le_bytes());
    }
    golden.extend_from_slice(&10_u64.to_le_bytes());
    golden.extend_from_slice(&19_u64.to_le_bytes());
    golden.extend_from_slice(&[3, 2, 0, 0]);
    for step in [
        2_u32,
        0xFFFF_FFFE,
        0xFFFF_FFFF,
        0xFFFF_FFFF,
        0xFFFF_FFFF,
        0xFFFF_FFFF,
        0xFFFF_FFFF,
        0xFFFF_FFFF,
    ] {
        golden.extend_from_slice(&step.to_le_bytes());
    }
    assert_eq!(golden.len(), PLACE_USE_BYTES);
    let found = bytes
        .windows(PLACE_USE_BYTES)
        .filter(|window| *window == golden.as_slice())
        .count();
    assert_eq!(found, 1, "the encoded file contains the golden row once");

    // The file is an ordinary minor-1 LCPGRF1 file whose extension frames
    // carry the two tags, and it is refused once a row byte is changed.
    let plain = libcpg_rust_fact_wire::decode(&bytes, &[trusted()], &UseLimits::local_test().base)
        .expect("a use file is a canonical LCPGRF1 file");
    assert_eq!(plain.minor, 1);
    let tags: Vec<u16> = plain.extensions.iter().map(|frame| frame.tag).collect();
    assert_eq!(tags, [PLACE_USE_TAG, USE_LEDGER_TAG, USE_LEDGER_TAG]);
    let mut corrupted = bytes;
    let at = corrupted
        .windows(PLACE_USE_BYTES)
        .position(|window| window == golden.as_slice())
        .expect("golden row is present");
    corrupted[at + 40] = ACCESS_MOVE;
    assert!(decode(&corrupted, &[trusted()], &UseLimits::local_test()).is_err());
}
