//! Property tests extracted from `formal/rocq/RustFactsPlaceUse.v` (U0 to
//! U5) and a known-answer test on the pinned compiler.
#![feature(rustc_private)]

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    BuildSpec, PathStep, PinnedCompiler, PlaceEventPredicate, PlaceUsePredicate, SourceSnapshot,
    StructuralOutcome, UseAccess, classify_place_event, classify_place_use, count_candidate,
    prepare_structural, prepare_uses, wire_path,
};
use libcpg_rust_fact_wire::events::{self, EventLimits};
use libcpg_rust_fact_wire::uses::{self, UseLedger, UseLimits};
use libcpg_rust_fact_wire::{Limits, TrustedSource};
use proptest::prelude::*;
use std::fs;

fn accesses() -> impl Strategy<Value = UseAccess> {
    prop::sample::select(vec![
        UseAccess::Copy,
        UseAccess::Move,
        UseAccess::SharedBorrow,
        UseAccess::MutBorrow,
        UseAccess::TwoPhaseMutBorrow,
        UseAccess::Unsupported,
    ])
}

fn predicates() -> impl Strategy<Value = PlaceUsePredicate> {
    (
        accesses(),
        any::<bool>(),
        0_usize..12,
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(access, path_supported, path_len, root_span, span_bounded)| PlaceUsePredicate {
                access,
                path_supported,
                path_len,
                root_span,
                span_bounded,
            },
        )
}

/// The model's access code: 0 for an unsupported access.
fn code(access: UseAccess) -> u8 {
    match access {
        UseAccess::Unsupported => 0,
        UseAccess::Copy => 1,
        UseAccess::Move => 2,
        UseAccess::SharedBorrow => 3,
        UseAccess::MutBorrow => 4,
        UseAccess::TwoPhaseMutBorrow => 5,
    }
}

/// The admission rule of the model, written independently.
fn model(predicate: PlaceUsePredicate) -> Option<u8> {
    let access = code(predicate.access);
    if access == 0 || !predicate.path_supported || predicate.path_len > 8 {
        return None;
    }
    if !predicate.root_span || !predicate.span_bounded {
        return None;
    }
    if access <= 2 && predicate.path_len == 0 {
        return None;
    }
    Some(access)
}

fn event_predicates() -> impl Strategy<Value = PlaceEventPredicate> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(user_variable, whole_local, span_bounded, declaration_bounded)| PlaceEventPredicate {
            user_variable,
            whole_local,
            span_bounded,
            declaration_bounded,
        },
    )
}

fn steps() -> impl Strategy<Value = Vec<PathStep>> {
    prop::collection::vec(
        prop_oneof![
            (0_u32..4).prop_map(PathStep::Field),
            Just(PathStep::Field(0x8000_0000)),
            Just(PathStep::Deref),
            (0_u32..3).prop_map(PathStep::Downcast),
            Just(PathStep::Downcast(0x4000_0000)),
            Just(PathStep::Index),
            Just(PathStep::ConstantIndex),
            Just(PathStep::Subslice),
            Just(PathStep::Other),
        ],
        0..11,
    )
}

proptest! {
    #[test]
    fn prop_u0_classifier_equals_its_rule(predicate in predicates()) {
        prop_assert_eq!(classify_place_use(predicate), model(predicate));
    }

    #[test]
    fn prop_u1_whole_local_transfer_is_never_a_place_use(
        predicate in predicates(),
        moved in any::<bool>(),
    ) {
        let access = if moved { UseAccess::Move } else { UseAccess::Copy };
        let whole_local = PlaceUsePredicate { access, path_len: 0, ..predicate };
        prop_assert_eq!(classify_place_use(whole_local), None);
    }

    #[test]
    fn prop_u2_unsupported_access_never_emits(predicate in predicates()) {
        let unsupported = PlaceUsePredicate { access: UseAccess::Unsupported, ..predicate };
        prop_assert_eq!(classify_place_use(unsupported), None);
    }

    #[test]
    fn prop_u6_an_event_is_emitted_only_for_a_whole_source_variable(predicate in event_predicates()) {
        let expected = predicate.user_variable
            && predicate.whole_local
            && predicate.span_bounded
            && predicate.declaration_bounded;
        prop_assert_eq!(classify_place_event(predicate), expected);
        // Every candidate is counted once, emitted or excluded.
        let ledger = UseLedger { body: 0, visited: 3, emitted: 2, excluded: 1 };
        let counted = count_candidate(ledger, classify_place_event(predicate)).expect("no overflow");
        prop_assert_eq!(counted.visited, 4);
        prop_assert_eq!(counted.emitted + counted.excluded, 4);
        prop_assert_eq!(counted.emitted == 3, expected);
    }

    #[test]
    fn prop_u3_unsupported_or_long_path_never_emits(predicate in predicates(), path in steps()) {
        let (supported, wire) = wire_path(&path);
        let independent = path.iter().all(|step| match step {
            PathStep::Field(index) => *index < 0x8000_0000,
            PathStep::Downcast(variant) => *variant < 0x4000_0000,
            PathStep::Deref | PathStep::Index | PathStep::ConstantIndex | PathStep::Subslice => true,
            PathStep::Other => false,
        });
        prop_assert_eq!(supported, independent);
        prop_assert_eq!(wire.is_some(), independent && path.len() <= 8);
        let observed = PlaceUsePredicate { path_supported: supported, path_len: path.len(), ..predicate };
        if !independent || path.len() > 8 {
            prop_assert_eq!(classify_place_use(observed), None);
        }
        if let Some(slots) = wire {
            for (slot, value) in slots.iter().enumerate() {
                let expected = match path.get(slot) {
                    Some(PathStep::Field(index)) => *index,
                    Some(PathStep::Deref) => 0xFFFF_FFFE,
                    Some(PathStep::Downcast(variant)) => 0x8000_0000 + *variant,
                    Some(PathStep::Index) => 0xFFFF_FFFD,
                    Some(PathStep::ConstantIndex) => 0xFFFF_FFFC,
                    Some(PathStep::Subslice) => 0xFFFF_FFFB,
                    Some(PathStep::Other) => unreachable!("an unsupported step has no wire path"),
                    None => 0xFFFF_FFFF,
                };
                prop_assert_eq!(*value, expected);
            }
        }
    }

    #[test]
    fn prop_u4_every_candidate_is_emitted_or_excluded(outcomes in prop::collection::vec(any::<bool>(), 0..64)) {
        let mut ledger = UseLedger { body: 0, visited: 0, emitted: 0, excluded: 0 };
        for &emitted in &outcomes {
            ledger = count_candidate(ledger, emitted).expect("small counts do not overflow");
            prop_assert_eq!(ledger.visited, ledger.emitted + ledger.excluded);
        }
        prop_assert_eq!(ledger.visited, outcomes.len() as u64);
    }

    #[test]
    fn prop_u5_emitted_count_equals_admitted_candidates(candidates in prop::collection::vec(predicates(), 0..64)) {
        let mut ledger = UseLedger { body: 0, visited: 0, emitted: 0, excluded: 0 };
        for &candidate in &candidates {
            ledger = count_candidate(ledger, classify_place_use(candidate).is_some())
                .expect("small counts do not overflow");
        }
        let admitted = candidates.iter().filter(|candidate| model(**candidate).is_some()).count();
        prop_assert_eq!(ledger.emitted, admitted as u64);
        prop_assert_eq!(ledger.excluded, (candidates.len() - admitted) as u64);
    }
}

#[test]
fn ledger_count_refuses_overflow() {
    let full = UseLedger {
        body: 0,
        visited: u64::MAX,
        emitted: 0,
        excluded: u64::MAX,
    };
    assert_eq!(count_candidate(full, true), None);
    assert_eq!(count_candidate(full, false), None);
}

const FIXTURE: &str = include_str!("fixtures/place_use.rs");

fn compile(
    prepare: fn(SourceSnapshot) -> Result<StructuralOutcome, libcpg_rust_fact_driver::DriverError>,
) -> (Vec<u8>, TrustedSource) {
    let directory = tempfile::tempdir().expect("private fixture");
    let path = directory.path().join("unit.rs");
    fs::write(&path, FIXTURE).expect("write fixture");
    let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT))
        .expect("pinned source");
    let trusted = TrustedSource {
        path_label: snapshot
            .canonical_path()
            .to_str()
            .expect("UTF-8 path")
            .to_owned(),
        bytes: FIXTURE.as_bytes().to_vec(),
    };
    match prepare(snapshot).expect("typed outcome") {
        StructuralOutcome::Candidate(candidate) => (candidate.bytes().to_vec(), trusted),
        StructuralOutcome::Incomplete { reason, .. } => panic!("fixture is incomplete: {reason:?}"),
    }
}

/// What the pinned compiler reports for the fixture, as
/// (function, expression text, access code, path).
#[test]
fn pinned_compiler_reports_field_uses_and_borrows() {
    let (bytes, trusted) = compile(prepare_uses);
    let artifact = events::decode(
        &bytes,
        core::slice::from_ref(&trusted),
        &EventLimits::local_test(),
    )
    .expect("the candidate is a valid place-use file")
    .uses;

    // Name each body by the function whose text contains its rows.
    let function_of = |start: u64| {
        let before = &FIXTURE[..start as usize];
        let at = before.rfind("pub fn ").expect("row lies in a function");
        let name = &before[at + 7..];
        name[..name
            .find('(')
            .expect("function name ends at its parameters")]
            .to_owned()
    };
    let mut observed: Vec<(String, &str, u8, Vec<u32>)> = artifact
        .uses
        .iter()
        .map(|row| {
            (
                function_of(row.start_byte),
                &FIXTURE[row.start_byte as usize..row.end_byte as usize],
                row.access,
                row.path[..usize::from(row.path_len)].to_vec(),
            )
        })
        .collect();
    observed.sort();
    let deref = 0xFFFF_FFFE_u32;
    let row = |function: &str, text: &'static str, access: u8, path: &[u32]| {
        (function.to_owned(), text, access, path.to_vec())
    };
    let mut expected = vec![
        // A Copy of one field, then a Move of another, of the same local.
        row("field_copy_then_reuse", "pair.left", 1, &[0]),
        row("field_copy_then_reuse", "pair.right", 2, &[1]),
        // The receiver of `text.len()` is borrowed shared.
        row("field_copy_then_reuse", "text", 3, &[]),
        // The checked addition reads field 0 of a compiler temporary.
        row(
            "field_copy_then_reuse",
            "count as usize + text.len()",
            2,
            &[0],
        ),
        row("field_move", "pair.right", 2, &[1]),
        row("shared_borrow", "&text", 3, &[]),
        // `view.len()` reborrows through the reference.
        row("shared_borrow", "view", 3, &[deref]),
        row("mutable_borrow", "&mut text", 4, &[]),
        // `slot.push('x')` is a two-phase mutable reborrow.
        row("mutable_borrow", "slot", 5, &[deref]),
        row("mutable_borrow", "text", 3, &[]),
        // `items.push(1)` borrows the receiver mutably in two phases.
        row("receiver", "items", 5, &[]),
        row("receiver", "text", 3, &[]),
        row("receiver", "items", 3, &[]),
        row("receiver", "text.len() + items.len()", 2, &[0]),
        // Pattern bindings read a field of an enum variant.
        row("variant_field", "side", 1, &[0x8000_0000, 0]),
        row("variant_field", "name", 2, &[0x8000_0001, 0]),
        row("variant_field", "name", 3, &[]),
        // `values[position]` copies an element at a run-time index.
        row("indexed", "values[position]", 1, &[0xFFFF_FFFD]),
        // `[first, rest @ ..]` moves an element and a subslice.
        row("slice_pattern", "first", 2, &[0xFFFF_FFFC]),
        row("slice_pattern", "rest", 2, &[0xFFFF_FFFB]),
        row("slice_pattern", "first", 3, &[]),
        row("slice_pattern", "rest", 3, &[]),
        row("slice_pattern", "first.len() + rest.len()", 2, &[0]),
        row("scoped", "inner", 3, &[]),
        // `guard.0.len()` borrows a field of `guard`.
        row("scoped", "guard.0", 3, &[0]),
        row("scoped", "length + guard.0.len()", 2, &[0]),
    ];
    expected.sort();
    assert_eq!(observed, expected);

    // Every ledger closes and nothing in this fixture was excluded.
    assert_eq!(artifact.ledgers.len(), artifact.base.bodies.len());
    for ledger in &artifact.ledgers {
        assert_eq!(ledger.visited, ledger.emitted + ledger.excluded);
        assert_eq!(ledger.excluded, 0);
    }
    assert_eq!(
        artifact
            .ledgers
            .iter()
            .map(|ledger| ledger.emitted)
            .sum::<u64>(),
        26
    );
}

/// What the pinned compiler reports for the storage and drops of the
/// variables of `scoped`, as (variable, event text, kind, on unwind).
#[test]
fn pinned_compiler_reports_storage_and_drop_events() {
    let (bytes, trusted) = compile(prepare_uses);
    let artifact = events::decode(
        &bytes,
        core::slice::from_ref(&trusted),
        &EventLimits::local_test(),
    )
    .expect("the candidate is a valid place-use file");
    let scoped = FIXTURE.find("pub fn scoped").expect("fixture has `scoped`") as u64;
    let mut observed: Vec<_> = artifact
        .events
        .iter()
        .filter(|event| event.declaration_start >= scoped)
        .map(|event| {
            (
                &FIXTURE[event.declaration_start as usize..event.declaration_end as usize],
                event.kind,
                event.cleanup,
                FIXTURE[event.start_byte as usize..event.end_byte as usize]
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(24)
                    .collect::<String>(),
            )
        })
        .collect();
    observed.sort();
    observed.dedup();
    let row = |name: &'static str, kind: u8, cleanup: u8, text: &str| {
        (name, kind, cleanup, text.to_owned())
    };
    let expected = vec![
        // Storage begins at the binding and ends at the closing brace of
        // the variable's scope.
        row("guard", 1, 0, "guard"),
        row("guard", 2, 0, "}"),
        // Before drop elaboration a drop is conditional: `guard` is dropped
        // at the end of scope if `drop(guard)` did not take it first. The
        // same drop appears on the unwind path.
        row("guard", 3, 0, "}"),
        row("guard", 3, 1, "}"),
        row("inner", 1, 0, "inner"),
        row("inner", 2, 0, "}"),
        row("inner", 3, 0, "}"),
        row("inner", 3, 1, "}"),
        // `length` is a `usize`: storage markers, no drop.
        row("length", 1, 0, "length"),
        row("length", 2, 0, "}"),
    ];
    assert_eq!(observed, expected);
    for ledger in &artifact.ledgers {
        assert_eq!(ledger.visited, ledger.emitted + ledger.excluded);
    }
}

#[test]
fn place_use_file_extends_the_site_file_without_changing_it() {
    let (use_bytes, trusted) = compile(prepare_uses);
    let (site_bytes, _) = compile(prepare_structural);
    let extended = events::decode(
        &use_bytes,
        core::slice::from_ref(&trusted),
        &EventLimits::local_test(),
    )
    .expect("valid place-use file")
    .uses;
    // The site file is not a place-use file, and its rows are the base rows.
    assert!(
        uses::decode(
            &site_bytes,
            core::slice::from_ref(&trusted),
            &UseLimits::local_test()
        )
        .is_err()
    );
    // The whole-local transfers of the fixture, as the site profile reports them.
    assert_eq!(extended.base.sites.len(), 9);
    let plain = libcpg_rust_fact_wire::decode(
        &use_bytes,
        core::slice::from_ref(&trusted),
        &EventLimits::local_test().uses.base,
    )
    .expect("a place-use file is a canonical LCPGRF1 file");
    assert_eq!(plain.sites, extended.base.sites);
    let _ = Limits::local_test();
}
