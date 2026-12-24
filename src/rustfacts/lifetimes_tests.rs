//! Property tests extracted from `formal/rocq/RustFactsLifetimes.v` (L0 to
//! L3) and an end-to-end test on a fact file published by the real driver.

use super::*;
use libcpg_rust_fact_wire::events::PlaceEvent;
use proptest::prelude::*;

const SOURCE_BYTES: usize = 64;
const BODIES: usize = 2;

/// Events whose every field may be out of range.
fn arbitrary_event() -> impl Strategy<Value = PlaceEvent> {
    (
        0_u32..4,
        (0_u8..6, 0_u8..3),
        (0_u64..70, 0_u64..70),
        (0_u64..70, 0_u64..70),
    )
        .prop_map(|(body, (kind, cleanup), span, declaration)| PlaceEvent {
            body,
            basic_block: 0,
            position: 0,
            local: 1,
            source_id: 0,
            kind,
            cleanup,
            start_byte: span.0,
            end_byte: span.1,
            declaration_start: declaration.0,
            declaration_end: declaration.1,
        })
}

fn kinds() -> impl Strategy<Value = (PlaceEventKind, bool)> {
    (
        prop::sample::select(vec![
            PlaceEventKind::StorageLive,
            PlaceEventKind::StorageDead,
            PlaceEventKind::Drop,
        ]),
        any::<bool>(),
    )
}

fn empty_lifetime() -> VariableLifetime {
    VariableLifetime {
        declaration: crate::NodeId::new(0),
        storage_live: Vec::new(),
        storage_dead: Vec::new(),
        drops: Vec::new(),
        unwind_drops: Vec::new(),
    }
}

proptest! {
    #[test]
    fn prop_l0_admitted_event_is_typed_and_in_source(event in arbitrary_event()) {
        let expected = (event.body as usize) < BODIES
            && (1..=3).contains(&event.kind)
            && event.cleanup <= 1
            && event.start_byte < event.end_byte
            && event.end_byte <= SOURCE_BYTES as u64
            && event.declaration_start < event.declaration_end
            && event.declaration_end <= SOURCE_BYTES as u64;
        let admitted = admit_place_event(&event, SOURCE_BYTES, BODIES);
        prop_assert_eq!(admitted.is_some(), expected);
        if let Some(fact) = admitted {
            prop_assert_eq!(fact.on_unwind, event.cleanup == 1);
            prop_assert_eq!(fact.kind == PlaceEventKind::Drop, event.kind == 3);
            prop_assert!(fact.end_byte <= SOURCE_BYTES && fact.declaration_end <= SOURCE_BYTES);
        }
    }

    #[test]
    fn prop_l1_each_event_is_grouped_into_exactly_one_list(events in prop::collection::vec(kinds(), 0..12)) {
        let mut lifetime = empty_lifetime();
        for (index, &(kind, on_unwind)) in events.iter().enumerate() {
            let fact = PlaceEventFact {
                body: 0,
                basic_block: 0,
                position: index as u32,
                local: 1,
                kind,
                on_unwind,
                start_byte: 0,
                end_byte: 1,
                declaration_start: 0,
                declaration_end: 1,
            };
            group_event(&mut lifetime, index, &fact);
        }
        prop_assert_eq!(lifetime.event_count(), events.len());
        let count = |wanted: PlaceEventKind, unwind: Option<bool>| {
            events
                .iter()
                .filter(|&&(kind, on_unwind)| kind == wanted && unwind.is_none_or(|flag| flag == on_unwind))
                .count()
        };
        prop_assert_eq!(lifetime.storage_live.len(), count(PlaceEventKind::StorageLive, None));
        prop_assert_eq!(lifetime.storage_dead.len(), count(PlaceEventKind::StorageDead, None));
        prop_assert_eq!(lifetime.drops.len(), count(PlaceEventKind::Drop, Some(false)));
        prop_assert_eq!(lifetime.unwind_drops.len(), count(PlaceEventKind::Drop, Some(true)));
        let mut all: Vec<usize> = [
            &lifetime.storage_live,
            &lifetime.storage_dead,
            &lifetime.drops,
            &lifetime.unwind_drops,
        ]
        .into_iter()
        .flatten()
        .copied()
        .collect();
        all.sort_unstable();
        prop_assert_eq!(all, (0..events.len()).collect::<Vec<_>>());
        prop_assert_eq!(lifetime.needs_drop(), count(PlaceEventKind::Drop, None) > 0);
    }
}

#[cfg(feature = "lang-rust")]
mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::uses_tests::with_parser::{facts, SOURCE};
    use super::*;
    use crate::CodePropertyGraph;

    fn name(cpg: &CodePropertyGraph, node: crate::NodeId) -> &'static str {
        let range = cpg.node(node).expect("node exists").range;
        &SOURCE[range.start as usize..range.end as usize]
    }

    #[test]
    fn real_events_give_each_variable_its_storage_and_drop_points() {
        let cpg = graph(SOURCE);
        let facts = facts();
        let join =
            join_variable_lifetimes(&cpg, &facts).expect("facts describe the graph's source");
        let scoped = SOURCE.find("pub fn scoped").expect("fixture has `scoped`");
        let after = SOURCE
            .find("pub fn captures")
            .expect("fixture has `captures`");
        let in_scoped = |start: usize| scoped < start && start < after;
        let mut observed: Vec<_> = join
            .lifetimes()
            .iter()
            .filter(|lifetime| {
                in_scoped(
                    cpg.node(lifetime.declaration)
                        .expect("node exists")
                        .range
                        .start as usize,
                )
            })
            .map(|lifetime| {
                (
                    name(&cpg, lifetime.declaration),
                    lifetime.storage_live.len(),
                    lifetime.storage_dead.len(),
                    lifetime.drops.len(),
                    lifetime.unwind_drops.len(),
                )
            })
            .collect();
        observed.sort_unstable();
        // `guard` and `inner` own heap data: the compiler drops them, on
        // ordinary paths and while unwinding. `length` is a `usize`.
        assert_eq!(observed.len(), 3);
        let by_name = |wanted: &str| {
            *observed
                .iter()
                .find(|row| row.0 == wanted)
                .expect("variable is matched")
        };
        let (_, live, dead, drops, unwind_drops) = by_name("guard");
        assert!(live == 1 && dead >= 1 && drops >= 1 && unwind_drops >= 1);
        let (_, live, dead, drops, unwind_drops) = by_name("inner");
        assert!(live == 1 && dead >= 1 && drops >= 1 && unwind_drops >= 1);
        let (_, live, dead, drops, unwind_drops) = by_name("length");
        assert!(live == 1 && dead >= 1 && drops == 0 && unwind_drops == 0);

        // The end of `inner`'s storage is the closing brace of its block,
        // before `guard`'s.
        let end_of = |wanted: &str| {
            let lifetime = join
                .lifetimes()
                .iter()
                .find(|lifetime| {
                    name(&cpg, lifetime.declaration) == wanted
                        && in_scoped(
                            cpg.node(lifetime.declaration).expect("node").range.start as usize,
                        )
                })
                .expect("variable is matched");
            lifetime
                .storage_dead
                .iter()
                .map(|&event| facts.events()[event].start_byte)
                .min()
                .expect("storage ends")
        };
        assert!(end_of("inner") < end_of("guard"));
        assert_eq!(&SOURCE[end_of("inner")..=end_of("inner")], "}");

        for lifetime in join.lifetimes() {
            assert_eq!(join.lifetime_of(lifetime.declaration), Some(lifetime));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(8))]

        #[test]
        fn prop_l2_a_lifetime_holds_exactly_the_events_of_its_binding(seed in 0_u8..4) {
            let _ = seed;
            let cpg = graph(SOURCE);
            let facts = facts();
            let join = join_variable_lifetimes(&cpg, &facts).expect("same source");
            let mut attached = 0;
            for lifetime in join.lifetimes() {
                let range = cpg.node(lifetime.declaration).expect("node exists").range;
                let binding = (range.start as usize, range.end as usize);
                let expected = facts
                    .events()
                    .iter()
                    .filter(|event| (event.declaration_start, event.declaration_end) == binding)
                    .count();
                prop_assert_eq!(lifetime.event_count(), expected);
                attached += expected;
            }
            // Every event is attached to one variable or listed as unmatched.
            prop_assert_eq!(attached + join.compiler_only().len(), facts.events().len());
            let mut declarations: Vec<_> = join.lifetimes().iter().map(|l| l.declaration).collect();
            let count = declarations.len();
            declarations.dedup();
            prop_assert_eq!(declarations.len(), count);
        }

        #[test]
        fn prop_l3_events_for_other_source_match_nothing(position in 0_usize..SOURCE.len()) {
            let mut edited = SOURCE.as_bytes().to_vec();
            edited[position] = if edited[position] == b' ' { b'\t' } else { b' ' };
            let edited = String::from_utf8(edited).expect("ASCII fixture stays UTF-8");
            prop_assert_eq!(
                join_variable_lifetimes(&graph(&edited), &facts()).err(),
                Some(JoinRefusal::SourceMismatch)
            );
        }
    }
}
