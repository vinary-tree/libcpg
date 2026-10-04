use libcpg_rust_fact_wire::{
    Artifact, Body, Error, Extension, Input, Ledger, Limits, Site, Source, TrustedSource, decode,
    encode, source_manifest_for_one,
};
use proptest::prelude::*;

#[test]
fn one_source_manifest_helper_matches_independent_golden_and_rejects_wrong_bytes() {
    let (_, artifact, trusted) = independent_golden();
    let digest = source_manifest_for_one(&artifact.sources[0], &trusted, &Limits::local_test())
        .expect("golden source manifest");
    let expected = artifact
        .inputs
        .iter()
        .find(|input| input.kind == 12)
        .expect("INPUT 12");
    assert_eq!(digest.as_slice(), expected.value.as_slice());
    let mut corrupted = trusted;
    corrupted.bytes[0] ^= 1;
    assert_eq!(
        source_manifest_for_one(&artifact.sources[0], &corrupted, &Limits::local_test()),
        Err(Error::SourceMismatch)
    );
}
use sha2::{Digest, Sha256};

fn sha(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn source() -> TrustedSource {
    TrustedSource {
        path_label: "positive.rs".into(),
        bytes: vec![b'x'; 300],
    }
}

fn put_frame(out: &mut Vec<u8>, tag: u16, flags: u16, payload: &[u8]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
}
fn put_input(out: &mut Vec<u8>, kind: u16, ordinal: u32, value: &[u8]) {
    let mut p = Vec::new();
    p.extend_from_slice(&kind.to_le_bytes());
    p.extend_from_slice(&ordinal.to_le_bytes());
    p.extend_from_slice(&(value.len() as u32).to_le_bytes());
    p.extend_from_slice(value);
    put_frame(out, 1, 1, &p);
}
fn input(kind: u16, ordinal: u32, value: impl Into<Vec<u8>>) -> Input {
    Input {
        kind,
        ordinal,
        value: value.into(),
    }
}
fn env(name: &str, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    out.extend_from_slice(value);
    out
}

// This builder writes the wire bytes field-by-field without calling the production encoder.
// Its fixed, hand-inspectable row values and the separate SITE vector are known-answer controls.
fn independent_golden() -> (Vec<u8>, Artifact, TrustedSource) {
    let trusted = source();
    let source_hash = sha(&trusted.bytes);
    let mut source_frame = Vec::new();
    let mut source_row = Vec::new();
    source_row.extend_from_slice(&0_u32.to_le_bytes());
    source_row.extend_from_slice(&source_hash);
    source_row.extend_from_slice(&300_u64.to_le_bytes());
    source_row.push(1);
    source_row.extend_from_slice(&11_u32.to_le_bytes());
    source_row.extend_from_slice(b"positive.rs");
    put_frame(&mut source_frame, 2, 1, &source_row);
    let manifest = sha(&[b"LCPGRF1/source-manifest\0".as_slice(), &source_frame].concat());

    let mut input_frames = Vec::new();
    let inputs = vec![
        input(1, 0, [1]),
        input(2, 0, [0x22; 20]),
        input(3, 0, b"rustc 1.100.0-nightly"),
        input(4, 0, [0x44; 32]),
        input(5, 0, [0x55; 32]),
        input(6, 0, b"x86_64-unknown-linux-gnu"),
        input(7, 0, 2024_u16.to_le_bytes()),
        input(8, 0, b"golden"),
        input(9, 0, [1]),
        input(10, 0, b"rustc"),
        input(11, 0, env("LC_ALL", b"C")),
        input(12, 0, manifest),
        input(13, 0, b"LLVM 21"),
        input(14, 0, [0xee; 32]),
    ];
    for i in &inputs {
        put_input(&mut input_frames, i.kind, i.ordinal, &i.value);
    }
    let unit = sha(&[
        b"LCPGRF1/unit-identity\0".as_slice(),
        &input_frames,
        &source_frame,
    ]
    .concat());

    let mut body_row = Vec::new();
    body_row.extend_from_slice(&0_u32.to_le_bytes());
    body_row.extend_from_slice(&[0xbb; 16]);
    body_row.push(1);
    body_row.extend_from_slice(&1_u32.to_le_bytes());
    body_row.push(b'f');
    let mut body_frame = Vec::new();
    put_frame(&mut body_frame, 3, 1, &body_row);

    // Independently specified in T2 note 15038: 8-byte frame header + 44-byte SITE.
    const SITE_HEX: &str = "040001002c000000000000000000000001000000000000000100000000000000f000000000000000f60000000000000001010100";
    let site_frame: Vec<u8> = SITE_HEX
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u8::from_str_radix(core::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(site_frame.len(), 52);
    assert_eq!(
        hex(&sha(&site_frame)),
        "bb1c151bc23f6e7a6c857698781ea0d3b60ded30319ab0e5b98c97d42c97ab3b"
    );

    let mut ledger_frame = Vec::new();
    let mut ledger = Vec::new();
    ledger.extend_from_slice(&0_u32.to_le_bytes());
    ledger.extend_from_slice(&1_u16.to_le_bytes());
    ledger.extend_from_slice(&1_u16.to_le_bytes());
    ledger.extend_from_slice(&1_u64.to_le_bytes());
    ledger.extend_from_slice(&1_u64.to_le_bytes());
    ledger.extend_from_slice(&0_u64.to_le_bytes());
    put_frame(&mut ledger_frame, 5, 1, &ledger);
    let mut commit_frame = Vec::new();
    let mut commit = Vec::new();
    commit.extend_from_slice(&unit);
    commit.extend_from_slice(&manifest);
    commit.extend_from_slice(&0_u32.to_le_bytes());
    commit.extend_from_slice(&1_u16.to_le_bytes());
    commit.extend_from_slice(&1_u16.to_le_bytes());
    for n in [14_u64, 1, 1, 1, 1, 1, 0] {
        commit.extend_from_slice(&n.to_le_bytes());
    }
    assert_eq!(commit.len(), 128);
    put_frame(&mut commit_frame, 6, 1, &commit);

    let payload = [
        input_frames,
        source_frame,
        body_frame,
        site_frame,
        ledger_frame,
        commit_frame,
    ]
    .concat();
    let mut expected = Vec::new();
    expected.extend_from_slice(b"LCPGRF1\0");
    expected.extend_from_slice(&1_u16.to_le_bytes());
    expected.extend_from_slice(&0_u16.to_le_bytes());
    expected.extend_from_slice(&96_u32.to_le_bytes());
    expected.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    expected.extend_from_slice(&19_u32.to_le_bytes());
    expected.extend_from_slice(&0_u32.to_le_bytes());
    expected.extend_from_slice(&sha(&payload));
    expected.extend_from_slice(&unit);
    assert_eq!(expected.len(), 96);
    expected.extend_from_slice(&payload);

    let artifact = Artifact {
        minor: 0,
        inputs,
        sources: vec![Source {
            id: 0,
            sha256: source_hash,
            byte_length: 300,
            path_label: trusted.path_label.clone(),
        }],
        bodies: vec![Body {
            id: 0,
            opaque_def_path_hash: [0xbb; 16],
            diagnostic_name: "f".into(),
        }],
        sites: vec![Site {
            body_id: 0,
            basic_block: 0,
            statement_index: 1,
            operand_index: 0,
            local_id: 1,
            source_id: 0,
            start_byte: 240,
            end_byte: 246,
            relation: 1,
        }],
        ledgers: vec![Ledger {
            body_id: 0,
            visited_eligible: 1,
            emitted_rows: 1,
            excluded_scanned_use_sites: 0,
        }],
        extensions: vec![],
    };
    (expected, artifact, trusted)
}

fn limits() -> Limits {
    Limits::local_test()
}
fn recalc_payload_hash(bytes: &mut [u8]) {
    let payload_hash = sha(&bytes[96..]);
    bytes[32..64].copy_from_slice(&payload_hash);
}
fn frame_offset(bytes: &[u8], tag: u16) -> usize {
    let mut at = 96;
    while at < bytes.len() {
        let found = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        if found == tag {
            return at;
        }
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        at += 8 + size;
    }
    panic!("missing frame {tag}");
}

#[test]
fn exact_independent_site_and_complete_artifact() {
    let (expected, a, src) = independent_golden();
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()).unwrap(),
        expected
    );
    assert_eq!(decode(&expected, &[src], &limits()).unwrap(), a);
    // Fixed digest guards the complete independent construction, not a round trip.
    assert_eq!(
        hex(&sha(&expected)),
        "a1d939d88f06cbcc90935a410969c15b4c2837d480be42f7814fba89fbd2721c"
    );
}

#[test]
fn row_permutation_and_id_reassignment() {
    let (expected, mut a, src) = independent_golden();
    a.sources[0].id = 91;
    a.bodies[0].id = 42;
    a.sites[0].source_id = 91;
    a.sites[0].body_id = 42;
    a.ledgers[0].body_id = 42;
    a.inputs.reverse();
    assert_eq!(encode(&a, &[src], &limits()).unwrap(), expected);
}

#[test]
fn optional_minor_and_required_addition() {
    let (_, mut a, src) = independent_golden();
    a.minor = 1;
    a.extensions.push(Extension {
        tag: 0x8000,
        payload: vec![7, 8, 9],
    });
    let bytes = encode(&a, std::slice::from_ref(&src), &limits()).unwrap();
    assert_eq!(
        decode(&bytes, std::slice::from_ref(&src), &limits()).unwrap(),
        a
    );
    let mut bad = bytes;
    let extension_header = bad.windows(2).position(|w| w == [0x00, 0x80]).unwrap();
    bad[extension_header + 2] = 1; // optional becomes unknown required
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, &[src], &limits()),
        Err(Error::UnsupportedSchema)
    );
}

#[test]
fn malformed_truncated_digest_and_noncanonical_order() {
    let (golden, a, src) = independent_golden();
    let mut wrong = golden.clone();
    wrong[0] = 0;
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut wrong = golden.clone();
    wrong[8] = 2;
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut wrong = golden.clone();
    wrong[96] ^= 1;
    assert!(matches!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::Integrity(_))
    ));
    assert_eq!(
        decode(
            &golden[..golden.len() - 1],
            std::slice::from_ref(&src),
            &limits()
        ),
        Err(Error::Truncated)
    );
    let mut wrong = golden.clone();
    wrong.extend_from_slice(&[0]);
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::Truncated)
    );
    let mut wrong = golden.clone();
    wrong[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::Limit("frames"))
    );
    let mut wrong = golden.clone();
    wrong[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut wrong = golden.clone();
    wrong[96 + 8 + 2..96 + 8 + 6].copy_from_slice(&1_u32.to_le_bytes());
    recalc_payload_hash(&mut wrong);
    assert!(decode(&wrong, std::slice::from_ref(&src), &limits()).is_err());
    assert_eq!(encode(&a, &[src], &limits()).unwrap(), golden);
}

#[test]
fn duplicate_conflicting_dangling_and_ledger_rejected() {
    let (_, mut a, src) = independent_golden();
    a.sites.push(a.sites[0].clone());
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate site key"))
    );
    a.sites[1].relation = 2;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate site key"))
    );
    a.sites.pop();
    a.sites[0].body_id = 77;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("dangling ID"))
    );
    a.sites[0].body_id = 0;
    a.sites[0].source_id = 77;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("dangling ID"))
    );
    a.sites[0].source_id = 0;
    a.sites[0].end_byte = 301;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("site out of source"))
    );
    a.sites[0].end_byte = 246;
    a.ledgers[0].visited_eligible = 2;
    assert_eq!(encode(&a, &[src], &limits()), Err(Error::Incomplete));
}

#[test]
fn source_identity_inputs_caps_and_forgery() {
    let (golden, mut a, src) = independent_golden();
    let mut other = src.clone();
    other.bytes[0] = b'y';
    assert_eq!(
        decode(&golden, &[other], &limits()),
        Err(Error::SourceMismatch)
    );
    a.sources[0].sha256 = [0; 32];
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::SourceMismatch)
    );
    a.sources[0].sha256 = sha(&src.bytes);
    let mut small = limits();
    small.artifact_bytes = golden.len() - 1;
    assert_eq!(
        decode(&golden, std::slice::from_ref(&src), &small),
        Err(Error::Limit("artifact bytes"))
    );
    let mut small = limits();
    small.label_bytes = 3;
    assert!(matches!(
        decode(&golden, std::slice::from_ref(&src), &small),
        Err(Error::Limit(_))
    ));
    let mut small = limits();
    small.sites = 0;
    assert!(matches!(
        decode(&golden, std::slice::from_ref(&src), &small),
        Err(Error::Limit(_))
    ));
    let mut a2 = a.clone();
    a2.inputs
        .iter_mut()
        .find(|i| i.kind == 10)
        .unwrap()
        .value
        .push(b'!');
    let argv_changed = encode(&a2, std::slice::from_ref(&src), &limits()).unwrap();
    assert_ne!(&argv_changed[64..96], &golden[64..96]);
    let mut a2 = a.clone();
    a2.inputs.iter_mut().find(|i| i.kind == 2).unwrap().value[0] ^= 1;
    let compiler_changed = encode(&a2, std::slice::from_ref(&src), &limits()).unwrap();
    assert_ne!(&compiler_changed[64..96], &golden[64..96]);
    let mut a2 = a;
    a2.inputs.iter_mut().find(|i| i.kind == 12).unwrap().value[0] ^= 1;
    assert!(matches!(
        encode(&a2, &[src], &limits()),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn encoder_preflights_actual_lengths_before_sorting_or_source_scan() {
    let (_, a, src) = independent_golden();
    let mut small = limits();
    small.inputs = a.inputs.len() - 1;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &small),
        Err(Error::Limit("inputs"))
    );
    let mut oversized = a.clone();
    oversized
        .inputs
        .iter_mut()
        .find(|i| i.kind == 10)
        .unwrap()
        .value = vec![b'a'; 1_000];
    small = limits();
    small.value_bytes = 100;
    assert_eq!(
        encode(&oversized, std::slice::from_ref(&src), &small),
        Err(Error::Limit("input value"))
    );
    let mut oversized = a.clone();
    oversized.bodies[0].diagnostic_name = "x".repeat(1_000);
    small = limits();
    small.label_bytes = 100;
    assert_eq!(
        encode(&oversized, std::slice::from_ref(&src), &small),
        Err(Error::Limit("body label"))
    );
    let mut oversized = a.clone();
    oversized.minor = 1;
    oversized.extensions.push(Extension {
        tag: 0x8001,
        payload: vec![7; 1_000],
    });
    small = limits();
    small.extension_bytes = 100;
    assert_eq!(
        encode(&oversized, std::slice::from_ref(&src), &small),
        Err(Error::Limit("extension"))
    );
    let mut oversized_source = src.clone();
    oversized_source.bytes = vec![b'\r'; 100_000];
    small = limits();
    small.total_source_bytes = 300;
    assert_eq!(
        encode(&a, &[oversized_source], &small),
        Err(Error::Limit("total source bytes"))
    );
    small.total_source_bytes = 299;
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &small),
        Err(Error::Limit("total source bytes"))
    );
}

#[test]
fn semantic_frame_tampering_and_source_profile() {
    let (golden, mut a, src) = independent_golden();
    let mut bad = golden.clone();
    let site = frame_offset(&bad, 4);
    // The source reference is the sixth u32 in the fixed SITE row.
    bad[site + 8 + 20..site + 8 + 24].copy_from_slice(&99_u32.to_le_bytes());
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("dangling ID"))
    );
    let mut bad = golden.clone();
    let ledger = frame_offset(&bad, 5);
    bad[ledger + 8 + 8..ledger + 8 + 16].copy_from_slice(&2_u64.to_le_bytes());
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Incomplete)
    );
    let mut bad = golden.clone();
    let source_frame = frame_offset(&bad, 2);
    bad[source_frame + 8 + 4] ^= 1; // forged source digest
    recalc_payload_hash(&mut bad);
    assert!(decode(&bad, std::slice::from_ref(&src), &limits()).is_err());
    a.inputs.push(a.inputs[0].clone());
    assert_eq!(
        encode(&a, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate singleton"))
    );
    a.inputs.pop();
    let mut crlf = src.clone();
    crlf.bytes[0] = b'\r';
    assert_eq!(
        encode(&a, &[crlf], &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut bom = src;
    bom.bytes[0..3].copy_from_slice(&[0xef, 0xbb, 0xbf]);
    assert_eq!(encode(&a, &[bom], &limits()), Err(Error::UnsupportedSchema));
    let mut non_utf8 = source();
    non_utf8.bytes[0] = 0xff;
    assert_eq!(
        encode(&a, &[non_utf8], &limits()),
        Err(Error::UnsupportedSchema)
    );
}

#[test]
fn malformed_lengths_flags_enums_labels_and_registry_fail_closed() {
    let (golden, a, src) = independent_golden();
    let mut bad = golden.clone();
    bad[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Truncated)
    );
    let mut bad = golden.clone();
    bad[100..104].copy_from_slice(&u32::MAX.to_le_bytes()); // first frame payload length
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Truncated)
    );
    let mut bad = golden.clone();
    bad[98] = 0; // known INPUT required bit removed
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut bad = golden.clone();
    let site = frame_offset(&bad, 4);
    bad[site + 8 + 41] = 3; // unknown relation code
    recalc_payload_hash(&mut bad);
    assert!(decode(&bad, std::slice::from_ref(&src), &limits()).is_err());
    let mut bad = golden.clone();
    let source_frame = frame_offset(&bad, 2);
    bad[source_frame + 8 + 49] = 0xff; // invalid UTF-8 path label
    recalc_payload_hash(&mut bad);
    assert_eq!(
        decode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("non-UTF8 string"))
    );
    let mut missing = a.clone();
    missing.inputs.retain(|i| i.kind != 14);
    assert_eq!(
        encode(&missing, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("missing singleton"))
    );
    let mut wrong = a;
    wrong.inputs.iter_mut().find(|i| i.kind == 1).unwrap().value = vec![2];
    assert_eq!(
        encode(&wrong, &[src], &limits()),
        Err(Error::UnsupportedSchema)
    );
}

#[test]
fn terminal_commit_and_ledger_mutations_fail_closed() {
    let (golden, a, src) = independent_golden();
    let commit = frame_offset(&golden, 6);
    for offset in [64_usize, 68, 70, 72, 80, 88, 96, 104, 112, 120] {
        let mut bad = golden.clone();
        bad[commit + 8 + offset] ^= 1;
        recalc_payload_hash(&mut bad);
        assert_eq!(
            decode(&bad, std::slice::from_ref(&src), &limits()),
            Err(Error::Incomplete),
            "commit offset {offset}"
        );
    }
    let mut missing = a.clone();
    missing.ledgers.clear();
    assert_eq!(
        encode(&missing, std::slice::from_ref(&src), &limits()),
        Err(Error::Incomplete)
    );
    let mut duplicate = a.clone();
    duplicate.ledgers.push(duplicate.ledgers[0].clone());
    assert_eq!(
        encode(&duplicate, std::slice::from_ref(&src), &limits()),
        Err(Error::Incomplete)
    );
    let mut bad = golden;
    let ledger = frame_offset(&bad, 5);
    bad[ledger + 8 + 6] = 2; // status Incomplete inside a Complete artifact
    recalc_payload_hash(&mut bad);
    assert_eq!(decode(&bad, &[src], &limits()), Err(Error::Incomplete));
}

#[test]
fn duplicate_keys_and_optional_extension_order_are_rejected() {
    let (_, a, src) = independent_golden();
    let mut bad = a.clone();
    bad.bodies.push(Body {
        id: 0,
        opaque_def_path_hash: [0xcc; 16],
        diagnostic_name: "h".into(),
    });
    assert_eq!(
        encode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate ID"))
    );
    let mut bad = a.clone();
    bad.bodies.push(Body {
        id: 2,
        opaque_def_path_hash: [0xbb; 16],
        diagnostic_name: "other".into(),
    });
    assert_eq!(
        encode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate body key"))
    );
    let mut bad = a.clone();
    bad.sources.push(bad.sources[0].clone());
    assert_eq!(
        encode(&bad, std::slice::from_ref(&src), &limits()),
        Err(Error::UnsupportedSchema)
    );
    let mut ext = a;
    ext.minor = 1;
    ext.extensions.push(Extension {
        tag: 0x8000,
        payload: vec![1],
    });
    ext.extensions.push(Extension {
        tag: 0x8001,
        payload: vec![2],
    });
    let canonical = encode(&ext, std::slice::from_ref(&src), &limits()).unwrap();
    let mut reversed = ext.clone();
    reversed.extensions.reverse();
    assert_eq!(
        encode(&reversed, std::slice::from_ref(&src), &limits()).unwrap(),
        canonical
    );
    let mut wrong = canonical.clone();
    let first = frame_offset(&wrong, 0x8000);
    let second = frame_offset(&wrong, 0x8001);
    let saved = wrong[first..first + 9].to_vec();
    let other = wrong[second..second + 9].to_vec();
    wrong[first..first + 9].copy_from_slice(&other);
    wrong[second..second + 9].copy_from_slice(&saved);
    recalc_payload_hash(&mut wrong);
    assert_eq!(
        decode(&wrong, std::slice::from_ref(&src), &limits()),
        Err(Error::NonCanonical)
    );
    ext.extensions.push(ext.extensions[0].clone());
    assert_eq!(
        encode(&ext, std::slice::from_ref(&src), &limits()),
        Err(Error::Malformed("duplicate extension"))
    );
    let mut small = limits();
    small.extensions = 1;
    assert_eq!(
        decode(&canonical, &[src], &small),
        Err(Error::Limit("extensions"))
    );
}

#[test]
fn numeric_site_sort_and_multi_body_ledger() {
    let (_, mut a, src) = independent_golden();
    a.bodies.push(Body {
        id: 72,
        opaque_def_path_hash: [0xaa; 16],
        diagnostic_name: "g".into(),
    });
    a.sites[0].basic_block = 256;
    a.sites.push(Site {
        body_id: 0,
        basic_block: 1,
        statement_index: 0,
        operand_index: 0,
        local_id: 2,
        source_id: 0,
        start_byte: 10,
        end_byte: 11,
        relation: 2,
    });
    a.ledgers[0].visited_eligible = 2;
    a.ledgers[0].emitted_rows = 2;
    a.ledgers.push(Ledger {
        body_id: 72,
        visited_eligible: 0,
        emitted_rows: 0,
        excluded_scanned_use_sites: 3,
    });
    let bytes = encode(&a, std::slice::from_ref(&src), &limits()).unwrap();
    let decoded = decode(&bytes, std::slice::from_ref(&src), &limits()).unwrap();
    assert_eq!(decoded.sites.len(), 2);
    assert_eq!(decoded.sites[0].body_id, 1); // [aa] sorts before [bb], both sites remain in [bb]
    assert_eq!(decoded.sites[0].basic_block, 1);
    assert_eq!(decoded.sites[1].basic_block, 256);
    let mut permuted = a;
    permuted.bodies.reverse();
    permuted.sites.reverse();
    permuted.ledgers.reverse();
    permuted.inputs.reverse();
    assert_eq!(encode(&permuted, &[src], &limits()).unwrap(), bytes);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // Rocq S7: canonical bytes depend on site membership and exact identity,
    // not on the callback's visitation order. The production codec sorts the
    // complete structured SITE key and validates the matching body ledger.
    #[test]
    fn s7_site_row_permutation_does_not_change_canonical_bytes(
        count in 0usize..64,
        keys in prop::collection::vec(any::<u32>(), 64),
    ) {
        let (_, mut artifact, source) = independent_golden();
        artifact.sites.clear();
        for n in 0..count {
            artifact.sites.push(Site {
                body_id: 0,
                basic_block: n as u32,
                statement_index: n as u32,
                operand_index: 0,
                local_id: n as u32,
                source_id: 0,
                start_byte: n as u64,
                end_byte: n as u64 + 1,
                relation: if n % 2 == 0 { 1 } else { 2 },
            });
        }
        artifact.ledgers[0].visited_eligible = count as u64;
        artifact.ledgers[0].emitted_rows = count as u64;
        let canonical = encode(&artifact, std::slice::from_ref(&source), &limits()).unwrap();
        artifact.sites.sort_unstable_by_key(|site| keys[site.basic_block as usize]);
        let permuted = encode(&artifact, &[source], &limits()).unwrap();
        prop_assert_eq!(permuted, canonical);
    }
}

#[test]
fn shallow_stack_encode_decode_error_teardown() {
    let (golden, mut a, src) = independent_golden();
    // Wide flat table exercises iteration/sort/teardown without recursive row values.
    a.sites.clear();
    for n in 0..1_000 {
        a.sites.push(Site {
            body_id: 0,
            basic_block: n,
            statement_index: 0,
            operand_index: 0,
            local_id: n,
            source_id: 0,
            start_byte: 0,
            end_byte: 1,
            relation: 1,
        });
    }
    a.ledgers[0].visited_eligible = 1_000;
    a.ledgers[0].emitted_rows = 1_000;
    let handle = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            let bytes = encode(&a, std::slice::from_ref(&src), &limits()).unwrap();
            assert_eq!(
                decode(&bytes, std::slice::from_ref(&src), &limits())
                    .unwrap()
                    .sites
                    .len(),
                1_000
            );
            let mut bad = bytes;
            let commit = frame_offset(&bad, 6);
            bad[commit + 8 + 72..commit + 8 + 80].copy_from_slice(&2_u64.to_le_bytes());
            recalc_payload_hash(&mut bad);
            assert_eq!(decode(&bad, &[src], &limits()), Err(Error::Incomplete));
            assert!(!golden.is_empty());
        })
        .unwrap();
    handle.join().unwrap();
}
