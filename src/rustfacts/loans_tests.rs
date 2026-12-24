//! Property tests extracted from `formal/rocq/RustFactsLoanJoin.v` (H0 to
//! H6) and end-to-end tests on a fact file published by the real driver.

use super::*;
use crate::analysis::{BorrowViolation, BorrowViolationKind};
use crate::NodeId;
use libcpg_rust_fact_wire::loans::{validate_loan, Loan};
use proptest::prelude::*;

const SOURCE_BYTES: usize = 64;
const BODIES: usize = 2;

/// Loan rows whose every field may break a rule.
fn arbitrary_row() -> impl Strategy<Value = Loan> {
    (
        (0_u32..4, 0_u32..9, 0_u32..2, 0_u8..7, 0_u8..9),
        (0_u64..70, 0_u64..70, 0_u64..70, 0_u64..70),
    )
        .prop_map(
            |((body, loan, source_id, kind, flags), (start, end, first, last))| Loan {
                body,
                loan,
                source_id,
                kind,
                flags,
                start_byte: start,
                end_byte: end,
                live_start: first,
                live_end: last,
            },
        )
}

/// Admitted loan facts: a borrow inside its live extent.
fn arbitrary_fact() -> impl Strategy<Value = LoanFact> {
    (0_usize..20, 0_usize..10, 1_usize..10, 0_usize..20, 0_u32..5).prop_map(
        |(live_start, before, length, after, loan)| LoanFact {
            body: 0,
            loan,
            kind: LoanKind::Shared,
            start_byte: live_start + before,
            end_byte: live_start + before + length,
            live_start,
            live_end: live_start + before + length + after,
            live_at_suspension: false,
            live_at_return: false,
            activated: false,
        },
    )
}

fn arbitrary_step() -> impl Strategy<Value = PathStep> {
    prop_oneof![
        (0_u32..3).prop_map(PathStep::Field),
        Just(PathStep::Deref),
        (0_u32..2).prop_map(PathStep::Variant),
        Just(PathStep::Index),
    ]
}

fn arbitrary_use() -> impl Strategy<Value = PlaceUseFact> {
    (
        0_u32..2,
        0_u32..3,
        prop::sample::select(vec![
            PlaceAccess::Copy,
            PlaceAccess::Move,
            PlaceAccess::SharedBorrow,
            PlaceAccess::MutBorrow,
            PlaceAccess::TwoPhaseMutBorrow,
        ]),
        prop::collection::vec(arbitrary_step(), 0..4),
    )
        .prop_map(|(body, base_local, access, path)| PlaceUseFact {
            body,
            basic_block: 0,
            statement_index: 0,
            base_local,
            start_byte: 0,
            end_byte: 1,
            access,
            path,
        })
}

fn finding(kind: BorrowViolationKind, operation: u32) -> BorrowViolation {
    BorrowViolation {
        kind,
        function: NodeId::new(0),
        place: NodeId::new(1),
        operation: NodeId::new(operation),
        conflicting_operation: NodeId::new(2),
        witness: Vec::new(),
        qualified: false,
    }
}

proptest! {
    #[test]
    fn prop_h0_a_loan_is_admitted_exactly_when_the_wire_accepts_it(row in arbitrary_row()) {
        let admitted = admit_loan(&row, SOURCE_BYTES, BODIES);
        prop_assert_eq!(
            admitted.is_some(),
            validate_loan(&row, BODIES, SOURCE_BYTES as u64).is_ok()
        );
        if let Some(fact) = admitted {
            // Admitted unchanged.
            prop_assert_eq!((fact.body, fact.loan), (row.body, row.loan));
            prop_assert_eq!(
                (fact.start_byte as u64, fact.end_byte as u64),
                (row.start_byte, row.end_byte)
            );
            prop_assert_eq!(
                (fact.live_start as u64, fact.live_end as u64),
                (row.live_start, row.live_end)
            );
            prop_assert!(fact.live_start <= fact.start_byte && fact.end_byte <= fact.live_end);
            prop_assert!(!fact.activated || fact.kind == LoanKind::TwoPhase);
            prop_assert!(!fact.is_over_in(fact.start_byte, fact.end_byte));
        }
    }

    #[test]
    fn prop_h1_a_finding_is_refuted_exactly_when_every_loan_of_the_earlier_borrow_is_over(
        earlier in prop::collection::vec(arbitrary_fact(), 0..4),
        later in (0_usize..60, 1_usize..6),
    ) {
        let later = (later.0, later.0 + later.1);
        let expected = !earlier.is_empty()
            && earlier.iter().all(|loan| later.1 <= loan.live_start || loan.live_end <= later.0);
        prop_assert_eq!(ended_loans_refute(&earlier, later), expected);
    }

    #[test]
    fn prop_h2_no_loan_fact_refutes_nothing(later in (0_usize..60, 1_usize..6)) {
        prop_assert!(!ended_loans_refute(&[], (later.0, later.0 + later.1)));
    }

    #[test]
    fn prop_h3_a_refuted_later_borrow_shares_no_byte_with_any_live_extent(
        earlier in prop::collection::vec(arbitrary_fact(), 1..4),
        later in (0_usize..60, 1_usize..6),
    ) {
        let later = (later.0, later.0 + later.1);
        if ended_loans_refute(&earlier, later) {
            for loan in &earlier {
                for byte in later.0..later.1 {
                    prop_assert!(!(loan.live_start..loan.live_end).contains(&byte));
                }
            }
        } else {
            // Kept: some loan's live extent reaches into the later borrow.
            let reached = earlier.iter().any(|loan| {
                (later.0..later.1).any(|byte| (loan.live_start..loan.live_end).contains(&byte))
            });
            prop_assert!(reached);
        }
    }

    #[test]
    fn prop_h4_every_finding_is_refuted_or_kept_and_only_conflicts_are_refuted(
        rows in prop::collection::vec((any::<bool>(), any::<bool>()), 0..10),
    ) {
        let findings: Vec<BorrowViolation> = rows
            .iter()
            .enumerate()
            .map(|(index, (conflict, _))| {
                let kind = if *conflict {
                    BorrowViolationKind::ConflictingBorrow
                } else {
                    BorrowViolationKind::UseAfterMove
                };
                finding(kind, index as u32)
            })
            .collect();
        let answer = |found: &BorrowViolation| rows[found.operation.as_u32() as usize].1;
        let (refuted, kept) = split_conflicts(findings.clone(), answer);
        // Nothing is lost or repeated, and each side keeps its order.
        let expected_refuted: Vec<BorrowViolation> = findings
            .iter()
            .filter(|found| found.kind == BorrowViolationKind::ConflictingBorrow && answer(found))
            .cloned()
            .collect();
        let expected_kept: Vec<BorrowViolation> = findings
            .iter()
            .filter(|found| !(found.kind == BorrowViolationKind::ConflictingBorrow && answer(found)))
            .cloned()
            .collect();
        prop_assert_eq!(refuted.len() + kept.len(), findings.len());
        prop_assert_eq!(&refuted, &expected_refuted);
        prop_assert_eq!(&kept, &expected_kept);
        // Only conflicting-borrow findings are set aside.
        prop_assert!(refuted
            .iter()
            .all(|found| found.kind == BorrowViolationKind::ConflictingBorrow));
    }

    #[test]
    fn prop_h5_every_fact_is_attached_or_compiler_only(
        suspension in prop::option::of(0_usize..4),
        declaration in prop::option::of((0_u32..9).prop_map(NodeId::new)),
        stored in 0_usize..9,
        ranges in prop::collection::btree_set((0_usize..9, 9_usize..18), 0..6),
        borrow in (0_usize..9, 9_usize..18),
    ) {
        // A stored variable needs its suspension and its binding.
        match place_stored(suspension, declaration, stored) {
            Ok(found) => {
                prop_assert_eq!(Some(found.suspension), suspension);
                prop_assert_eq!(Some(found.declaration), declaration);
                prop_assert_eq!(found.stored, stored);
            }
            Err(fact) => {
                prop_assert_eq!(fact, stored);
                prop_assert!(suspension.is_none() || declaration.is_none());
            }
        }
        // A loan needs a node with exactly the range of its borrow.
        let ranges: Vec<(usize, usize)> = ranges.into_iter().collect();
        prop_assert_eq!(loan_is_attached(&ranges, borrow), ranges.contains(&borrow));
    }

    #[test]
    fn prop_h6_borrows_of_different_fields_overlap_in_neither_direction(
        earlier in arbitrary_use(),
        later in arbitrary_use(),
    ) {
        let is_borrow = |access: PlaceAccess| !matches!(access, PlaceAccess::Copy | PlaceAccess::Move);
        let refuted = different_fields_refute(&earlier, &later);
        // The order of the two borrows does not matter.
        prop_assert_eq!(refuted, different_fields_refute(&later, &earlier));
        if refuted {
            prop_assert!(is_borrow(earlier.access) && is_borrow(later.access));
            prop_assert_eq!((earlier.body, earlier.base_local), (later.body, later.base_local));
            // Neither place contains the other.
            prop_assert!(!later.path.starts_with(&earlier.path));
            prop_assert!(!earlier.path.starts_with(&later.path));
            // The first step at which they differ is a field on both sides.
            let (first, second) = earlier
                .path
                .iter()
                .zip(&later.path)
                .find(|(first, second)| first != second)
                .expect("the paths differ");
            prop_assert!(matches!((first, second), (PathStep::Field(_), PathStep::Field(_))));
        }
        // A borrow never has different fields from itself.
        prop_assert!(!different_fields_refute(&earlier, &earlier));
    }
}

mod with_parser {
    use super::super::join_tests::with_parser::graph;
    use super::super::tests::fixture_policy;
    use super::*;
    use crate::analysis::borrow_check;
    use crate::{CodePropertyGraph, CpgNodeKind};

    const LABEL: &str = "/var/tmp/libcpg-rf-receipt/fixture/loans.rs";
    const SOURCE: &str = include_str!("../../tests/fixtures/rust-facts/loans.rs");
    const FILE: &[u8] = include_bytes!("../../tests/fixtures/rust-facts/loans.use.complete");

    fn facts() -> RustUseFacts {
        let policy = UseIngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test(),
        };
        ingest_published_uses(FILE, SOURCE.as_bytes(), LABEL, &policy)
            .expect("the committed loans fixture is a valid published file")
    }

    fn site_join(cpg: &CodePropertyGraph) -> SiteJoin {
        let site_policy = IngestPolicy {
            expected_worker_sha256: fixture_policy().expected_worker_sha256,
            limits: UseWireLimits::local_test().uses.base,
        };
        let sites = ingest_published(FILE, SOURCE.as_bytes(), LABEL, &site_policy)
            .expect("a place-use file is also a valid site file");
        join_sites(cpg, &sites).expect("site facts describe the graph's source")
    }

    fn function(cpg: &CodePropertyGraph, name: &str) -> NodeId {
        cpg.functions()
            .find_map(|node| match &node.kind {
                CpgNodeKind::Function { signature } if signature.name.as_ref() == name => {
                    Some(node.id)
                }
                _ => None,
            })
            .expect("the fixture function is represented")
    }

    #[test]
    fn a_use_after_a_borrowing_method_call_is_no_use_after_move() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let uses = join_place_uses(&cpg, &facts).expect("the facts describe this source");
        let sites = site_join(&cpg);
        let target = function(&cpg, "moved_before");
        // Without types, `text.len()` is recorded as a move of `text`, so
        // the later `drop(text)` is reported as a use after move.
        let before = borrow_check(&cpg, target).expect("the function is analysable");
        let false_moves: Vec<&BorrowViolation> = before
            .iter()
            .filter(|found| found.kind == BorrowViolationKind::UseAfterMove)
            .collect();
        assert_eq!(false_moves.len(), 1);
        assert_eq!(
            text(&cpg, false_moves[0].conflicting_operation),
            "text.len()"
        );
        assert!(!false_moves[0].qualified);
        // The compiler borrowed the receiver of that call.
        assert_eq!(
            uses.receiver_mode_at(false_moves[0].conflicting_operation),
            Some(PlaceAccess::SharedBorrow)
        );
        let (range, _) = uses
            .borrowed_receiver_at(false_moves[0].conflicting_operation)
            .expect("the receiver borrow is recorded");
        assert_eq!(&SOURCE[range.0..range.1], "text");

        let after = borrow_check_with_all_facts(&cpg, target, &sites, &uses)
            .expect("the facts describe this source");
        assert!(after
            .violations()
            .iter()
            .all(|found| found.kind != BorrowViolationKind::UseAfterMove));
        assert_eq!(after.refuted_by_borrowed_receivers().len(), 1);
        assert_eq!(&after.refuted_by_borrowed_receivers()[0], false_moves[0]);

        // Over the whole fixture nothing else is set aside for this
        // reason, and no finding is lost: every finding of the syntactic
        // check is kept or in exactly one set-aside list.
        let mut set_aside = 0;
        for function in cpg.functions() {
            let report = borrow_check_with_all_facts(&cpg, function.id, &sites, &uses)
                .expect("the facts describe this source");
            set_aside += report.refuted_by_borrowed_receivers().len();
            assert!(report
                .refuted_by_borrowed_receivers()
                .iter()
                .all(|found| !report.violations().contains(found)));
        }
        assert_eq!(set_aside, 1);
    }

    fn text(cpg: &CodePropertyGraph, node: NodeId) -> &'static str {
        let range = cpg.node(node).expect("node exists").range;
        &SOURCE[range.start as usize..range.end as usize]
    }

    /// The byte range of the `nth` occurrence of `needle` inside function
    /// `name`.
    fn range_in(cpg: &CodePropertyGraph, name: &str, needle: &str, nth: usize) -> (usize, usize) {
        let whole = cpg.node(function(cpg, name)).expect("node exists").range;
        let (from, to) = (whole.start as usize, whole.end as usize);
        let start = SOURCE[from..to]
            .match_indices(needle)
            .nth(nth)
            .map(|(at, _)| from + at)
            .expect("the text occurs in the function");
        (start, start + needle.len())
    }

    #[test]
    fn every_loan_of_the_fixture_is_attached_to_its_borrow_expression() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let join = join_loans(&cpg, &facts).expect("the facts describe this source");
        assert_eq!(facts.loans().len(), 36);
        assert_eq!(join.attached().len(), facts.loans().len());
        assert!(join.compiler_only().is_empty());
        // The join is ordered by borrow range, and every loan contains its
        // borrow in its live extent.
        assert!(join.attached().windows(2).all(|pair| pair[0] <= pair[1]));
        for (range, loan) in join.attached() {
            assert_eq!(*range, (loan.start_byte, loan.end_byte));
            assert!(!loan.is_over_in(loan.start_byte, loan.end_byte));
        }
        // One expression, one loan.
        let shared = join.loans_in(range_in(&cpg, "lexical", "&text", 0));
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].1.kind, LoanKind::Shared);
        assert_eq!(
            &SOURCE[shared[0].1.live_start..shared[0].1.live_end],
            "view = &text;\n    let length = view.len()"
        );
        // A returned reborrow creates one loan per step, all live at return.
        let escaping = join.loans_in(range_in(&cpg, "escapes", "&mut pair.left", 0));
        assert_eq!(escaping.len(), 3);
        assert!(escaping
            .iter()
            .all(|(_, loan)| loan.kind == LoanKind::Mutable && loan.live_at_return));
        // The receiver of `push` is a two-phase loan the call activates.
        let receiver = join.loans_in(range_in(&cpg, "lexical", "text", 2));
        assert_eq!(receiver.len(), 1);
        assert_eq!(receiver[0].1.kind, LoanKind::TwoPhase);
        assert!(receiver[0].1.activated);
        // A reference kept across an await.
        let held = join.loans_in(range_in(&cpg, "across", "&text", 0));
        assert!(held[0].1.live_at_suspension);
        // A range that is no borrow expression has no loan.
        assert!(join
            .loans_in(range_in(&cpg, "lexical", "length", 0))
            .is_empty());
        assert!(join.loans_at(&cpg, NodeId::new(u32::MAX)).is_empty());
    }

    #[test]
    fn a_borrow_that_ended_around_a_loop_is_not_a_conflict() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let uses = join_place_uses(&cpg, &facts).expect("the facts describe this source");
        let loans = join_loans(&cpg, &facts).expect("the facts describe this source");
        let sites = site_join(&cpg);
        let target = function(&cpg, "alternating");

        // Syntax alone: `last` is used again on the next iteration, so the
        // shared borrow looks live where `&mut values` is taken.
        let before = borrow_check(&cpg, target).expect("syntactic check runs");
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].kind, BorrowViolationKind::ConflictingBorrow);
        assert_eq!(text(&cpg, before[0].conflicting_operation), "&values");
        assert_eq!(text(&cpg, before[0].operation), "&mut values");

        // Place-use facts alone cannot decide it: both borrow all of `values`.
        let with_uses = borrow_check_with_all_facts(&cpg, target, &sites, &uses)
            .expect("the facts describe this source");
        assert_eq!(with_uses.violations(), &before[..]);
        assert!(with_uses.refuted_by_ended_loans().is_empty());

        // The loan facts say the shared borrow is over at `&mut values`.
        let after = borrow_check_with_loan_facts(&cpg, target, &sites, &uses, &loans)
            .expect("the facts describe this source");
        assert!(after.violations().is_empty());
        assert_eq!(after.refuted_by_ended_loans(), &before[..]);
        assert!(after.refuted_by_disjoint_fields().is_empty());
        let earlier = loans.loans_at(&cpg, before[0].conflicting_operation);
        assert_eq!(earlier.len(), 1);
        assert_eq!(
            &SOURCE[earlier[0].1.live_start..earlier[0].1.live_end],
            "last = &values;\n        total += last.len() as u32"
        );
    }

    #[test]
    fn borrows_of_two_fields_that_are_live_together_are_not_a_conflict() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let uses = join_place_uses(&cpg, &facts).expect("the facts describe this source");
        let loans = join_loans(&cpg, &facts).expect("the facts describe this source");
        let sites = site_join(&cpg);
        let target = function(&cpg, "fields");

        let before = borrow_check(&cpg, target).expect("syntactic check runs");
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].kind, BorrowViolationKind::ConflictingBorrow);
        assert_eq!(
            text(&cpg, before[0].conflicting_operation),
            "&mut pair.left"
        );
        assert_eq!(text(&cpg, before[0].operation), "&pair.right");

        // The two loans are live together, so the loan rule does not apply.
        let later = cpg.node(before[0].operation).expect("node").range;
        assert!(!ended_loans_refute(
            loans
                .loans_at(&cpg, before[0].conflicting_operation)
                .iter()
                .map(|(_, loan)| loan),
            (later.start as usize, later.end as usize),
        ));
        // They borrow different fields of `pair`.
        let after = borrow_check_with_loan_facts(&cpg, target, &sites, &uses, &loans)
            .expect("the facts describe this source");
        assert!(after.violations().is_empty());
        assert!(after.refuted_by_ended_loans().is_empty());
        assert_eq!(after.refuted_by_disjoint_fields(), &before[..]);
    }

    #[test]
    fn findings_the_loan_facts_do_not_cover_are_kept() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let uses = join_place_uses(&cpg, &facts).expect("the facts describe this source");
        let loans = join_loans(&cpg, &facts).expect("the facts describe this source");
        let sites = site_join(&cpg);
        // Over the whole fixture, the loan-aware check sets aside exactly
        // the two conflicting-borrow findings and changes nothing else.
        let mut set_aside = 0;
        for function in cpg.functions() {
            let with_uses = borrow_check_with_all_facts(&cpg, function.id, &sites, &uses)
                .expect("the facts describe this source");
            let with_loans = borrow_check_with_loan_facts(&cpg, function.id, &sites, &uses, &loans)
                .expect("the facts describe this source");
            let moved: Vec<&BorrowViolation> = with_uses
                .violations()
                .iter()
                .filter(|found| !with_loans.violations().contains(found))
                .collect();
            assert!(moved
                .iter()
                .all(|found| found.kind == BorrowViolationKind::ConflictingBorrow));
            assert_eq!(
                with_loans.violations().len() + moved.len(),
                with_uses.violations().len()
            );
            assert_eq!(with_loans.applied(), with_uses.applied());
            set_aside += moved.len();
        }
        assert_eq!(set_aside, 2);
    }

    #[test]
    fn each_await_keeps_exactly_the_variables_the_compiler_stores() {
        let facts = facts();
        let cpg = graph(SOURCE);
        let stored = join_stored_variables(&cpg, &facts).expect("the facts describe this source");
        assert!(stored.compiler_only().is_empty());
        assert_eq!(stored.matched().len(), facts.stored_variables().len());
        let names = |name: &str| -> Vec<&str> {
            let whole = cpg.node(function(&cpg, name)).expect("node").range;
            let suspension = facts
                .suspensions()
                .iter()
                .position(|point| {
                    (whole.start as usize..whole.end as usize).contains(&point.start_byte)
                })
                .expect("the function awaits");
            stored
                .stored_at(suspension)
                .iter()
                .map(|found| text(&cpg, found.declaration))
                .collect()
        };
        assert_eq!(names("across"), ["text", "view"]);
        // `text` was moved into `drop` before the await, but it was
        // borrowed earlier and the compiler keeps its slot.
        assert_eq!(names("moved_before"), ["text", "length"]);
        // A suspension with no stored variable has an empty answer.
        assert!(stored.stored_at(usize::MAX).is_empty());

        // The scope-based list is an upper bound of this one.
        let lifetimes =
            join_variable_lifetimes(&cpg, &facts).expect("the facts describe this source");
        let scopes = variables_in_scope_across_suspensions(&cpg, &facts, &lifetimes)
            .expect("the lifetimes come from these facts");
        for found in stored.matched() {
            assert!(
                scopes.iter().any(|scope| {
                    (scope.suspension, scope.declaration) == (found.suspension, found.declaration)
                }),
                "`{}` is stored but not in scope",
                text(&cpg, found.declaration)
            );
        }

        // Every stored variable here is `Send`.
        let types = join_local_types(&cpg, &facts).expect("the facts describe this source");
        assert!(not_send_stored_across_suspensions(&stored, &types, &facts)
            .expect("the joins come from these facts")
            .is_empty());
    }

    #[test]
    fn a_stored_value_that_is_not_send_is_reported() {
        use super::super::resolution_tests::with_parser::{facts as resolution_facts, SOURCE};
        let facts = resolution_facts();
        let cpg = graph(SOURCE);
        let stored = join_stored_variables(&cpg, &facts).expect("the facts describe this source");
        let types = join_local_types(&cpg, &facts).expect("the facts describe this source");
        let reported = not_send_stored_across_suspensions(&stored, &types, &facts)
            .expect("the joins come from these facts");
        let names: Vec<&str> = reported
            .iter()
            .map(|found| {
                let range = cpg.node(found.declaration).expect("node").range;
                &SOURCE[range.start as usize..range.end as usize]
            })
            .collect();
        // `holds_shared` keeps two `Rc` values across its await: `kept`,
        // which is read afterwards, and its parameter `shared`, which is
        // not read again but must be dropped when the body ends.
        assert_eq!(names, ["shared", "kept"]);
        // `future` in `pending` is consumed by the await that suspends, so
        // it is in scope there but is not a stored variable.
        assert!(!stored.matched().iter().any(|found| {
            let range = cpg.node(found.declaration).expect("node").range;
            &SOURCE[range.start as usize..range.end as usize] == "future"
        }));
        for found in &reported {
            assert_eq!(
                facts.local_types()[found.local_type].send,
                TypeProperty::DoesNotHold
            );
        }
    }

    #[test]
    fn facts_of_another_text_or_compilation_are_refused() {
        let facts = facts();
        let other = graph("fn other() {}\n");
        assert_eq!(
            join_loans(&other, &facts).err(),
            Some(JoinRefusal::SourceMismatch)
        );
        assert_eq!(
            join_stored_variables(&other, &facts).err(),
            Some(JoinRefusal::SourceMismatch)
        );
        let cpg = graph(SOURCE);
        let uses = join_place_uses(&cpg, &facts).expect("joins");
        let sites = site_join(&cpg);
        let another = facts.as_another_compilation();
        let other_loans = join_loans(&cpg, &another).expect("the text is the same");
        let target = function(&cpg, "alternating");
        assert_eq!(
            borrow_check_with_loan_facts(&cpg, target, &sites, &uses, &other_loans).err(),
            Some(JoinRefusal::SourceMismatch)
        );
        let stored = join_stored_variables(&cpg, &facts).expect("joins");
        let types = join_local_types(&cpg, &facts).expect("joins");
        assert_eq!(
            not_send_stored_across_suspensions(&stored, &types, &another).err(),
            Some(JoinRefusal::SourceMismatch)
        );
    }
}
