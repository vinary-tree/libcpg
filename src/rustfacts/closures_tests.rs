//! Property tests extracted from `formal/rocq/RustFactsClosures.v` (C0 to
//! C5) and end-to-end tests on a fact file published by the real driver.

use super::*;
use libcpg_rust_fact_wire::events::{Capture, Suspension};
use proptest::prelude::*;

const SOURCE_BYTES: usize = 64;
const BODIES: usize = 2;

fn range() -> impl Strategy<Value = (u64, u64)> {
    (0_u64..70, 0_u64..70)
}

/// Captures whose every field may be out of range.
fn arbitrary_capture() -> impl Strategy<Value = Capture> {
    (0_u32..4, 0_u8..7, range(), range(), range()).prop_map(
        |(body, mode, used, declared, closure)| Capture {
            body,
            index: 0,
            source_id: 0,
            mode,
            path_len: 0,
            use_start: used.0,
            use_end: used.1,
            declaration_start: declared.0,
            declaration_end: declared.1,
            closure_start: closure.0,
            closure_end: closure.1,
        },
    )
}

fn in_source((start, end): (u64, u64)) -> bool {
    start < end && end <= SOURCE_BYTES as u64
}

proptest! {
    #[test]
    fn prop_c0_admitted_capture_is_typed_and_in_source(row in arbitrary_capture()) {
        let expected = (row.body as usize) < BODIES
            && (1..=4).contains(&row.mode)
            && in_source((row.use_start, row.use_end))
            && in_source((row.declaration_start, row.declaration_end))
            && in_source((row.closure_start, row.closure_end));
        let admitted = admit_capture(&row, SOURCE_BYTES, BODIES);
        prop_assert_eq!(admitted.is_some(), expected);
        if let Some(fact) = admitted {
            let mode = match fact.mode {
                CaptureMode::ByValue => 1,
                CaptureMode::SharedRef => 2,
                CaptureMode::UniqueRef => 3,
                CaptureMode::MutRef => 4,
            };
            prop_assert_eq!(mode, row.mode);
            prop_assert!(fact.use_end <= SOURCE_BYTES);
            prop_assert!(fact.declaration_end <= SOURCE_BYTES);
            prop_assert!(fact.closure_end <= SOURCE_BYTES);
        }
    }

    #[test]
    fn prop_c1_admitted_suspension_is_in_source(body in 0_u32..4, span in range()) {
        let row = Suspension { body, basic_block: 3, start_byte: span.0, end_byte: span.1 };
        let admitted = admit_suspension(&row, SOURCE_BYTES, BODIES);
        prop_assert_eq!(admitted.is_some(), (body as usize) < BODIES && in_source(span));
        if let Some(fact) = admitted {
            prop_assert_eq!((fact.start_byte as u64, fact.end_byte as u64), span);
            prop_assert_eq!(fact.basic_block, 3);
        }
    }

    #[test]
    fn prop_c2_a_capture_is_attached_or_compiler_only(
        resolved in prop::collection::vec(
            (prop::option::of(0_u32..9), prop::option::of(0_u32..9)),
            0..12,
        ),
    ) {
        let mut attached = 0;
        let mut compiler_only = 0;
        for (fact, &(closure, variable)) in resolved.iter().enumerate() {
            let closure = closure.map(crate::NodeId::new);
            let variable = variable.map(crate::NodeId::new);
            match place_capture(fact, closure, variable) {
                Ok(found) => {
                    prop_assert_eq!(Some(found.closure), closure);
                    prop_assert_eq!(Some(found.variable), variable);
                    prop_assert_eq!(found.fact, fact);
                    attached += 1;
                }
                Err(index) => {
                    prop_assert!(closure.is_none() || variable.is_none());
                    prop_assert_eq!(index, fact);
                    compiler_only += 1;
                }
            }
        }
        prop_assert_eq!(attached + compiler_only, resolved.len());
    }

    #[test]
    fn declaring_statement_is_the_smallest_declaration_around_the_binding(
        declarations in prop::collection::vec((0_usize..30, 1_usize..20), 0..6),
        binding in (0_usize..40, 1_usize..4),
    ) {
        let declarations: Vec<(usize, usize)> =
            declarations.into_iter().map(|(start, length)| (start, start + length)).collect();
        let binding = (binding.0, binding.0 + binding.1);
        let end = declaring_statement_end(&declarations, binding);
        let around: Vec<_> = declarations
            .iter()
            .filter(|&&(start, finish)| start <= binding.0 && binding.1 <= finish)
            .collect();
        match around.iter().map(|&&(start, finish)| finish - start).min() {
            // No declaration contains the binding: a parameter.
            None => prop_assert_eq!(end, binding.1),
            Some(smallest) => {
                prop_assert!(end >= binding.1);
                prop_assert!(around
                    .iter()
                    .any(|&&(start, finish)| finish == end && finish - start == smallest));
            }
        }
    }

    #[test]
    fn prop_c3_scope_rule_equals_its_definition(
        declared in 0_usize..40,
        scope_end in prop::option::of(0_usize..40),
        start in 0_usize..40,
        length in 1_usize..6,
    ) {
        let end = start + length;
        let expected = declared <= start && scope_end.is_none_or(|finish| end <= finish);
        prop_assert_eq!(scope_spans_suspension(declared, scope_end, (start, end)), expected);
        // Declared after the suspension: never in scope.
        prop_assert!(!scope_spans_suspension(start + 1 + declared, scope_end, (start, end)));
        // Scope ended before the suspension ended: never in scope.
        prop_assert!(!scope_spans_suspension(declared, Some(end - 1), (start, end)));
    }
}

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::uses_tests::with_parser::{facts, SOURCE};
    use super::*;
    use crate::CodePropertyGraph;

    fn text(cpg: &CodePropertyGraph, node: crate::NodeId) -> &'static str {
        let range = cpg.node(node).expect("node exists").range;
        &SOURCE[range.start as usize..range.end as usize]
    }

    /// The compiler's view of the three closures in `captures`: which
    /// variable each takes, and how. Syntax alone shows none of the modes.
    #[test]
    fn captures_are_attached_to_their_closure_and_variable() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let join = join_captures(&cpg, &facts).expect("same source");
        let mut observed: Vec<_> = join
            .matched()
            .iter()
            .map(|found| {
                let fact = &facts.captures()[found.fact];
                (
                    text(&cpg, found.closure),
                    text(&cpg, found.variable),
                    fact.mode,
                    fact.path_len,
                    &SOURCE[fact.use_start..fact.use_end],
                )
            })
            .collect();
        observed.sort_unstable();
        assert_eq!(
            observed,
            [
                // An `async move` block takes what it uses by value.
                (
                    "async move { text.len() }",
                    "text",
                    CaptureMode::ByValue,
                    0,
                    "text"
                ),
                // A `move` closure that uses one field takes that field.
                (
                    "move || pair.right",
                    "pair",
                    CaptureMode::ByValue,
                    1,
                    "pair.right"
                ),
                // Assigning to `count` needs a mutable reference.
                ("|| count += 1", "count", CaptureMode::MutRef, 0, "count"),
                // Reading `text` needs only a shared reference.
                ("|| text.len()", "text", CaptureMode::SharedRef, 0, "text"),
            ]
        );
        assert!(join.compiler_only().is_empty());
        // Lookup by closure node returns exactly that closure's captures.
        for found in join.matched() {
            let own = join.captures_of(found.closure);
            assert_eq!(own.len(), 1);
            assert_eq!(own[0], *found);
        }
        assert!(join.captures_of(crate::NodeId::new(u32::MAX)).is_empty());
    }

    #[test]
    fn each_suspension_is_attached_to_its_await_expression() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let join = join_suspensions(&cpg, &facts).expect("same source");
        let awaits: Vec<_> = join
            .matched()
            .iter()
            .map(|found| {
                let point = &facts.suspensions()[found.fact];
                (
                    text(&cpg, found.await_node),
                    &SOURCE[point.start_byte..point.end_byte],
                )
            })
            .collect();
        assert_eq!(
            awaits,
            [
                ("leaf(1).await", "await"),
                ("inner.await", "await"),
                ("leaf(2).await", "await"),
            ]
        );
        assert!(join.compiler_only().is_empty());
    }

    /// The variables in scope across each await, as (await, variable,
    /// needs a drop).
    #[test]
    fn variables_kept_across_each_await_are_listed() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let lifetimes = join_variable_lifetimes(&cpg, &facts).expect("same source");
        let awaits = join_suspensions(&cpg, &facts).expect("same source");
        let listed = variables_in_scope_across_suspensions(&cpg, &facts, &lifetimes)
            .expect("the lifetimes come from the same facts");
        let await_text = |suspension: usize| {
            let found = awaits
                .matched()
                .iter()
                .find(|found| found.fact == suspension)
                .expect("every suspension of the fixture has an await node");
            text(&cpg, found.await_node)
        };
        let mut observed: Vec<_> = listed
            .iter()
            .map(|entry| {
                (
                    await_text(entry.suspension),
                    text(&cpg, entry.declaration),
                    entry.needs_drop,
                )
            })
            .collect();
        observed.sort_unstable();
        assert_eq!(
            observed,
            [
                // `nested`, first await: the future being awaited, and the
                // parameter. `first` is what this await initialises.
                ("inner.await", "inner", true),
                ("inner.await", "text", true),
                // `held`: the guard and the parameter both own a `String`.
                // `got` is what this await initialises, so it is not listed.
                ("leaf(1).await", "guard", true),
                ("leaf(1).await", "text", true),
                // `nested`, second await. `first` is a `usize`. The other
                // three were moved out earlier (`drop(guard)`, `inner.await`,
                // the `async move` block took `text`), but their storage is
                // still live: the query reads storage, not values.
                ("leaf(2).await", "first", false),
                ("leaf(2).await", "guard", true),
                ("leaf(2).await", "inner", true),
                ("leaf(2).await", "text", true),
            ]
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(8))]

        #[test]
        fn prop_c4_listed_variables_are_exactly_those_in_scope(seed in 0_u8..4) {
            let _ = seed;
            let cpg = graph(SOURCE);
            let facts = facts();
            let lifetimes = join_variable_lifetimes(&cpg, &facts).expect("same source");
            let listed = variables_in_scope_across_suspensions(&cpg, &facts, &lifetimes)
                .expect("the lifetimes come from the same facts");
            // Recompute from the definition, one (suspension, variable) pair
            // at a time.
            let mut expected = Vec::new();
            for (suspension, point) in facts.suspensions().iter().enumerate() {
                for lifetime in lifetimes.lifetimes() {
                    let range = cpg.node(lifetime.declaration).expect("node exists").range;
                    let here: Vec<_> = facts
                        .events()
                        .iter()
                        .filter(|event| {
                            event.body == point.body
                                && event.declaration_start == range.start as usize
                                && event.declaration_end == range.end as usize
                        })
                        .collect();
                    if here.is_empty() {
                        continue;
                    }
                    let scope_end = here
                        .iter()
                        .filter(|event| event.kind != PlaceEventKind::StorageLive)
                        .map(|event| event.end_byte)
                        .max();
                    // The smallest declaration statement around the binding.
                    let statement_end = cpg
                        .nodes()
                        .filter(|node| matches!(node.kind, crate::CpgNodeKind::Variable { .. }))
                        .filter(|node| node.range.start <= range.start && range.end <= node.range.end)
                        .map(|node| (node.range.end - node.range.start, node.range.end as usize))
                        .min()
                        .map_or(range.end as usize, |(_, end)| end);
                    if scope_spans_suspension(
                        statement_end,
                        scope_end,
                        (point.start_byte, point.end_byte),
                    ) {
                        expected.push(ScopeAcrossSuspension {
                            suspension,
                            declaration: lifetime.declaration,
                            needs_drop: here.iter().any(|event| event.kind == PlaceEventKind::Drop),
                        });
                    }
                }
            }
            expected.sort_unstable();
            prop_assert_eq!(listed, expected);
        }

        #[test]
        fn prop_c5_facts_for_other_source_match_nothing(position in 0_usize..SOURCE.len()) {
            let mut edited = SOURCE.as_bytes().to_vec();
            edited[position] = if edited[position] == b' ' { b'\t' } else { b' ' };
            let edited = String::from_utf8(edited).expect("ASCII fixture stays UTF-8");
            let other = graph(&edited);
            prop_assert_eq!(
                join_captures(&other, &facts()).err(),
                Some(JoinRefusal::SourceMismatch)
            );
            prop_assert_eq!(
                join_suspensions(&other, &facts()).err(),
                Some(JoinRefusal::SourceMismatch)
            );
        }
    }

    /// Lifetimes joined from one compilation are not combined with the
    /// suspensions of another.
    #[test]
    fn lifetimes_of_another_compilation_are_refused() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let lifetimes = join_variable_lifetimes(&cpg, &facts).expect("same source");
        assert_eq!(
            variables_in_scope_across_suspensions(
                &cpg,
                &facts.as_another_compilation(),
                &lifetimes
            )
            .err(),
            Some(JoinRefusal::SourceMismatch)
        );
    }
}
