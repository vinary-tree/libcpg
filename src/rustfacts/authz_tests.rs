//! Property tests extracted from `formal/rocq/RustFactsAuthzRefute.v` (Z0
//! to Z7) and end-to-end tests on a fact file published by the real
//! driver.

use super::*;
use crate::analysis::bugs::{ApiIdentity, CheckFingerprintNode, CheckNodeKind};
use crate::analysis::security::AuthzFinding;
use crate::NodeId;
use proptest::prelude::*;
use std::collections::BTreeMap;

/// A token drawn from a small alphabet: two definitions, an unresolved
/// call, a negation, two parameters, an untracked value, two names and
/// two literals.
fn token() -> impl Strategy<Value = GuardToken> {
    prop_oneof![
        (0_u8..2).prop_map(|index| GuardToken::Resolved {
            definition: [index; 16],
            operands: 1,
        }),
        Just(GuardToken::UnresolvedCall),
        Just(GuardToken::Syntax(CheckFingerprintNode {
            kind: CheckNodeKind::UnaryOperator("!".into()),
            child_count: 1,
        })),
        (0_u8..2).prop_map(|index| GuardToken::Parameter(format!("parameter{index}"))),
        Just(GuardToken::UntrackedValue),
        (0_u8..2).prop_map(|index| GuardToken::Name(format!("NAME{index}"))),
        (0_u8..2).prop_map(|index| GuardToken::Literal(format!("{index}u32"))),
    ]
}

fn shape() -> impl Strategy<Value = Vec<GuardToken>> {
    prop::collection::vec(token(), 0..4)
}

fn shapes() -> impl Strategy<Value = Vec<Vec<GuardToken>>> {
    prop::collection::vec(shape(), 0..4)
}

fn is_resolved(token: &GuardToken) -> bool {
    matches!(token, GuardToken::Resolved { .. })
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
    fn prop_z1_a_finding_is_set_aside_only_when_every_witness_of_every_expected_guard_is_covered(
        guards in prop::collection::vec(shapes(), 0..4),
        site_guards in shapes(),
    ) {
        let covered: Vec<Vec<bool>> = guards
            .iter()
            .map(|witnesses| {
                witnesses
                    .iter()
                    .map(|witness| guard_shape_is_covered(witness, &site_guards))
                    .collect()
            })
            .collect();
        let set_aside = every_expected_guard_is_covered(&covered);
        let expected = !guards.is_empty()
            && guards.iter().all(|witnesses| {
                !witnesses.is_empty()
                    && witnesses
                        .iter()
                        .all(|witness| guard_shape_is_covered(witness, &site_guards))
            });
        prop_assert_eq!(set_aside, expected);
    }

    #[test]
    fn prop_z2_a_guard_with_an_uncomparable_node_or_no_resolved_call_is_never_covered(
        witness in shape(),
        site_guards in shapes(),
        position in 0_usize..5,
    ) {
        // Even when the site carries the very same guard.
        let mut with_same = site_guards;
        for uncomparable in [GuardToken::UnresolvedCall, GuardToken::UntrackedValue] {
            let mut with_uncomparable = witness.clone();
            with_uncomparable.insert(position.min(with_uncomparable.len()), uncomparable);
            with_same.push(with_uncomparable.clone());
            prop_assert!(!guard_shape_is_covered(&with_uncomparable, &with_same));
        }
        let without_calls: Vec<GuardToken> =
            witness.into_iter().filter(|token| !is_resolved(token)).collect();
        with_same.push(without_calls.clone());
        prop_assert!(!guard_shape_is_covered(&without_calls, &with_same));
    }

    #[test]
    fn prop_z3_without_a_guard_at_the_site_nothing_is_covered(witness in shape()) {
        prop_assert!(!guard_shape_is_covered(&witness, &[]));
    }

    #[test]
    fn prop_z4_more_guards_at_the_site_never_uncover_a_guard(
        witness in shape(),
        site_guards in shapes(),
        more in shapes(),
    ) {
        if guard_shape_is_covered(&witness, &site_guards) {
            let mut longer = more;
            longer.extend(site_guards);
            prop_assert!(guard_shape_is_covered(&witness, &longer));
        }
    }

    #[test]
    fn prop_z5_a_finding_that_expects_no_guard_always_remains(
        witnesses in prop::collection::vec(any::<bool>(), 0..4),
    ) {
        prop_assert!(!every_expected_guard_is_covered(&[]));
        // A guard with no witness is not covered either.
        prop_assert!(!every_expected_guard_is_covered(&[witnesses.clone(), Vec::new()]));
        // One covered witness among uncovered ones is not enough.
        prop_assert_eq!(
            every_expected_guard_is_covered(std::slice::from_ref(&witnesses)),
            !witnesses.is_empty() && !witnesses.contains(&false)
        );
    }

    #[test]
    fn prop_z7_a_parameter_is_proved_only_when_every_condition_holds(
        graph in any::<bool>(),
        unrecorded in 0_u64..3,
        variables in 0_usize..4,
        at_start in any::<bool>(),
        copy in prop_oneof![
            Just(TypeProperty::Holds),
            Just(TypeProperty::DoesNotHold),
            Just(TypeProperty::Undecided),
        ],
        scalar in any::<bool>(),
        only_variables in any::<bool>(),
    ) {
        let proved = parameter_is_proved(ParameterEvidence {
            graph_traces_it_to_one_parameter: graph,
            unrecorded_candidates: unrecorded,
            variables_of_that_name: variables,
            declared_at_the_parameter_start: at_start,
            copy,
            plain_scalar_type: scalar,
            body_declares_only_variables: only_variables,
        });
        // A second variable of the name (a shadowing pattern or closure
        // parameter), an incomplete variable list, a `mut` or pattern
        // parameter, a type that is not `Copy` (`&mut T`), a type that is
        // not a plain scalar, and an item or import in the body each
        // defeat the proof on their own.
        prop_assert_eq!(
            proved,
            graph
                && unrecorded == 0
                && variables == 1
                && at_start
                && copy == TypeProperty::Holds
                && scalar
                && only_variables
        );
    }

    #[test]
    fn prop_z6_a_covered_guard_has_exactly_the_shape_of_a_guard_at_the_site(
        witness in shape(),
        site_guards in shapes(),
        position in 0_usize..5,
    ) {
        if guard_shape_is_covered(&witness, &site_guards) {
            prop_assert!(site_guards.contains(&witness));
        }
        // A site whose only guard is the witness with one more node (a
        // negation around it, say) does not cover it, and neither does
        // one whose guard calls another definition.
        let mut negated = witness.clone();
        negated.insert(position.min(negated.len()), GuardToken::Syntax(CheckFingerprintNode {
            kind: CheckNodeKind::UnaryOperator("!".into()),
            child_count: 1,
        }));
        prop_assert!(!guard_shape_is_covered(&witness, &[negated]));
        let other: Vec<GuardToken> = witness
            .iter()
            .map(|token| match token {
                GuardToken::Resolved { operands, .. } => GuardToken::Resolved {
                    definition: [9; 16],
                    operands: *operands,
                },
                same => same.clone(),
            })
            .collect();
        if witness.iter().any(is_resolved) {
            prop_assert!(!guard_shape_is_covered(&witness, &[other]));
        }
    }
}

#[cfg(feature = "lang-rust")]
pub(crate) mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::*;
    use crate::analysis::bugs::{PeerScope, PopulationThreshold};
    use crate::analysis::security::{analyze_builtin_authz, AuthzAnalysis, AuthzAnalysisConfig};
    use crate::builder::PdgBuilder;
    use crate::CodePropertyGraph;

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/authz.rs";
    pub(crate) const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/authz.rs");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/authz.use.complete");

    pub(crate) fn facts() -> RustUseFacts {
        let policy = UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test(),
        };
        ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy)
            .expect("the committed authz fixture is a valid published file")
    }

    /// The fixture's graph with control dependence, which the analysis
    /// reads its guards from.
    pub(crate) fn analysed_graph() -> CodePropertyGraph {
        let mut cpg = graph(SOURCE);
        PdgBuilder::default().build_all(&mut cpg);
        cpg
    }

    /// Ten of the twenty-six mutations must carry a guard for it to be
    /// expected. The cases written through `self.policy` share one
    /// syntactic fingerprint, which must stay below that support.
    pub(crate) fn analysis(cpg: &CodePropertyGraph) -> AuthzAnalysis {
        let config = AuthzAnalysisConfig {
            minimum_support: PopulationThreshold::new(10, 26),
            minimum_population: 5,
            peer_scope: PeerScope::WholeProgram,
            ..AuthzAnalysisConfig::default()
        };
        analyze_builtin_authz(cpg, &config).expect("the built-in policy is valid")
    }

    pub(crate) fn function_of(cpg: &CodePropertyGraph, found: &AuthzFinding) -> &'static str {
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
        // Ten functions guard `db.delete(id)` with `policy.authorize(user)`.
        // `fifth` guards it with `self.policy.authorize(user)`, the same
        // method written through a field. `sixth` does not guard it.
        // `seventh` runs it when the check fails, `eighth` calls the check
        // and discards the answer, and `ninth` also lets user 7 through.
        // `tenth` deletes on the `else` branch, `eleventh` and `twelfth`
        // check a constant and a literal instead of the user, `thirteenth`
        // checks through a receiver that is itself a call, and
        // `fourteenth` returns early when the check fails. `fifteenth`
        // shadows the user with another value, `sixteenth` reassigns it,
        // and `seventeenth` checks the row id instead of the user.
        // `eighteenth` to `twentieth` rebind `user` in a tuple pattern,
        // an `if let` and a closure parameter.
        let before = analysis(&cpg);
        let reported: Vec<&str> = before
            .findings
            .iter()
            .map(|found| function_of(&cpg, found))
            .collect();
        assert_eq!(
            reported,
            [
                "fifth",
                "sixth",
                "seventh",
                "eighth",
                "ninth",
                "tenth",
                "eleventh",
                "twelfth",
                "thirteenth",
                "fourteenth",
                "fifteenth",
                "sixteenth",
                "seventeenth",
                "eighteenth",
                "nineteenth",
                "twentieth"
            ]
        );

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
        // Only the site that runs when the peers' check holds is set
        // aside. Every other site is still reported, the correctly
        // guarded `thirteenth` and `fourteenth` included: the rule does
        // not accept what it cannot compare.
        assert_eq!(
            kept,
            [
                "sixth",
                "seventh",
                "eighth",
                "ninth",
                "tenth",
                "eleventh",
                "twelfth",
                "thirteenth",
                "fourteenth",
                "fifteenth",
                "sixteenth",
                "seventeenth",
                "eighteenth",
                "nineteenth",
                "twentieth"
            ]
        );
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

    /// The first function and its first parameter in `source`.
    fn function_and_parameter(cpg: &CodePropertyGraph) -> (NodeId, NodeId) {
        use crate::graph::CpgNodeKind;
        let function = cpg
            .nodes()
            .find(|node| matches!(node.kind, CpgNodeKind::Function { .. }))
            .expect("a function")
            .id;
        let parameter = cpg
            .ast_descendants(function)
            .into_iter()
            .find(|&node| {
                cpg.node(node)
                    .is_some_and(|found| matches!(found.kind, CpgNodeKind::Parameter { .. }))
            })
            .expect("a parameter");
        (function, parameter)
    }

    #[test]
    fn a_body_with_an_item_an_import_or_a_macro_call_declares_more_than_variables() {
        use super::super::authz::body_declares_only_variables;
        let declares_only_variables = |body: &str| {
            let source = format!("pub fn check(user: u32) -> bool {{ {body} }}\n");
            let cpg = graph(&source);
            let (function, _) = function_and_parameter(&cpg);
            body_declares_only_variables(&cpg, &source, function)
        };
        for body in [
            "user == 0",
            "let a = !(user != 1); a",
            "let a: u32 = user; let b = a as u64; b == 0",
            "let note = \"const use fn\"; // static user\n let b = 'c'; /* use x; */ let c = '\\\\'; user == 0",
            "let text = r#\"macro!(\"#; { let inner = user; inner == 0 }",
        ] {
            assert!(declares_only_variables(body), "{body}");
        }
        for body in [
            "const user: u32 = 9; user == 0",
            "let found = user == 0; const user: u32 = 9; found",
            "use other::GUEST as user; user == 0",
            "static user: u32 = 9; user == 0",
            "fn user() -> u32 { 9 } user() == 0",
            "println!(\"x\"); user == 0",
            "vec![1].len() == 0",
            "vec /* gap */ ! /* gap */ [1].len() == 0",
            "type Alias = u32; user == 0",
            "pub type Alias = u32; user == 0",
            "struct Inner; user == 0",
            "let quote = '\\\\'; const user: u32 = 9; user == 0",
            "let quote = b'\\''; use other::GUEST as user; user == 0",
        ] {
            assert!(!declares_only_variables(body), "{body}");
        }
    }

    #[test]
    fn a_macro_call_in_a_function_that_encloses_the_parameter_refuses_it() {
        use super::super::authz::is_plain_scalar_parameter;
        use crate::graph::CpgNodeKind;
        let source = "pub fn outer() {\n    declare_scalar!();\n    fn check(user: u32) {}\n}\n";
        let cpg = graph(source);
        let parameter = cpg
            .nodes()
            .find(|node| matches!(node.kind, CpgNodeKind::Parameter { .. }))
            .expect("the nested function's parameter")
            .id;
        assert!(!is_plain_scalar_parameter(&cpg, source, parameter));
    }

    #[test]
    fn only_an_undeclared_primitive_scalar_is_a_plain_scalar_parameter() {
        use super::super::authz::is_plain_scalar_parameter;
        let is_plain = |source: &str| {
            let cpg = graph(source);
            let (_, parameter) = function_and_parameter(&cpg);
            is_plain_scalar_parameter(&cpg, source, parameter)
        };
        for source in [
            "pub fn check(user: u32) -> u32 { user as u32 }\n// type u32 = Handle;\nconst NOTE: &str = \"struct u32;\";\nuse std::fmt::Debug;\npub struct Rows { rows: Vec<u32> }\n",
            "pub fn check(flag: bool) {}\n",
            "pub fn check(user: u32) {}\npub fn other() { let text = vec![1]; }\n",
        ] {
            assert!(is_plain(source), "{source}");
        }
        for source in [
            "pub fn check(user: Handle) {}\n",
            "pub fn check(user: &u32) {}\n",
            "pub fn check(user: &mut u32) {}\n",
            "pub fn check(user: *const u32) {}\n",
            "pub fn check(mut user: u32) {}\n",
            "pub fn check(user: Wrapper<u32>) {}\n",
            "pub fn check(user: u32) {}\ntype u32 = &'static Cell<i32>;\n",
            "pub fn check(user: u32) {}\ntype /* gap */ u32 = Handle;\n",
            "pub fn check(user: u32) {}\npub type u32 = Handle;\n",
            "pub fn check(user: u32) {}\npub(crate) type u32 = Handle;\n",
            "pub fn check(user: u32) { declare!(); }\n",
            "pub fn check(user: u32) {}\nstruct u32;\n",
            "pub fn check(user: u32) {}\nenum u32 { A }\n",
            "pub fn check(user: u32) {}\nunion u32 { a: u8 }\n",
            "pub fn check(user: u32) {}\nuse other::Handle as u32;\n",
            "pub fn check(user: u32) {}\nuse other::u32;\n",
            "pub fn check(user: u32) {}\nuse other::{a, u32};\n",
            "pub fn check(user: u32) {}\nuse other::*;\n",
            "pub fn check(user: u32) {}\nextern crate other as u32;\n",
            "pub fn check<u32: Copy>(user: u32) {}\n",
            "pub fn check<F: Fn(u8) -> u8, u32>(user: u32) {}\n",
            "pub fn check(user: u32) {}\nimpl<T, u32> Service<T, u32> {}\n",
            "pub fn check(user: u32) {}\nthread_local! { static T: u8 = 1; }\n",
            "pub fn check(user: u32) {}\nconst QUOTE: char = '\\\\'; type u32 = Handle;\n",
        ] {
            assert!(!is_plain(source), "{source}");
        }
    }
}
