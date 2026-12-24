//! Property tests extracted from `formal/rocq/RustFactsLoans.v` (N0 to
//! N6), and what the pinned compiler reports for the loans fixture.

#![feature(rustc_private)]

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    BlockShape, BuildSpec, LoanObservation, LoanPredicate, LoanShape, PinnedCompiler, Point,
    SourceSnapshot, StoredPredicate, StructuralOutcome, classify_loan, classify_stored,
    live_extent, live_points, loan_row, prepare_uses,
};
use libcpg_rust_fact_wire::TrustedSource;
use libcpg_rust_fact_wire::events::{self, EventArtifact, EventLimits};
use libcpg_rust_fact_wire::loans::{
    LOAN_ACTIVATED, LOAN_LIVE_AT_RETURN, LOAN_LIVE_AT_SUSPENSION, LOAN_MUTABLE, LOAN_SHARED,
    LOAN_TWO_PHASE, LOAN_UNIQUE, Loan, validate_loan,
};
use proptest::prelude::*;
use std::fs;
use std::sync::OnceLock;

const FIXTURE: &str = include_str!("fixtures/loans.rs");

fn shapes() -> impl Strategy<Value = LoanShape> {
    prop::sample::select(vec![
        LoanShape::Shared,
        LoanShape::Mutable,
        LoanShape::TwoPhase,
        LoanShape::Unique,
        LoanShape::Fake,
    ])
}

/// A small control-flow graph, a borrow point in it, and sorted ended
/// points.
fn graphs() -> impl Strategy<Value = (Vec<BlockShape>, Point, Vec<Point>)> {
    prop::collection::vec((0_u32..3, prop::collection::vec(0_u32..5, 0..3)), 1..5)
        .prop_flat_map(|shapes| {
            let count = shapes.len() as u32;
            let blocks: Vec<BlockShape> = shapes
                .into_iter()
                .map(|(statements, successors)| BlockShape {
                    statements,
                    // Targets outside the body are ignored by the computation.
                    successors,
                })
                .collect();
            let points: Vec<Point> = blocks
                .iter()
                .enumerate()
                .flat_map(|(block, shape)| {
                    (0..=shape.statements).map(move |position| (block as u32, position))
                })
                .collect();
            let total = points.len();
            (
                Just(blocks),
                (0..total).prop_map({
                    let points = points.clone();
                    move |index| points[index]
                }),
                prop::collection::btree_set(0..total, 0..3).prop_map(move |chosen| {
                    chosen
                        .into_iter()
                        .map(|index| points[index])
                        .collect::<Vec<Point>>()
                }),
                Just(count),
            )
        })
        .prop_map(|(blocks, borrow, ended, _)| (blocks, borrow, ended))
}

/// The points control may reach directly from `point`: the model's `next`.
fn next(blocks: &[BlockShape], (block, position): Point) -> Vec<Point> {
    let shape = &blocks[block as usize];
    if position < shape.statements {
        vec![(block, position + 1)]
    } else {
        shape
            .successors
            .iter()
            .filter(|target| (**target as usize) < blocks.len())
            .map(|target| (*target, 0))
            .collect()
    }
}

/// The model's `reach`: the points found in at most `rounds` rounds, each
/// round moving one step from the frontier to points that have not ended.
fn reach(blocks: &[BlockShape], ended: &[Point], rounds: usize, frontier: &[Point]) -> Vec<Point> {
    let mut found = Vec::new();
    let mut frontier = frontier.to_vec();
    for _ in 0..rounds {
        let mut step: Vec<Point> = frontier
            .iter()
            .flat_map(|point| next(blocks, *point))
            .filter(|point| !ended.contains(point))
            .collect();
        step.sort_unstable();
        step.dedup();
        found.extend_from_slice(&step);
        frontier = step;
    }
    found.sort_unstable();
    found.dedup();
    found
}

proptest! {
    #[test]
    fn prop_n0_a_loan_is_excluded_exactly_when_it_is_fake_or_not_user_text(
        shape in shapes(),
        span_bounded in any::<bool>(),
    ) {
        let kind = classify_loan(LoanPredicate { shape, span_bounded });
        prop_assert_eq!(kind.is_none(), shape == LoanShape::Fake || !span_bounded);
        if let Some(kind) = kind {
            let expected = match shape {
                LoanShape::Shared => LOAN_SHARED,
                LoanShape::Mutable => LOAN_MUTABLE,
                LoanShape::TwoPhase => LOAN_TWO_PHASE,
                LoanShape::Unique => LOAN_UNIQUE,
                LoanShape::Fake => unreachable!("a fake borrow is excluded"),
            };
            prop_assert_eq!(kind, expected);
        }
    }

    #[test]
    fn prop_n1_every_live_point_is_reached_without_entering_an_ended_point(
        (blocks, borrow, ended) in graphs(),
    ) {
        let mut budget = usize::MAX;
        let live = live_points(&blocks, borrow, &ended, &mut budget).expect("within budget");
        // Each live point has a predecessor that is the borrow or is live:
        // by induction it ends a walk from the borrow through live points.
        for point in &live {
            let entered_from = core::iter::once(borrow)
                .chain(live.iter().copied())
                .any(|from| next(&blocks, from).contains(point));
            prop_assert!(entered_from, "{point:?} has no live predecessor");
        }
        // Every live point is found by the model within one round per point.
        let total: usize = blocks.iter().map(|block| block.statements as usize + 1).sum();
        let model = reach(&blocks, &ended, total, &[borrow]);
        for point in &live {
            prop_assert!(model.contains(point));
        }
    }

    #[test]
    fn prop_n2_every_point_reached_that_way_is_live(
        (blocks, borrow, ended) in graphs(),
        rounds in 0_usize..12,
    ) {
        let mut budget = usize::MAX;
        let live = live_points(&blocks, borrow, &ended, &mut budget).expect("within budget");
        // Whatever the model finds in any number of rounds is live.
        for point in reach(&blocks, &ended, rounds, &[borrow]) {
            prop_assert!(live.binary_search(&point).is_ok(), "{point:?} is missing");
        }
        // The result is ordered and has no repeats.
        prop_assert!(live.windows(2).all(|pair| pair[0] < pair[1]));
        // One unit of budget is spent per live point.
        prop_assert_eq!(usize::MAX - budget, live.len());
        let mut short = live.len().saturating_sub(1);
        if !live.is_empty() {
            prop_assert_eq!(live_points(&blocks, borrow, &ended, &mut short), None);
        }
    }

    #[test]
    fn prop_n3_no_ended_point_is_live((blocks, borrow, ended) in graphs()) {
        let mut budget = usize::MAX;
        let live = live_points(&blocks, borrow, &ended, &mut budget).expect("within budget");
        for point in &ended {
            prop_assert!(live.binary_search(point).is_err());
        }
        // Ending the loan at every point leaves nothing live.
        let mut everywhere: Vec<Point> = blocks
            .iter()
            .enumerate()
            .flat_map(|(block, shape)| (0..=shape.statements).map(move |position| (block as u32, position)))
            .collect();
        everywhere.sort_unstable();
        let mut budget = usize::MAX;
        prop_assert_eq!(live_points(&blocks, borrow, &everywhere, &mut budget), Some(vec![]));
    }

    #[test]
    fn prop_n4_the_live_extent_contains_the_borrow_and_every_live_range(
        borrow in (0_u64..40, 1_u64..6),
        ranges in prop::collection::vec((0_u64..60, 1_u64..6), 0..6),
    ) {
        let borrow = (borrow.0, borrow.0 + borrow.1);
        let ranges: Vec<(u64, u64)> = ranges.into_iter().map(|(start, length)| (start, start + length)).collect();
        let (first, last) = live_extent(borrow, ranges.iter().copied());
        prop_assert!(first <= borrow.0 && borrow.1 <= last);
        for (start, end) in &ranges {
            prop_assert!(first <= *start && *end <= last);
        }
        // Each bound is the borrow's or a live range's: the extent is tight.
        prop_assert!(first == borrow.0 || ranges.iter().any(|range| range.0 == first));
        prop_assert!(last == borrow.1 || ranges.iter().any(|range| range.1 == last));
        // The order of the ranges does not matter.
        let mut reversed = ranges.clone();
        reversed.reverse();
        prop_assert_eq!(live_extent(borrow, reversed), (first, last));
    }

    #[test]
    fn prop_n5_a_stored_variable_is_emitted_exactly_when_it_is_new_user_text(
        suspension_bounded in any::<bool>(),
        binding_bounded in any::<bool>(),
        repeated in any::<bool>(),
    ) {
        prop_assert_eq!(
            classify_stored(StoredPredicate { suspension_bounded, binding_bounded, repeated }),
            suspension_bounded && binding_bounded && !repeated
        );
    }

    #[test]
    fn prop_n6_every_emitted_loan_row_obeys_the_wire_rules(
        shape in shapes(),
        flags in (any::<bool>(), any::<bool>(), any::<bool>()),
        borrow in (0_u64..40, 1_u64..6),
        ranges in prop::collection::vec((0_u64..58, 1_u64..6), 0..6),
        ids in (0_u32..2, 0_u32..9),
    ) {
        let Some(kind) = classify_loan(LoanPredicate { shape, span_bounded: true }) else {
            prop_assert_eq!(shape, LoanShape::Fake);
            return Ok(());
        };
        let range = (borrow.0, borrow.0 + borrow.1);
        let row: Loan = loan_row(LoanObservation {
            body: ids.0,
            loan: ids.1,
            kind,
            range,
            extent: live_extent(range, ranges.iter().map(|(start, length)| (*start, start + length))),
            live_at_suspension: flags.0,
            live_at_return: flags.1,
            activated: flags.2,
        });
        prop_assert_eq!(validate_loan(&row, 2, 64), Ok(()));
        prop_assert_eq!(row.flags & LOAN_LIVE_AT_SUSPENSION != 0, flags.0);
        prop_assert_eq!(row.flags & LOAN_LIVE_AT_RETURN != 0, flags.1);
        prop_assert_eq!(row.flags & LOAN_ACTIVATED != 0, flags.2 && kind == LOAN_TWO_PHASE);
        prop_assert!(!row.is_over_in(row.start_byte, row.end_byte));
    }
}

fn compile_source(source: &str) -> Result<(EventArtifact, Vec<u8>), String> {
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
    let file = events::decode(
        &bytes,
        core::slice::from_ref(&trusted),
        &EventLimits::local_test(),
    )
    .expect("the candidate is a valid place-use file");
    Ok((file, bytes))
}

fn fixture() -> &'static EventArtifact {
    static FILE: OnceLock<EventArtifact> = OnceLock::new();
    FILE.get_or_init(|| compile_source(FIXTURE).expect("the fixture compiles").0)
}

/// The byte range of function `name` in the fixture: from its `fn` to the
/// end of the paragraph it is in. Every item of the fixture is followed by
/// a blank line or the end of the file.
fn function(name: &str) -> (usize, usize) {
    let start = FIXTURE
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("fn {name} is in the fixture"));
    let end = FIXTURE[start..]
        .find("\n\n")
        .map_or(FIXTURE.len(), |length| start + length);
    (start, end)
}

/// The loans whose borrow expression is the first occurrence of `borrow`
/// at the start of `anchor` in function `name`.
fn loans_at(name: &str, anchor: &str, borrow: &str) -> Vec<Loan> {
    let (from, to) = function(name);
    let start = from
        + FIXTURE[from..to]
            .find(anchor)
            .unwrap_or_else(|| panic!("`{anchor}` is in fn {name}"));
    assert!(FIXTURE[start..].starts_with(borrow));
    let range = (start as u64, (start + borrow.len()) as u64);
    let found: Vec<Loan> = fixture()
        .loans
        .loans
        .iter()
        .filter(|loan| (loan.start_byte, loan.end_byte) == range)
        .copied()
        .collect();
    assert!(!found.is_empty(), "no loan at `{anchor}` in fn {name}");
    found
}

fn extent_text(loan: &Loan) -> &'static str {
    &FIXTURE[loan.live_start as usize..loan.live_end as usize]
}

/// (function, anchor, borrow expression, kind, flags, first and last text
/// of the live extent).
type Expected = (
    &'static str,
    &'static str,
    &'static str,
    u8,
    u8,
    &'static str,
    &'static str,
);

const LOANS: &[Expected] = &[
    // Non-lexical: the borrow ends at its last use, not at the scope end.
    (
        "lexical",
        "&text;",
        "&text",
        LOAN_SHARED,
        0,
        "view = &text",
        "view.len()",
    ),
    (
        "lexical",
        "text.push('x')",
        "text",
        LOAN_TWO_PHASE,
        LOAN_ACTIVATED,
        "text.push",
        "push('x')",
    ),
    (
        "reborrow",
        "&mut *values",
        "&mut *values",
        LOAN_MUTABLE,
        0,
        "first = &mut",
        "first.push(1)",
    ),
    (
        "reborrow",
        "first.push(1)",
        "first",
        LOAN_TWO_PHASE,
        LOAN_ACTIVATED,
        "first.push",
        "push(1)",
    ),
    // The receiver is reserved, then the argument reads it, then the call
    // activates the reservation.
    (
        "two_phase",
        "values.push(values.len())",
        "values",
        LOAN_TWO_PHASE,
        LOAN_ACTIVATED,
        "values.push",
        "len())",
    ),
    (
        "two_phase",
        "values.len())",
        "values",
        LOAN_SHARED,
        0,
        "values.len",
        "len()",
    ),
    // Two fields of one variable, borrowed at the same time.
    (
        "fields",
        "&mut pair.left",
        "&mut pair.left",
        LOAN_MUTABLE,
        0,
        "left = &mut",
        "left.push_str(right)",
    ),
    (
        "fields",
        "&pair.right",
        "&pair.right",
        LOAN_SHARED,
        0,
        "right = &pair",
        "left.push_str(right)",
    ),
    (
        "fields",
        "left.push_str(right)",
        "left",
        LOAN_TWO_PHASE,
        LOAN_ACTIVATED,
        "left.push_str",
        "(right)",
    ),
    (
        "looped",
        "&values",
        "&values",
        LOAN_SHARED,
        0,
        "last = &values",
        "as u32 + index",
    ),
    (
        "looped",
        "values.push(index)",
        "values",
        LOAN_TWO_PHASE,
        LOAN_ACTIVATED,
        "values.push",
        "push(index)",
    ),
    (
        "alternating",
        "&values",
        "&values",
        LOAN_SHARED,
        0,
        "last = &values",
        "last.len() as u32",
    ),
    (
        "alternating",
        "&mut values",
        "&mut values",
        LOAN_MUTABLE,
        0,
        "edit = &mut",
        "edit.push(index)",
    ),
    (
        "alternating",
        "edit.push(index)",
        "edit",
        LOAN_TWO_PHASE,
        LOAN_ACTIVATED,
        "edit.push",
        "push(index)",
    ),
    // The variable is pointed at something else: the first borrow is over
    // although the variable is used again.
    (
        "reassigned",
        "&mut left",
        "&mut left",
        LOAN_MUTABLE,
        0,
        "mut view = &mut left",
        "view.push('a')",
    ),
    (
        "reassigned",
        "&mut left;\n    other",
        "&mut left",
        LOAN_MUTABLE,
        0,
        "other = &mut left",
        "other.push('b')",
    ),
    (
        "reassigned",
        "&mut right",
        "&mut right",
        LOAN_MUTABLE,
        0,
        "view = &mut right",
        "view.push('c')",
    ),
    // The reference is returned: the loan outlives the body.
    (
        "escapes",
        "&mut pair.left",
        "&mut pair.left",
        LOAN_MUTABLE,
        LOAN_LIVE_AT_RETURN,
        "&mut pair.left",
        "}",
    ),
    // Creating the closure borrows the variable it assigns to.
    (
        "captured",
        "|| count += 1",
        "|| count += 1",
        LOAN_MUTABLE,
        0,
        "mut bump =",
        "bump()",
    ),
    (
        "branches",
        "&text",
        "&text",
        LOAN_SHARED,
        0,
        "view = &text",
        "return view.len();\n    }",
    ),
    (
        "branches",
        "text.push('y')",
        "text",
        LOAN_TWO_PHASE,
        LOAN_ACTIVATED,
        "text.push",
        "push('y')",
    ),
    // Held across the await.
    (
        "across",
        "&text",
        "&text",
        LOAN_SHARED,
        LOAN_LIVE_AT_SUSPENSION,
        "view = &text",
        "view.len()",
    ),
    (
        "moved_before",
        "text.len()",
        "text",
        LOAN_SHARED,
        0,
        "text.len",
        "len()",
    ),
];

#[test]
fn pinned_compiler_reports_every_loan_of_the_fixture_with_its_live_extent() {
    for (name, anchor, borrow, kind, flags, first, last) in LOANS {
        for loan in loans_at(name, anchor, borrow) {
            let label = format!("fn {name}: `{anchor}`");
            assert_eq!(loan.kind, *kind, "{label}");
            assert_eq!(loan.flags, *flags, "{label}");
            let extent = extent_text(&loan);
            assert!(extent.starts_with(first), "{label}: extent `{extent}`");
            assert!(extent.ends_with(last), "{label}: extent `{extent}`");
        }
    }
    // A reborrow that is returned is reported once per step of the chain.
    assert_eq!(
        loans_at("escapes", "&mut pair.left", "&mut pair.left").len(),
        3
    );
    // Every loan of the fixture is in the table: none is unexplained.
    let listed: usize = LOANS
        .iter()
        .map(|(name, anchor, borrow, ..)| loans_at(name, anchor, borrow).len())
        .sum();
    let mut unlisted: Vec<&str> = fixture()
        .loans
        .loans
        .iter()
        .filter(|loan| {
            !LOANS
                .iter()
                .any(|(name, anchor, borrow, ..)| loans_at(name, anchor, borrow).contains(loan))
        })
        .map(|loan| &FIXTURE[loan.start_byte as usize..loan.end_byte as usize])
        .collect();
    unlisted.sort_unstable();
    // The rest are the call of the closure, the receivers of the `.len()`
    // calls that end `fields`, `branches`, `reborrow`, `two_phase` and
    // `reassigned`, the receiver of the second `push` in `reborrow`, and
    // the receivers of the three `push` calls in `reassigned`.
    assert_eq!(
        unlisted,
        [
            "bump",
            "other",
            "pair.left",
            "right",
            "text",
            "values",
            "values",
            "values",
            "view",
            "view"
        ],
        "{listed} listed"
    );
    for loan in &fixture().loans.loans {
        assert!(!loan.is_over_in(loan.start_byte, loan.end_byte));
    }
}

#[test]
fn a_borrow_that_ended_is_over_where_the_next_one_starts() {
    let one = |name: &str, anchor: &str, borrow: &str| loans_at(name, anchor, borrow)[0];
    // Straight-line code: the shared borrow is over at the mutation.
    let view = one("lexical", "&text;", "&text");
    let push = one("lexical", "text.push('x')", "text");
    assert!(view.is_over_in(push.start_byte, push.end_byte));
    assert!(push.is_over_in(view.start_byte, view.end_byte));
    // A loop: each borrow is over where the other is taken, in both
    // directions, although control flows from each to the other.
    let last = one("alternating", "&values", "&values");
    let edit = one("alternating", "&mut values", "&mut values");
    assert!(last.is_over_in(edit.start_byte, edit.end_byte));
    assert!(edit.is_over_in(last.start_byte, last.end_byte));
    // Two borrows that are live together are not over at each other.
    let left = one("fields", "&mut pair.left", "&mut pair.left");
    let right = one("fields", "&pair.right", "&pair.right");
    assert!(!left.is_over_in(right.start_byte, right.end_byte));
    // A reassigned variable: the first borrow is over where the second
    // borrow of the same place is taken.
    let first = one("reassigned", "&mut left", "&mut left");
    let second = one("reassigned", "&mut left;\n    other", "&mut left");
    assert!(first.is_over_in(second.start_byte, second.end_byte));
    // An early return: the borrow covers the branch that uses it and is
    // over after it.
    let view = one("branches", "&text", "&text");
    let push = one("branches", "text.push('y')", "text");
    assert!(view.is_over_in(push.start_byte, push.end_byte));
}

#[test]
fn pinned_compiler_reports_what_each_await_keeps() {
    let stored = |name: &str| -> Vec<&str> {
        let (from, to) = function(name);
        let mut names: Vec<(u64, &str)> = fixture()
            .loans
            .stored
            .iter()
            .filter(|row| (from as u64..to as u64).contains(&row.suspension_start))
            .map(|row| {
                assert_eq!(
                    &FIXTURE[row.suspension_start as usize..row.suspension_end as usize],
                    "await"
                );
                assert_eq!(row.flags, 0);
                (
                    row.declaration_start,
                    &FIXTURE[row.declaration_start as usize..row.declaration_end as usize],
                )
            })
            .collect();
        names.sort_unstable();
        names.into_iter().map(|(_, name)| name).collect()
    };
    assert_eq!(stored("across"), ["text", "view"]);
    // `text` was moved into `drop` before the await. Its slot is still
    // part of the state the compiler lays out, because it was borrowed.
    assert_eq!(stored("moved_before"), ["text", "length"]);
    // A body without an await keeps nothing.
    assert!(stored("leaf").is_empty());
    // Every stored row names the suspension row of the same body.
    for row in &fixture().loans.stored {
        assert!(fixture().suspensions.iter().any(|point| {
            point.body == row.body
                && (point.start_byte, point.end_byte) == (row.suspension_start, row.suspension_end)
        }));
    }
}

#[test]
fn every_loan_and_stored_variable_is_counted_once() {
    let file = fixture();
    assert_eq!(file.loans.ledgers.len(), file.uses.base.bodies.len());
    for (body, ledger) in file.loans.ledgers.iter().enumerate() {
        let emitted = file
            .loans
            .loans
            .iter()
            .filter(|row| row.body as usize == body)
            .count()
            + file
                .loans
                .stored
                .iter()
                .filter(|row| row.body as usize == body)
                .count();
        assert_eq!(ledger.emitted, emitted as u64, "body {body}");
        assert_eq!(
            ledger.visited,
            ledger.emitted + ledger.excluded,
            "body {body}"
        );
    }
    // The compiler's own borrows (the loop iterator, the awaited future)
    // are counted as excluded.
    assert!(file.loans.ledgers.iter().any(|ledger| ledger.excluded > 0));
}

#[test]
fn the_loan_pass_is_deterministic() {
    // A second compilation, in another temporary directory, reports the
    // same rows. (The files differ in the path label they attest.)
    let (again, _) = compile_source(FIXTURE).expect("compiles");
    assert_eq!(again.loans, fixture().loans);
}

#[test]
fn a_file_the_borrow_checker_rejects_yields_no_facts() {
    let rejected = "pub fn conflict(mut text: String) -> usize {\n    let view = &text;\n    text.push('x');\n    view.len()\n}\n";
    let outcome = compile_source(rejected);
    assert!(
        outcome.is_err(),
        "a borrow error must not produce a fact file"
    );
}
