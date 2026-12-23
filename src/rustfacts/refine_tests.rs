//! Property tests extracted from `formal/rocq/RustFactsPcgRefinement.v` (P0 to P5).

use super::*;
use crate::analysis::{Pcg, PcgIssue, PlaceCapabilityEdge, PlaceCapabilityEvidence};
use crate::graph::{NodeId, PlaceCapabilityEdgeKind};
use proptest::prelude::*;

fn relation(
    source: u32,
    operation: u32,
    operand: u32,
    kind: PlaceCapabilityEdgeKind,
) -> PlaceCapabilityEdge {
    PlaceCapabilityEdge {
        source: NodeId(source),
        target: NodeId(100 + operation),
        operation: NodeId(operation),
        kind,
        evidence: PlaceCapabilityEvidence {
            scope: NodeId(0),
            operand: NodeId(operand),
            data_flow: None,
            reference: None,
        },
    }
}

fn kinds() -> impl Strategy<Value = PlaceCapabilityEdgeKind> {
    prop::sample::select(vec![
        PlaceCapabilityEdgeKind::Move,
        PlaceCapabilityEdgeKind::Move,
        PlaceCapabilityEdgeKind::SharedBorrow,
        PlaceCapabilityEdgeKind::MutableBorrow,
    ])
}

/// A graph over small identifier spaces, so that several relations share a
/// (place, operation) pair and several operands carry a fact.
fn graphs() -> impl Strategy<Value = Pcg> {
    (
        prop::collection::vec((1_u32..5, 10_u32..14, 20_u32..27, kinds()), 0..10),
        prop::collection::vec((1_u32..5, 10_u32..14), 0..8),
        prop::collection::vec(10_u32..14, 0..3),
    )
        .prop_map(|(relations, unknown, missing)| {
            let mut capability_edges: Vec<_> = relations
                .into_iter()
                .map(|(source, operation, operand, kind)| {
                    relation(source, operation, operand, kind)
                })
                .collect();
            capability_edges.sort_unstable();
            capability_edges.dedup();
            let mut issues: Vec<_> = unknown
                .into_iter()
                .map(|(place, operation)| PcgIssue::UnknownCopySemantics {
                    place: NodeId(place),
                    operation: NodeId(operation),
                })
                .chain(
                    missing
                        .into_iter()
                        .map(|operation| PcgIssue::MissingSource {
                            operation: NodeId(operation),
                        }),
                )
                .collect();
            issues.sort_unstable();
            issues.dedup();
            Pcg {
                function: NodeId(0),
                places: Vec::new(),
                capability_edges,
                issues,
            }
        })
}

fn copy_facts() -> impl Strategy<Value = Vec<u32>> {
    prop::collection::vec(20_u32..27, 0..5)
}

fn is_move(edge: &PlaceCapabilityEdge) -> bool {
    edge.kind == PlaceCapabilityEdgeKind::Move
}

/// Whether `issue` concerns `edge`, from the model's `concerns`.
fn concerns(issue: &PcgIssue, edge: &PlaceCapabilityEdge) -> bool {
    match *issue {
        PcgIssue::UnknownCopySemantics { place, operation } => {
            is_move(edge) && edge.source == place && edge.operation == operation
        }
        PcgIssue::MissingSource { .. } => false,
    }
}

proptest! {
    #[test]
    fn prop_p0_refinement_only_removes_relations_and_issues(pcg in graphs(), facts in copy_facts()) {
        let (refined, _) = refine_with_copy_facts(pcg.clone(), |operand| facts.contains(&operand.0));
        prop_assert!(refined.capability_edges.iter().all(|edge| pcg.capability_edges.contains(edge)));
        prop_assert!(refined.issues.iter().all(|issue| pcg.issues.contains(issue)));
        // What remains keeps its canonical order.
        prop_assert!(refined.capability_edges.windows(2).all(|pair| pair[0] < pair[1]));
        prop_assert!(refined.issues.windows(2).all(|pair| pair[0] < pair[1]));
        prop_assert_eq!(refined.function, pcg.function);
    }

    #[test]
    fn prop_p1_every_removed_relation_is_a_move_with_a_copy_fact(pcg in graphs(), facts in copy_facts()) {
        let (refined, applied) = refine_with_copy_facts(pcg.clone(), |operand| facts.contains(&operand.0));
        let mut removed = 0;
        for edge in &pcg.capability_edges {
            let expected_removed = is_move(edge) && facts.contains(&edge.evidence.operand.0);
            prop_assert_eq!(!refined.capability_edges.contains(edge), expected_removed);
            if expected_removed {
                removed += 1;
                let fact = AppliedCopyFact {
                    place: edge.source,
                    operation: edge.operation,
                    operand: edge.evidence.operand,
                };
                prop_assert!(applied.contains(&fact));
            }
        }
        prop_assert_eq!(applied.len(), removed);
    }

    #[test]
    fn prop_p2_without_copy_facts_nothing_changes(pcg in graphs()) {
        let (refined, applied) = refine_with_copy_facts(pcg.clone(), |_| false);
        prop_assert_eq!(refined, pcg);
        prop_assert!(applied.is_empty());
    }

    #[test]
    fn prop_p3_a_surviving_move_keeps_its_issue(pcg in graphs(), facts in copy_facts()) {
        let (refined, _) = refine_with_copy_facts(pcg.clone(), |operand| facts.contains(&operand.0));
        for edge in refined.capability_edges.iter().filter(|edge| is_move(edge)) {
            let issue = PcgIssue::UnknownCopySemantics { place: edge.source, operation: edge.operation };
            prop_assert_eq!(refined.issues.contains(&issue), pcg.issues.contains(&issue));
        }
    }

    #[test]
    fn prop_p4_borrow_relations_are_never_removed(pcg in graphs(), facts in copy_facts()) {
        let (refined, _) = refine_with_copy_facts(pcg.clone(), |operand| facts.contains(&operand.0));
        for edge in pcg.capability_edges.iter().filter(|edge| !is_move(edge)) {
            prop_assert!(refined.capability_edges.contains(edge));
        }
    }

    #[test]
    fn prop_p5_an_issue_is_removed_only_with_its_last_move(pcg in graphs(), facts in copy_facts()) {
        let (refined, _) = refine_with_copy_facts(pcg.clone(), |operand| facts.contains(&operand.0));
        for issue in &pcg.issues {
            let lost_a_move = pcg.capability_edges.iter().any(|edge| {
                concerns(issue, edge) && facts.contains(&edge.evidence.operand.0)
            });
            let still_moved = refined.capability_edges.iter().any(|edge| concerns(issue, edge));
            prop_assert_eq!(!refined.issues.contains(issue), lost_a_move && !still_moved);
        }
    }
}

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::join_tests::with_parser::{fixture_facts, graph};
    use super::super::tests::FIXTURE_SOURCE;
    use super::*;
    use crate::{
        borrow_check, place_capability_graph, BorrowViolationKind, CodePropertyGraph, CpgNodeKind,
    };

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
    fn a_compiler_copy_fact_removes_a_false_use_after_move() {
        let cpg = graph(FIXTURE_SOURCE);
        let join = join_sites(&cpg, &fixture_facts()).expect("facts describe the graph's source");
        let reused = function(&cpg, "copy_then_reuse");

        // From syntax alone the nominal type is unclassified: two assumed
        // moves, two issues, and one qualified use-after-move finding.
        let source_only = place_capability_graph(&cpg, reused).expect("source-only graph");
        assert_eq!(source_only.capability_edges.len(), 2);
        assert_eq!(source_only.issues.len(), 2);
        let before = borrow_check(&cpg, reused).expect("source-only findings");
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].kind, BorrowViolationKind::UseAfterMove);
        assert!(before[0].qualified);

        // The compiler copied both uses.
        let refined =
            place_capability_graph_with_facts(&cpg, reused, &join).expect("refined graph");
        assert!(refined.capability_edges().is_empty());
        assert!(refined.is_complete());
        assert_eq!(refined.applied().len(), 2);
        assert_eq!(refined.unit(), join.unit());
        let after = borrow_check_with_facts(&cpg, reused, &join).expect("refined findings");
        assert!(after.violations().is_empty());
        assert_eq!(after.applied().len(), 2);
    }

    #[test]
    fn a_compiler_move_fact_changes_nothing() {
        let cpg = graph(FIXTURE_SOURCE);
        let join = join_sites(&cpg, &fixture_facts()).expect("facts describe the graph's source");
        let moved = function(&cpg, "move_once");
        let source_only = place_capability_graph(&cpg, moved).expect("source-only graph");
        let refined = place_capability_graph_with_facts(&cpg, moved, &join).expect("refined graph");
        assert_eq!(
            refined.capability_edges(),
            source_only.capability_edges.as_slice()
        );
        assert_eq!(refined.issues(), source_only.issues.as_slice());
        assert!(refined.applied().is_empty());
        assert_eq!(
            borrow_check_with_facts(&cpg, moved, &join)
                .expect("refined findings")
                .violations(),
            borrow_check(&cpg, moved)
                .expect("source-only findings")
                .as_slice()
        );
    }

    #[test]
    fn a_join_for_other_source_text_is_refused() {
        let cpg = graph(FIXTURE_SOURCE);
        let join = join_sites(&cpg, &fixture_facts()).expect("facts describe the graph's source");
        let edited_source = FIXTURE_SOURCE.replace("second", "other");
        let edited = graph(&edited_source);
        let reused = function(&edited, "copy_then_reuse");
        assert_eq!(
            place_capability_graph_with_facts(&edited, reused, &join),
            Err(JoinRefusal::SourceMismatch)
        );
        assert_eq!(
            borrow_check_with_facts(&edited, reused, &join),
            Err(JoinRefusal::SourceMismatch)
        );
    }
}
