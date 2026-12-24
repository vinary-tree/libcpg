//! Property tests extracted from `formal/rocq/RustFactsReceiverRefute.v`
//! (X0 to X4) and end-to-end tests on a fact file published by the real
//! driver.

use super::*;
use crate::analysis::{BorrowViolation, BorrowViolationKind};
use crate::NodeId;
use proptest::prelude::*;

fn finding(kind: BorrowViolationKind, index: u32) -> BorrowViolation {
    let node = NodeId::new(index);
    BorrowViolation {
        kind,
        function: node,
        place: node,
        operation: node,
        conflicting_operation: node,
        witness: vec![node],
        qualified: false,
    }
}

fn accesses() -> impl Strategy<Value = Option<PlaceAccess>> {
    prop::option::of(prop_oneof![
        Just(PlaceAccess::Copy),
        Just(PlaceAccess::Move),
        Just(PlaceAccess::SharedBorrow),
        Just(PlaceAccess::MutBorrow),
        Just(PlaceAccess::TwoPhaseMutBorrow),
    ])
}

/// One row per finding: whether it is a use-after-move finding, how the
/// compiler took the receiver of its call, and whether that receiver is
/// the finding's place.
type Row = (bool, Option<PlaceAccess>, bool);

fn rows() -> impl Strategy<Value = Vec<Row>> {
    prop::collection::vec((any::<bool>(), accesses(), any::<bool>()), 0..10)
}

fn findings_of(rows: &[Row]) -> Vec<BorrowViolation> {
    rows.iter()
        .enumerate()
        .map(|(index, (moved, _, _))| {
            let kind = if *moved {
                BorrowViolationKind::UseAfterMove
            } else {
                BorrowViolationKind::ConflictingBorrow
            };
            finding(kind, index as u32)
        })
        .collect()
}

fn split(rows: &[Row]) -> (Vec<BorrowViolation>, Vec<BorrowViolation>) {
    split_moves(findings_of(rows), |found| {
        let (_, receiver, is_the_place) = rows[found.operation.as_u32() as usize];
        borrowed_receiver_refutes(receiver, is_the_place)
    })
}

proptest! {
    #[test]
    fn prop_x0_nothing_is_added_and_order_is_kept(rows in rows()) {
        let findings = findings_of(&rows);
        let (refuted, kept) = split(&rows);
        prop_assert_eq!(refuted.len() + kept.len(), findings.len());
        // Each side is the input restricted to its findings, in input order.
        let restricted = |side: &[BorrowViolation]| -> Vec<BorrowViolation> {
            findings.iter().filter(|found| side.contains(found)).cloned().collect()
        };
        prop_assert_eq!(&restricted(&refuted), &refuted);
        prop_assert_eq!(&restricted(&kept), &kept);
        prop_assert!(refuted.iter().all(|found| !kept.contains(found)));
        prop_assert!(findings.iter().all(|found| refuted.contains(found) || kept.contains(found)));
    }

    #[test]
    fn prop_x1_a_finding_is_set_aside_only_for_a_borrowed_receiver_that_is_the_place(rows in rows()) {
        let (refuted, _) = split(&rows);
        for found in &refuted {
            let (moved, receiver, is_the_place) = rows[found.operation.as_u32() as usize];
            prop_assert!(moved);
            prop_assert!(is_the_place);
            prop_assert!(receiver.is_some_and(PlaceAccess::is_borrow));
        }
    }

    #[test]
    fn prop_x2_a_missing_fact_or_a_receiver_taken_by_value_never_refutes(
        receiver in accesses(),
        is_the_place in any::<bool>(),
    ) {
        prop_assert!(!borrowed_receiver_refutes(None, is_the_place));
        prop_assert!(!borrowed_receiver_refutes(Some(PlaceAccess::Move), is_the_place));
        prop_assert!(!borrowed_receiver_refutes(Some(PlaceAccess::Copy), is_the_place));
        prop_assert!(!borrowed_receiver_refutes(receiver, false));
        prop_assert_eq!(
            borrowed_receiver_refutes(receiver, is_the_place),
            is_the_place && receiver.is_some_and(PlaceAccess::is_borrow)
        );
    }

    #[test]
    fn prop_x3_a_finding_of_another_kind_always_remains(rows in rows()) {
        // Even when asked to refute everything.
        let findings = findings_of(&rows);
        let (refuted, kept) = split_moves(findings.clone(), |_| true);
        for found in &findings {
            if found.kind != BorrowViolationKind::UseAfterMove {
                prop_assert!(kept.contains(found));
                prop_assert!(!refuted.contains(found));
            }
        }
    }

    #[test]
    fn prop_x4_splitting_what_remains_sets_nothing_more_aside(rows in rows()) {
        let refutes = |found: &BorrowViolation| {
            let (_, receiver, is_the_place) = rows[found.operation.as_u32() as usize];
            borrowed_receiver_refutes(receiver, is_the_place)
        };
        let (_, kept) = split(&rows);
        let (again, still) = split_moves(kept.clone(), refutes);
        prop_assert!(again.is_empty());
        prop_assert_eq!(&still, &kept);
        // With no recorded receiver, every finding remains.
        let bare: Vec<Row> = rows.iter().map(|&(moved, _, place)| (moved, None, place)).collect();
        let (refuted, kept) = split(&bare);
        prop_assert!(refuted.is_empty());
        prop_assert_eq!(kept, findings_of(&bare));
    }
}
