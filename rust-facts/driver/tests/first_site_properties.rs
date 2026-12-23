//! Executable refinements of formal/tla/RustFactsFirstSite.tla and
//! formal/rocq/RustFactsFirstSite.v. Stable S-IDs map to the ledger in
//! rust-facts/driver/docs/first-site-invariants.md.
#![feature(rustc_private)]

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    FirstSiteObservations, SiteOperand, SitePredicate, classify_first_site, complete_first_site,
};
use proptest::prelude::*;

fn predicate(
    kind: u8,
    projection_empty: bool,
    direct_local: bool,
    root_span: bool,
    span_bounded: bool,
) -> SitePredicate {
    SitePredicate {
        operand: match kind % 3 {
            0 => SiteOperand::Copy,
            1 => SiteOperand::Move,
            _ => SiteOperand::Other,
        },
        projection_empty,
        direct_local,
        root_span,
        span_bounded,
    }
}

fn observation(
    gates: [bool; 5],
    body_count: u16,
    visited: u16,
    ledgers: u16,
    eligible: u16,
    emitted: u16,
) -> FirstSiteObservations {
    FirstSiteObservations {
        full_compilation_success: gates[0],
        identity_checked: gates[1],
        within_caps: gates[2],
        source_checked: gates[3],
        canonical_wire: gates[4],
        body_count: usize::from(body_count),
        visited_bodies: usize::from(visited),
        ledger_count: usize::from(ledgers),
        eligible_sites: u64::from(eligible),
        emitted_rows: u64::from(emitted),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    // TLA TypeOK: the owned classifier cannot produce a relation outside
    // the v1 {Copy, Move} domain, even for arbitrary guard combinations.
    #[test]
    fn s0_type_domain_is_closed(
        kind in any::<u8>(),
        projection in any::<bool>(),
        direct in any::<bool>(),
        root in any::<bool>(),
        bounded in any::<bool>(),
    ) {
        prop_assert!(matches!(
            classify_first_site(predicate(kind, projection, direct, root, bounded)),
            None | Some(1 | 2)
        ));
    }

    // TLA S1 and Rocq S1/S2/S3: every scanned use partitions into one
    // supported Copy/Move row or one exclusion; no unsupported row leaks.
    #[test]
    fn s1_s2_s3_classification_partition_and_exact_relation(
        inputs in prop::collection::vec((any::<u8>(), any::<bool>(), any::<bool>(),
                                         any::<bool>(), any::<bool>()), 0..256)
    ) {
        let mut rows = 0usize;
        let mut excluded = 0usize;
        for (kind, projection, direct, root, bounded) in &inputs {
            let site = predicate(*kind, *projection, *direct, *root, *bounded);
            let guards = *projection && *direct && *root && *bounded;
            let expected = if guards {
                match kind % 3 { 0 => Some(1), 1 => Some(2), _ => None }
            } else { None };
            let observed = classify_first_site(site);
            prop_assert_eq!(observed, expected);
            if observed.is_some() { rows += 1; } else { excluded += 1; }
        }
        prop_assert_eq!(rows + excluded, inputs.len());
    }

    // TLA S3/S4/S5/S6 and Rocq S4/S5/S6: terminal authorization is exactly
    // the independent conjunction; a provisional or failed compile cannot
    // publish even if callback rows are present.
    #[test]
    fn s3_s4_s5_s6_complete_is_exact_terminal_conjunction(
        gates in any::<[bool; 5]>(),
        body_count in 0u16..8,
        visited in 0u16..8,
        ledgers in 0u16..8,
        eligible in 0u16..16,
        emitted in 0u16..16,
    ) {
        let o = observation(gates, body_count, visited, ledgers, eligible, emitted);
        let expected = gates.into_iter().all(|gate| gate)
            && visited == body_count
            && ledgers == body_count
            && emitted == eligible;
        prop_assert_eq!(complete_first_site(o), expected);
    }

    #[test]
    fn s6_failed_compile_and_row_mismatch_never_complete(
        tail in any::<[bool; 4]>(),
        count in 0u16..64,
        eligible in 0u16..64,
    ) {
        let failing = observation([false, tail[0], tail[1], tail[2], tail[3]],
                                  count, count, count, eligible, eligible);
        prop_assert!(!complete_first_site(failing));
        let missing = observation([true; 5], count, count, count,
                                  eligible.saturating_add(1), eligible);
        prop_assert!(!complete_first_site(missing));
    }
}
