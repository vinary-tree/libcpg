//! Property tests extracted from `formal/rocq/RustFactsResolution.v` (D0 to
//! D5) and known-answer tests on the pinned compiler.
#![feature(rustc_private)]

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    Answer, BuildSpec, CallObservation, CallPredicate, Callee, LocalTypePredicate, PinnedCompiler,
    Selection, SourceSnapshot, StructuralOutcome, call_row, candidates_complete, classify_call,
    classify_local_type, prepare_uses,
};
use libcpg_rust_fact_wire::TrustedSource;
use libcpg_rust_fact_wire::events::{self, EventArtifact, EventLimits};
use libcpg_rust_fact_wire::resolution::{
    CALL_BUILTIN, CALL_GENERIC, CALL_INDIRECT, CALL_STATIC, CALL_TRAIT_IMPL, CALL_TRAIT_PROVIDED,
    CALL_UNRESOLVED, CALL_VIRTUAL, DOES_NOT_HOLD, FLAG_CANDIDATES_COMPLETE, FLAG_TARGET_IN_SOURCE,
    FLAG_TRAIT_METHOD, HOLDS, NO_DEFINITION, UNDECIDED, validate_call,
};
use proptest::prelude::*;
use std::fs;
use std::sync::OnceLock;

fn callees() -> impl Strategy<Value = Callee> {
    prop::sample::select(vec![
        Callee::Value,
        Callee::Intrinsic,
        Callee::Function,
        Callee::TraitMethod,
    ])
}

fn selections() -> impl Strategy<Value = Selection> {
    prop::sample::select(vec![
        Selection::NotAsked,
        Selection::Implementation { overrides: true },
        Selection::Implementation { overrides: false },
        Selection::Object,
        Selection::Parameter,
        Selection::Builtin,
        Selection::Failed,
    ])
}

fn answers() -> impl Strategy<Value = Answer> {
    prop::sample::select(vec![Answer::Yes, Answer::No, Answer::Unknown])
}

/// The model's kind for an admitted call.
fn model_kind(callee: Callee, selection: Selection) -> u8 {
    match callee {
        Callee::Value => 7,
        Callee::Intrinsic => 6,
        Callee::Function => 1,
        Callee::TraitMethod => match selection {
            Selection::Implementation { overrides: true } => 2,
            Selection::Implementation { overrides: false } => 3,
            Selection::Object => 4,
            Selection::Parameter => 5,
            Selection::Builtin => 6,
            Selection::NotAsked | Selection::Failed => 8,
        },
    }
}

const DECLARED: [u8; 16] = [0x11; 16];
const IMPLEMENTED: [u8; 16] = [0x22; 16];

proptest! {
    #[test]
    fn prop_d0_a_call_is_excluded_exactly_when_its_span_is_not_admitted(
        span_bounded in any::<bool>(),
        callee in callees(),
        selection in selections(),
    ) {
        let kind = classify_call(CallPredicate { span_bounded, callee, selection });
        prop_assert_eq!(kind.is_none(), !span_bounded);
        if span_bounded {
            prop_assert_eq!(kind, Some(model_kind(callee, selection)));
        }
    }

    #[test]
    fn prop_d1_an_exact_kind_needs_a_function_or_one_selected_impl(
        callee in callees(),
        selection in selections(),
    ) {
        let kind = classify_call(CallPredicate { span_bounded: true, callee, selection })
            .expect("an admitted call is emitted");
        let exact = matches!(kind, CALL_STATIC | CALL_TRAIT_IMPL | CALL_TRAIT_PROVIDED);
        let justified = callee == Callee::Function
            || (callee == Callee::TraitMethod
                && matches!(selection, Selection::Implementation { .. }));
        prop_assert_eq!(exact, justified);
    }

    #[test]
    fn prop_d2_selection_matters_only_for_a_trait_method(
        span_bounded in any::<bool>(),
        callee in callees(),
        first in selections(),
        second in selections(),
    ) {
        let kind = |selection| classify_call(CallPredicate { span_bounded, callee, selection });
        if callee != Callee::TraitMethod {
            prop_assert_eq!(kind(first), kind(second));
        }
    }

    #[test]
    fn prop_d3_candidates_are_complete_only_when_every_definition_is_emitted(
        kind in 0_u8..10,
        visible in 0_usize..6,
        emitted in 0_usize..6,
        truncated in any::<bool>(),
    ) {
        let open = matches!(kind, CALL_VIRTUAL | CALL_GENERIC);
        prop_assert_eq!(
            candidates_complete(kind, visible, emitted, truncated),
            open && !truncated && emitted == visible
        );
        // One definition outside the admitted file withholds the flag.
        if emitted < visible {
            prop_assert!(!candidates_complete(kind, visible, emitted, truncated));
        }
    }

    #[test]
    fn prop_d4_an_undecidable_type_is_reported_as_undecided(
        declaration_bounded in any::<bool>(),
        decidable in any::<bool>(),
        copy in any::<bool>(),
        send in answers(),
        sync in answers(),
        needs_drop in any::<bool>(),
    ) {
        let codes = classify_local_type(LocalTypePredicate {
            declaration_bounded,
            decidable,
            copy,
            send,
            sync,
            needs_drop,
        });
        prop_assert_eq!(codes.is_none(), !declaration_bounded);
        let Some([copy_code, send_code, sync_code, drop_code]) = codes else {
            return Ok(());
        };
        if decidable {
            let code = |holds: bool| if holds { HOLDS } else { DOES_NOT_HOLD };
            let answer = |value: Answer| match value {
                Answer::Yes => HOLDS,
                Answer::No => DOES_NOT_HOLD,
                Answer::Unknown => UNDECIDED,
            };
            prop_assert_eq!(
                [copy_code, send_code, sync_code, drop_code],
                [code(copy), answer(send), answer(sync), code(needs_drop)]
            );
        } else {
            prop_assert_eq!([copy_code, send_code, sync_code, drop_code], [UNDECIDED; 4]);
        }
    }

    #[test]
    fn prop_d5_every_emitted_call_row_obeys_the_rules_of_its_kind(
        callee in callees(),
        selection in selections(),
        in_source in any::<bool>(),
        stray in any::<bool>(),
    ) {
        let kind = classify_call(CallPredicate { span_bounded: true, callee, selection })
            .expect("an admitted call is emitted");
        // The observations a correct scan makes for this callee and selection.
        let declared = if callee == Callee::Value { NO_DEFINITION } else { DECLARED };
        let range = in_source.then_some((40, 44));
        let reached = match (callee, selection) {
            (Callee::Function, _) => Some((DECLARED, range)),
            (Callee::TraitMethod, Selection::Implementation { overrides: true }) => {
                Some((IMPLEMENTED, range))
            }
            (Callee::TraitMethod, Selection::Implementation { overrides: false }) => {
                Some((DECLARED, range))
            }
            _ => None,
        };
        let observation = CallObservation {
            body: 0,
            basic_block: 0,
            kind,
            trait_method: callee == Callee::TraitMethod,
            declared,
            reached,
            call: (8, 20),
        };
        let row = call_row(observation);
        prop_assert!(validate_call(&row, 1, 64).is_ok(), "{row:?}");
        prop_assert_eq!(row.flags & FLAG_TARGET_IN_SOURCE != 0, reached.is_some() && in_source);
        // A reached definition observed for a kind that is not exact is
        // not carried into the row.
        if stray && !row.is_exact() && callee != Callee::Value {
            let row = call_row(CallObservation {
                reached: Some((IMPLEMENTED, Some((40, 44)))),
                ..observation
            });
            prop_assert_eq!(row.resolved, NO_DEFINITION);
            prop_assert!(validate_call(&row, 1, 64).is_ok(), "{row:?}");
        }
    }
}

const FIXTURE: &str = include_str!("fixtures/resolution.rs");

fn compile_source(source: &str) -> (EventArtifact, Vec<u8>) {
    let directory = tempfile::tempdir().expect("private fixture");
    let path = directory.path().join("unit.rs");
    fs::write(&path, source).expect("write fixture");
    let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT))
        .expect("pinned source");
    let trusted = TrustedSource {
        path_label: snapshot
            .canonical_path()
            .to_str()
            .expect("UTF-8 path")
            .to_owned(),
        bytes: source.as_bytes().to_vec(),
    };
    let bytes = match prepare_uses(snapshot).expect("typed outcome") {
        StructuralOutcome::Candidate(candidate) => candidate.bytes().to_vec(),
        StructuralOutcome::Incomplete { reason, .. } => panic!("fixture is incomplete: {reason:?}"),
    };
    let file = events::decode(
        &bytes,
        core::slice::from_ref(&trusted),
        &EventLimits::local_test(),
    )
    .expect("the candidate is a valid place-use file");
    (file, bytes)
}

/// The fixture's rows, compiled once for all tests.
fn fixture() -> &'static EventArtifact {
    static FILE: OnceLock<EventArtifact> = OnceLock::new();
    FILE.get_or_init(|| compile_source(FIXTURE).0)
}

/// The byte offset of `name` at its first occurrence after `marker`.
fn offset_after(source: &str, marker: &str, name: &str) -> u64 {
    let from = source.find(marker).expect("the marker is in the fixture");
    (from
        + source[from..]
            .find(name)
            .expect("the name follows the marker")) as u64
}

const TRAIT: u8 = FLAG_TRAIT_METHOD;
const LOCAL: u8 = FLAG_TARGET_IN_SOURCE;
const COMPLETE: u8 = FLAG_CANDIDATES_COMPLETE;

/// One expected call: its text, kind, flags, the reached definition as
/// `(marker, name)`, and its candidates in the same form.
type Expected = (
    &'static str,
    u8,
    u8,
    Option<(&'static str, &'static str)>,
    &'static [(&'static str, &'static str)],
);

const SQUARE_AREA: (&str, &str) = ("impl Shape for Square", "area");
const CIRCLE_AREA: (&str, &str) = ("impl Shape for Circle", "area");
const CIRCLE_DESCRIBE: (&str, &str) = ("fn area(&self) -> u32 {\n        3 *", "describe");
const PROVIDED_DESCRIBE: (&str, &str) = ("trait Shape", "describe");
const BOTH_AREAS: &[(&str, &str)] = &[SQUARE_AREA, CIRCLE_AREA];

/// Every call of the fixture, in source order.
const CALLS: &[Expected] = &[
    // The provided method calls `area` on `Self`: decided per implementor.
    (
        "self.area()",
        CALL_GENERIC,
        TRAIT | COMPLETE,
        None,
        BOTH_AREAS,
    ),
    // Inside `impl Shape for Circle` the receiver type is known.
    (
        "self.area()",
        CALL_TRAIT_IMPL,
        TRAIT | LOCAL,
        Some(CIRCLE_AREA),
        &[],
    ),
    (
        "double(1)",
        CALL_STATIC,
        LOCAL,
        Some(("fn double", "double")),
        &[],
    ),
    (
        "square.side()",
        CALL_STATIC,
        LOCAL,
        Some(("impl Square", "side")),
        &[],
    ),
    (
        "square.area()",
        CALL_TRAIT_IMPL,
        TRAIT | LOCAL,
        Some(SQUARE_AREA),
        &[],
    ),
    // `Square` does not override `describe`: the trait's body runs.
    (
        "square.describe()",
        CALL_TRAIT_PROVIDED,
        TRAIT | LOCAL,
        Some(PROVIDED_DESCRIBE),
        &[],
    ),
    (
        "circle.describe()",
        CALL_TRAIT_IMPL,
        TRAIT | LOCAL,
        Some(CIRCLE_DESCRIBE),
        &[],
    ),
    (
        "shape.area()",
        CALL_VIRTUAL,
        TRAIT | COMPLETE,
        None,
        BOTH_AREAS,
    ),
    (
        "shape.describe()",
        CALL_VIRTUAL,
        TRAIT | COMPLETE,
        None,
        &[PROVIDED_DESCRIBE, CIRCLE_DESCRIBE],
    ),
    (
        "shape.area()",
        CALL_GENERIC,
        TRAIT | COMPLETE,
        None,
        BOTH_AREAS,
    ),
    ("callback(1)", CALL_INDIRECT, 0, None, &[]),
    // Calling a closure reaches the closure expression.
    (
        "add(pointer)",
        CALL_TRAIT_IMPL,
        TRAIT | LOCAL,
        Some(("let add = ", "|value: u32| value + 1")),
        &[],
    ),
    // A library method: resolved, but not written in this file.
    ("text.len()", CALL_STATIC, 0, None, &[]),
    (
        "leaf()",
        CALL_STATIC,
        LOCAL,
        Some(("async fn leaf", "leaf")),
        &[],
    ),
    // Inside the blanket impl the receiver is a type parameter.
    (
        "self.area()",
        CALL_GENERIC,
        TRAIT | COMPLETE,
        None,
        BOTH_AREAS,
    ),
    // A blanket impl is selected like any other.
    (
        "Square(1).name_length()",
        CALL_TRAIT_IMPL,
        TRAIT | LOCAL,
        Some(("impl<T: Shape> Named for T", "name_length")),
        &[],
    ),
    // Auto-dereferencing `Box<dyn Shape>` ends in a virtual call.
    (
        "boxed.area()",
        CALL_VIRTUAL,
        TRAIT | COMPLETE,
        None,
        BOTH_AREAS,
    ),
    (
        "factory.make()",
        CALL_TRAIT_IMPL,
        TRAIT | LOCAL,
        Some(("impl Maker for Factory", "make")),
        &[],
    ),
    // The associated type `Made` is normalised to `Square`.
    (
        "factory.make().area()",
        CALL_TRAIT_IMPL,
        TRAIT | LOCAL,
        Some(SQUARE_AREA),
        &[],
    ),
    // An overloaded operator is a call of the operator trait's method.
    (
        "(Square(1) + Square(2))",
        CALL_TRAIT_IMPL,
        TRAIT | LOCAL,
        Some(("impl std::ops::Add for Square", "add")),
        &[],
    ),
    (
        "(Square(1) + Square(2)).side()",
        CALL_STATIC,
        LOCAL,
        Some(("impl Square", "side")),
        &[],
    ),
    (
        "hidden()",
        CALL_STATIC,
        LOCAL,
        Some(("fn hidden", "hidden")),
        &[],
    ),
    // The concrete type behind `impl Shape` is not revealed.
    (
        "opaque.area()",
        CALL_GENERIC,
        TRAIT | COMPLETE,
        None,
        BOTH_AREAS,
    ),
    (
        "maker.make()",
        CALL_GENERIC,
        TRAIT | COMPLETE,
        None,
        &[("impl Maker for Factory", "make")],
    ),
    (
        "maker.make().area()",
        CALL_GENERIC,
        TRAIT | COMPLETE,
        None,
        BOTH_AREAS,
    ),
    // `Fn` and `Clone` have implementations outside this file: no
    // candidate is listed and the list is not flagged complete.
    ("function(argument.area())", CALL_GENERIC, TRAIT, None, &[]),
    (
        "argument.area()",
        CALL_GENERIC,
        TRAIT | COMPLETE,
        None,
        BOTH_AREAS,
    ),
    ("value.clone()", CALL_GENERIC, TRAIT, None, &[]),
    (
        "open(&Square(2))",
        CALL_STATIC,
        LOCAL,
        Some(("fn open", "open")),
        &[],
    ),
    (
        "generic(&Circle(1))",
        CALL_STATIC,
        LOCAL,
        Some(("fn generic", "generic")),
        &[],
    ),
    (
        "made_by(&Factory)",
        CALL_STATIC,
        LOCAL,
        Some(("fn made_by", "made_by")),
        &[],
    ),
    (
        "formatted(total)",
        CALL_STATIC,
        LOCAL,
        Some(("fn formatted", "formatted")),
        &[],
    ),
    ("formatted(total).len()", CALL_STATIC, 0, None, &[]),
    (
        "applied(double, Square(5))",
        CALL_STATIC,
        LOCAL,
        Some(("fn applied", "applied")),
        &[],
    ),
    (
        "cloned(&length)",
        CALL_STATIC,
        LOCAL,
        Some(("fn cloned", "cloned")),
        &[],
    ),
    // A library trait method: the impl is selected, its text is elsewhere.
    ("Rc::clone(&shared)", CALL_TRAIT_IMPL, TRAIT, None, &[]),
    (
        "leaf()",
        CALL_STATIC,
        LOCAL,
        Some(("async fn leaf", "leaf")),
        &[],
    ),
    // Dereferencing an `Rc` calls `Deref::deref`: a call with no call
    // syntax.
    ("*kept", CALL_TRAIT_IMPL, TRAIT, None, &[]),
];

#[test]
fn pinned_compiler_resolves_every_call_of_the_fixture() {
    let file = fixture();
    let rows = &file.resolution;
    let mut calls: Vec<_> = rows.calls.iter().collect();
    calls.sort_unstable_by_key(|call| (call.call_start, call.call_end));
    let text = |start: u64, end: u64| &FIXTURE[start as usize..end as usize];
    let observed: Vec<&str> = calls
        .iter()
        .map(|call| text(call.call_start, call.call_end))
        .collect();
    let expected: Vec<&str> = CALLS.iter().map(|row| row.0).collect();
    assert_eq!(observed, expected);
    for (call, (source, kind, flags, target, candidates)) in calls.iter().zip(CALLS) {
        assert_eq!((call.kind, call.flags), (*kind, *flags), "{source}");
        match target {
            Some((marker, name)) => {
                let start = offset_after(FIXTURE, marker, name);
                assert_eq!(
                    (call.target_start, call.target_end),
                    (start, start + name.len() as u64),
                    "{source}"
                );
                assert_ne!(call.resolved, NO_DEFINITION, "{source}");
            }
            None => assert_eq!((call.target_start, call.target_end), (0, 0), "{source}"),
        }
        let listed: Vec<u64> = rows
            .candidates
            .iter()
            .filter(|candidate| (candidate.body, candidate.basic_block) == call.key())
            .map(|candidate| candidate.target_start)
            .collect();
        let mut wanted: Vec<u64> = candidates
            .iter()
            .map(|(marker, name)| offset_after(FIXTURE, marker, name))
            .collect();
        wanted.sort_unstable();
        assert_eq!(listed, wanted, "{source}");
    }
    // One definition, one hash: both calls of `Square::area` agree, and the
    // provided `describe` is the definition named at its calls.
    let reached = |source: &str| {
        calls
            .iter()
            .find(|call| text(call.call_start, call.call_end) == source)
            .expect("the call is in the fixture")
    };
    assert_eq!(
        reached("square.area()").resolved,
        reached("factory.make().area()").resolved
    );
    let provided = reached("square.describe()");
    assert_eq!(provided.resolved, provided.declared);
    let overridden = reached("circle.describe()");
    assert_eq!(overridden.declared, provided.declared);
    assert_ne!(overridden.resolved, overridden.declared);
    // The library method is resolved although its text is elsewhere.
    assert_ne!(reached("text.len()").resolved, NO_DEFINITION);
    assert!(
        !calls
            .iter()
            .any(|call| call.kind == CALL_BUILTIN || call.kind == CALL_UNRESOLVED)
    );
}

/// Expected type facts as (function, variable, [Copy, Send, Sync, needs
/// dropping]).
const TYPES: &[(&str, &str, [u8; 4])] = &[
    ("fn kinds", "count", [HOLDS, HOLDS, HOLDS, DOES_NOT_HOLD]),
    ("fn kinds", "text", [DOES_NOT_HOLD, HOLDS, HOLDS, HOLDS]),
    // `Rc` is neither `Send` nor `Sync`.
    (
        "fn kinds",
        "shared",
        [DOES_NOT_HOLD, DOES_NOT_HOLD, DOES_NOT_HOLD, HOLDS],
    ),
    // `Cell` is `Send` but not `Sync`, and owns nothing to drop.
    (
        "fn kinds",
        "cell",
        [DOES_NOT_HOLD, HOLDS, DOES_NOT_HOLD, DOES_NOT_HOLD],
    ),
    // Nothing is known about an unbounded type parameter.
    (
        "fn kinds",
        "generic",
        [DOES_NOT_HOLD, DOES_NOT_HOLD, DOES_NOT_HOLD, HOLDS],
    ),
    // An `impl Trait` value and an async future are undecided.
    ("async fn pending", "future", [UNDECIDED; 4]),
    ("fn indirect", "opaque", [UNDECIDED; 4]),
    // A trait object reference is `Copy` but not `Send`.
    (
        "fn open",
        "shape",
        [HOLDS, DOES_NOT_HOLD, DOES_NOT_HOLD, DOES_NOT_HOLD],
    ),
    (
        "fn indirect",
        "boxed",
        [DOES_NOT_HOLD, DOES_NOT_HOLD, DOES_NOT_HOLD, HOLDS],
    ),
    // A recursive type and a type with a destructor need dropping.
    ("fn indirect", "list", [DOES_NOT_HOLD, HOLDS, HOLDS, HOLDS]),
    ("fn indirect", "guard", [DOES_NOT_HOLD, HOLDS, HOLDS, HOLDS]),
    (
        "fn indirect",
        "factory",
        [DOES_NOT_HOLD, HOLDS, HOLDS, DOES_NOT_HOLD],
    ),
    // A closure that captures nothing, and a function pointer.
    ("fn values", "add", [HOLDS, HOLDS, HOLDS, DOES_NOT_HOLD]),
    (
        "fn values",
        "callback",
        [HOLDS, HOLDS, HOLDS, DOES_NOT_HOLD],
    ),
    (
        "fn cloned",
        "value",
        [HOLDS, DOES_NOT_HOLD, DOES_NOT_HOLD, DOES_NOT_HOLD],
    ),
    (
        "async fn holds_shared",
        "kept",
        [DOES_NOT_HOLD, DOES_NOT_HOLD, DOES_NOT_HOLD, HOLDS],
    ),
    (
        "async fn holds_shared",
        "value",
        [HOLDS, HOLDS, HOLDS, DOES_NOT_HOLD],
    ),
];

#[test]
fn pinned_compiler_reports_the_marker_traits_of_variables() {
    let file = fixture();
    let locals = &file.resolution.local_types;
    for (function, variable, codes) in TYPES {
        let from = FIXTURE
            .find(function)
            .expect("the function is in the fixture") as u64;
        let row = locals
            .iter()
            .filter(|row| row.declaration_start >= from)
            .filter(|row| {
                &FIXTURE[row.declaration_start as usize..row.declaration_end as usize] == *variable
            })
            .min_by_key(|row| row.declaration_start)
            .unwrap_or_else(|| panic!("{function}: {variable} has a type row"));
        assert_eq!(
            [row.copy, row.send, row.sync, row.needs_drop],
            *codes,
            "{function}: {variable}"
        );
    }
    // No row claims a `Copy` type that needs dropping.
    assert!(
        !locals
            .iter()
            .any(|row| row.copy == HOLDS && row.needs_drop == HOLDS)
    );
}

#[test]
fn every_call_and_variable_is_counted_once() {
    let file = fixture();
    let rows = &file.resolution;
    assert_eq!(rows.ledgers.len(), file.uses.base.bodies.len());
    let emitted: u64 = rows.ledgers.iter().map(|ledger| ledger.emitted).sum();
    let excluded: u64 = rows.ledgers.iter().map(|ledger| ledger.excluded).sum();
    assert_eq!(emitted as usize, rows.calls.len() + rows.local_types.len());
    assert_eq!(rows.calls.len(), CALLS.len());
    // Calls produced by `format!` and by the `await` desugaring are
    // counted, not emitted.
    assert!(excluded >= 6, "excluded {excluded}");
    assert!(!rows.calls.iter().any(|call| {
        FIXTURE[call.call_start as usize..call.call_end as usize].contains("format!")
    }));
}

#[test]
fn the_scan_is_deterministic() {
    // A second compilation, in another temporary directory, reports the
    // same rows.
    let (again, _) = compile_source(FIXTURE);
    assert_eq!(again.resolution, fixture().resolution);
}
