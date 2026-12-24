//! Property tests extracted from `formal/rocq/RustFactsUseJoin.v` (T0 to T5)
//! and end-to-end tests on a fact file published by the real driver.

use super::*;
use libcpg_rust_fact_wire::uses::{
    PlaceUse, ACCESS_COPY, MAX_PATH, PATH_DEREF, PATH_FIELD_LIMIT, PATH_UNUSED,
};
use proptest::prelude::*;

const SOURCE_BYTES: usize = 64;
const BODIES: usize = 2;

/// Rows whose every field may be out of range.
fn arbitrary_row() -> impl Strategy<Value = PlaceUse> {
    let slot = prop_oneof![
        Just(0_u32),
        Just(7),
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
        0_u32..4,
        (0_u64..70, 0_u64..70),
        (0_u8..8, 0_u8..11),
        prop::collection::vec(slot, MAX_PATH),
    )
        .prop_map(|(body, (start, end), (access, path_len), slots)| {
            let mut path = [0_u32; MAX_PATH];
            path.copy_from_slice(&slots);
            PlaceUse {
                body,
                basic_block: 0,
                statement_index: 0,
                operand_index: 0,
                base_local: 1,
                source_id: 0,
                start_byte: start,
                end_byte: end,
                access,
                path_len,
                path,
            }
        })
}

/// The admission rule of the model, written independently.
fn model_admits(row: &PlaceUse) -> bool {
    let len = usize::from(row.path_len);
    if !(1..=5).contains(&row.access) || len > 8 || row.body as usize >= BODIES {
        return false;
    }
    if row.start_byte >= row.end_byte || row.end_byte > SOURCE_BYTES as u64 {
        return false;
    }
    if row.access <= 2 && len == 0 {
        return false;
    }
    (0..8).all(|slot| {
        let step = row.path[slot];
        if slot < len {
            step < 0xC000_0000 || (0xFFFF_FFFB..=0xFFFF_FFFE).contains(&step)
        } else {
            step == 0xFFFF_FFFF
        }
    })
}

fn fact(access: PlaceAccess, path: Vec<PathStep>) -> PlaceUseFact {
    PlaceUseFact {
        body: 0,
        basic_block: 0,
        statement_index: 0,
        base_local: 1,
        start_byte: 0,
        end_byte: 1,
        access,
        path,
    }
}

fn accesses() -> impl Strategy<Value = PlaceAccess> {
    prop::sample::select(vec![
        PlaceAccess::Copy,
        PlaceAccess::Move,
        PlaceAccess::SharedBorrow,
        PlaceAccess::MutBorrow,
        PlaceAccess::TwoPhaseMutBorrow,
    ])
}

fn paths() -> impl Strategy<Value = Vec<PathStep>> {
    prop::collection::vec(
        prop_oneof![
            (0_u32..3).prop_map(PathStep::Field),
            Just(PathStep::Deref),
            (0_u32..2).prop_map(PathStep::Variant),
            Just(PathStep::Index),
            Just(PathStep::ConstantIndex),
            Just(PathStep::Subslice),
        ],
        0..4,
    )
}

/// Expression texts: field paths and near misses.
fn expressions() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z]{1,3}(\\.[a-z0-9]{1,3}){0,3}",
        "[a-z]{1,3}\\(\\)\\.[a-z]{1,2}",
        "&[a-z]{1,3}",
        "\\*[a-z]{1,3}\\.[a-z]",
        "[a-z]{1,3}\\.\\.[a-z]",
        "[a-z]{1,3}\\[0\\]\\.[a-z]",
    ]
}

/// Independent count of `.name` segments after a leading identifier.
fn model_segments(text: &str) -> Option<usize> {
    let mut count = 0;
    let mut name = String::new();
    let mut first = true;
    for character in text.chars().chain(['.']) {
        if character == '.' {
            let identifier =
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            let starts_well = name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
            if !identifier || (first && !starts_well) {
                return None;
            }
            if !first {
                count += 1;
            }
            first = false;
            name.clear();
        } else {
            name.push(character);
        }
    }
    (count > 0).then_some(count)
}

proptest! {
    #[test]
    fn prop_t0_admitted_use_is_typed_and_in_source(row in arbitrary_row()) {
        let admitted = admit_place_use(&row, SOURCE_BYTES, BODIES);
        prop_assert_eq!(admitted.is_some(), model_admits(&row));
        if let Some(fact) = admitted {
            prop_assert!(fact.start_byte < fact.end_byte && fact.end_byte <= SOURCE_BYTES);
            prop_assert_eq!(fact.path.len(), usize::from(row.path_len));
            prop_assert_eq!(fact.access == PlaceAccess::Copy, row.access == ACCESS_COPY);
        }
    }

    #[test]
    fn prop_t6_disjoint_paths_differ_first_at_two_fields(first in paths(), second in paths()) {
        // Independent statement: walk to the first difference.
        let mut expected = false;
        for position in 0..first.len().min(second.len()) {
            if first[position] != second[position] {
                expected = matches!(
                    (first[position], second[position]),
                    (PathStep::Field(_), PathStep::Field(_))
                );
                break;
            }
        }
        prop_assert_eq!(paths_are_disjoint(&first, &second), expected);
        prop_assert_eq!(paths_are_disjoint(&second, &first), expected);
        // A path overlaps itself and every extension of itself.
        prop_assert!(!paths_are_disjoint(&first, &first));
        let mut extended = first.clone();
        extended.extend_from_slice(&second);
        prop_assert!(!paths_are_disjoint(&first, &extended));
    }

    #[test]
    fn prop_t7_refutation_needs_one_local_and_disjoint_paths(
        first in paths(),
        second in paths(),
        bodies in (0_u32..2, 0_u32..2),
        locals in (1_u32..3, 1_u32..3),
        accesses in (accesses(), accesses()),
    ) {
        let mut moved = fact(accesses.0, first.clone());
        let mut used = fact(accesses.1, second.clone());
        moved.body = bodies.0;
        used.body = bodies.1;
        moved.base_local = locals.0;
        used.base_local = locals.1;
        let expected = bodies.0 == bodies.1
            && locals.0 == locals.1
            && paths_are_disjoint(&first, &second);
        prop_assert_eq!(disjoint_field_refutes(&moved, &used), expected);
    }

    #[test]
    fn prop_t8_a_receiver_is_followed_by_a_method_name_and_parenthesis(
        rest in prop_oneof![
            r"\.[a-z_][a-z0-9_]{0,3}\(.{0,3}",
            r"\.[a-z_][a-z0-9_]{0,3}.{0,3}",
            r"\.[0-9]\(",
            r"[ ;)]\.[a-z]\(",
            r"\.\(",
            "",
        ],
    ) {
        let bytes = rest.as_bytes();
        let name: Vec<u8> = bytes
            .iter()
            .skip(1)
            .copied()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .collect();
        let expected = bytes.first() == Some(&b'.')
            && !name.is_empty()
            && !name[0].is_ascii_digit()
            && bytes.get(1 + name.len()) == Some(&b'(');
        prop_assert_eq!(is_method_call_on(bytes), expected);
    }

    #[test]
    fn prop_t1_a_transfer_pairs_only_with_a_field_path_of_equal_length(
        access in accesses(),
        path in paths(),
        text in expressions(),
    ) {
        let expected = matches!(access, PlaceAccess::Copy | PlaceAccess::Move)
            && path.iter().all(|step| matches!(step, PathStep::Field(_)))
            && model_segments(&text) == Some(path.len());
        prop_assert_eq!(field_path_segments(text.as_bytes()), model_segments(&text));
        prop_assert_eq!(
            transfer_matches_expression(&fact(access, path), text.as_bytes()),
            expected
        );
    }
}

#[cfg(feature = "lang-rust")]
pub(crate) mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::*;
    use crate::{borrow_check, BorrowViolationKind, CodePropertyGraph, CpgNodeKind, NodeId};

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/place_use.rs";
    pub(crate) const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/place_use.rs");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/place_use.use.complete");

    fn policy() -> UseIngestPolicy {
        UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test(),
        }
    }

    pub(crate) fn facts() -> RustUseFacts {
        ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy())
            .expect("the committed place-use fixture is a valid published file")
    }

    /// Site facts for the same text. A place-use file extends a site file,
    /// so the site reader accepts it and returns its whole-local rows.
    fn site_join(cpg: &CodePropertyGraph) -> SiteJoin {
        // The site reader must be given limits that admit the extra frames.
        let site_policy = IngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test().uses.base,
        };
        let sites = ingest_published(FILE, SOURCE.as_bytes(), LABEL, &site_policy)
            .expect("a place-use file is also a valid site file");
        join_sites(cpg, &sites).expect("site facts describe the graph's source")
    }

    fn function(cpg: &CodePropertyGraph, name: &str) -> NodeId {
        cpg.functions()
            .find_map(|node| match &node.kind {
                CpgNodeKind::Function { signature } if signature.name.as_ref() == name => {
                    Some(node.id)
                }
                _ => None,
            })
            .expect("the fixture function is represented")
    }

    fn text(cpg: &CodePropertyGraph, node: NodeId) -> &'static str {
        let range = cpg.node(node).expect("node exists").range;
        &SOURCE[range.start as usize..range.end as usize]
    }

    #[test]
    fn real_place_uses_pair_with_field_transfers_and_borrow_expressions() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let join = join_place_uses(&cpg, &facts).expect("facts describe the graph's source");
        let mut paired: Vec<_> = join
            .matched()
            .iter()
            .map(|pair| {
                (
                    text(&cpg, pair.operation),
                    text(&cpg, pair.operand),
                    pair.access,
                )
            })
            .collect();
        paired.sort();
        assert_eq!(
            paired,
            [
                ("&mut text", "text", PlaceAccess::MutBorrow),
                ("&text", "text", PlaceAccess::SharedBorrow),
                ("names.first", "names", PlaceAccess::Move),
                ("names.last", "names", PlaceAccess::Move),
                ("pair.left", "pair", PlaceAccess::Copy),
                ("pair.right", "pair", PlaceAccess::Move),
                ("pair.right", "pair", PlaceAccess::Move),
            ]
        );
        let mut receivers: Vec<_> = join
            .implicit_borrows()
            .iter()
            .map(|borrow| (&SOURCE[borrow.start_byte..borrow.end_byte], borrow.access))
            .collect();
        receivers.sort();
        assert_eq!(
            receivers,
            [
                ("first", PlaceAccess::SharedBorrow),
                ("first", PlaceAccess::SharedBorrow),
                ("guard", PlaceAccess::SharedBorrow),
                ("inner", PlaceAccess::SharedBorrow),
                ("items", PlaceAccess::SharedBorrow),
                ("items", PlaceAccess::TwoPhaseMutBorrow),
                ("last", PlaceAccess::SharedBorrow),
                ("name", PlaceAccess::SharedBorrow),
                // Calling the closure `read` borrows the closure itself.
                ("read", PlaceAccess::SharedBorrow),
                ("rest", PlaceAccess::SharedBorrow),
                ("text", PlaceAccess::SharedBorrow),
                ("text", PlaceAccess::SharedBorrow),
                ("text", PlaceAccess::SharedBorrow),
                ("text", PlaceAccess::SharedBorrow),
            ]
        );
        // The rest are compiler temporaries, reborrows through a reference,
        // uses through a variant, an index or a slice pattern, the borrows
        // that creating and calling a closure make, and accesses through a
        // closure's environment. None has a syntactic move to pair with.
        assert_eq!(join.compiler_only().len(), 26);
        for step in [
            PathStep::Variant(0),
            PathStep::Variant(1),
            PathStep::Index,
            PathStep::ConstantIndex,
            PathStep::Subslice,
        ] {
            assert!(
                join.compiler_only()
                    .iter()
                    .any(|&fact| facts.uses()[fact].path.contains(&step)),
                "{step:?} is ingested"
            );
        }
        assert_eq!(
            join.matched().len() + join.implicit_borrows().len() + join.compiler_only().len(),
            facts.uses().len()
        );
    }

    #[test]
    fn a_field_copy_no_longer_moves_the_whole_value() {
        let cpg = graph(SOURCE);
        let uses = join_place_uses(&cpg, &facts()).expect("facts describe the graph's source");
        let sites = site_join(&cpg);
        let target = function(&cpg, "field_copy_then_reuse");

        // Syntax alone: `let count = pair.left;` is taken as a move of
        // `pair`, so `pair.right` looks like a use after move.
        let before = borrow_check(&cpg, target).expect("syntactic check runs");
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].kind, BorrowViolationKind::UseAfterMove);

        // With the compiler's fact that `pair.left` was copied, it is not.
        let after = borrow_check_with_all_facts(&cpg, target, &sites, &uses)
            .expect("facts describe the graph's source");
        assert!(after.violations().is_empty());
        assert_eq!(after.applied().len(), 1);
        assert_eq!(text(&cpg, after.applied()[0].operation), "pair.left");
        assert_eq!(after.unit(), uses.unit());

        // A field that the compiler moved keeps its move relation.
        let moved = function(&cpg, "field_move");
        let refined = place_capability_graph_with_all_facts(&cpg, moved, &sites, &uses)
            .expect("facts describe the graph's source");
        assert!(refined.applied().is_empty());
        assert_eq!(refined.capability_edges().len(), 1);
    }

    #[test]
    fn moves_of_different_fields_are_not_a_use_after_move() {
        let cpg = graph(SOURCE);
        let uses = join_place_uses(&cpg, &facts()).expect("facts describe the graph's source");
        let sites = site_join(&cpg);
        let target = function(&cpg, "two_field_moves");

        // Syntax alone: `names.first` moves `names`, so `names.last` looks
        // like a use after that move.
        let before = borrow_check(&cpg, target).expect("syntactic check runs");
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].kind, BorrowViolationKind::UseAfterMove);

        // The compiler's facts say the two transfers take different fields.
        let after = borrow_check_with_all_facts(&cpg, target, &sites, &uses)
            .expect("facts describe the graph's source");
        assert!(after.violations().is_empty());
        assert!(after.applied().is_empty());
        let refuted = after.refuted_by_disjoint_fields();
        assert_eq!(refuted.len(), 1);
        assert_eq!(text(&cpg, refuted[0].conflicting_operation), "names.first");
        assert_eq!(refuted[0], before[0]);

        // The same field moved twice is not refuted: `field_move` has one
        // move and no finding, and a fact is never disjoint from itself.
        let first = uses
            .fact_at(refuted[0].conflicting_operation)
            .expect("the move has a matched fact");
        assert!(!disjoint_field_refutes(first, first));
    }

    #[test]
    fn method_calls_report_how_they_borrow_their_receiver() {
        let cpg = graph(SOURCE);
        let join = join_place_uses(&cpg, &facts()).expect("facts describe the graph's source");
        let mut modes: Vec<_> = join
            .receiver_modes()
            .iter()
            .map(|&(call, access)| (text(&cpg, call), access))
            .collect();
        modes.sort();
        assert_eq!(
            modes,
            [
                ("first.len()", PlaceAccess::SharedBorrow),
                ("first.len()", PlaceAccess::SharedBorrow),
                ("guard.len()", PlaceAccess::SharedBorrow),
                ("inner.len()", PlaceAccess::SharedBorrow),
                ("items.len()", PlaceAccess::SharedBorrow),
                ("items.push(1)", PlaceAccess::TwoPhaseMutBorrow),
                ("last.len()", PlaceAccess::SharedBorrow),
                ("name.len()", PlaceAccess::SharedBorrow),
                ("rest.len()", PlaceAccess::SharedBorrow),
                ("text.clone()", PlaceAccess::SharedBorrow),
                ("text.len()", PlaceAccess::SharedBorrow),
                ("text.len()", PlaceAccess::SharedBorrow),
                ("text.len()", PlaceAccess::SharedBorrow),
            ]
        );
        for &(call, access) in join.receiver_modes() {
            assert_eq!(join.receiver_mode_at(call), Some(access));
        }
    }

    #[test]
    fn place_use_facts_for_other_source_are_refused() {
        let edited = SOURCE.replace("count", "total");
        assert_eq!(
            ingest_published_uses(FILE, edited.as_bytes(), LABEL, &policy()),
            Err(RustFactError::Receipt(
                libcpg_rust_fact_wire::receipt::ReceiptError::Source
            ))
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12))]

        #[test]
        fn prop_t2_each_fact_and_each_expression_is_paired_at_most_once(seed in 0_u8..4) {
            let _ = seed;
            let cpg = graph(SOURCE);
            let facts = facts();
            let join = join_place_uses(&cpg, &facts).expect("same source");
            let mut fact_ids: Vec<_> = join.matched().iter().map(|pair| pair.fact).collect();
            let mut operations: Vec<_> = join.matched().iter().map(|pair| pair.operation).collect();
            let count = fact_ids.len();
            fact_ids.sort_unstable();
            fact_ids.dedup();
            operations.sort_unstable();
            operations.dedup();
            prop_assert_eq!(fact_ids.len(), count);
            prop_assert_eq!(operations.len(), count);
            // A paired fact has exactly the byte range of its expression.
            for pair in join.matched() {
                let range = cpg.node(pair.operation).expect("node exists").range;
                let fact = &facts.uses()[pair.fact];
                prop_assert_eq!((fact.start_byte, fact.end_byte), (range.start as usize, range.end as usize));
            }
        }

        #[test]
        fn prop_t3_only_a_matched_field_copy_marks_an_operand_copied(seed in 0_u8..4) {
            let _ = seed;
            let cpg = graph(SOURCE);
            let join = join_place_uses(&cpg, &facts()).expect("same source");
            for node in cpg.nodes() {
                let expected = join
                    .matched()
                    .iter()
                    .any(|pair| pair.operand == node.id && pair.access == PlaceAccess::Copy);
                prop_assert_eq!(join.copy_at(node.id), expected);
            }
        }

        #[test]
        fn prop_t9_a_receiver_mode_comes_from_one_implicit_borrow_at_the_call_start(seed in 0_u8..4) {
            let _ = seed;
            let cpg = graph(SOURCE);
            let join = join_place_uses(&cpg, &facts()).expect("same source");
            let mut calls: Vec<_> = join.receiver_modes().iter().map(|&(call, _)| call).collect();
            let count = calls.len();
            calls.dedup();
            prop_assert_eq!(calls.len(), count);
            for &(call, access) in join.receiver_modes() {
                let range = cpg.node(call).expect("node exists").range;
                let sources: Vec<_> = join
                    .implicit_borrows()
                    .iter()
                    .filter(|borrow| {
                        borrow.start_byte == range.start as usize
                            && borrow.end_byte < range.end as usize
                            && borrow.access == access
                    })
                    .collect();
                prop_assert!(!sources.is_empty());
                prop_assert!(matches!(
                    access,
                    PlaceAccess::SharedBorrow | PlaceAccess::TwoPhaseMutBorrow
                ));
                prop_assert!(is_method_call_on(&SOURCE.as_bytes()[sources[0].end_byte..]));
            }
        }

        #[test]
        fn prop_t4_shifted_text_is_refused_not_mispaired(lines in 0_usize..3) {
            // The same facts cannot describe a shifted text: every range
            // would be stale, so the join refuses instead of mis-pairing.
            let shifted = format!("{}{SOURCE}", "\n".repeat(lines));
            let outcome = join_place_uses(&graph(&shifted), &facts());
            prop_assert_eq!(outcome.is_ok(), lines == 0);
        }

        #[test]
        fn prop_t5_facts_for_other_source_match_nothing(position in 0_usize..SOURCE.len()) {
            let mut edited = SOURCE.as_bytes().to_vec();
            edited[position] = if edited[position] == b' ' { b'\t' } else { b' ' };
            let edited = String::from_utf8(edited).expect("ASCII fixture stays UTF-8");
            // A graph of different text is refused, whether or not it parses
            // into the same shape.
            prop_assert_eq!(
                join_place_uses(&graph(&edited), &facts()).err(),
                Some(JoinRefusal::SourceMismatch)
            );
        }
    }
}
