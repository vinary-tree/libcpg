//! Property tests extracted from `formal/rocq/RustFactsAuthzRefute.v` (Z0
//! to Z5) and end-to-end tests on a fact file published by the real
//! driver.

use super::*;
use crate::analysis::bugs::ApiIdentity;
use crate::analysis::security::AuthzFinding;
use crate::NodeId;
use proptest::prelude::*;
use std::collections::BTreeMap;

fn definition(index: u8) -> [u8; 16] {
    [index; 16]
}

fn calls() -> impl Strategy<Value = Vec<Option<[u8; 16]>>> {
    prop::collection::vec(prop::option::of((0_u8..4).prop_map(definition)), 0..4)
}

fn present() -> impl Strategy<Value = Vec<[u8; 16]>> {
    prop::collection::vec((0_u8..4).prop_map(definition), 0..4)
}

fn finding(index: u32) -> AuthzFinding {
    AuthzFinding {
        site: NodeId::new(index),
        function: NodeId::new(0),
        api: ApiIdentity::Named("store::delete".into()),
        expected_guards: Vec::new(),
        peer_support: BTreeMap::new(),
        peer_sites: Vec::new(),
        guard_witnesses: BTreeMap::new(),
    }
}

proptest! {
    #[test]
    fn prop_z0_nothing_is_added_and_order_is_kept(answers in prop::collection::vec(any::<bool>(), 0..10)) {
        let findings: Vec<AuthzFinding> = (0..answers.len() as u32).map(finding).collect();
        let (refuted, kept) =
            split_authz_findings(findings.clone(), |found| answers[found.site.as_u32() as usize]);
        prop_assert_eq!(refuted.len() + kept.len(), findings.len());
        let expected_refuted: Vec<AuthzFinding> = findings
            .iter()
            .filter(|found| answers[found.site.as_u32() as usize])
            .cloned()
            .collect();
        let expected_kept: Vec<AuthzFinding> = findings
            .iter()
            .filter(|found| !answers[found.site.as_u32() as usize])
            .cloned()
            .collect();
        prop_assert_eq!(refuted, expected_refuted);
        prop_assert_eq!(kept, expected_kept);
    }

    #[test]
    fn prop_z1_a_finding_is_set_aside_only_when_every_expected_guard_has_a_covered_witness(
        guards in prop::collection::vec(prop::collection::vec(calls(), 0..3), 0..4),
        present in present(),
    ) {
        let covered: Vec<Vec<bool>> = guards
            .iter()
            .map(|witnesses| {
                witnesses
                    .iter()
                    .map(|witness| resolved_guards_cover(witness, &present))
                    .collect()
            })
            .collect();
        let set_aside = every_expected_guard_is_covered(&covered);
        let expected = !guards.is_empty()
            && guards.iter().all(|witnesses| {
                witnesses.iter().any(|witness| {
                    !witness.is_empty()
                        && witness
                            .iter()
                            .all(|call| call.is_some_and(|found| present.contains(&found)))
                })
            });
        prop_assert_eq!(set_aside, expected);
    }

    #[test]
    fn prop_z2_a_guard_with_an_unresolved_call_or_no_call_is_never_covered(
        expected in calls(),
        present in present(),
        position in 0_usize..5,
    ) {
        prop_assert!(!resolved_guards_cover(&[], &present));
        let mut with_unresolved = expected;
        with_unresolved.insert(position.min(with_unresolved.len()), None);
        prop_assert!(!resolved_guards_cover(&with_unresolved, &present));
    }

    #[test]
    fn prop_z3_without_resolved_calls_at_the_site_nothing_is_covered(expected in calls()) {
        prop_assert!(!resolved_guards_cover(&expected, &[]));
    }

    #[test]
    fn prop_z4_more_calls_at_the_site_never_uncover_a_guard(
        expected in calls(),
        present in present(),
        more in present(),
    ) {
        if resolved_guards_cover(&expected, &present) {
            let mut longer = more;
            longer.extend_from_slice(&present);
            prop_assert!(resolved_guards_cover(&expected, &longer));
        }
    }

    #[test]
    fn prop_z5_a_finding_that_expects_no_guard_always_remains(
        witnesses in prop::collection::vec(any::<bool>(), 0..4),
    ) {
        prop_assert!(!every_expected_guard_is_covered(&[]));
        // A guard with no witness is not covered either.
        prop_assert!(!every_expected_guard_is_covered(&[witnesses.clone(), Vec::new()]));
        prop_assert_eq!(
            every_expected_guard_is_covered(std::slice::from_ref(&witnesses)),
            witnesses.contains(&true)
        );
    }
}

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::*;
    use crate::analysis::bugs::{PeerScope, PopulationThreshold};
    use crate::analysis::security::{analyze_builtin_authz, AuthzAnalysis, AuthzAnalysisConfig};
    use crate::builder::PdgBuilder;
    use crate::CodePropertyGraph;

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/authz.rs";
    const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/authz.rs");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/authz.use.complete");

    fn facts() -> RustUseFacts {
        let policy = UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test(),
        };
        ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy)
            .expect("the committed authz fixture is a valid published file")
    }

    /// The fixture's graph with control dependence, which the analysis
    /// reads its guards from.
    fn analysed_graph() -> CodePropertyGraph {
        let mut cpg = graph(SOURCE);
        PdgBuilder::default().build_all(&mut cpg);
        cpg
    }

    /// Four of the six mutations must carry a guard for it to be expected.
    fn analysis(cpg: &CodePropertyGraph) -> AuthzAnalysis {
        let config = AuthzAnalysisConfig {
            minimum_support: PopulationThreshold::new(4, 6),
            minimum_population: 5,
            peer_scope: PeerScope::WholeProgram,
            ..AuthzAnalysisConfig::default()
        };
        analyze_builtin_authz(cpg, &config).expect("the built-in policy is valid")
    }

    fn function_of(cpg: &CodePropertyGraph, found: &AuthzFinding) -> &'static str {
        let range = cpg.node(found.function).expect("node exists").range;
        let text = &SOURCE[range.start as usize..range.end as usize];
        let name_start = text.find("fn ").expect("a function") + 3;
        let name_end = text[name_start..].find('(').expect("parameters") + name_start;
        &text[name_start..name_end]
    }

    #[test]
    fn a_site_guarded_by_the_same_check_through_another_receiver_is_set_aside() {
        let facts = facts();
        let cpg = analysed_graph();
        // Four functions guard `db.delete(id)` with `policy.authorize(user)`.
        // `fifth` guards it with `self.policy.authorize(user)`, the same
        // method written through a field; `sixth` does not guard it.
        let before = analysis(&cpg);
        let reported: Vec<&str> = before
            .findings
            .iter()
            .map(|found| function_of(&cpg, found))
            .collect();
        assert_eq!(reported, ["fifth", "sixth"]);

        let resolutions =
            join_call_resolutions(&cpg, &facts).expect("the facts describe this source");
        let refined = refine_authz_with_resolutions(&cpg, before.clone(), &resolutions, &facts)
            .expect("the join is of this compilation");
        assert_eq!(refined.unit(), facts.unit());
        let kept: Vec<&str> = refined
            .analysis()
            .findings
            .iter()
            .map(|found| function_of(&cpg, found))
            .collect();
        let set_aside: Vec<&str> = refined
            .refuted_by_resolved_guards()
            .iter()
            .map(|found| function_of(&cpg, found))
            .collect();
        // The unguarded mutation is still reported.
        assert_eq!(kept, ["sixth"]);
        assert_eq!(set_aside, ["fifth"]);
        // Nothing but the findings changes.
        assert_eq!(refined.analysis().analyzed_sites, before.analyzed_sites);
        assert_eq!(refined.analysis().issues, before.issues);
        assert_eq!(
            refined.analysis().findings.len() + refined.refuted_by_resolved_guards().len(),
            before.findings.len()
        );
    }

    #[test]
    fn without_control_dependence_or_for_another_compilation_nothing_is_set_aside() {
        let facts = facts();
        let cpg = analysed_graph();
        let before = analysis(&cpg);
        let resolutions =
            join_call_resolutions(&cpg, &facts).expect("the facts describe this source");
        // A graph without control dependence has no guard for any site:
        // the same findings are all kept.
        let bare = graph(SOURCE);
        let (refuted, kept) =
            split_by_resolved_guards(&bare, &resolutions, &facts, before.findings.clone());
        assert!(refuted.is_empty());
        assert_eq!(kept, before.findings);
        // A join of another compilation is refused.
        let other = super::super::reconcile_tests::with_parser::facts();
        assert_eq!(
            refine_authz_with_resolutions(&cpg, before, &resolutions, &other).err(),
            Some(JoinRefusal::SourceMismatch)
        );
    }
}
