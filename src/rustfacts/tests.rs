//! Property tests extracted from `formal/rocq/RustFactsIngest.v` (I0 to I4).

use super::*;
use libcpg_rust_fact_wire::receipt::encode_receipt;
use libcpg_rust_fact_wire::{
    encode, source_manifest_for_one, Artifact, Body, Input, Ledger, Source,
};
use proptest::prelude::*;

pub(crate) const LABEL: &str = "unit.rs";
pub(crate) const WORKER: [u8; 32] = [0x5a; 32];

pub(crate) fn policy() -> IngestPolicy {
    IngestPolicy {
        expected_worker_sha256: WORKER,
        limits: WireLimits::local_test(),
    }
}

fn input(kind: u16, value: impl Into<Vec<u8>>) -> Input {
    Input {
        kind,
        ordinal: 0,
        value: value.into(),
    }
}

/// Builds a published file for `source` carrying `sites` in one body. The
/// wire bytes come from the production encoder; the rows are the test's own.
pub(crate) fn published(source: &[u8], sites: Vec<Site>) -> Vec<u8> {
    let limits = WireLimits::local_test();
    let trusted = TrustedSource {
        path_label: LABEL.to_owned(),
        bytes: source.to_vec(),
    };
    let row = Source {
        id: 0,
        sha256: receipt::sha256(source),
        byte_length: source.len() as u64,
        path_label: LABEL.to_owned(),
    };
    let manifest = source_manifest_for_one(&row, &trusted, &limits).expect("source manifest");
    let mut environment = Vec::new();
    environment.extend_from_slice(&6_u16.to_le_bytes());
    environment.extend_from_slice(b"LC_ALL");
    environment.extend_from_slice(&1_u32.to_le_bytes());
    environment.extend_from_slice(b"C");
    let emitted = sites.len() as u64;
    let artifact = Artifact {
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
        bodies: vec![Body {
            id: 0,
            opaque_def_path_hash: [0xbb; 16],
            diagnostic_name: "f".to_owned(),
        }],
        sites,
        ledgers: vec![Ledger {
            body_id: 0,
            visited_eligible: emitted,
            emitted_rows: emitted,
            excluded_scanned_use_sites: 0,
        }],
        extensions: vec![],
    };
    let wire = encode(&artifact, core::slice::from_ref(&trusted), &limits).expect("wire encode");
    encode_receipt(&wire, source, WORKER, limits.artifact_bytes).expect("receipt")
}

pub(crate) fn site(statement: u32, start: u64, end: u64, relation: u8) -> Site {
    Site {
        body_id: 0,
        basic_block: 0,
        statement_index: statement,
        operand_index: 0,
        local_id: statement + 1,
        source_id: 0,
        start_byte: start,
        end_byte: end,
        relation,
    }
}

/// Independent statement of row admissibility, from the model's `Site_ok`.
fn independently_ok(site: &Site, source_bytes: usize) -> bool {
    (site.relation == 1 || site.relation == 2)
        && site.start_byte < site.end_byte
        && site.end_byte <= source_bytes as u64
}

/// Rows whose ranges may be empty, with distinct statement indices so the
/// wire's own duplicate check never fires. The wire encoder itself refuses a
/// range past the source, so that refusal is exercised directly on
/// `admit_site` by the I3 property.
fn rows(source_bytes: usize) -> impl Strategy<Value = Vec<Site>> {
    let bound = source_bytes as u64 + 1;
    prop::collection::vec((0..bound, 0..bound, 1_u8..=2), 0..6).prop_map(|raw| {
        raw.into_iter()
            .enumerate()
            .map(|(index, (first, second, relation))| {
                site(index as u32, first.min(second), first.max(second), relation)
            })
            .collect()
    })
}

fn source_and_rows() -> impl Strategy<Value = (Vec<u8>, Vec<Site>)> {
    // The driver admits only UTF-8 text without carriage returns.
    "[ -~\n]{1,48}".prop_flat_map(|text| {
        let source = text.into_bytes();
        let length = source.len();
        (Just(source), rows(length))
    })
}

#[derive(Debug, Clone)]
enum Tamper {
    Nothing,
    FlipByte(prop::sample::Index, u8),
    OtherWorker,
    OtherSource(u8),
    Truncate(prop::sample::Index),
}

fn tamper() -> impl Strategy<Value = Tamper> {
    prop_oneof![
        Just(Tamper::Nothing),
        (any::<prop::sample::Index>(), 1_u8..=255).prop_map(|(at, bit)| Tamper::FlipByte(at, bit)),
        Just(Tamper::OtherWorker),
        any::<u8>().prop_map(Tamper::OtherSource),
        any::<prop::sample::Index>().prop_map(Tamper::Truncate),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    #[test]
    fn prop_i0_admitted_iff_every_gate_holds(
        (source, sites) in source_and_rows(),
        tamper in tamper(),
    ) {
        let mut file = published(&source, sites.clone());
        let mut analysed = source.clone();
        let mut policy = policy();
        let untouched = match tamper {
            Tamper::Nothing => true,
            Tamper::FlipByte(at, bit) => {
                let at = at.index(file.len());
                file[at] ^= bit;
                false
            }
            Tamper::OtherWorker => {
                policy.expected_worker_sha256[0] ^= 1;
                false
            }
            Tamper::OtherSource(extra) => {
                analysed.push(extra);
                false
            }
            Tamper::Truncate(at) => {
                file.truncate(at.index(file.len()));
                false
            }
        };
        let every_row_ok = sites.iter().all(|row| independently_ok(row, source.len()));
        let outcome = ingest_published(&file, &analysed, LABEL, &policy);
        prop_assert_eq!(outcome.is_ok(), untouched && every_row_ok);
    }

    #[test]
    fn prop_i1_rejection_yields_no_carrier((source, sites) in source_and_rows()) {
        let file = published(&source, sites.clone());
        let first_bad = sites.iter().position(|row| !independently_ok(row, source.len()));
        match (ingest_published(&file, &source, LABEL, &policy()), first_bad) {
            (Ok(_), None) => {}
            (Err(RustFactError::Site { .. }), Some(_)) => {}
            (outcome, expected) => prop_assert!(
                false,
                "outcome {:?} disagrees with first inadmissible row {:?}",
                outcome.map(|facts| facts.sites().len()),
                expected
            ),
        }
        let mut other_worker = policy();
        other_worker.expected_worker_sha256 = [0; 32];
        prop_assert_eq!(
            ingest_published(&file, &source, LABEL, &other_worker),
            Err(RustFactError::Receipt(ReceiptError::Worker))
        );
        prop_assert!(matches!(
            ingest_published(&file, &source, "other.rs", &policy()),
            Err(RustFactError::Decode(_))
        ));
    }

    #[test]
    fn prop_i2_carrier_rows_are_exactly_the_decoded_rows((source, sites) in source_and_rows()) {
        prop_assume!(sites.iter().all(|row| independently_ok(row, source.len())));
        let file = published(&source, sites);
        let facts = ingest_published(&file, &source, LABEL, &policy()).expect("admissible rows");
        let trusted = TrustedSource { path_label: LABEL.to_owned(), bytes: source.clone() };
        let decoded = decode(&file[144..], &[trusted], &WireLimits::local_test()).expect("decode");
        prop_assert_eq!(facts.sites().len(), decoded.sites.len());
        for (fact, row) in facts.sites().iter().zip(&decoded.sites) {
            prop_assert_eq!(
                (fact.body, fact.basic_block, fact.statement_index, fact.local),
                (row.body_id, row.basic_block, row.statement_index, row.local_id)
            );
            prop_assert_eq!((fact.start_byte as u64, fact.end_byte as u64), (row.start_byte, row.end_byte));
            prop_assert_eq!(fact.relation == SiteRelation::Copy, row.relation == 1);
        }
        prop_assert_eq!(facts.bodies().len(), decoded.bodies.len());
    }

    #[test]
    fn prop_i3_every_carried_site_is_typed_and_in_source(
        start in 0_u64..80,
        end in 0_u64..80,
        relation in 0_u8..5,
        body in 0_u32..3,
        source_bytes in 0_usize..64,
        bodies in 0_usize..3,
    ) {
        let mut row = site(0, start, end, relation);
        row.body_id = body;
        let expected = independently_ok(&row, source_bytes) && (body as usize) < bodies;
        match admit_site(&row, source_bytes, bodies) {
            Ok(fact) => {
                prop_assert!(expected);
                prop_assert!(fact.start_byte < fact.end_byte && fact.end_byte <= source_bytes);
                prop_assert_eq!(fact.relation == SiteRelation::Move, relation == 2);
            }
            Err(_) => prop_assert!(!expected),
        }
    }

    #[test]
    fn prop_i4_carrier_is_bound_to_the_callers_source(
        (source, sites) in source_and_rows(),
        extra in any::<u8>(),
    ) {
        prop_assume!(sites.iter().all(|row| independently_ok(row, source.len())));
        let file = published(&source, sites);
        let facts = ingest_published(&file, &source, LABEL, &policy()).expect("admissible rows");
        prop_assert_eq!(facts.unit().source_sha256, receipt::sha256(&source));
        prop_assert_eq!(facts.unit().worker_sha256, WORKER);
        prop_assert_eq!(&facts.unit().unit_identity[..], &file[144 + 64..144 + 96]);
        prop_assert!(facts.describes_source(&source));
        let mut edited = source.clone();
        edited.push(extra);
        prop_assert!(!facts.describes_source(&edited));
        prop_assert_eq!(
            ingest_published(&file, &edited, LABEL, &policy()),
            Err(RustFactError::Receipt(ReceiptError::Source))
        );
    }
}

#[test]
fn oversized_source_or_label_is_refused_before_any_hashing() {
    let source = b"fn f() {}\n";
    let file = published(source, vec![]);
    let mut tight = policy();
    tight.limits.total_source_bytes = source.len() - 1;
    assert_eq!(
        ingest_published(&file, source, LABEL, &tight),
        Err(RustFactError::SourceLimit)
    );
    let long_label = "a".repeat(WireLimits::local_test().label_bytes + 1);
    assert_eq!(
        ingest_published(&file, source, &long_label, &policy()),
        Err(RustFactError::SourceLimit)
    );
}

#[test]
fn ingestion_runs_on_a_64_kib_stack() {
    let source = vec![b'x'; 2_000];
    let rows = (0..500_u32)
        .map(|index| {
            site(
                index,
                u64::from(index),
                u64::from(index) + 1,
                1 + (index % 2) as u8,
            )
        })
        .collect();
    let file = published(&source, rows);
    let worker = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            ingest_published(&file, &source, LABEL, &policy())
                .expect("ingest")
                .sites()
                .len()
        })
        .expect("spawn");
    assert_eq!(worker.join().expect("join"), 500);
}

/// Label the pinned driver recorded for the committed fixture: the canonical
/// absolute path of the file it compiled.
pub(crate) const FIXTURE_LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/copy_move.rs";
pub(crate) const FIXTURE_SOURCE: &str =
    include_str!("../../tests/fixtures/rust-facts/copy_move.rs");
pub(crate) const FIXTURE_FILE: &[u8] =
    include_bytes!("../../tests/fixtures/rust-facts/copy_move.complete");

/// Policy for the committed fixture: the digest of the driver executable that
/// published it, as recorded next to the fixture.
pub(crate) fn fixture_policy() -> IngestPolicy {
    let hex = include_str!("../../tests/fixtures/rust-facts/worker.sha256").trim();
    let mut worker = [0_u8; 32];
    for (index, byte) in worker.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16).expect("hex digit pair");
    }
    IngestPolicy {
        expected_worker_sha256: worker,
        limits: WireLimits::local_test(),
    }
}

#[test]
fn facts_published_by_the_pinned_driver_are_ingested() {
    let facts = ingest_published(
        FIXTURE_FILE,
        FIXTURE_SOURCE.as_bytes(),
        FIXTURE_LABEL,
        &fixture_policy(),
    )
    .expect("the committed fixture is a valid published file");
    let observed: Vec<_> = facts
        .sites()
        .iter()
        .map(|site| {
            (
                &FIXTURE_SOURCE[site.start_byte..site.end_byte],
                site.relation,
            )
        })
        .collect();
    assert_eq!(
        observed,
        [
            ("distance", SiteRelation::Copy),
            ("distance", SiteRelation::Copy),
            ("token", SiteRelation::Move),
        ]
    );
    assert!(facts.describes_source(FIXTURE_SOURCE.as_bytes()));
    let edited = FIXTURE_SOURCE.replace("second", "third");
    assert_eq!(
        ingest_published(
            FIXTURE_FILE,
            edited.as_bytes(),
            FIXTURE_LABEL,
            &fixture_policy()
        ),
        Err(RustFactError::Receipt(ReceiptError::Source))
    );
}

/// Every analysis named in the consumer map is a public libcpg item.
#[test]
fn consumer_map_names_resolve() {
    #[allow(unused_imports)]
    use crate::{
        analyze_effects, analyze_exception_flow, analyze_missing_authz, analyze_resource_leaks,
        atomicity_candidates, borrow_check, check_typestate, communication_deadlocks, devirtualize,
        may_happen_in_parallel, place_capability_graph, resolve_calls,
    };
    let resolved = [
        "analyze_effects",
        "analyze_exception_flow",
        "analyze_missing_authz",
        "analyze_resource_leaks",
        "atomicity_candidates",
        "borrow_check",
        "check_typestate",
        "communication_deadlocks",
        "devirtualize",
        "may_happen_in_parallel",
        "place_capability_graph",
        "resolve_calls",
    ];
    let map = include_str!("../../docs/components/rust-facts/consumer-map.toml");
    let mut named: Vec<&str> = map
        .lines()
        .filter_map(|line| line.strip_prefix("api = \""))
        .filter_map(|rest| rest.strip_suffix('"'))
        .collect();
    named.sort_unstable();
    assert_eq!(named, resolved);
    for entry in map
        .lines()
        .filter_map(|line| line.strip_prefix("status = \""))
    {
        let status = entry.trim_end_matches('"');
        assert!(
            ["implemented", "available", "needs-family", "negative"].contains(&status),
            "unknown status {status}"
        );
    }
}
