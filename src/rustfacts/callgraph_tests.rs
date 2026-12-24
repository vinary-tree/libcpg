//! Property tests extracted from `formal/rocq/RustFactsCallGraph.v` (F0 to
//! F5) and end-to-end tests on a fact file published by the real driver.

use std::collections::BTreeSet;

use super::callgraph::call_edges;
use super::tests::fixture_policy;
use super::*;
use crate::analysis::{CallOverrides, CalleeRef};
use crate::{
    call_graph_sccs, call_graph_sccs_with_overrides, resolve_calls, CodePropertyGraph, CpgBuilder,
    CpgEdgeKind, CpgNode, CpgNodeKind, IfdsCaps, Language, MethodSignature, NodeId, Purity,
    ResolveConfig, SourceRange, TreeSitterCpgBuilder, Visibility,
};
use proptest::prelude::*;

const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/callgraph.rs";
const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/callgraph.rs");
const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/callgraph.use.complete");

fn facts() -> RustUseFacts {
    let policy = UseIngestPolicy {
        expected_worker_sha256: fixture_policy().expected_worker_sha256,
        limits: UseWireLimits::local_test(),
    };
    ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy).expect("the fixture is valid")
}

/// The fixture's graph after libcpg's own call resolution, which is what
/// a caller without facts solves summaries over.
fn graph(source: &str) -> CodePropertyGraph {
    let mut cpg = TreeSitterCpgBuilder::new()
        .build(source, Language::Rust)
        .expect("the source parses")
        .with_source_code(source);
    resolve_calls(&mut cpg, &ResolveConfig::default());
    cpg
}

/// The function whose text starts with `signature`.
fn function(cpg: &CodePropertyGraph, signature: &str) -> NodeId {
    let mut found = cpg.functions().filter(|node| {
        SOURCE[node.range.start as usize..node.range.end as usize].starts_with(signature)
    });
    let node = found
        .next()
        .unwrap_or_else(|| panic!("no function {signature}"));
    assert!(found.next().is_none(), "{signature} is not unique");
    node.id
}

struct Fixture {
    cpg: CodePropertyGraph,
    overrides: CallGraphOverrides,
    stack_len: NodeId,
    is_empty: NodeId,
    eval_u32: NodeId,
    eval_expr: NodeId,
    double: NodeId,
    countdown: NodeId,
    through_object: NodeId,
    constant: NodeId,
}

fn fixture() -> Fixture {
    let cpg = graph(SOURCE);
    let facts = facts();
    let join = join_call_resolutions(&cpg, &facts).expect("the facts describe this source");
    let overrides = call_overrides(&cpg, &join, &facts).expect("the join is of these facts");
    Fixture {
        stack_len: function(&cpg, "pub fn len"),
        is_empty: function(&cpg, "pub fn is_empty"),
        eval_u32: function(&cpg, "fn eval(&self) -> u32 {\n        *self"),
        eval_expr: function(&cpg, "fn eval(&self) -> u32 {\n        match"),
        double: function(&cpg, "pub fn double"),
        countdown: function(&cpg, "pub fn countdown"),
        through_object: function(&cpg, "pub fn through_object"),
        constant: function(&cpg, "pub fn constant"),
        cpg,
        overrides,
    }
}

fn cyclic_components(decomposition: &crate::SccDecomposition) -> BTreeSet<Vec<NodeId>> {
    decomposition
        .components
        .iter()
        .filter(|component| component.cyclic)
        .map(|component| component.nodes.clone())
        .collect()
}

#[test]
fn the_name_based_call_graph_invents_two_recursions_and_misses_one() {
    let found = fixture();
    // By name, `self.items.len()` is a call of `Stack::len` by itself, and
    // `value.eval()` inside the implementation for `Expr` is a call of that
    // implementation by itself. `expr.eval()` in `double` is not resolved.
    assert_eq!(
        cyclic_components(&call_graph_sccs(&found.cpg)),
        BTreeSet::from([
            vec![found.stack_len],
            vec![found.eval_expr],
            vec![found.countdown]
        ])
    );
    // The compiler resolves the first to `Vec::len`, the second to the
    // implementation for `u32`, and the third to the implementation for
    // `Expr`, which calls `double` back.
    assert_eq!(
        found.overrides.removed_edges(),
        [
            (found.stack_len, found.stack_len),
            (found.eval_expr, found.eval_expr)
        ]
    );
    assert_eq!(
        found.overrides.added_edges(),
        [
            (found.eval_expr, found.eval_u32),
            (found.double, found.eval_expr)
        ]
    );
    assert_eq!(
        cyclic_components(&found.overrides.components(&found.cpg)),
        BTreeSet::from([vec![found.eval_expr, found.double], vec![found.countdown]])
    );
    assert_eq!(found.overrides.not_call_nodes(), 0);
}

#[test]
fn effect_summaries_follow_the_compiler_resolved_calls() {
    let found = fixture();
    let effects = analyze_effects_with_facts(&found.cpg, &IfdsCaps::default(), &found.overrides)
        .expect("the overrides are for this source");
    assert!(effects.syntactic().is_complete());
    assert!(effects.refined().is_complete());
    assert_eq!(effects.unit(), found.overrides.unit());
    let purity =
        |analysis: &crate::EffectAnalysis, function: NodeId| analysis.summaries[&function].purity;
    let before = |function| purity(effects.syntactic(), function);
    let after = |function| purity(effects.refined(), function);

    // `Stack::len` calls `Vec::len`, which is outside the file. By name it
    // looked like a call of itself and no outside call was seen; with the
    // compiler's answer the outside call makes it, and its caller, impure.
    assert_ne!(before(found.stack_len), Purity::Impure);
    assert_eq!(after(found.stack_len), Purity::Impure);
    assert_ne!(before(found.is_empty), Purity::Impure);
    assert_eq!(after(found.is_empty), Purity::Impure);

    // `double` and the implementation for `Expr` call each other and
    // nothing outside the file. By name `double`'s call was unresolved,
    // which made both impure.
    assert_eq!(before(found.double), Purity::Impure);
    assert_eq!(before(found.eval_expr), Purity::Impure);
    assert_ne!(after(found.double), Purity::Impure);
    assert_ne!(after(found.eval_expr), Purity::Impure);
    assert_eq!(after(found.double), after(found.eval_expr));

    // Where both readings agree, or there is nothing to resolve, the
    // summary is the same. A call through a trait object stays unresolved.
    for unchanged in [
        found.eval_u32,
        found.countdown,
        found.through_object,
        found.constant,
    ] {
        assert_eq!(
            effects.syntactic().summaries[&unchanged],
            effects.refined().summaries[&unchanged]
        );
    }
    assert_eq!(after(found.through_object), Purity::Impure);
    assert_eq!(
        effects.changed(),
        [
            found.stack_len,
            found.is_empty,
            found.eval_expr,
            found.double
        ]
    );
}

#[test]
fn the_graph_is_not_changed_and_two_runs_agree() {
    let found = fixture();
    let untouched = graph(SOURCE);
    assert_eq!(call_graph_sccs(&found.cpg), call_graph_sccs(&untouched));
    let again = fixture();
    assert_eq!(found.overrides, again.overrides);
    let caps = IfdsCaps::default();
    assert_eq!(
        analyze_effects_with_facts(&found.cpg, &caps, &found.overrides).expect("same source"),
        analyze_effects_with_facts(&again.cpg, &caps, &again.overrides).expect("same source"),
    );
}

#[test]
fn a_ring_of_a_thousand_functions_made_by_overrides_is_solved_on_a_64_kib_stack() {
    const FUNCTIONS: usize = 1_000;
    // Function `i` has one call the graph cannot resolve; the override
    // sends it to function `i + 1`, and the last one back to the first.
    let sites: Vec<Site> = (0..FUNCTIONS).map(|caller| (caller, None)).collect();
    let cpg = site_graph(FUNCTIONS, &sites);
    let overrides: CallOverrides = (0..FUNCTIONS)
        .map(|caller| {
            (
                call_id(caller),
                CalleeRef::Resolved(function_id((caller + 1) % FUNCTIONS)),
            )
        })
        .collect();
    let (components, effects) = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            let components = call_graph_sccs_with_overrides(&cpg, &overrides);
            let effects = crate::analyze_effects_with_overrides(
                &cpg,
                &components,
                &IfdsCaps::default(),
                &overrides,
            );
            (components, effects)
        })
        .expect("the thread starts")
        .join()
        .expect("the solver does not overflow a 64 KiB stack");
    assert_eq!(components.components.len(), 1);
    assert!(components.components[0].cyclic);
    assert!(effects.is_complete());
    assert_eq!(effects.summaries.len(), FUNCTIONS);
    assert!(effects
        .summaries
        .values()
        .all(|summary| summary.purity == Purity::Pure));
}

// ---- Hand-built graphs for the properties --------------------------------

/// One call: the function it is written in, and the function the graph
/// resolved it to, if any.
type Site = (usize, Option<usize>);

fn function_id(index: usize) -> NodeId {
    NodeId::new(10 + index as u32)
}

fn call_id(index: usize) -> NodeId {
    NodeId::new(10_000 + index as u32)
}

fn site_graph(function_count: usize, sites: &[Site]) -> CodePropertyGraph {
    let mut cpg = CodePropertyGraph::new(Language::Rust);
    for index in 0..function_count {
        cpg.add_node_with_id(CpgNode::new(
            function_id(index),
            CpgNodeKind::Function {
                signature: Box::new(MethodSignature {
                    name: format!("f{index}").into(),
                    params: Default::default(),
                    return_type: None,
                    is_static: false,
                    is_async: false,
                    visibility: Visibility::Private,
                }),
            },
            SourceRange::default(),
        ));
    }
    for (index, &(caller, callee)) in sites.iter().enumerate() {
        cpg.add_node_with_id(CpgNode::new(
            call_id(index),
            CpgNodeKind::Call {
                target: callee.map(function_id),
                is_method: false,
            },
            SourceRange::default(),
        ));
        cpg.connect(function_id(caller), call_id(index), CpgEdgeKind::AstChild)
            .expect("both nodes exist");
    }
    cpg
}

fn sites(function_count: usize) -> impl Strategy<Value = Vec<Site>> {
    prop::collection::vec(
        (0..function_count, prop::option::of(0..function_count)),
        0..12,
    )
}

fn decisions(function_count: usize) -> impl Strategy<Value = Vec<Option<CalleeOverride>>> {
    prop::collection::vec(
        prop::option::of(prop_oneof![
            (0..function_count).prop_map(|index| CalleeOverride::Function(function_id(index))),
            Just(CalleeOverride::Outside),
            Just(CalleeOverride::NoSingleFunction),
        ]),
        12,
    )
}

fn graph_and_decisions() -> impl Strategy<Value = (usize, Vec<Site>, Vec<Option<CalleeOverride>>)> {
    (1_usize..=6).prop_flat_map(|count| (Just(count), sites(count), decisions(count)))
}

fn override_map(sites: &[Site], decisions: &[Option<CalleeOverride>]) -> CallOverrides {
    sites
        .iter()
        .zip(decisions)
        .enumerate()
        .filter_map(|(index, (_, decision))| {
            let callee = match (*decision)? {
                CalleeOverride::Function(function) => CalleeRef::Resolved(function),
                CalleeOverride::Outside => CalleeRef::External("outside".into()),
                CalleeOverride::NoSingleFunction => CalleeRef::Unresolved("unknown".into()),
            };
            Some((call_id(index), callee))
        })
        .collect()
}

/// The callee the solver uses for a call, as the model defines it.
fn effective(site: Site, decision: Option<CalleeOverride>) -> Option<NodeId> {
    match decision {
        None => site.1.map(function_id),
        Some(CalleeOverride::Function(function)) => Some(function),
        Some(CalleeOverride::Outside | CalleeOverride::NoSingleFunction) => None,
    }
}

#[derive(Debug, Clone)]
enum Reported {
    One(u32),
    Elsewhere,
    OneOf(Vec<u32>, bool),
    Unknown,
}

fn reported() -> impl Strategy<Value = Reported> {
    prop_oneof![
        (0_u32..8).prop_map(Reported::One),
        Just(Reported::Elsewhere),
        (prop::collection::vec(0_u32..8, 0..4), any::<bool>())
            .prop_map(|(definitions, complete)| Reported::OneOf(definitions, complete)),
        Just(Reported::Unknown),
    ]
}

proptest! {
    #[test]
    fn prop_f0_a_call_without_a_fact_keeps_its_syntactic_target(
        (function_count, sites, _) in graph_and_decisions(),
        functions in any::<u8>(),
    ) {
        // No attached resolution: no override, whatever is a function.
        prop_assert_eq!(callee_override(None, |node| functions >> (node.as_u32() % 8) & 1 == 1), None);
        // And a graph whose calls have no override gives the graph's edges.
        let cpg = site_graph(function_count, &sites);
        let expected: BTreeSet<_> = sites
            .iter()
            .filter_map(|&(caller, callee)| Some((function_id(caller), function_id(callee?))))
            .collect();
        prop_assert_eq!(call_edges(&cpg, &CallOverrides::new()), expected);
    }

    #[test]
    fn prop_f1_an_override_follows_the_compilers_answer(found in reported(), functions in any::<u8>()) {
        let is_function = |node: NodeId| functions >> (node.as_u32() % 8) & 1 == 1;
        let nodes: Vec<NodeId>;
        let targets = match &found {
            Reported::One(definition) => CallTargets::One(NodeId::new(*definition)),
            Reported::Elsewhere => CallTargets::Elsewhere,
            Reported::OneOf(definitions, complete) => {
                nodes = definitions.iter().copied().map(NodeId::new).collect();
                CallTargets::OneOf { definitions: &nodes, complete: *complete }
            }
            Reported::Unknown => CallTargets::Unknown,
        };
        let decided = callee_override(Some(targets), is_function);
        let expected = match found {
            Reported::One(definition) if is_function(NodeId::new(definition)) => {
                CalleeOverride::Function(NodeId::new(definition))
            }
            Reported::Elsewhere => CalleeOverride::Outside,
            Reported::One(_) | Reported::OneOf(..) | Reported::Unknown => {
                CalleeOverride::NoSingleFunction
            }
        };
        prop_assert_eq!(decided, Some(expected));
    }

    #[test]
    fn prop_f2_a_changed_edge_comes_from_an_overridden_call(
        (function_count, sites, decisions) in graph_and_decisions(),
    ) {
        let cpg = site_graph(function_count, &sites);
        let overrides = override_map(&sites, &decisions);
        let before = call_edges(&cpg, &CallOverrides::new());
        let after = call_edges(&cpg, &overrides);
        let (removed, added) = edge_changes(&before, &after);
        let calls = || sites.iter().copied().zip(decisions.iter().copied());
        for (from, to) in &removed {
            prop_assert!(before.contains(&(*from, *to)) && !after.contains(&(*from, *to)));
            let supported = calls().any(|(site, decision)| {
                function_id(site.0) == *from
                    && site.1.map(function_id) == Some(*to)
                    && decision.is_some()
            });
            prop_assert!(supported);
        }
        for (from, to) in &added {
            prop_assert!(after.contains(&(*from, *to)) && !before.contains(&(*from, *to)));
            let supported = calls().any(|(site, decision)| {
                function_id(site.0) == *from && decision == Some(CalleeOverride::Function(*to))
            });
            prop_assert!(supported);
        }
        // Nothing else changed.
        let mut rebuilt = before.clone();
        rebuilt.retain(|edge| !removed.contains(edge));
        rebuilt.extend(added.iter().copied());
        prop_assert_eq!(rebuilt, after);
    }

    #[test]
    fn prop_f3_every_resolved_callee_is_an_edge_of_the_call_graph(
        (function_count, sites, decisions) in graph_and_decisions(),
    ) {
        let cpg = site_graph(function_count, &sites);
        let overrides = override_map(&sites, &decisions);
        let edges = call_edges(&cpg, &overrides);
        let components = call_graph_sccs_with_overrides(&cpg, &overrides);
        let mut expected = BTreeSet::new();
        for (&site, &decision) in sites.iter().zip(&decisions) {
            let Some(callee) = effective(site, decision) else { continue };
            let caller = function_id(site.0);
            expected.insert((caller, callee));
            // The callee is in the caller's component or in one the
            // caller's component has an edge to, so it is evaluated first
            // or in the same fixed point.
            let from = components.component_by_node[&caller];
            let to = components.component_by_node[&callee];
            let joined = components
                .condensation_edges
                .iter()
                .any(|edge| edge.source == from && edge.target == to);
            prop_assert!(from == to || joined);
        }
        prop_assert_eq!(edges, expected);
    }

    #[test]
    fn prop_f4_without_overrides_the_call_graph_is_unchanged(
        (function_count, sites, _) in graph_and_decisions(),
    ) {
        let cpg = site_graph(function_count, &sites);
        let empty = CallOverrides::new();
        prop_assert_eq!(call_graph_sccs_with_overrides(&cpg, &empty), call_graph_sccs(&cpg));
        let caps = IfdsCaps::default();
        prop_assert_eq!(
            crate::analyze_effects_with_overrides(&cpg, &call_graph_sccs(&cpg), &caps, &empty),
            crate::analyze_effects(&cpg, &call_graph_sccs(&cpg), &caps)
        );
    }

    #[test]
    fn prop_f5_facts_of_another_compilation_are_refused(position in 0..SOURCE.len()) {
        // The same text with one ASCII letter changed is another source.
        let bytes = SOURCE.as_bytes();
        prop_assume!(bytes[position].is_ascii_lowercase());
        let mut edited = bytes.to_vec();
        edited[position] = if bytes[position] == b'z' { b'y' } else { bytes[position] + 1 };
        let edited = String::from_utf8(edited).expect("an ASCII letter was replaced by one");
        let facts = facts();
        let found = fixture();
        let join = join_call_resolutions(&found.cpg, &facts).expect("same source");
        let Ok(other) = TreeSitterCpgBuilder::new().build(&edited, Language::Rust) else {
            return Ok(());
        };
        let other = other.with_source_code(edited.as_str());
        prop_assert_eq!(call_overrides(&other, &join, &facts), Err(JoinRefusal::SourceMismatch));
        prop_assert_eq!(
            analyze_effects_with_facts(&other, &IfdsCaps::default(), &found.overrides),
            Err(JoinRefusal::SourceMismatch)
        );
        // A graph without its source text is refused too.
        let bare = TreeSitterCpgBuilder::new().build(SOURCE, Language::Rust).expect("parses");
        prop_assert_eq!(call_overrides(&bare, &join, &facts), Err(JoinRefusal::SourceUnavailable));
    }
}
