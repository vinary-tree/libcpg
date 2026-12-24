//! Property tests extracted from `formal/rocq/RustFactsCancellation.v`
//! (Y0 to Y4) and end-to-end tests on a fact file published by the real
//! driver.

use super::*;
use crate::NodeId;
use proptest::prelude::*;

const SUSPENSIONS: usize = 4;
const VARIABLES: u32 = 4;
const BODIES: u32 = 3;

fn properties() -> impl Strategy<Value = TypeProperty> {
    prop_oneof![
        Just(TypeProperty::Holds),
        Just(TypeProperty::DoesNotHold),
        Just(TypeProperty::Undecided),
    ]
}

/// Stored `(suspension, variable)` pairs, type facts `(variable, body,
/// answer)`, and the body of each suspension (`None`: no such suspension).
type World = (
    Vec<(usize, u32)>,
    Vec<(u32, u32, TypeProperty)>,
    Vec<Option<u32>>,
);

fn worlds() -> impl Strategy<Value = World> {
    (
        prop::collection::vec((0..SUSPENSIONS, 0..VARIABLES), 0..8),
        prop::collection::vec((0..VARIABLES, 0..BODIES, properties()), 0..8),
        prop::collection::vec(prop::option::of(0..BODIES), SUSPENSIONS),
    )
}

fn rows_of(
    kept: &[(usize, u32)],
    types: &[(u32, u32, TypeProperty)],
    bodies: &[Option<u32>],
) -> Vec<DroppedAtCancellation> {
    let kept: Vec<(usize, NodeId, usize)> = kept
        .iter()
        .enumerate()
        .map(|(stored, &(suspension, variable))| (suspension, NodeId::new(variable), stored))
        .collect();
    cancellation_rows(
        &kept,
        |suspension| bodies.get(suspension).copied().flatten(),
        |declaration| {
            types
                .iter()
                .enumerate()
                .filter(|(_, &(variable, _, _))| NodeId::new(variable) == declaration)
                .map(|(fact, &(_, body, needs_drop))| StoredType {
                    fact,
                    body,
                    needs_drop,
                })
                .collect()
        },
        |suspension| Some(NodeId::new(100 + suspension as u32)),
    )
}

proptest! {
    #[test]
    fn prop_y0_every_row_has_a_stored_fact_and_a_type_fact_in_the_suspending_body(
        (kept, types, bodies) in worlds(),
    ) {
        let rows = rows_of(&kept, &types, &bodies);
        for row in &rows {
            let variable = row.declaration.as_u32();
            prop_assert_eq!(kept[row.stored], (row.suspension, variable));
            let (fact_variable, fact_body, needs_drop) = types[row.local_type];
            prop_assert_eq!(fact_variable, variable);
            prop_assert_eq!(Some(fact_body), bodies[row.suspension]);
            prop_assert_eq!(drop_at_cancellation(needs_drop), Some(row.drop));
            prop_assert_eq!(row.await_node, Some(NodeId::new(100 + row.suspension as u32)));
        }
        // Sorted by suspension and then variable, without repeats.
        prop_assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn prop_y1_a_type_that_needs_no_drop_is_never_listed(needs_drop in properties()) {
        prop_assert_eq!(drop_at_cancellation(TypeProperty::DoesNotHold), None);
        prop_assert_eq!(
            drop_at_cancellation(TypeProperty::Holds),
            Some(DropAtCancellation::Needed)
        );
        prop_assert_eq!(
            drop_at_cancellation(TypeProperty::Undecided),
            Some(DropAtCancellation::Undecided)
        );
        prop_assert_eq!(
            drop_at_cancellation(needs_drop).is_none(),
            needs_drop == TypeProperty::DoesNotHold
        );
    }

    #[test]
    fn prop_y2_without_stored_or_type_facts_nothing_is_listed((kept, types, bodies) in worlds()) {
        prop_assert!(rows_of(&[], &types, &bodies).is_empty());
        prop_assert!(rows_of(&kept, &[], &bodies).is_empty());
        // A suspension the file does not have keeps nothing.
        let none = vec![None; SUSPENSIONS];
        prop_assert!(rows_of(&kept, &types, &none).is_empty());
    }

    #[test]
    fn prop_y3_every_stored_variable_that_may_need_drop_is_listed(
        (kept, types, bodies) in worlds(),
    ) {
        let rows = rows_of(&kept, &types, &bodies);
        for (stored, &(suspension, variable)) in kept.iter().enumerate() {
            for (fact, &(fact_variable, fact_body, needs_drop)) in types.iter().enumerate() {
                let expected = fact_variable == variable
                    && bodies[suspension] == Some(fact_body)
                    && needs_drop != TypeProperty::DoesNotHold;
                let listed = rows.iter().any(|row| row.stored == stored && row.local_type == fact);
                prop_assert_eq!(listed, expected);
            }
        }
    }

    #[test]
    fn prop_y4_another_fact_never_removes_a_row(
        (kept, types, bodies) in worlds(),
        more_kept in (0..SUSPENSIONS, 0..VARIABLES),
        more_type in (0..VARIABLES, 0..BODIES, properties()),
    ) {
        let rows = rows_of(&kept, &types, &bodies);
        let mut longer_kept = kept.clone();
        longer_kept.push(more_kept);
        let with_stored = rows_of(&longer_kept, &types, &bodies);
        let mut longer_types = types.clone();
        longer_types.push(more_type);
        let with_type = rows_of(&kept, &longer_types, &bodies);
        for row in &rows {
            prop_assert!(with_stored.contains(row));
            prop_assert!(with_type.contains(row));
        }
    }
}

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::*;
    use crate::CodePropertyGraph;

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/cancellation.rs";
    const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/cancellation.rs");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/cancellation.use.complete");

    fn facts() -> RustUseFacts {
        let policy = UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test(),
        };
        ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy)
            .expect("the committed cancellation fixture is a valid published file")
    }

    fn name(cpg: &CodePropertyGraph, node: NodeId) -> &'static str {
        let range = cpg.node(node).expect("node exists").range;
        &SOURCE[range.start as usize..range.end as usize]
    }

    /// The index of the suspension that ends on the 1-based `line`.
    fn suspension_on(facts: &RustUseFacts, line: usize) -> usize {
        facts
            .suspensions()
            .iter()
            .position(|point| SOURCE[..point.end_byte].lines().count() == line)
            .expect("the line has an await")
    }

    #[test]
    fn a_cancellation_drops_what_the_suspension_stores_and_not_what_is_merely_in_scope() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let suspensions = join_suspensions(&cpg, &facts).expect("the facts describe this source");
        let stored = join_stored_variables(&cpg, &facts).expect("the facts describe this source");
        let types = join_local_types(&cpg, &facts).expect("the facts describe this source");
        let rows = cancellation_drops(&suspensions, &stored, &types, &facts)
            .expect("the joins are of one compilation");
        let dropped_at = |line: usize| -> Vec<(&str, DropAtCancellation)> {
            let suspension = suspension_on(&facts, line);
            rows.iter()
                .filter(|row| row.suspension == suspension)
                .map(|row| (name(&cpg, row.declaration), row.drop))
                .collect()
        };
        use DropAtCancellation::Needed;
        // `let first = leaf().await;`: `scratch` was dropped before, and
        // `count` has no drop code.
        assert_eq!(dropped_at(15), [("text", Needed), ("guard", Needed)]);
        // `let second = leaf().await;`: `guard` was dropped before.
        assert_eq!(dropped_at(18), [("text", Needed)]);
        // A type parameter may need drop.
        assert_eq!(dropped_at(24), [("value", Needed), ("copy", Needed)]);
        // Only integers are kept: nothing to drop.
        assert_eq!(dropped_at(30), []);
        // Every row names its await expression.
        assert!(rows
            .iter()
            .all(|row| row.await_node.map(|node| name(&cpg, node)) == Some("leaf().await")));

        // The scope-based list, which needs no borrow checking, cannot
        // tell that `scratch` and `guard` were given up before the await.
        let lifetimes =
            join_variable_lifetimes(&cpg, &facts).expect("the facts describe this source");
        let in_scope = variables_in_scope_across_suspensions(&cpg, &facts, &lifetimes)
            .expect("the joins are of one compilation");
        let second = suspension_on(&facts, 18);
        let needing_drop: Vec<&str> = in_scope
            .iter()
            .filter(|row| row.suspension == second && row.needs_drop)
            .map(|row| name(&cpg, row.declaration))
            .collect();
        assert_eq!(needing_drop, ["text", "guard", "scratch"]);
    }

    #[test]
    fn joins_of_another_compilation_are_refused() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let suspensions = join_suspensions(&cpg, &facts).expect("the facts describe this source");
        let stored = join_stored_variables(&cpg, &facts).expect("the facts describe this source");
        let types = join_local_types(&cpg, &facts).expect("the facts describe this source");
        let other = super::super::reconcile_tests::with_parser::facts();
        assert_eq!(
            cancellation_drops(&suspensions, &stored, &types, &other).err(),
            Some(JoinRefusal::SourceMismatch)
        );
    }
}
