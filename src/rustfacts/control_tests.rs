//! Property tests extracted from `formal/rocq/RustFactsControlSummary.v` (K0 to K5).

use super::*;
use proptest::prelude::*;

fn unwind_actions() -> impl Strategy<Value = UnwindAction> {
    prop::sample::select(vec![
        UnwindAction::NotApplicable,
        UnwindAction::Continue,
        UnwindAction::Unreachable,
        UnwindAction::TerminateAbi,
        UnwindAction::TerminateInCleanup,
        UnwindAction::Cleanup,
    ])
}

fn call_classes() -> impl Strategy<Value = CallClass> {
    prop::sample::select(vec![
        CallClass::NotACall,
        CallClass::Declared,
        CallClass::Indirect,
        CallClass::Unknown,
    ])
}

fn terminators() -> impl Strategy<Value = Vec<TerminatorFact>> {
    prop::collection::vec((1_u16..=15, unwind_actions(), call_classes()), 0..24).prop_map(|rows| {
        rows.into_iter()
            .enumerate()
            .map(|(block, (kind, unwind, call))| TerminatorFact {
                block: block as u32,
                kind,
                unwind,
                call,
                range: None,
            })
            .collect()
    })
}

/// Independent statements of the model's predicates.
fn enters_cleanup(terminator: &TerminatorFact) -> bool {
    terminator.unwind == UnwindAction::Cleanup
}

fn unwind_leaves_body(terminator: &TerminatorFact) -> bool {
    terminator.unwind == UnwindAction::Continue || terminator.kind == 3
}

fn count(terminators: &[TerminatorFact], test: impl Fn(&TerminatorFact) -> bool) -> usize {
    terminators
        .iter()
        .filter(|terminator| test(terminator))
        .count()
}

proptest! {
    #[test]
    fn prop_k0_summary_counts_are_exact(rows in terminators()) {
        let summary = summarize_terminators(&rows);
        prop_assert_eq!(summary.cleanup_unwinds, count(&rows, enters_cleanup));
        prop_assert_eq!(summary.escaping_unwinds, count(&rows, unwind_leaves_body));
        prop_assert_eq!(summary.declared_calls, count(&rows, |row| row.call == CallClass::Declared));
        prop_assert_eq!(summary.indirect_calls, count(&rows, |row| row.call == CallClass::Indirect));
        prop_assert_eq!(summary.unknown_calls, count(&rows, |row| row.call == CallClass::Unknown));
        prop_assert_eq!(summary.not_calls, count(&rows, |row| row.call == CallClass::NotACall));
    }

    #[test]
    fn prop_k1_no_unwind_claim_is_sound(rows in terminators()) {
        if !summarize_terminators(&rows).may_unwind() {
            prop_assert!(rows.iter().all(|row| !enters_cleanup(row) && !unwind_leaves_body(row)));
        }
    }

    #[test]
    fn prop_k2_any_unwinding_terminator_is_reported(rows in terminators()) {
        if rows.iter().any(|row| enters_cleanup(row) || unwind_leaves_body(row)) {
            prop_assert!(summarize_terminators(&rows).may_unwind());
        }
    }

    #[test]
    fn prop_k3_call_classes_partition_the_terminators(rows in terminators()) {
        let summary = summarize_terminators(&rows);
        prop_assert_eq!(
            summary.not_calls + summary.declared_calls + summary.indirect_calls + summary.unknown_calls,
            rows.len()
        );
    }

    #[test]
    fn prop_k4_summary_ignores_terminator_order(
        (rows, reordered) in terminators().prop_flat_map(|rows| (Just(rows.clone()), Just(rows).prop_shuffle())),
    ) {
        prop_assert_eq!(summarize_terminators(&rows), summarize_terminators(&reordered));
    }
}

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::*;
    use crate::{CodePropertyGraph, CpgNodeKind, NodeId};

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/control_flow.rs";
    const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/control_flow.rs");
    const FILE: &[u8] =
        include_bytes!("../../tests/fixtures/rust-facts/control_flow.control.complete");

    fn policy() -> ControlIngestPolicy {
        ControlIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: ControlWireLimits::qualification(),
        }
    }

    fn facts() -> RustControlFacts {
        ingest_published_control(FILE, SOURCE.as_bytes(), LABEL, &policy())
            .expect("the committed control fixture is a valid published file")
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

    #[test]
    fn real_control_facts_pair_every_body_with_its_function() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let join = join_bodies(&cpg, &facts).expect("facts describe the graph's source");
        assert_eq!(join.matched().len(), 3);
        assert!(join.compiler_only().is_empty());
        assert!(join.source_only().is_empty());
        for &(body, node) in join.matched() {
            let range = cpg.node(node).expect("matched function exists").range;
            assert_eq!(
                facts.bodies()[body].root_range,
                Some((range.start as usize, range.end as usize))
            );
        }
    }

    #[test]
    fn the_compiler_summary_shows_what_syntax_cannot() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let join = join_bodies(&cpg, &facts).expect("facts describe the graph's source");

        // `value + 1` has no call in the source, yet the compiler inserts an
        // overflow assertion that can panic and unwind.
        let helper = control_summary(&facts, &join, function(&cpg, "helper")).expect("matched");
        assert_eq!(
            helper.terminators.declared_calls + helper.terminators.indirect_calls,
            0
        );
        assert!(helper.terminators.may_unwind());
        assert_eq!(helper.cleanup_blocks, 1);

        let branchy = control_summary(&facts, &join, function(&cpg, "branchy")).expect("matched");
        assert_eq!(branchy.terminators.declared_calls, 1);
        assert_eq!(branchy.terminators.indirect_calls, 0);
        assert_eq!(branchy.blocks, 12);

        let through =
            control_summary(&facts, &join, function(&cpg, "calls_through")).expect("matched");
        assert_eq!(through.terminators.declared_calls, 0);
        assert_eq!(through.terminators.indirect_calls, 1);
        assert_eq!(through.unit, *facts.unit());
    }

    #[test]
    fn real_call_terminators_pair_with_the_graph_calls() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let join = join_calls(&cpg, &facts).expect("facts describe the graph's source");
        let observed: Vec<_> = join
            .matched()
            .iter()
            .map(|fact| {
                let range = cpg.node(fact.call).expect("matched call exists").range;
                (
                    &SOURCE[range.start as usize..range.end as usize],
                    fact.class,
                    fact.unwind,
                )
            })
            .collect();
        assert_eq!(
            observed,
            [
                ("helper(base)", CallClass::Declared, UnwindAction::Cleanup),
                ("callback(seed)", CallClass::Indirect, UnwindAction::Cleanup),
            ]
        );
        assert_eq!(join.compiler_only(), 0);
        assert!(join.source_only().is_empty());
        for fact in join.matched() {
            assert_eq!(join.fact_at(fact.call), Some(fact));
        }
        assert_eq!(join.unit(), facts.unit());
        let edited = SOURCE.replace("total", "sum");
        assert_eq!(
            join_calls(&graph(&edited), &facts),
            Err(JoinRefusal::SourceMismatch)
        );
    }

    #[test]
    fn control_facts_for_other_source_are_refused() {
        let edited = SOURCE.replace("total", "sum");
        assert_eq!(
            ingest_published_control(FILE, edited.as_bytes(), LABEL, &policy()),
            Err(RustFactError::Receipt(
                libcpg_rust_fact_wire::receipt::ReceiptError::Source
            ))
        );
        assert_eq!(
            join_bodies(&graph(&edited), &facts()),
            Err(JoinRefusal::SourceMismatch)
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]

        #[test]
        fn prop_k5_unmatched_function_has_no_summary(stray in 100_000_u32..200_000) {
            let cpg = graph(SOURCE);
            let facts = facts();
            let join = join_bodies(&cpg, &facts).expect("facts describe the graph's source");
            // A node that is not a matched function has no summary at all.
            prop_assert_eq!(control_summary(&facts, &join, NodeId(stray)), None);
            for node in cpg.nodes() {
                let matched = join.body_of(node.id).is_some();
                prop_assert_eq!(control_summary(&facts, &join, node.id).is_some(), matched);
            }
        }
    }
}
