//! Property tests extracted from `formal/rocq/RustFactsLocks.v` (R0 to
//! R4), and what the pinned compiler reports for the locks fixture.

#![feature(rustc_private)]

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    BuildSpec, Holder, LockMethod, LockObservation, LockPredicate, Origin, PinnedCompiler,
    Resource, SourceSnapshot, StructuralOutcome, TRACE_CAP, classify_lock, lock_row, prepare_uses,
    trace_guard, trace_resource,
};
use libcpg_rust_fact_wire::TrustedSource;
use libcpg_rust_fact_wire::events::{self, EventArtifact, EventLimits};
use libcpg_rust_fact_wire::locks::{
    LOCK_EXCLUSIVE, LOCK_SHARED, LockAcquisition, PRIMITIVE_MUTEX, PRIMITIVE_RWLOCK,
    RESOURCE_FIELD, RESOURCE_STATIC, RESOURCE_UNTRACED, validate_lock,
};
use libcpg_rust_fact_wire::resolution::NO_DEFINITION;
use proptest::prelude::*;
use std::fs;
use std::sync::OnceLock;

const FIXTURE: &str = include_str!("fixtures/locks.rs");

fn methods() -> impl Strategy<Value = LockMethod> {
    prop::sample::select(vec![
        LockMethod::Lock,
        LockMethod::Read,
        LockMethod::Write,
        LockMethod::Other,
    ])
}

/// The origin of each of a few locals. Resources are small numbers.
fn origins() -> impl Strategy<Value = Vec<Origin<u8>>> {
    prop::collection::vec(
        prop_oneof![
            6 => (0_u32..14).prop_map(Origin::Alias),
            1 => (0_u8..4).prop_map(Origin::Static),
            1 => (0_u8..4).prop_map(Origin::Field),
            1 => Just(Origin::Opaque),
        ],
        1..14,
    )
}

fn holders() -> impl Strategy<Value = Vec<Holder>> {
    prop::collection::vec(
        prop_oneof![
            6 => (0_u32..14).prop_map(Holder::MovedTo),
            1 => Just(Holder::Variable),
            1 => Just(Holder::Temporary),
        ],
        1..14,
    )
}

fn optional_ranges() -> impl Strategy<Value = Option<(u64, u64)>> {
    prop::option::of((0_u64..64, 0_u64..65))
}

proptest! {
    #[test]
    fn prop_r0_an_acquisition_is_emitted_exactly_when_it_waits_for_the_lock_in_user_text(
        span_bounded in any::<bool>(),
        primitive in 0_u8..4,
        method in methods(),
    ) {
        let expected = match (span_bounded, primitive, method) {
            (true, PRIMITIVE_MUTEX, LockMethod::Lock) => Some(LOCK_EXCLUSIVE),
            (true, PRIMITIVE_RWLOCK, LockMethod::Write) => Some(LOCK_EXCLUSIVE),
            (true, PRIMITIVE_RWLOCK, LockMethod::Read) => Some(LOCK_SHARED),
            _ => None,
        };
        prop_assert_eq!(classify_lock(LockPredicate { span_bounded, primitive, method }), expected);
    }

    #[test]
    fn prop_r1_a_named_lock_ends_a_chain_of_aliases_from_the_receiver(
        table in origins(),
        start in 0_u32..14,
    ) {
        let origin = |local: u32| table.get(local as usize).copied().unwrap_or(Origin::Opaque);
        // Walk the chain independently, recording each local looked at.
        let mut chain = vec![start];
        while let Origin::Alias(next) = origin(*chain.last().expect("non-empty")) {
            if chain.len() == TRACE_CAP {
                break;
            }
            chain.push(next);
        }
        let end = origin(*chain.last().expect("non-empty"));
        let traced = trace_resource(start, origin);
        match traced {
            Resource::Static(resource) => prop_assert_eq!(end, Origin::Static(resource)),
            Resource::Field(resource) => prop_assert_eq!(end, Origin::Field(resource)),
            Resource::Untraced => prop_assert!(matches!(end, Origin::Opaque | Origin::Alias(_))),
        }
        // Every local before the end is an alias of the next one.
        for pair in chain.windows(2) {
            prop_assert_eq!(origin(pair[0]), Origin::Alias(pair[1]));
        }
    }

    #[test]
    fn prop_r2_a_chain_longer_than_the_cap_is_untraced(length in 0_usize..20, named in any::<bool>()) {
        // Local `i` aliases `i + 1`; local `length` is the lock.
        let origin = |local: u32| match (local as usize).cmp(&length) {
            core::cmp::Ordering::Less => Origin::Alias(local + 1),
            _ if named => Origin::Static(7_u8),
            _ => Origin::Field(7_u8),
        };
        let traced = trace_resource(0, origin);
        if length < TRACE_CAP {
            prop_assert_eq!(traced, if named { Resource::Static(7) } else { Resource::Field(7) });
        } else {
            prop_assert_eq!(traced, Resource::Untraced);
        }
        // A cycle of aliases names nothing.
        let cycle = |local: u32| Origin::<u8>::Alias((local + 1) % (length as u32 + 1));
        prop_assert_eq!(trace_resource(0, cycle), Resource::Untraced);
    }

    #[test]
    fn prop_r3_the_guard_variable_is_the_first_variable_the_guard_is_moved_into(
        table in holders(),
        start in 0_u32..14,
    ) {
        let holder = |local: u32| table.get(local as usize).copied().unwrap_or(Holder::Temporary);
        let mut chain = vec![start];
        while let Holder::MovedTo(next) = holder(*chain.last().expect("non-empty")) {
            if chain.len() == TRACE_CAP {
                break;
            }
            chain.push(next);
        }
        let last = *chain.last().expect("non-empty");
        match trace_guard(start, holder) {
            Some(variable) => {
                prop_assert_eq!(variable, last);
                prop_assert_eq!(holder(variable), Holder::Variable);
            }
            None => prop_assert_ne!(holder(last), Holder::Variable),
        }
        // No local before the last one is a variable.
        for local in &chain[..chain.len() - 1] {
            prop_assert_ne!(holder(*local), Holder::Variable);
        }
    }

    #[test]
    fn prop_r4_every_emitted_row_obeys_the_wire_rules(
        ids in (0_u32..2, 0_u32..9),
        shape in prop::sample::select(vec![
            (PRIMITIVE_MUTEX, LockMethod::Lock),
            (PRIMITIVE_RWLOCK, LockMethod::Read),
            (PRIMITIVE_RWLOCK, LockMethod::Write),
        ]),
        kind in 0_u8..3,
        hash in prop_oneof![Just([0_u8; 16]), any::<[u8; 16]>()],
        declared in optional_ranges(),
        call in (0_u64..63).prop_flat_map(|start| (Just(start), start + 1..65)),
        guard in optional_ranges(),
    ) {
        let mode = classify_lock(LockPredicate { span_bounded: true, primitive: shape.0, method: shape.1 })
            .expect("the three acquiring methods are emitted");
        let resource = match kind {
            0 => Resource::Static((hash, declared)),
            1 => Resource::Field((hash, declared)),
            _ => Resource::Untraced,
        };
        let row = lock_row(LockObservation {
            body: ids.0,
            basic_block: ids.1,
            primitive: shape.0,
            mode,
            resource,
            call,
            guard,
        });
        prop_assert_eq!(validate_lock(&row, 2, 64), Ok(()));
        let named = kind < 2 && hash != NO_DEFINITION;
        prop_assert_eq!(row.is_traced(), named);
        prop_assert_eq!(row.resource, if named { hash } else { NO_DEFINITION });
        let non_empty = |range: Option<(u64, u64)>| range.filter(|(start, end)| start < end);
        prop_assert_eq!(row.resource_range(), if named { non_empty(declared) } else { None });
        prop_assert_eq!(row.guard_range(), non_empty(guard));
        prop_assert_eq!((row.call_start, row.call_end), call);
    }
}

fn compile_source(source: &str) -> Result<EventArtifact, String> {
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
    let bytes = match prepare_uses(snapshot) {
        Ok(StructuralOutcome::Candidate(candidate)) => candidate.bytes().to_vec(),
        Ok(StructuralOutcome::Incomplete { reason, .. }) => {
            return Err(format!("incomplete: {reason:?}"));
        }
        Err(error) => return Err(format!("refused: {error:?}")),
    };
    Ok(events::decode(
        &bytes,
        core::slice::from_ref(&trusted),
        &EventLimits::local_test(),
    )
    .expect("the candidate is a valid place-use file"))
}

fn fixture() -> &'static EventArtifact {
    static FILE: OnceLock<EventArtifact> = OnceLock::new();
    FILE.get_or_init(|| compile_source(FIXTURE).expect("the fixture compiles"))
}

fn text(range: Option<(u64, u64)>) -> &'static str {
    range.map_or("-", |(start, end)| &FIXTURE[start as usize..end as usize])
}

/// The function a byte of the fixture is in: the name after the last `fn`
/// before it.
fn function_at(byte: u64) -> &'static str {
    let before = &FIXTURE[..byte as usize];
    let start = before.rfind("fn ").expect("the byte is inside a function") + 3;
    let length = FIXTURE[start..].find('(').expect("a parameter list");
    &FIXTURE[start..start + length]
}

/// (function, call, primitive, mode, resource kind, lock, guard).
type Described = (
    &'static str,
    &'static str,
    u8,
    u8,
    u8,
    &'static str,
    &'static str,
);

fn described(row: &LockAcquisition) -> Described {
    (
        function_at(row.call_start),
        text(Some((row.call_start, row.call_end))),
        row.primitive,
        row.mode,
        row.resource_kind,
        text(row.resource_range()),
        text(row.guard_range()),
    )
}

#[test]
fn the_compiler_reports_every_acquisition_of_the_fixture() {
    const MUTEX: u8 = PRIMITIVE_MUTEX;
    const RWLOCK: u8 = PRIMITIVE_RWLOCK;
    const EXCLUSIVE: u8 = LOCK_EXCLUSIVE;
    const SHARED: u8 = LOCK_SHARED;
    const STATIC: u8 = RESOURCE_STATIC;
    const FIELD: u8 = RESOURCE_FIELD;
    let expected: Vec<Described> = vec![
        (
            "left_then_right",
            "LEFT.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "LEFT",
            "left",
        ),
        (
            "left_then_right",
            "RIGHT.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "RIGHT",
            "right",
        ),
        (
            "right_then_left",
            "RIGHT.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "RIGHT",
            "right",
        ),
        (
            "right_then_left",
            "LEFT.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "LEFT",
            "left",
        ),
        (
            "deposit",
            "self.balance.lock()",
            MUTEX,
            EXCLUSIVE,
            FIELD,
            "balance",
            "balance",
        ),
        (
            "deposit",
            "self.history.lock()",
            MUTEX,
            EXCLUSIVE,
            FIELD,
            "history",
            "history",
        ),
        (
            "audit",
            "self.history.lock()",
            MUTEX,
            EXCLUSIVE,
            FIELD,
            "history",
            "history",
        ),
        (
            "audit",
            "self.balance.lock()",
            MUTEX,
            EXCLUSIVE,
            FIELD,
            "balance",
            "balance",
        ),
        (
            "table_then_index",
            "TABLE.read()",
            RWLOCK,
            SHARED,
            STATIC,
            "TABLE",
            "table",
        ),
        (
            "table_then_index",
            "INDEX.read()",
            RWLOCK,
            SHARED,
            STATIC,
            "INDEX",
            "index",
        ),
        (
            "index_then_table",
            "INDEX.read()",
            RWLOCK,
            SHARED,
            STATIC,
            "INDEX",
            "index",
        ),
        (
            "index_then_table",
            "TABLE.read()",
            RWLOCK,
            SHARED,
            STATIC,
            "TABLE",
            "table",
        ),
        (
            "first_released_then_second",
            "FIRST.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "FIRST",
            "first",
        ),
        (
            "first_released_then_second",
            "SECOND.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "SECOND",
            "second",
        ),
        (
            "second_then_first",
            "SECOND.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "SECOND",
            "second",
        ),
        (
            "second_then_first",
            "FIRST.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "FIRST",
            "first",
        ),
        (
            "bump_left",
            "LEFT.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "LEFT",
            "-",
        ),
        (
            "reset_table",
            "TABLE.write()",
            RWLOCK,
            EXCLUSIVE,
            STATIC,
            "TABLE",
            "table",
        ),
        (
            "through_parameter",
            "lock.lock()",
            MUTEX,
            EXCLUSIVE,
            RESOURCE_UNTRACED,
            "-",
            "value",
        ),
        (
            "held_across_await",
            "LEFT.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "LEFT",
            "left",
        ),
        (
            "released_before_await",
            "LEFT.lock()",
            MUTEX,
            EXCLUSIVE,
            STATIC,
            "LEFT",
            "left",
        ),
    ];
    let mut rows: Vec<&LockAcquisition> = fixture().locks.acquisitions.iter().collect();
    rows.sort_unstable_by_key(|row| row.call_start);
    let found: Vec<Described> = rows.into_iter().map(described).collect();
    assert_eq!(found, expected);
}

#[test]
fn a_lock_has_one_name_wherever_it_is_taken() {
    let locks = &fixture().locks;
    let named = |name: &str| -> Vec<[u8; 16]> {
        let mut hashes: Vec<[u8; 16]> = locks
            .acquisitions
            .iter()
            .filter(|row| text(row.resource_range()) == name)
            .map(|row| row.resource)
            .collect();
        hashes.sort_unstable();
        hashes.dedup();
        hashes
    };
    let names = [
        "LEFT", "RIGHT", "TABLE", "INDEX", "FIRST", "SECOND", "balance", "history",
    ];
    let mut all = Vec::new();
    for name in names {
        let hashes = named(name);
        assert_eq!(hashes.len(), 1, "{name}");
        all.push(hashes[0]);
    }
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), names.len(), "distinct locks have distinct names");
    // The declaration range is where the lock is declared, not where it is used.
    let left = locks
        .acquisitions
        .iter()
        .find(|row| text(row.resource_range()) == "LEFT")
        .expect("LEFT is taken");
    let declared = FIXTURE.find("static LEFT").expect("declared") as u64 + 7;
    assert_eq!(left.resource_start, declared);
}

#[test]
fn every_candidate_is_counted_and_a_method_named_lock_is_not_one() {
    let file = fixture();
    assert!(file.locks.reported());
    assert_eq!(file.locks.ledgers.len(), file.uses.base.bodies.len());
    let visited: u64 = file.locks.ledgers.iter().map(|ledger| ledger.visited).sum();
    let excluded: u64 = file
        .locks
        .ledgers
        .iter()
        .map(|ledger| ledger.excluded)
        .sum();
    // `try_lock` is the one candidate that is not emitted.
    assert_eq!(excluded, 1);
    assert_eq!(visited, file.locks.acquisitions.len() as u64 + 1);
    // `door.lock()` resolves to `Door::lock`: no row and no candidate.
    assert!(
        file.locks
            .acquisitions
            .iter()
            .all(|row| function_at(row.call_start) != "close")
    );
    // Each row sits on the block of a call the resolution rows also report.
    for row in &file.locks.acquisitions {
        let call = file
            .resolution
            .calls
            .iter()
            .find(|call| (call.body, call.basic_block) == row.key())
            .expect("an acquisition is a resolved call");
        assert_eq!(
            (call.call_start, call.call_end),
            (row.call_start, row.call_end)
        );
    }
}

#[test]
fn a_file_with_no_lock_reports_empty_ledgers() {
    let file = compile_source("pub fn add(left: u32, right: u32) -> u32 {\n    left + right\n}\n")
        .expect("the source compiles");
    assert!(file.locks.reported());
    assert!(file.locks.acquisitions.is_empty());
    assert!(file.locks.ledgers.iter().all(|ledger| ledger.visited == 0));
}
