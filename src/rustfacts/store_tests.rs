//! Property tests extracted from `formal/rocq/RustFactsStore.v` (S0 to S5).

use super::tests::{policy, published, site, LABEL};
use super::*;
use proptest::prelude::*;
use std::sync::Arc;

/// A stand-in fact value: only its compilation identity matters to the store.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tagged(FactUnit);

impl UnitTagged for Tagged {
    fn fact_unit(&self) -> &FactUnit {
        &self.0
    }
}

/// A compilation of one of four small texts, with one of four fact digests.
fn tagged(text: u8, wire: u8) -> Tagged {
    let source = vec![b'a' + text; usize::from(text) + 1];
    Tagged(FactUnit {
        unit_identity: [wire; 32],
        source_sha256: libcpg_rust_fact_wire::receipt::sha256(&source),
        source_bytes: source.len(),
        worker_sha256: [7; 32],
        wire_sha256: [wire; 32],
        path_label: Arc::from("unit.rs"),
        schema_minor: 0,
    })
}

fn text(index: u8) -> Vec<u8> {
    vec![b'a' + index; usize::from(index) + 1]
}

fn entries() -> impl Strategy<Value = Vec<(u8, u8)>> {
    prop::collection::vec((0_u8..4, 0_u8..4), 0..16)
}

fn store(entries: &[(u8, u8)]) -> UnitIndex<Tagged> {
    let mut index = UnitIndex::default();
    for &(source, wire) in entries {
        index.insert(tagged(source, wire));
    }
    index
}

/// The model's lookup: the distinct inserted entries for one text.
fn expected(entries: &[(u8, u8)], source: u8) -> Vec<u8> {
    let mut wires: Vec<u8> = entries
        .iter()
        .filter(|entry| entry.0 == source)
        .map(|entry| entry.1)
        .collect();
    wires.sort_unstable();
    wires.dedup();
    wires
}

fn wires(found: &[Arc<Tagged>]) -> Vec<u8> {
    found.iter().map(|facts| facts.0.wire_sha256[0]).collect()
}

proptest! {
    #[test]
    fn prop_s0_lookup_returns_only_units_of_the_queried_source(rows in entries(), query in 0_u8..4) {
        let source = text(query);
        for facts in store(&rows).lookup(&source) {
            prop_assert!(facts.0.describes_source(&source));
        }
    }

    #[test]
    fn prop_s1_lookup_returns_every_inserted_unit(rows in entries(), query in 0_u8..4) {
        prop_assert_eq!(wires(&store(&rows).lookup(&text(query))), expected(&rows, query));
    }

    #[test]
    fn prop_s2_inserting_twice_changes_nothing(rows in entries(), source in 0_u8..4, wire in 0_u8..4) {
        let mut index = store(&rows);
        index.insert(tagged(source, wire));
        let before = index.len();
        prop_assert!(!index.insert(tagged(source, wire)));
        prop_assert_eq!(index.len(), before);
    }

    #[test]
    fn prop_s3_lookup_ignores_insertion_order(
        (rows, reordered) in entries().prop_flat_map(|rows| (Just(rows.clone()), Just(rows).prop_shuffle())),
        query in 0_u8..4,
    ) {
        let source = text(query);
        prop_assert_eq!(
            wires(&store(&rows).lookup(&source)),
            wires(&store(&reordered).lookup(&source))
        );
    }

    #[test]
    fn prop_s4_unknown_source_has_no_facts(rows in entries(), query in 0_u8..4) {
        let kept: Vec<_> = rows.into_iter().filter(|entry| entry.0 != query).collect();
        prop_assert!(store(&kept).lookup(&text(query)).is_empty());
        // Text that was never compiled, of any content, finds nothing.
        prop_assert!(store(&kept).lookup(b"never compiled").is_empty());
    }

    #[test]
    fn prop_s5_stored_units_are_distinct(rows in entries()) {
        let mut distinct = rows.clone();
        distinct.sort_unstable();
        distinct.dedup();
        prop_assert_eq!(store(&rows).len(), distinct.len());
    }
}

#[test]
fn store_returns_ingested_facts_for_their_exact_source() {
    let first = b"fn a() { let x = 1; let y = x; }".to_vec();
    let second = b"fn b() { let p = 2; let q = p; }".to_vec();
    let ingest = |source: &[u8]| {
        ingest_published(
            &published(source, vec![site(0, 9, 10, 1)]),
            source,
            LABEL,
            &policy(),
        )
        .expect("generated fact file is valid")
    };
    let mut store = FactStore::default();
    assert!(store.sites.insert(ingest(&first)));
    assert!(store.sites.insert(ingest(&second)));
    assert!(!store.sites.insert(ingest(&first)));
    assert_eq!(store.sites.len(), 2);
    assert!(store.control.is_empty());

    let found = store.sites.lookup(&first);
    assert_eq!(found.len(), 1);
    assert!(found[0].describes_source(&first));
    let mut edited = first.clone();
    edited[0] = b'F';
    assert!(store.sites.lookup(&edited).is_empty());
}
