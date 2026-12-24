//! Property tests extracted from `formal/rocq/RustFactsLockOrder.v` (O0 to
//! O6) and end-to-end tests on a fact file published by the real driver.

use super::tests::fixture_policy;
use super::*;
use crate::{
    communication_deadlocks, lock_order_deadlocks, CodePropertyGraph, CpgBuilder,
    DeadlockFindingKind, DeadlockWitness, Language, LockEvidence, LockMode, LockStep, NodeId,
    SourceRange, TreeSitterCpgBuilder,
};
use libcpg_rust_fact_wire::locks::{validate_lock, LockAcquisition};
use proptest::prelude::*;

const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/locks.rs";
const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/locks.rs");
const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/locks.use.complete");

fn facts() -> RustUseFacts {
    let policy = UseIngestPolicy {
        expected_worker_sha256: fixture_policy().expected_worker_sha256,
        limits: UseWireLimits::local_test(),
    };
    ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy).expect("the fixture is valid")
}

fn graph(source: &str) -> CodePropertyGraph {
    TreeSitterCpgBuilder::new()
        .build(source, Language::Rust)
        .expect("the source parses")
        .with_source_code(source)
}

struct Fixture {
    cpg: CodePropertyGraph,
    facts: RustUseFacts,
    locks: LockJoin,
    calls: ResolutionJoin,
}

fn fixture() -> Fixture {
    let cpg = graph(SOURCE);
    let facts = facts();
    let locks = join_lock_acquisitions(&cpg, &facts).expect("the facts describe this source");
    let calls = join_call_resolutions(&cpg, &facts).expect("the facts describe this source");
    Fixture {
        cpg,
        facts,
        locks,
        calls,
    }
}

impl Fixture {
    /// The first line of a node's text.
    fn text(&self, node: NodeId) -> &'static str {
        let range = self.cpg.node(node).expect("a node of the graph").range;
        SOURCE[range.start as usize..range.end as usize]
            .lines()
            .next()
            .expect("a node has text")
    }

    /// The name of the function a node is: the text between `fn ` and `(`.
    fn name(&self, function: NodeId) -> &'static str {
        let line = self.text(function);
        let start = line.find("fn ").expect("a function") + 3;
        &line[start..start + line[start..].find('(').expect("parameters")]
    }

    /// The steps of the function `name`, written out.
    fn steps(&self, evidence: &LockEvidence, name: &str) -> Vec<String> {
        let process = evidence
            .processes()
            .find(|process| self.name(*process) == name)
            .unwrap_or_else(|| panic!("{name} has steps"));
        evidence
            .steps(process)
            .iter()
            .map(|step| match step {
                LockStep::Acquire { resource, mode, .. } => {
                    format!("acquire {} {mode:?}", self.text(*resource))
                }
                LockStep::Release { resource } => {
                    format!("release {}", resource.map_or("?", |lock| self.text(lock)))
                }
                LockStep::Call { callee, .. } => format!("call {}", self.name(*callee)),
            })
            .collect()
    }
}

#[test]
fn every_acquisition_is_attached_to_its_call_function_lock_and_guard() {
    let found = fixture();
    assert!(found.facts.locks_reported());
    assert!(found.locks.reported());
    assert!(found.locks.compiler_only().is_empty());
    let mut attached: Vec<(usize, [&str; 4])> = found
        .locks
        .matched()
        .iter()
        .map(|site| {
            (
                found.facts.lock_acquisitions()[site.fact].call_start,
                [
                    found.name(site.process),
                    found.text(site.call),
                    site.resource.map_or("-", |lock| found.text(lock)),
                    site.guard.map_or("-", |guard| found.text(guard)),
                ],
            )
        })
        .collect();
    attached.sort_unstable();
    let attached: Vec<[&str; 4]> = attached.into_iter().map(|(_, row)| row).collect();
    assert_eq!(
        attached,
        [
            ["left_then_right", "LEFT.lock()", "LEFT", "left"],
            ["left_then_right", "RIGHT.lock()", "RIGHT", "right"],
            ["right_then_left", "RIGHT.lock()", "RIGHT", "right"],
            ["right_then_left", "LEFT.lock()", "LEFT", "left"],
            ["deposit", "self.balance.lock()", "balance", "balance"],
            ["deposit", "self.history.lock()", "history", "history"],
            ["audit", "self.history.lock()", "history", "history"],
            ["audit", "self.balance.lock()", "balance", "balance"],
            ["table_then_index", "TABLE.read()", "TABLE", "table"],
            ["table_then_index", "INDEX.read()", "INDEX", "index"],
            ["index_then_table", "INDEX.read()", "INDEX", "index"],
            ["index_then_table", "TABLE.read()", "TABLE", "table"],
            [
                "first_released_then_second",
                "FIRST.lock()",
                "FIRST",
                "first"
            ],
            [
                "first_released_then_second",
                "SECOND.lock()",
                "SECOND",
                "second"
            ],
            ["second_then_first", "SECOND.lock()", "SECOND", "second"],
            ["second_then_first", "FIRST.lock()", "FIRST", "first"],
            ["bump_left", "LEFT.lock()", "LEFT", "-"],
            ["reset_table", "TABLE.write()", "TABLE", "table"],
            ["through_parameter", "lock.lock()", "-", "value"],
            ["held_across_await", "LEFT.lock()", "LEFT", "left"],
            ["released_before_await", "LEFT.lock()", "LEFT", "left"],
        ]
    );
    // The same lock is the same node wherever it is taken, and the field
    // of the declaration is not the variable that happens to share its name.
    let lock_nodes = |name: &str| -> Vec<NodeId> {
        let mut nodes: Vec<NodeId> = found
            .locks
            .matched()
            .iter()
            .filter_map(|site| site.resource)
            .filter(|lock| found.text(*lock) == name)
            .collect();
        nodes.sort_unstable();
        nodes.dedup();
        nodes
    };
    for name in [
        "LEFT", "RIGHT", "TABLE", "INDEX", "FIRST", "SECOND", "balance", "history",
    ] {
        assert_eq!(lock_nodes(name).len(), 1, "{name}");
    }
    let field = lock_nodes("balance")[0];
    let declared = SOURCE.find("    balance: Mutex").expect("the field") + 4;
    assert_eq!(
        found.cpg.node(field).expect("node").range.start as usize,
        declared
    );
    assert_eq!(found.locks.site_at(field), None);
}

#[test]
fn the_steps_of_a_function_follow_where_its_guards_are_dropped() {
    let found = fixture();
    let (evidence, not_ordered) =
        lock_evidence_from_facts(&found.cpg, &found.facts, &found.locks, &found.calls)
            .expect("the joins are of these facts");
    let steps = |name: &str| found.steps(&evidence, name);
    // Both guards live to the end of the function.
    assert_eq!(
        steps("left_then_right"),
        [
            "acquire LEFT Write",
            "acquire RIGHT Write",
            "release LEFT",
            "release RIGHT"
        ]
    );
    // `drop(first)` gives the first lock back before the second is taken.
    assert_eq!(
        steps("first_released_then_second"),
        [
            "acquire FIRST Write",
            "release FIRST",
            "acquire SECOND Write",
            "release SECOND"
        ]
    );
    // The early return does not end the hold on the path that continues.
    assert_eq!(
        steps("second_then_first"),
        [
            "acquire SECOND Write",
            "acquire FIRST Write",
            "release SECOND",
            "release FIRST"
        ]
    );
    // A temporary guard holds nothing past its call.
    assert_eq!(steps("bump_left"), ["acquire LEFT Write", "release LEFT"]);
    assert_eq!(
        steps("reset_table"),
        ["acquire TABLE Write", "release TABLE"]
    );
    assert_eq!(
        steps("table_then_index"),
        [
            "acquire TABLE Read",
            "acquire INDEX Read",
            "release TABLE",
            "release INDEX"
        ]
    );
    // A call the compiler resolved to a function of the file is a step.
    assert_eq!(
        steps("held_across_await"),
        ["acquire LEFT Write", "call pause", "release LEFT"]
    );
    assert_eq!(
        steps("released_before_await"),
        ["acquire LEFT Write", "release LEFT", "call pause"]
    );
    // `door.lock()` is a call to `Door::lock`, not an acquisition.
    assert_eq!(steps("close"), ["call lock"]);
    // The lock that arrives as a parameter has no identity and no step.
    let rows = found.facts.lock_acquisitions();
    assert_eq!(not_ordered.len(), 1);
    let (fact, reason) = not_ordered[0];
    assert_eq!(reason, LockNotOrdered::UntracedLock);
    assert_eq!(
        &SOURCE[rows[fact].call_start..rows[fact].call_end],
        "lock.lock()"
    );
    assert!(evidence
        .processes()
        .all(|process| found.name(process) != "through_parameter"));
}

#[test]
fn compiler_facts_find_the_two_inversions_the_syntax_cannot_see() {
    let found = fixture();
    // Without facts: no call carries a lock label, so nothing is found.
    assert!(communication_deadlocks(&found.cpg).is_empty());
    let report = lock_order_with_facts(&found.cpg, &found.facts, &found.locks, &found.calls)
        .expect("the joins are of these facts");
    assert!(report.reported());
    assert_eq!(report.unit(), found.facts.unit());
    let described: Vec<(Vec<&str>, Vec<&str>)> = report
        .findings()
        .iter()
        .map(|finding| {
            assert_eq!(finding.kind, DeadlockFindingKind::LockOrderCycle);
            (
                finding
                    .resources
                    .iter()
                    .map(|lock| found.text(*lock))
                    .collect(),
                finding
                    .processes
                    .iter()
                    .map(|process| found.name(*process))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            (
                vec!["LEFT", "RIGHT"],
                vec!["left_then_right", "right_then_left"]
            ),
            (vec!["balance", "history"], vec!["deposit", "audit"]),
        ]
    );
    // Each witness points at the two acquiring calls, both exclusive.
    for finding in report.findings() {
        assert_eq!(finding.witnesses.len(), 2);
        for witness in &finding.witnesses {
            let DeadlockWitness::LockOrder {
                held_site,
                acquired_site,
                held_mode,
                acquired_mode,
                via_call,
                ..
            } = *witness
            else {
                panic!("a lock finding has only lock witnesses");
            };
            assert_eq!(
                (held_mode, acquired_mode),
                (LockMode::Write, LockMode::Write)
            );
            assert_eq!(via_call, None);
            assert!(found.locks.site_at(held_site).is_some());
            assert!(found.locks.site_at(acquired_site).is_some());
        }
    }
    // The graph is as it was, and a second run agrees.
    assert!(communication_deadlocks(&found.cpg).is_empty());
    let again = fixture();
    assert_eq!(
        lock_order_with_facts(&again.cpg, &again.facts, &again.locks, &again.calls)
            .expect("same source"),
        report
    );
}

#[test]
fn one_guard_is_kept_across_an_await() {
    let found = fixture();
    let stored = join_stored_variables(&found.cpg, &found.facts).expect("same source");
    let kept = guards_stored_across_suspensions(&found.locks, &stored, &found.facts)
        .expect("the joins are of these facts");
    assert_eq!(kept.len(), 1);
    let guard = kept[0];
    assert_eq!(found.text(guard.call), "LEFT.lock()");
    assert_eq!(found.text(guard.guard), "left");
    let site = found
        .locks
        .site_at(guard.call)
        .expect("an attached acquisition");
    assert_eq!(found.name(site.process), "held_across_await");
    let suspension = found.facts.suspensions()[guard.suspension];
    assert_eq!(&SOURCE[suspension.start_byte..suspension.end_byte], "await");
    // The guard of `released_before_await` is dropped at the end of its
    // block, before the await, and is not reported.
}

#[test]
fn a_fact_file_published_before_lock_facts_says_nothing_about_locks() {
    const OLD_LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/callgraph.rs";
    const OLD_SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/callgraph.rs");
    const OLD_FILE: &[u8] =
        include_bytes!("../../tests/fixtures/rust-facts/before-locks/callgraph.use.complete");
    let hex = include_str!("../../tests/fixtures/rust-facts/before-locks/worker.sha256").trim();
    let mut worker = [0_u8; 32];
    for (index, byte) in worker.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16).expect("hex digit pair");
    }
    let policy = UseIngestPolicy {
        expected_worker_sha256: worker,
        limits: UseWireLimits::local_test(),
    };
    let facts = ingest_published_uses(OLD_FILE, OLD_SOURCE.as_bytes(), OLD_LABEL, &policy)
        .expect("a file of the earlier format is still accepted");
    assert!(!facts.locks_reported());
    assert!(facts.lock_acquisitions().is_empty());
    // Its other facts are all there.
    assert!(!facts.calls().is_empty());
    let cpg = graph(OLD_SOURCE);
    let locks = join_lock_acquisitions(&cpg, &facts).expect("same source");
    let calls = join_call_resolutions(&cpg, &facts).expect("same source");
    let report = lock_order_with_facts(&cpg, &facts, &locks, &calls).expect("same source");
    assert!(!report.reported());
    assert!(report.findings().is_empty());
}

fn node(id: u32) -> NodeId {
    NodeId::new(id)
}

/// A hold of lock `1000 + index` by the call node `index`.
fn hold(index: usize, mode: LockMode, acquired: usize, released: usize) -> LockHold {
    LockHold {
        resource: node(1_000 + index as u32),
        mode,
        site: node(index as u32),
        range: SourceRange::from_bytes(acquired as u32, acquired as u32 + 1),
        acquired,
        released,
    }
}

fn position_of(steps: &[LockStep], wanted: impl Fn(&LockStep) -> bool) -> usize {
    steps.iter().position(wanted).expect("the step is present")
}

fn acquire_of(steps: &[LockStep], index: usize) -> usize {
    position_of(
        steps,
        |step| matches!(step, LockStep::Acquire { site, .. } if *site == node(index as u32)),
    )
}

fn release_of(steps: &[LockStep], index: usize) -> usize {
    position_of(
        steps,
        |step| matches!(step, LockStep::Release { resource } if *resource == Some(node(1_000 + index as u32))),
    )
}

/// A wire row whose every field may break a rule.
fn arbitrary_row() -> impl Strategy<Value = LockAcquisition> {
    (
        (0_u32..4, 0_u32..2, 0_u8..4, 0_u8..4, 0_u8..5, any::<bool>()),
        (0_u64..70, 0_u64..70),
        (0_u64..70, 0_u64..70, any::<bool>()),
        (0_u64..70, 0_u64..70, any::<bool>()),
    )
        .prop_map(
            |(
                (body, source_id, mode, primitive, resource_kind, named),
                (call_start, call_end),
                (resource_start, resource_end, no_resource_range),
                (guard_start, guard_end, no_guard_range),
            )| {
                let absent = |none: bool, range: (u64, u64)| if none { (0, 0) } else { range };
                let (resource_start, resource_end) =
                    absent(no_resource_range, (resource_start, resource_end));
                let (guard_start, guard_end) = absent(no_guard_range, (guard_start, guard_end));
                LockAcquisition {
                    body,
                    basic_block: 0,
                    source_id,
                    mode,
                    primitive,
                    resource_kind,
                    resource: if named { [9; 16] } else { [0; 16] },
                    call_start,
                    call_end,
                    resource_start,
                    resource_end,
                    guard_start,
                    guard_end,
                }
            },
        )
}

proptest! {
    #[test]
    fn prop_o0_an_acquisition_is_admitted_exactly_when_the_wire_accepts_it(row in arbitrary_row()) {
        let admitted = admit_lock(&row, 64, 2);
        prop_assert_eq!(admitted.is_some(), validate_lock(&row, 2, 64).is_ok());
        if let Some(fact) = admitted {
            prop_assert_eq!(fact.mode == LockMode::Read, row.mode == 2);
            prop_assert_eq!(fact.primitive == LockPrimitive::Mutex, row.primitive == 1);
            prop_assert_eq!(fact.resource.is_some(), row.is_traced());
            prop_assert_eq!(
                fact.resource.and_then(|lock| lock.declared),
                row.resource_range().map(|(start, end)| (start as usize, end as usize))
            );
            prop_assert_eq!(
                fact.guard,
                row.guard_range().map(|(start, end)| (start as usize, end as usize))
            );
            prop_assert_eq!((fact.call_start as u64, fact.call_end as u64), (row.call_start, row.call_end));
        }
    }

    #[test]
    fn prop_o1_a_hold_ends_at_the_first_move_or_else_the_last_drop(
        acquired in 0_usize..40,
        moves in prop::collection::vec(0_usize..60, 0..5),
        drops in prop::collection::vec(0_usize..60, 0..5),
    ) {
        let later_moves: Vec<usize> = moves.iter().copied().filter(|&at| at >= acquired).collect();
        let later_drops: Vec<usize> = drops.iter().copied().filter(|&at| at >= acquired).collect();
        let released = hold_end(acquired, moves.iter().copied(), drops.iter().copied());
        match released {
            Some(released) => {
                prop_assert!(released >= acquired);
                if later_moves.is_empty() {
                    prop_assert!(later_drops.contains(&released));
                    prop_assert!(later_drops.iter().all(|&at| at <= released));
                } else {
                    prop_assert!(later_moves.contains(&released));
                    prop_assert!(later_moves.iter().all(|&at| released <= at));
                }
            }
            None => prop_assert!(later_moves.is_empty() && later_drops.is_empty()),
        }
    }

    #[test]
    fn prop_o2_every_acquire_precedes_its_own_release(
        intervals in prop::collection::vec((0_usize..30, 0_usize..30, any::<bool>()), 0..6),
        calls in prop::collection::vec(0_usize..30, 0..4),
    ) {
        let holds: Vec<LockHold> = intervals
            .iter()
            .enumerate()
            .map(|(index, &(acquired, released, write))| {
                hold(index, if write { LockMode::Write } else { LockMode::Read }, acquired, released)
            })
            .collect();
        let made: Vec<LockCall> = calls
            .iter()
            .enumerate()
            .map(|(index, &at)| LockCall { at, site: node(500 + index as u32), callee: node(900) })
            .collect();
        let steps = ordered_steps(&holds, &made);
        // One acquire and one release for each hold, one step for each call.
        prop_assert_eq!(steps.len(), 2 * holds.len() + made.len());
        for index in 0..holds.len() {
            prop_assert!(acquire_of(&steps, index) < release_of(&steps, index));
        }
        // The steps are in the order of their positions.
        let position = |step: &LockStep| match step {
            LockStep::Acquire { site, .. } => holds[site.as_u32() as usize].acquired,
            LockStep::Release { resource } => {
                let lock = &holds[resource.expect("a named release").as_u32() as usize - 1_000];
                lock.released.max(lock.acquired)
            }
            LockStep::Call { site, .. } => made[site.as_u32() as usize - 500].at,
        };
        let positions: Vec<usize> = steps.iter().map(position).collect();
        prop_assert!(positions.windows(2).all(|pair| pair[0] <= pair[1]), "{:?}", positions);
        // The order the holds and calls are supplied in is the only tie-break.
        prop_assert_eq!(ordered_steps(&holds, &made), steps);
    }

    #[test]
    fn prop_o3_a_lock_released_where_another_is_acquired_is_not_held_with_it(
        acquired in 0_usize..20,
        length in 1_usize..10,
        second_length in 0_usize..10,
        swap in any::<bool>(),
    ) {
        let released = acquired + length;
        let first = hold(0, LockMode::Write, acquired, released);
        let second = hold(1, LockMode::Write, released, released + second_length);
        // Whichever order the holds are supplied in.
        let holds = if swap { vec![second, first] } else { vec![first, second] };
        let steps = ordered_steps(&holds, &[]);
        let released_at = position_of(&steps, |step| {
            matches!(step, LockStep::Release { resource } if *resource == Some(first.resource))
        });
        let acquired_at = position_of(&steps, |step| {
            matches!(step, LockStep::Acquire { resource, .. } if *resource == second.resource)
        });
        prop_assert!(released_at < acquired_at);
        // So another function taking the two locks nested in the opposite
        // order makes no cycle with this one.
        let mut evidence = LockEvidence::new();
        evidence.set_steps(node(10), steps);
        evidence.set_steps(
            node(20),
            ordered_steps(
                &[
                    LockHold { site: node(2), ..hold(1, LockMode::Write, 100, 120) },
                    LockHold { site: node(3), ..hold(0, LockMode::Write, 105, 110) },
                ],
                &[],
            ),
        );
        prop_assert!(lock_order_deadlocks(&evidence).is_empty());
    }

    #[test]
    fn prop_o4_only_a_lock_that_is_a_node_of_the_graph_is_ordered(
        lock in prop::option::of(0_u32..9),
        traced in any::<bool>(),
    ) {
        let made = hold_of(lock.map(node), traced, |resource| LockHold {
            resource,
            ..hold(0, LockMode::Write, 3, 9)
        });
        match (lock, made) {
            (Some(lock), Ok(hold)) => prop_assert_eq!(hold.resource, node(lock)),
            (None, Err(reason)) => prop_assert_eq!(
                reason,
                if traced { LockNotOrdered::LockDeclaredElsewhere } else { LockNotOrdered::UntracedLock }
            ),
            other => prop_assert!(false, "{:?}", other),
        }
    }

    #[test]
    fn prop_o5_a_guard_is_held_at_a_suspension_only_when_stored_inside_its_hold(
        stored in any::<bool>(),
        acquired in 0_usize..20,
        released in 0_usize..20,
        suspension in 0_usize..20,
    ) {
        prop_assert_eq!(
            guard_is_held_at(stored, acquired, released, suspension),
            stored && acquired <= suspension && suspension < released
        );
    }

    #[test]
    fn prop_o6_facts_of_another_compilation_are_refused(position in 0..SOURCE.len()) {
        // The same text with one ASCII letter changed is another source.
        let bytes = SOURCE.as_bytes();
        prop_assume!(bytes[position].is_ascii_lowercase());
        let mut edited = bytes.to_vec();
        edited[position] = if bytes[position] == b'z' { b'y' } else { bytes[position] + 1 };
        let edited = String::from_utf8(edited).expect("an ASCII letter was replaced by one");
        let found = fixture();
        let Ok(other) = TreeSitterCpgBuilder::new().build(&edited, Language::Rust) else {
            return Ok(());
        };
        let other = other.with_source_code(edited.as_str());
        prop_assert_eq!(
            join_lock_acquisitions(&other, &found.facts),
            Err(JoinRefusal::SourceMismatch)
        );
        prop_assert_eq!(
            lock_evidence_from_facts(&other, &found.facts, &found.locks, &found.calls).map(|_| ()),
            Err(JoinRefusal::SourceMismatch)
        );
        prop_assert_eq!(
            lock_order_with_facts(&other, &found.facts, &found.locks, &found.calls),
            Err(JoinRefusal::SourceMismatch)
        );
        // Joins of one compilation are refused with the facts of another.
        let another = found.facts.as_another_compilation();
        prop_assert_eq!(
            lock_order_with_facts(&found.cpg, &another, &found.locks, &found.calls),
            Err(JoinRefusal::SourceMismatch)
        );
        let stored = join_stored_variables(&found.cpg, &found.facts).expect("same source");
        prop_assert_eq!(
            guards_stored_across_suspensions(&found.locks, &stored, &another),
            Err(JoinRefusal::SourceMismatch)
        );
        // A graph without its source text is refused too.
        let bare = TreeSitterCpgBuilder::new().build(SOURCE, Language::Rust).expect("parses");
        prop_assert_eq!(
            join_lock_acquisitions(&bare, &found.facts),
            Err(JoinRefusal::SourceUnavailable)
        );
    }
}
