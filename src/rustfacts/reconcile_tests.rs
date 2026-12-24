//! Property tests extracted from `formal/rocq/RustFactsReconcile.v` (M0
//! to M4) and end-to-end tests on a fact file published by the real driver.

use super::*;
use proptest::prelude::*;

/// Fact ranges, a compiler-only subset of their indices, and the sorted,
/// distinct ranges of the graph's nodes.
type Family = (Vec<(usize, usize)>, Vec<usize>, Vec<(usize, usize)>);

fn families() -> impl Strategy<Value = Family> {
    let range = || (0_usize..6, 6_usize..12);
    (
        prop::collection::vec((range(), any::<bool>()), 0..10),
        prop::collection::btree_set(range(), 0..8),
    )
        .prop_map(|(facts, nodes)| {
            let compiler_only: Vec<usize> = facts
                .iter()
                .enumerate()
                .filter(|(_, (_, unattached))| *unattached)
                .map(|(index, _)| index)
                .rev()
                .collect();
            (
                facts.into_iter().map(|(range, _)| range).collect(),
                compiler_only,
                nodes.into_iter().collect(),
            )
        })
}

fn report((ranges, compiler_only, nodes): &Family) -> FamilyReconciliation {
    reconcile_family(FactFamily::PlaceUses, ranges, compiler_only, nodes)
}

proptest! {
    #[test]
    fn prop_m0_every_fact_is_counted_exactly_once(family in families()) {
        let found = report(&family);
        prop_assert_eq!(found.facts, family.0.len());
        prop_assert_eq!(
            found.attached() + found.no_node.len() + found.not_joinable.len(),
            family.0.len()
        );
        prop_assert_eq!(found.no_node.len() + found.not_joinable.len(), family.1.len());
        // Stating the reason per fact gives the same report.
        let by_reason = reconcile_family_by(FactFamily::PlaceUses, family.0.len(), &family.1, |fact| {
            classify_unattached(&family.2, family.0[fact])
        });
        prop_assert_eq!(&by_reason, &found);
        // An index that names no fact is ignored.
        let mut stray = family.1.clone();
        stray.push(family.0.len() + 3);
        prop_assert_eq!(
            reconcile_family(FactFamily::PlaceUses, &family.0, &stray, &family.2),
            found
        );
    }

    #[test]
    fn prop_m1_a_fact_has_no_node_exactly_when_no_node_has_its_range(family in families()) {
        let found = report(&family);
        for &fact in &family.1 {
            let has_node = family.2.contains(&family.0[fact]);
            prop_assert_eq!(found.no_node.contains(&fact), !has_node);
            prop_assert_eq!(found.not_joinable.contains(&fact), has_node);
            let expected = if has_node { Unattached::NotJoinable } else { Unattached::NoNode };
            prop_assert_eq!(classify_unattached(&family.2, family.0[fact]), expected);
        }
    }

    #[test]
    fn prop_m2_the_two_lists_split_the_compiler_only_facts_in_order(family in families()) {
        let found = report(&family);
        let mut both: Vec<usize> = found.no_node.iter().chain(&found.not_joinable).copied().collect();
        both.sort_unstable();
        let mut expected = family.1.clone();
        expected.sort_unstable();
        prop_assert_eq!(both, expected);
        // Each list is ascending, whatever order the join listed the facts in.
        prop_assert!(found.no_node.windows(2).all(|pair| pair[0] < pair[1]));
        prop_assert!(found.not_joinable.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn prop_m3_a_family_is_complete_exactly_when_nothing_is_compiler_only(family in families()) {
        let found = report(&family);
        prop_assert_eq!(found.is_complete(), family.1.is_empty());
        if found.is_complete() {
            prop_assert_eq!(found.attached(), found.facts);
        }
    }

    #[test]
    fn prop_m4_the_totals_are_the_sums_over_the_families(
        several in prop::collection::vec(families(), 0..4),
    ) {
        let reports: Vec<FamilyReconciliation> = several.iter().map(report).collect();
        let facts: usize = several.iter().map(|family| family.0.len()).sum();
        let unattached: usize = several.iter().map(|family| family.1.len()).sum();
        prop_assert_eq!(total_facts(&reports), facts);
        prop_assert_eq!(total_attached(&reports), facts - unattached);
        prop_assert!(total_attached(&reports) <= total_facts(&reports));
        // Adding a family adds its counts.
        if let Some((last, rest)) = reports.split_last() {
            prop_assert_eq!(total_facts(&reports), total_facts(rest) + last.facts);
            prop_assert_eq!(total_attached(&reports), total_attached(rest) + last.attached());
        }
    }
}

proptest! {
    #[test]
    fn prop_m5_a_fact_joined_by_two_ranges_has_a_node_exactly_when_both_do(
        nodes in prop::collection::btree_set((0_usize..6, 6_usize..12), 0..8),
        first in (0_usize..6, 6_usize..12),
        second in (0_usize..6, 6_usize..12),
    ) {
        let nodes: Vec<(usize, usize)> = nodes.into_iter().collect();
        let both = nodes.contains(&first) && nodes.contains(&second);
        let expected = if both { Unattached::NotJoinable } else { Unattached::NoNode };
        prop_assert_eq!(classify_unattached_pair(&nodes, first, second), expected);
        prop_assert_eq!(
            classify_unattached_pair(&nodes, second, first),
            classify_unattached_pair(&nodes, first, second)
        );
    }
}

pub(crate) mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::*;

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/reconcile.rs";
    pub(crate) const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/reconcile.rs");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/reconcile.use.complete");

    pub(crate) fn facts() -> RustUseFacts {
        let policy = UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test(),
        };
        ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy)
            .expect("the committed reconcile fixture is a valid published file")
    }

    /// The source text of each listed fact, by its join range.
    pub(crate) fn texts(
        indices: &[usize],
        range: impl Fn(usize) -> (usize, usize),
    ) -> Vec<&'static str> {
        indices
            .iter()
            .map(|&fact| {
                let (start, end) = range(fact);
                &SOURCE[start..end]
            })
            .collect()
    }

    #[test]
    fn place_uses_and_events_are_counted_with_the_reason_each_is_unattached() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let report = reconcile(&cpg, &facts).expect("the facts describe this source");
        assert_eq!(report.unit(), facts.unit());

        let uses = report
            .family(FactFamily::PlaceUses)
            .expect("the family is reported");
        let join = join_place_uses(&cpg, &facts).expect("joins");
        assert_eq!(uses.facts, facts.uses().len());
        assert_eq!(
            uses.attached(),
            facts.uses().len() - join.compiler_only().len()
        );
        assert_eq!((uses.facts, uses.attached()), (26, 6));
        let use_range = |fact: usize| (facts.uses()[fact].start_byte, facts.uses()[fact].end_byte);
        // The arguments of `vec![...]` are kept as tokens, not expressions.
        assert_eq!(texts(&uses.no_node, use_range), ["pair.right"]);
        // These have a node, but no ownership relation of the graph to
        // pair with: uses of whole variables, operands of arithmetic, the
        // closure expression and code inside it.
        assert_eq!(uses.not_joinable.len(), 19);
        let unpaired = texts(&uses.not_joinable, use_range);
        assert!(unpaired.contains(&"*value"));
        assert!(unpaired.contains(&"|| count += 1"));

        let events = report
            .family(FactFamily::StorageAndDrops)
            .expect("the family is reported");
        let lifetimes = join_variable_lifetimes(&cpg, &facts).expect("joins");
        assert_eq!(
            events.attached(),
            facts.events().len() - lifetimes.compiler_only().len()
        );
        assert_eq!((events.facts, events.attached()), (76, 75));
        assert!(events.no_node.is_empty());
        let binding = |fact: usize| {
            (
                facts.events()[fact].declaration_start,
                facts.events()[fact].declaration_end,
            )
        };
        // The pattern of the `for` loop has a node but is not recorded as
        // a single binding identifier.
        assert_eq!(texts(&events.not_joinable, binding), ["value"]);

        assert!(!report.is_complete());
        assert_eq!(report.facts(), total_facts(report.families()));
        assert_eq!(report.attached(), total_attached(report.families()));
        // The families are reported in the order of `FactFamily`.
        assert!(report
            .families()
            .windows(2)
            .all(|pair| pair[0].family < pair[1].family));
    }

    #[test]
    fn calls_and_variable_types_are_counted_with_the_reason_each_is_unattached() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let report = reconcile(&cpg, &facts).expect("the facts describe this source");

        let calls = report
            .family(FactFamily::Calls)
            .expect("the family is reported");
        let join = join_call_resolutions(&cpg, &facts).expect("joins");
        assert_eq!(calls.attached(), join.matched().len());
        assert_eq!((calls.facts, calls.attached()), (14, 9));
        let call = |fact: usize| (facts.calls()[fact].call_start, facts.calls()[fact].call_end);
        // All are written inside a macro call: `vec![..]` or `assert!(..)`.
        assert_eq!(
            texts(&calls.no_node, call),
            [
                "leaf()",
                "(|| text.len())()",
                "text.len()",
                "pair.right.len()",
                "items.len()"
            ]
        );
        assert!(calls.not_joinable.is_empty());

        let types = report
            .family(FactFamily::VariableTypes)
            .expect("the family is reported");
        let join = join_local_types(&cpg, &facts).expect("joins");
        assert_eq!(types.attached(), join.matched().len());
        assert_eq!((types.facts, types.attached()), (17, 16));
        assert!(types.no_node.is_empty());
        let binding = |fact: usize| {
            (
                facts.local_types()[fact].declaration_start,
                facts.local_types()[fact].declaration_end,
            )
        };
        assert_eq!(texts(&types.not_joinable, binding), ["value"]);
    }

    #[test]
    fn captures_suspensions_and_stored_variables_are_counted_with_the_reason() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let report = reconcile(&cpg, &facts).expect("the facts describe this source");

        let captures = report
            .family(FactFamily::Captures)
            .expect("the family is reported");
        let join = join_captures(&cpg, &facts).expect("joins");
        assert_eq!(captures.attached(), join.matched().len());
        assert_eq!((captures.facts, captures.attached()), (2, 1));
        let closure = |fact: usize| {
            (
                facts.captures()[fact].closure_start,
                facts.captures()[fact].closure_end,
            )
        };
        // The closure is written inside `vec![..]`, so the graph has no
        // closure node for it.
        assert_eq!(texts(&captures.no_node, closure), ["|| text.len()"]);
        assert!(captures.not_joinable.is_empty());

        let points = report
            .family(FactFamily::Suspensions)
            .expect("the family is reported");
        let join = join_suspensions(&cpg, &facts).expect("joins");
        assert_eq!(points.attached(), join.matched().len());
        assert_eq!((points.facts, points.attached()), (4, 3));
        // The await inside `assert!(..)` is no await expression of the graph.
        let line = |fact: usize| {
            let end = facts.suspensions()[fact].end_byte;
            (end - "leaf().await".len(), end)
        };
        assert_eq!(texts(&points.no_node, line), ["leaf().await"]);
        assert!(SOURCE.contains("assert!(leaf().await == 1"));
        assert!(points.not_joinable.is_empty());

        let stored = report
            .family(FactFamily::StoredVariables)
            .expect("the family is reported");
        let join = join_stored_variables(&cpg, &facts).expect("joins");
        assert_eq!(stored.attached(), join.matched().len());
        assert_eq!((stored.facts, stored.attached()), (6, 6));
        assert!(stored.is_complete());
    }

    #[test]
    fn loans_are_counted_with_the_reason_each_is_unattached() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let report = reconcile(&cpg, &facts).expect("the facts describe this source");
        let loans = report
            .family(FactFamily::Loans)
            .expect("the family is reported");
        let join = join_loans(&cpg, &facts).expect("joins");
        assert_eq!(loans.attached(), join.attached().len());
        assert_eq!((loans.facts, loans.attached()), (12, 11));
        let borrow = |fact: usize| (facts.loans()[fact].start_byte, facts.loans()[fact].end_byte);
        // The receiver borrow of `pair.right.len()` is written inside
        // `vec![..]`: the compiler says where it is live, and the graph
        // has no expression to attach that to.
        assert_eq!(texts(&loans.no_node, borrow), ["pair.right"]);
        assert!(loans.not_joinable.is_empty());
        // Nine families, each reported once.
        assert_eq!(report.families().len(), 9);
        // The fixture takes no lock.
        let locks = report
            .family(FactFamily::LockAcquisitions)
            .expect("the family is reported");
        assert_eq!((locks.facts, locks.attached()), (0, 0));
        assert_eq!(report.facts(), 26 + 76 + 14 + 17 + 2 + 4 + 6 + 12);
        assert_eq!(report.attached(), 6 + 75 + 9 + 16 + 1 + 3 + 6 + 11);
    }

    #[test]
    fn a_family_without_facts_is_complete_and_says_nothing() {
        // A file with no borrow has an empty loan family. It is complete
        // only in the sense that nothing was left unattached.
        let empty = reconcile_family(FactFamily::Loans, &[], &[], &[(0, 4)]);
        assert!(empty.is_complete());
        assert_eq!((empty.facts, empty.attached()), (0, 0));
    }

    #[test]
    fn a_report_is_refused_for_another_text() {
        let facts = facts();
        let other = graph("fn other() {}\n");
        assert_eq!(
            reconcile(&other, &facts).err(),
            Some(JoinRefusal::SourceMismatch)
        );
    }
}
