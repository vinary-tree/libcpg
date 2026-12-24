//! Property tests extracted from `formal/rocq/RustFactsCallJoin.v` (G0 to
//! G5) and end-to-end tests on a fact file published by the real driver.

use super::*;
use crate::NodeId;
use libcpg_rust_fact_wire::resolution::{
    validate_call, validate_local_type, CallResolution, LocalType, NO_DEFINITION,
};
use proptest::prelude::*;

const SOURCE_BYTES: usize = 64;
const BODIES: usize = 2;

fn kinds() -> impl Strategy<Value = CallKind> {
    prop::sample::select(vec![
        CallKind::Static,
        CallKind::TraitImpl,
        CallKind::TraitProvided,
        CallKind::Virtual,
        CallKind::Generic,
        CallKind::Builtin,
        CallKind::Indirect,
        CallKind::Unresolved,
    ])
}

fn nodes(count: std::ops::Range<usize>) -> impl Strategy<Value = Vec<NodeId>> {
    prop::collection::vec((0_u32..50).prop_map(NodeId::new), count)
}

/// Call rows whose every field may break a rule.
fn arbitrary_call() -> impl Strategy<Value = CallResolution> {
    (
        (0_u32..4, 0_u8..10, 0_u8..9, 0_u16..3),
        (0_u8..3, 0_u8..3),
        (0_u64..70, 0_u64..70),
        (0_u64..70, 0_u64..70),
    )
        .prop_map(
            |((body, kind, flags, candidates), hashes, called, target)| {
                let hash = |choice: u8| [choice * 0x11; 16];
                CallResolution {
                    body,
                    basic_block: 0,
                    source_id: 0,
                    kind,
                    flags,
                    candidates,
                    declared: hash(hashes.0),
                    resolved: hash(hashes.1),
                    call_start: called.0,
                    call_end: called.1,
                    target_start: target.0,
                    target_end: target.1,
                }
            },
        )
}

proptest! {
    #[test]
    fn prop_g0_each_call_gets_exactly_its_own_candidates(
        counts in prop::collection::vec(0_usize..5, 0..8),
        surplus in 0_usize..3,
    ) {
        let total: usize = counts.iter().sum();
        let rows: Vec<usize> = (0..total).collect();
        let offsets = candidate_offsets(&counts, total).expect("the counts add up");
        prop_assert_eq!(offsets.len(), counts.len());
        // The slices are in order, disjoint, and cover every row.
        let mut covered = Vec::with_capacity(total);
        for (&first, &count) in offsets.iter().zip(&counts) {
            let slice = &rows[first..first + count];
            prop_assert_eq!(slice.len(), count);
            covered.extend_from_slice(slice);
        }
        prop_assert_eq!(covered, rows);
        // Counts that do not add up to the number of rows are refused.
        if surplus > 0 {
            prop_assert_eq!(candidate_offsets(&counts, total + surplus), None);
            if total >= surplus {
                prop_assert_eq!(candidate_offsets(&counts, total - surplus), None);
            }
        }
    }

    #[test]
    fn prop_g1_an_exact_call_is_one_definition_or_elsewhere(
        kind in kinds(),
        target in prop::option::of((0_u32..50).prop_map(NodeId::new)),
        located in nodes(0..4),
        listed in 0_usize..5,
        flagged in any::<bool>(),
    ) {
        let answer = call_targets(kind, target, &located, listed, flagged);
        if kind.is_exact() {
            let expected = target.map_or(CallTargets::Elsewhere, CallTargets::One);
            prop_assert_eq!(answer, expected);
        } else {
            prop_assert!(!matches!(answer, CallTargets::One(_) | CallTargets::Elsewhere));
        }
    }

    #[test]
    fn prop_g2_a_candidate_list_is_complete_only_when_flagged_and_fully_located(
        kind in kinds(),
        located in nodes(0..4),
        missing in 0_usize..3,
        flagged in any::<bool>(),
    ) {
        let listed = located.len() + missing;
        match call_targets(kind, None, &located, listed, flagged) {
            CallTargets::OneOf { definitions, complete } => {
                prop_assert!(kind.is_open());
                prop_assert_eq!(definitions, located.as_slice());
                prop_assert_eq!(complete, flagged && missing == 0);
            }
            _ => prop_assert!(!kind.is_open()),
        }
    }

    #[test]
    fn prop_g3_a_call_with_no_named_definition_is_unknown(
        kind in kinds(),
        target in prop::option::of((0_u32..50).prop_map(NodeId::new)),
        located in nodes(0..4),
        flagged in any::<bool>(),
    ) {
        let answer = call_targets(kind, target, &located, located.len(), flagged);
        prop_assert_eq!(
            answer == CallTargets::Unknown,
            !kind.is_exact() && !kind.is_open()
        );
    }

    #[test]
    fn prop_g4_the_located_definition_is_the_smallest_containing_one(
        ranges in prop::collection::vec((0_usize..40, 0_usize..40), 0..8),
        name in (0_usize..40, 1_usize..6),
    ) {
        let definitions: Vec<(NodeId, (usize, usize))> = ranges
            .iter()
            .enumerate()
            .map(|(index, &(start, length))| (NodeId::new(index as u32), (start, start + length)))
            .collect();
        let range = (name.0, name.0 + name.1);
        let containing: Vec<&(NodeId, (usize, usize))> = definitions
            .iter()
            .filter(|(_, (start, end))| *start <= range.0 && range.1 <= *end)
            .collect();
        let least = containing.iter().map(|(_, (start, end))| end - start).min();
        let smallest: Vec<NodeId> = containing
            .iter()
            .filter(|(_, (start, end))| Some(end - start) == least)
            .map(|(node, _)| *node)
            .collect();
        let expected = match smallest.as_slice() {
            [only] => Some(*only),
            _ => None,
        };
        let found = enclosing_definition(&definitions, range);
        prop_assert_eq!(found, expected);
        if let Some(found) = found {
            let (_, (start, end)) = definitions[found.as_u32() as usize];
            prop_assert!(start <= range.0 && range.1 <= end);
            for (other, (other_start, other_end)) in &containing {
                if *other != found {
                    prop_assert!(end - start < other_end - other_start);
                }
            }
        }
        // The order of the definitions does not change the answer.
        let mut reversed = definitions.clone();
        reversed.reverse();
        prop_assert_eq!(enclosing_definition(&reversed, range), found);
    }

    #[test]
    fn prop_g5_only_a_definite_answer_is_reported_as_not_send(code in 1_u8..4) {
        let row = LocalType {
            body: 0,
            local: 1,
            source_id: 0,
            copy: 2,
            send: code,
            sync: 2,
            needs_drop: 2,
            declaration_start: 4,
            declaration_end: 9,
        };
        let fact = admit_local_type(&row, SOURCE_BYTES, BODIES).expect("a valid row is admitted");
        prop_assert_eq!(withholds_send(fact.send), code == 2);
        prop_assert!(!withholds_send(TypeProperty::Undecided));
        prop_assert!(!withholds_send(TypeProperty::Holds));
    }

    #[test]
    fn a_call_is_admitted_exactly_when_the_wire_rules_accept_it(
        row in arbitrary_call(),
        first in 0_usize..9,
    ) {
        let valid = validate_call(&row, BODIES, SOURCE_BYTES as u64).is_ok();
        let admitted = admit_call(&row, SOURCE_BYTES, BODIES, first);
        prop_assert_eq!(admitted.is_some(), valid);
        if let Some(fact) = admitted {
            prop_assert_eq!(fact.kind.is_exact(), row.is_exact());
            prop_assert_eq!(fact.kind.is_open(), row.is_open());
            prop_assert_eq!(fact.resolved.is_some(), row.resolved != NO_DEFINITION);
            prop_assert_eq!(fact.declared.is_some(), row.declared != NO_DEFINITION);
            prop_assert_eq!(fact.first_candidate, first);
            prop_assert_eq!(fact.candidate_count, usize::from(row.candidates));
            prop_assert!(fact.call_end <= SOURCE_BYTES);
            if let Some((start, end)) = fact.target {
                prop_assert!(start < end && end <= SOURCE_BYTES);
                prop_assert!(fact.kind.is_exact());
            }
        }
    }

    #[test]
    fn a_variable_row_is_admitted_exactly_when_the_wire_rules_accept_it(
        body in 0_u32..4,
        codes in (0_u8..5, 0_u8..5, 0_u8..5, 0_u8..5),
        range in (0_u64..70, 0_u64..70),
    ) {
        let row = LocalType {
            body,
            local: 3,
            source_id: 0,
            copy: codes.0,
            send: codes.1,
            sync: codes.2,
            needs_drop: codes.3,
            declaration_start: range.0,
            declaration_end: range.1,
        };
        let valid = validate_local_type(&row, BODIES, SOURCE_BYTES as u64).is_ok();
        let admitted = admit_local_type(&row, SOURCE_BYTES, BODIES);
        prop_assert_eq!(admitted.is_some(), valid);
        if let Some(fact) = admitted {
            // A `Copy` type never needs dropping.
            prop_assert!(
                !(fact.copy == TypeProperty::Holds && fact.needs_drop == TypeProperty::Holds)
            );
        }
    }

    #[test]
    fn enclosing_parentheses_are_removed_and_nothing_else(
        inner in "[a-z+ ]{1,8}",
        layers in 0_usize..3,
        padding in 0_usize..3,
        prefix in "[a-z ]{0,4}",
    ) {
        let inner = inner.trim().to_owned();
        prop_assume!(!inner.is_empty());
        let pad = " ".repeat(padding);
        let mut wrapped = inner.clone();
        for _ in 0..layers {
            wrapped = format!("({pad}{wrapped}{pad})");
        }
        let source = format!("{prefix}{wrapped}");
        let range = (prefix.len(), source.len());
        let (start, end) = without_parentheses(source.as_bytes(), range);
        prop_assert_eq!(&source[start..end], inner.as_str());
        // Applying it again changes nothing.
        prop_assert_eq!(without_parentheses(source.as_bytes(), (start, end)), (start, end));
    }
}

#[test]
fn parentheses_that_do_not_enclose_the_whole_range_are_kept() {
    for text in ["(a)+(b)", "(a", "a)", ")(", "()x()", "f(a)", "(a))"] {
        assert_eq!(
            without_parentheses(text.as_bytes(), (0, text.len())),
            (0, text.len()),
            "{text}"
        );
    }
    assert_eq!(without_parentheses(b"((a)+(b))", (0, 9)), (1, 8));
    // A range outside the text is returned unchanged.
    assert_eq!(without_parentheses(b"(a)", (2, 9)), (2, 9));
}

#[cfg(feature = "lang-rust")]
pub(crate) mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::*;
    use crate::{CodePropertyGraph, CpgNodeKind};

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/resolution.rs";
    pub(crate) const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/resolution.rs");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/resolution.use.complete");

    pub(crate) fn facts() -> RustUseFacts {
        let policy = UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test(),
        };
        ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy)
            .expect("the committed resolution fixture is a valid published file")
    }

    fn text(cpg: &CodePropertyGraph, node: NodeId) -> &'static str {
        let range = cpg.node(node).expect("node exists").range;
        &SOURCE[range.start as usize..range.end as usize]
    }

    /// The first line of a definition node: enough to tell which `area`.
    fn header(cpg: &CodePropertyGraph, node: NodeId) -> &'static str {
        text(cpg, node)
            .lines()
            .next()
            .expect("a definition has text")
    }

    /// The function or method that contains the byte at `position`.
    fn function_at(cpg: &CodePropertyGraph, position: usize) -> &'static str {
        cpg.functions()
            .filter(|node| {
                (node.range.start as usize) <= position && position < node.range.end as usize
            })
            .min_by_key(|node| node.range.end - node.range.start)
            .and_then(|node| match &node.kind {
                CpgNodeKind::Function { signature } => {
                    let start = node.range.start as usize;
                    let name = &*signature.name;
                    SOURCE[start..]
                        .find(name)
                        .map(|at| &SOURCE[start + at..start + at + name.len()])
                }
                _ => None,
            })
            .expect("the position lies in a function")
    }

    /// What the join answers for the `nth` call (in source order) whose
    /// text is `call`, rendered for comparison.
    fn answer(
        cpg: &CodePropertyGraph,
        facts: &RustUseFacts,
        join: &ResolutionJoin,
        call: &str,
        nth: usize,
    ) -> (CallKind, String) {
        let mut found: Vec<&ResolvedCall> = join
            .matched()
            .iter()
            .filter(|found| text(cpg, found.call) == call)
            .collect();
        found.sort_unstable_by_key(|found| cpg.node(found.call).expect("node").range.start);
        let found = found
            .get(nth)
            .unwrap_or_else(|| panic!("call {nth} of `{call}` is attached"));
        let rendered = match join
            .targets_at(found.call, facts)
            .expect("an attached call has an answer")
        {
            CallTargets::One(node) => format!("one: {}", header(cpg, node)),
            CallTargets::Elsewhere => "elsewhere".to_owned(),
            CallTargets::OneOf {
                definitions,
                complete,
            } => {
                let owners: Vec<&str> = definitions.iter().map(|node| header(cpg, *node)).collect();
                format!("one of {owners:?}, complete: {complete}")
            }
            CallTargets::Unknown => "unknown".to_owned(),
        };
        (facts.calls()[found.fact].kind, rendered)
    }

    const BOTH_AREAS: &str =
        "one of [\"fn area(&self) -> u32 {\", \"fn area(&self) -> u32 {\"], complete: true";

    #[test]
    fn every_call_of_the_fixture_is_attached_and_answered() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let join = join_call_resolutions(&cpg, &facts).expect("the facts describe this source");
        assert_eq!(join.unit(), facts.unit());
        assert_eq!(facts.calls().len(), 38);
        assert_eq!(join.matched().len(), 38);
        assert!(join.compiler_only().is_empty());
        let expected: &[(&str, usize, CallKind, &str)] = &[
            ("double(1)", 0, CallKind::Static, "one: fn double(value: u32) -> u32 {"),
            ("square.side()", 0, CallKind::Static, "one: fn side(&self) -> u32 {"),
            ("square.area()", 0, CallKind::TraitImpl, "one: fn area(&self) -> u32 {"),
            // The trait's own body, not an impl's.
            ("square.describe()", 0, CallKind::TraitProvided, "one: fn describe(&self) -> u32 {"),
            ("circle.describe()", 0, CallKind::TraitImpl, "one: fn describe(&self) -> u32 {"),
            // The provided method, then `Circle`'s, then the blanket impl.
            ("self.area()", 0, CallKind::Generic, BOTH_AREAS),
            ("self.area()", 1, CallKind::TraitImpl, "one: fn area(&self) -> u32 {"),
            ("self.area()", 2, CallKind::Generic, BOTH_AREAS),
            // `open` takes `&dyn Shape`; `generic` takes `&T`.
            ("shape.area()", 0, CallKind::Virtual, BOTH_AREAS),
            ("shape.area()", 1, CallKind::Generic, BOTH_AREAS),
            (
                "shape.describe()",
                0,
                CallKind::Virtual,
                "one of [\"fn describe(&self) -> u32 {\", \"fn describe(&self) -> u32 {\"], complete: true",
            ),
            ("boxed.area()", 0, CallKind::Virtual, BOTH_AREAS),
            ("opaque.area()", 0, CallKind::Generic, BOTH_AREAS),
            ("factory.make().area()", 0, CallKind::TraitImpl, "one: fn area(&self) -> u32 {"),
            ("maker.make().area()", 0, CallKind::Generic, BOTH_AREAS),
            (
                "maker.make()",
                0,
                CallKind::Generic,
                "one of [\"fn make(&self) -> Square {\"], complete: true",
            ),
            ("callback(1)", 0, CallKind::Indirect, "unknown"),
            ("add(pointer)", 0, CallKind::TraitImpl, "one: |value: u32| value + 1"),
            ("text.len()", 0, CallKind::Static, "elsewhere"),
            ("Rc::clone(&shared)", 0, CallKind::TraitImpl, "elsewhere"),
            // An overloaded operator and an implicit dereference.
            (
                "Square(1) + Square(2)",
                0,
                CallKind::TraitImpl,
                "one: fn add(self, other: Square) -> Square {",
            ),
            ("*kept", 0, CallKind::TraitImpl, "elsewhere"),
            // `Fn` and `Clone` have implementations outside this file.
            ("function(argument.area())", 0, CallKind::Generic, "one of [], complete: false"),
            ("value.clone()", 0, CallKind::Generic, "one of [], complete: false"),
            (
                "Square(1).name_length()",
                0,
                CallKind::TraitImpl,
                "one: fn name_length(&self) -> u32 {",
            ),
        ];
        for (call, nth, kind, rendered) in expected {
            assert_eq!(
                answer(&cpg, &facts, &join, call, *nth),
                (*kind, (*rendered).to_owned()),
                "{call} #{nth}"
            );
        }
        // Each `area` call names the `area` of the right impl.
        let owner_of = |call: &str, nth: usize| {
            let mut found: Vec<&ResolvedCall> = join
                .matched()
                .iter()
                .filter(|found| text(&cpg, found.call) == call)
                .collect();
            found.sort_unstable_by_key(|found| cpg.node(found.call).expect("node").range.start);
            let target = found[nth].target.expect("the call has a located target");
            let start = cpg.node(target).expect("node").range.start as usize;
            let before = &SOURCE[..start];
            let block = before.rfind("\nimpl").expect("the target lies in an impl");
            SOURCE[block + 1..].lines().next().expect("impl header")
        };
        assert_eq!(owner_of("square.area()", 0), "impl Shape for Square {");
        assert_eq!(
            owner_of("factory.make().area()", 0),
            "impl Shape for Square {"
        );
        assert_eq!(owner_of("self.area()", 1), "impl Shape for Circle {");
        assert_eq!(owner_of("circle.describe()", 0), "impl Shape for Circle {");
        assert_eq!(
            owner_of("Square(1).name_length()", 0),
            "impl<T: Shape> Named for T {"
        );
    }

    #[test]
    fn exact_calls_form_a_call_graph_over_the_bodies_of_the_file() {
        let facts = facts();
        let cpg = graph(SOURCE);
        // (caller, callee) for every call the compiler resolved to a body
        // of this file, named by the function containing each side.
        let mut edges: Vec<(&str, &str)> = facts
            .calls()
            .iter()
            .filter_map(|call| {
                let callee = facts.callee_body(call)?;
                let (target_start, _) = call.target?;
                assert!((callee as usize) < facts.body_definitions().len());
                Some((
                    function_at(&cpg, call.call_start),
                    function_at(&cpg, target_start),
                ))
            })
            .collect();
        edges.sort_unstable();
        edges.dedup();
        for edge in [
            ("exact", "double"),
            ("exact", "side"),
            ("exact", "area"),
            ("exact", "describe"),
            ("entry", "open"),
            ("entry", "generic"),
            ("entry", "made_by"),
            ("entry", "formatted"),
            ("entry", "applied"),
            ("entry", "cloned"),
            ("indirect", "name_length"),
            ("indirect", "make"),
            ("indirect", "add"),
            ("indirect", "hidden"),
            ("pending", "leaf"),
            ("holds_shared", "leaf"),
            // The closure's body is inside `values`.
            ("values", "values"),
        ] {
            assert!(edges.contains(&edge), "{edge:?} in {edges:?}");
        }
        // A library callee and an open call have no body in this file.
        for call in facts.calls() {
            if call.target.is_none() || !call.kind.is_exact() {
                assert_eq!(facts.callee_body(call), None);
            }
        }
        // Every candidate list is the slice the call records.
        let total: usize = facts.calls().iter().map(|call| call.candidate_count).sum();
        assert_eq!(total, facts.call_candidates().len());
        for call in facts.calls() {
            for candidate in facts.candidates_of(call) {
                assert_eq!(
                    (candidate.body, candidate.basic_block),
                    (call.body, call.basic_block)
                );
            }
        }
    }

    #[test]
    fn variable_types_are_attached_to_their_bindings() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let types = join_local_types(&cpg, &facts).expect("the facts describe this source");
        assert_eq!(types.matched().len(), facts.local_types().len());
        assert!(types.compiler_only().is_empty());
        let properties = |function: &str, variable: &str| {
            let from = SOURCE
                .find(function)
                .expect("the function is in the fixture");
            let (node, _) = types
                .matched()
                .iter()
                .filter(|(node, _)| {
                    let range = cpg.node(*node).expect("node").range;
                    range.start as usize >= from && text(&cpg, *node) == variable
                })
                .min_by_key(|(node, _)| cpg.node(*node).expect("node").range.start)
                .unwrap_or_else(|| panic!("{function}: {variable} has a type"));
            let attached = types.types_of(*node);
            assert!(!attached.is_empty());
            let fact = &facts.local_types()[attached[0].1];
            (fact.copy, fact.send, fact.sync, fact.needs_drop)
        };
        use TypeProperty::{DoesNotHold as No, Holds as Yes, Undecided};
        assert_eq!(properties("fn kinds", "count"), (Yes, Yes, Yes, No));
        assert_eq!(properties("fn kinds", "text"), (No, Yes, Yes, Yes));
        assert_eq!(properties("fn kinds", "shared"), (No, No, No, Yes));
        assert_eq!(properties("fn kinds", "cell"), (No, Yes, No, No));
        assert_eq!(properties("fn kinds", "generic"), (No, No, No, Yes));
        assert_eq!(
            properties("async fn pending", "future"),
            (Undecided, Undecided, Undecided, Undecided)
        );
        assert_eq!(
            properties("fn indirect", "opaque"),
            (Undecided, Undecided, Undecided, Undecided)
        );
        assert_eq!(properties("fn indirect", "guard"), (No, Yes, Yes, Yes));
        assert_eq!(properties("fn indirect", "list"), (No, Yes, Yes, Yes));
        // A method receiver is a binding too.
        assert_eq!(properties("fn side", "self"), (Yes, Yes, Yes, No));
        // The parameter of an `async fn` is a user variable of the
        // generated body only, which is the body that suspends.
        let from = SOURCE.find("async fn holds_shared").expect("fixture");
        let shared = types
            .matched()
            .iter()
            .map(|(node, _)| *node)
            .find(|node| {
                cpg.node(*node).expect("node").range.start as usize >= from
                    && text(&cpg, *node) == "shared"
            })
            .expect("the parameter is attached");
        let bodies: Vec<u32> = types
            .types_of(shared)
            .iter()
            .map(|(_, fact)| facts.local_types()[*fact].body)
            .collect();
        assert_eq!(bodies.len(), 1);
        assert!(facts
            .suspensions()
            .iter()
            .any(|point| point.body == bodies[0]));
    }

    #[test]
    fn a_value_that_is_not_send_is_reported_across_the_await_it_spans() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let types = join_local_types(&cpg, &facts).expect("the facts describe this source");
        let lifetimes =
            join_variable_lifetimes(&cpg, &facts).expect("the facts describe this source");
        let scopes = variables_in_scope_across_suspensions(&cpg, &facts, &lifetimes)
            .expect("the lifetimes come from these facts");
        let reported = not_send_across_suspensions(&scopes, &types, &facts)
            .expect("the types come from these facts");
        let names: Vec<(&str, &str)> = reported
            .iter()
            .map(|found| {
                let point = &facts.suspensions()[found.suspension];
                (
                    function_at(&cpg, point.start_byte),
                    text(&cpg, found.declaration),
                )
            })
            .collect();
        // `Rc` is not `Send`; both variables are alive across `leaf().await`.
        assert_eq!(
            names,
            [("holds_shared", "shared"), ("holds_shared", "kept")]
        );
        for found in &reported {
            assert_eq!(
                facts.local_types()[found.local_type].send,
                TypeProperty::DoesNotHold
            );
        }
        // `future` in `pending` is in scope across its own await, but its
        // type is undecided, so it is not reported.
        assert!(scopes
            .iter()
            .any(|scope| text(&cpg, scope.declaration) == "future"));
        assert!(!names.iter().any(|(_, variable)| *variable == "future"));
        // `value` is declared by the awaiting statement: not across it.
        assert!(!names.iter().any(|(_, variable)| *variable == "value"));
    }

    #[test]
    fn facts_of_another_text_or_compilation_are_refused() {
        let facts = facts();
        let other = graph("fn other() {}\n");
        assert_eq!(
            join_call_resolutions(&other, &facts).err(),
            Some(JoinRefusal::SourceMismatch)
        );
        assert_eq!(
            join_local_types(&other, &facts).err(),
            Some(JoinRefusal::SourceMismatch)
        );
        let cpg = graph(SOURCE);
        let join = join_call_resolutions(&cpg, &facts).expect("joins");
        let types = join_local_types(&cpg, &facts).expect("joins");
        let another = facts.as_another_compilation();
        // An answer is given only for the facts the join was built from.
        let call = join.matched()[0].call;
        assert!(join.targets_at(call, &facts).is_some());
        assert_eq!(join.targets_at(call, &another), None);
        assert_eq!(
            not_send_across_suspensions(&[], &types, &another).err(),
            Some(JoinRefusal::SourceMismatch)
        );
        // A node that is not a call has no answer.
        let function = cpg.functions().next().expect("a function").id;
        assert_eq!(join.targets_at(function, &facts), None);
    }
}
